//! DVD-Video の画素処理 (RGB→YUV、プレイヤー出力、動き探索) の GPU 版。
//!
//! シェーダーの本体は `shaders/dvdvideo.slang`。`generated/dvdvideo.wgsl` は
//! `scripts/build-shaders.ps1` で slangc から生成したもので、slangc なしでもビルドできる。
//! 符号化・復号の可変長符号は CPU のまま。ここは画素単位で重い部分だけを受け持つ。
//!
//! CPU 版を基準に比較するテストは `tests/gpu_compare.rs`。

use std::sync::mpsc::channel;

use crate::mpeg2::{CodecFormat, MotionVector, Yuv420};
use crate::{DvdFormat, DvdOutput, DvdVideoParams};
use rarvs_composite::GpuContext;
use rarvs_core::video::VideoFrame;

pub const WGSL: &str = include_str!("../../generated/dvdvideo.wgsl");

/// RGB→YUV のカーネル (この順に流す)
pub const YUV_KERNELS: [&str; 2] = ["dvdY", "dvdChroma"];
/// プレイヤーの YUV→RGB
pub const PLAYER_KERNEL: &str = "dvdPlayer";
/// 動き探索 (ワークグループ = マクロブロック)
pub const SAD_KERNEL: &str = "dvdSad";

/// `DvdParams` (shaders/dvdvideo.slang) と同じ並び。48 バイト
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct DvdGpuParams {
    width: u32,
    height: u32,
    src_width: u32,
    dst_width: u32,
    mb_width: u32,
    mb_height: u32,
    search_limit: i32,
    chroma_interp: u32,
    dac_step: f32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

const _: () = assert!(std::mem::size_of::<DvdGpuParams>() == 48);

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn ceil_div(a: u32, b: u32) -> u32 {
    a.div_ceil(b)
}

/// DVD プレイヤーの画素処理を GPU で行うホスト。
///
/// 同じ大きさの映像 (フォーマット・有効幅は固定) を前提にバッファを 1 回だけ確保し、
/// フィールドごとの入力だけを差し替える。
pub struct GpuDvd {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: DvdFormat,
    codec: CodecFormat,
    yuv: [wgpu::ComputePipeline; 2],
    player: wgpu::ComputePipeline,
    sad: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    source: wgpu::Texture,
    planes: wgpu::Buffer,
    rgb: wgpu::Buffer,
    cur_y: wgpu::Buffer,
    ref_y: wgpu::Buffer,
    mv: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// RGB をアップロードするときの一時領域 (RGBA float)
    source_staging: Vec<f32>,
    /// u8 の平面を u32 に広げる一時領域
    plane_staging: Vec<u32>,
}

impl GpuDvd {
    pub fn new(ctx: &GpuContext, format: DvdFormat, codec: CodecFormat) -> Self {
        assert_eq!(format.frame_lines, codec.height);
        let device = ctx.device.clone();
        let queue = ctx.queue.clone();
        let w = codec.width as u32;
        let h = codec.height as u32;
        let (cw, ch) = (w / 2, h / 2);
        let mbw = w / 16;
        let mbh = h / 16;
        let src_w = format.active_width as u32;
        let dst_w = format.active_width as u32;

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rarvs-dvdvideo"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });

        let entries = [
            storage_entry(0, true),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            storage_entry(2, false),
            storage_entry(3, false),
            storage_entry(4, false),
            storage_entry(5, false),
            storage_entry(6, false),
        ];
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rarvs-dvdvideo"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rarvs-dvdvideo"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let yuv = [make(YUV_KERNELS[0]), make(YUV_KERNELS[1])];
        let player = make(PLAYER_KERNEL);
        let sad = make(SAD_KERNEL);

        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dvd-params"),
            size: std::mem::size_of::<DvdGpuParams>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let source = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dvd-source"),
            size: wgpu::Extent3d {
                width: src_w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let planes_len = (w * h + 2 * cw * ch) as u64;
        let rgb_len = (dst_w * h * 3) as u64;
        let mv_len = (mbw * mbh * 4) as u64;
        let make_storage = |label: &str, size: u64, copy_src: bool| {
            let mut usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            if copy_src {
                usage |= wgpu::BufferUsages::COPY_SRC;
            }
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size * 4,
                usage,
                mapped_at_creation: false,
            })
        };
        let planes = make_storage("dvd-planes", planes_len, true);
        let rgb = make_storage("dvd-rgb", rgb_len, true);
        let cur_y = make_storage("dvd-cur-y", (w * h) as u64, false);
        let ref_y = make_storage("dvd-ref-y", (w * h) as u64, false);
        let mv = make_storage("dvd-mv", mv_len, true);

        let source_view = source.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rarvs-dvdvideo"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&source_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: planes.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: rgb.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: cur_y.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: ref_y.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: mv.as_entire_binding(),
                },
            ],
        });

        Self {
            device,
            queue,
            format,
            codec,
            yuv,
            player,
            sad,
            params,
            source,
            planes,
            rgb,
            cur_y,
            ref_y,
            mv,
            bind_group,
            source_staging: vec![0.0; (src_w * h * 4) as usize],
            plane_staging: Vec::with_capacity(planes_len as usize),
        }
    }

    fn write_params(&self, p: DvdGpuParams) {
        self.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
    }

    fn dispatch(&self, pipeline: &wgpu::ComputePipeline, x: u32, y: u32, z: u32) {
        let mut cmd = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("rarvs-dvdvideo"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(x, y, z);
        }
        self.queue.submit([cmd.finish()]);
    }

    fn read_buffer<T>(&self, src: &wgpu::Buffer, size: u64, read: impl FnOnce(&[u8]) -> T) -> T {
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dvd-readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut cmd = self.device.create_command_encoder(&Default::default());
        cmd.copy_buffer_to_buffer(src, 0, &readback, 0, size);
        self.queue.submit([cmd.finish()]);
        let slice = readback.slice(..);
        let (tx, rx) = channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("GPU wait failed");
        rx.recv()
            .expect("map callback dropped")
            .expect("readback map failed");
        let out = {
            let view = slice.get_mapped_range().expect("mapped range");
            read(&view[..size as usize])
        };
        readback.unmap();
        out
    }

    fn read_u32(&self, src: &wgpu::Buffer, count: usize) -> Vec<u32> {
        let size = (count * 4) as u64;
        self.read_buffer(src, size, |data| {
            bytemuck::cast_slice::<u8, u32>(data).to_vec()
        })
    }

    fn read_f32_into(&self, src: &wgpu::Buffer, out: &mut [f32]) {
        let size = (out.len() * 4) as u64;
        out.copy_from_slice(&self.read_buffer(src, size, |data| {
            bytemuck::cast_slice::<u8, f32>(data).to_vec()
        }));
    }

    fn upload_source(&mut self, input: &VideoFrame) {
        assert_eq!(
            (input.width, input.height),
            (self.format.active_width, self.format.frame_lines)
        );
        for (dst, px) in self
            .source_staging
            .chunks_exact_mut(4)
            .zip(input.data.chunks_exact(3))
        {
            dst[0] = px[0];
            dst[1] = px[1];
            dst[2] = px[2];
            dst[3] = 1.0;
        }
        self.queue.write_texture(
            self.source.as_image_copy(),
            bytemuck::cast_slice(&self.source_staging),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(input.width as u32 * 16),
                rows_per_image: None,
            },
            self.source.size(),
        );
    }

    fn base_params(&self) -> DvdGpuParams {
        let (w, h) = (self.codec.width, self.codec.height);
        DvdGpuParams {
            width: w as u32,
            height: h as u32,
            mb_width: self.codec.mb_width() as u32,
            mb_height: self.codec.mb_height() as u32,
            ..DvdGpuParams::default()
        }
    }

    /// 入力 RGB を GPU で 4:2:0 に変換し、CPU 側の `Yuv420` に戻す。
    pub fn rgb_to_yuv(&mut self, input: &VideoFrame) -> Yuv420 {
        let (w, h) = (self.codec.width, self.codec.height);
        self.upload_source(input);
        let mut p = self.base_params();
        p.src_width = input.width as u32;
        self.write_params(p);
        self.dispatch(
            &self.yuv[0],
            ceil_div(w as u32, 8),
            ceil_div(h as u32, 8),
            1,
        );
        self.dispatch(
            &self.yuv[1],
            ceil_div(w as u32 / 2, 8),
            ceil_div(h as u32 / 2, 8),
            1,
        );
        let (cw, ch) = (w / 2, h / 2);
        let data = self.read_u32(&self.planes, w * h + 2 * cw * ch);
        let mut yuv = Yuv420::new(w, h);
        for (dst, src) in yuv.y.iter_mut().zip(&data[..w * h]) {
            *dst = *src as u8;
        }
        let cb = &data[w * h..w * h + cw * ch];
        for (dst, src) in yuv.cb.iter_mut().zip(cb) {
            *dst = *src as u8;
        }
        let cr = &data[w * h + cw * ch..];
        for (dst, src) in yuv.cr.iter_mut().zip(cr) {
            *dst = *src as u8;
        }
        yuv
    }

    /// プレイヤーの DAC と色差アップサンプリングを通して RGB を作り、`out` に書く。
    pub fn yuv_to_rgb(
        &mut self,
        yuv: &Yuv420,
        out: &mut VideoFrame,
        p: &DvdVideoParams,
        mode: DvdOutput,
    ) {
        let (w, h) = (self.codec.width, self.codec.height);
        assert_eq!((yuv.width, yuv.height), (w, h));
        assert_eq!((out.width, out.height), (self.format.active_width, h));
        let (cw, ch) = (w / 2, h / 2);
        self.plane_staging.clear();
        self.plane_staging.extend(yuv.y.iter().map(|&v| v as u32));
        self.plane_staging.extend(yuv.cb.iter().map(|&v| v as u32));
        self.plane_staging.extend(yuv.cr.iter().map(|&v| v as u32));
        debug_assert_eq!(self.plane_staging.len(), w * h + 2 * cw * ch);
        self.queue
            .write_buffer(&self.planes, 0, bytemuck::cast_slice(&self.plane_staging));

        let dac_step = if mode == DvdOutput::Direct {
            1.0
        } else {
            let bits = p.dac_bits.clamp(4, 10) as i32;
            if bits >= 8 {
                1.0
            } else {
                (1u32 << (8 - bits)) as f32
            }
        };
        let mut params = self.base_params();
        params.dst_width = out.width as u32;
        params.chroma_interp = u32::from(p.chroma_interpolation);
        params.dac_step = dac_step;
        self.write_params(params);
        self.dispatch(
            &self.player,
            ceil_div(out.width as u32, 8),
            ceil_div(h as u32, 8),
            1,
        );
        self.read_f32_into(&self.rgb, &mut out.data);
    }

    /// P フレームの動きベクトルを GPU で求める (CPU 版 [`crate::mpeg2::Encoder::motion_vectors`] と同値)。
    /// `current` と `reference` は符号化の幅 × ライン数。
    pub fn motion_vectors(
        &mut self,
        current: &[u8],
        reference: &[u8],
        search: u32,
    ) -> Vec<MotionVector> {
        let (w, h) = (self.codec.width, self.codec.height);
        let (mbw, mbh) = (self.codec.mb_width(), self.codec.mb_height());
        assert_eq!(current.len(), w * h);
        assert_eq!(reference.len(), w * h);
        self.plane_staging.clear();
        self.plane_staging.extend(current.iter().map(|&v| v as u32));
        self.queue
            .write_buffer(&self.cur_y, 0, bytemuck::cast_slice(&self.plane_staging));
        self.plane_staging.clear();
        self.plane_staging
            .extend(reference.iter().map(|&v| v as u32));
        self.queue
            .write_buffer(&self.ref_y, 0, bytemuck::cast_slice(&self.plane_staging));

        let mut params = self.base_params();
        params.search_limit = ((search.min(16) as i32) / 2) * 2;
        self.write_params(params);
        self.dispatch(&self.sad, mbw as u32, mbh as u32, 1);

        let data = self.read_u32(&self.mv, mbw * mbh * 4);
        data.chunks_exact(4)
            .map(|m| MotionVector {
                dx: m[0] as i32,
                dy: m[1] as i32,
                sad: m[2] as u32,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpeg2::Encoder;

    fn ctx() -> Option<&'static GpuContext> {
        static GPU: std::sync::OnceLock<Option<GpuContext>> = std::sync::OnceLock::new();
        GPU.get_or_init(|| match GpuContext::new() {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                None
            }
        })
        .as_ref()
    }

    fn codec() -> CodecFormat {
        CodecFormat {
            width: 720,
            height: 480,
            frame_rate: 30,
            frame_rate_num: 30000,
            frame_rate_den: 1001,
            pal: false,
            aspect: (4, 3),
        }
    }

    fn format() -> DvdFormat {
        DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        }
    }

    fn scene(w: usize, h: usize, shift: usize) -> VideoFrame {
        let mut f = VideoFrame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let boxed = (x + shift) % 320 < 120 && (y + shift / 2) % 240 < 100;
                let (r, g, b) = if boxed {
                    (0.9, 0.2, 0.1)
                } else {
                    (0.1, 0.6, 0.25)
                };
                f.data[i] = r;
                f.data[i + 1] = g;
                f.data[i + 2] = b;
            }
        }
        f
    }

    #[test]
    fn rgb_to_yuv_matches_cpu() {
        let Some(gpu) = ctx() else { return };
        let mut host = GpuDvd::new(&gpu, format(), codec());
        let input = scene(754, 480, 3);
        let cpu = crate::video_to_yuv(&input, 754, codec());
        let got = host.rgb_to_yuv(&input);
        assert_eq!(got, cpu);
    }

    #[test]
    fn player_matches_cpu() {
        let Some(gpu) = ctx() else { return };
        let mut host = GpuDvd::new(&gpu, format(), codec());
        let (w, h) = (codec().width, codec().height);
        let mut yuv = Yuv420::new(w, h);
        for (i, v) in yuv.y.iter_mut().enumerate() {
            *v = ((i * 7 + i / w * 3) % 256) as u8;
        }
        for (i, v) in yuv.cb.iter_mut().enumerate() {
            *v = ((i * 5) % 256) as u8;
        }
        for (i, v) in yuv.cr.iter_mut().enumerate() {
            *v = ((i * 11) % 256) as u8;
        }
        let cases = [
            (DvdOutput::Direct, DvdVideoParams::default()),
            (DvdOutput::Composite, DvdVideoParams::default()),
            (
                DvdOutput::Composite,
                DvdVideoParams {
                    dac_bits: 6,
                    ..DvdVideoParams::default()
                },
            ),
            (
                DvdOutput::Component,
                DvdVideoParams {
                    dac_bits: 4,
                    chroma_interpolation: false,
                    ..DvdVideoParams::default()
                },
            ),
        ];
        for (mode, p) in cases {
            let mut cpu = VideoFrame::new(754, 480);
            let mut got = VideoFrame::new(754, 480);
            crate::player::write(&yuv, &mut cpu, 754, &p, mode);
            host.yuv_to_rgb(&yuv, &mut got, &p, mode);
            let max = cpu
                .data
                .iter()
                .zip(&got.data)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            let step = if mode == DvdOutput::Direct || p.dac_bits >= 8 {
                1.0
            } else {
                (1u32 << (8 - p.dac_bits.min(10))) as f32
            };
            assert!(
                max * 255.0 < 2.0 * step + 1.0,
                "{mode:?} dac {} interp {}: max diff {:.3} LSB",
                p.dac_bits,
                p.chroma_interpolation,
                max * 255.0
            );
        }
    }

    #[test]
    fn motion_vectors_match_cpu() {
        let Some(gpu) = ctx() else { return };
        let mut host = GpuDvd::new(&gpu, format(), codec());
        let (_w, h) = (codec().width, codec().height);
        let mut enc = Encoder::new(codec());
        let p = crate::mpeg2::EncodeParams {
            motion_search: 12,
            ..Default::default()
        };
        let first = crate::video_to_yuv(&scene(754, h, 0), 754, codec());
        enc.push(&first, &p);
        let second = crate::video_to_yuv(&scene(754, h, 5), 754, codec());
        let reference = enc.reference().expect("reference");
        for search in [0u32, 2, 3, 12] {
            let cpu = enc.motion_vectors(&second, search).expect("cpu vectors");
            let got = host.motion_vectors(&second.y, &reference.y, search);
            assert_eq!(got, cpu, "search {search}");
            if search > 0 {
                assert!(
                    cpu.iter().any(|v| v.dx != 0 || v.dy != 0),
                    "search {search}"
                );
            }
        }
    }
}
