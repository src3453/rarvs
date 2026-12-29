//! Slang で書いたコンポジット信号のエンコード → デコードを wgpu で動かす参照ホスト。
//!
//! シェーダーの本体は `shaders/*.slang`。`generated/composite.wgsl` は `scripts/build-shaders.ps1`
//! で slangc から生成したもので、slangc なしでもビルドできるようにリポジトリに入れている。
//! Unity / Unreal 向けの HLSL も同じスクリプトで同じソースから出す。
//!
//! CPU 版と同じく帰線区間込みの全ラスタを、途切れのないライン列 (ストリーム) として扱う。
//! 通算ライン番号 (u64) はホストが持ち、シェーダーにはリングバッファの位置と途切れの有無だけを渡す。
//!
//! このホストはエンジン側の実装の手本と、CPU 版 (`rarvs-ntsc`) との比較テストに使う。

use std::sync::mpsc::channel;

use crate::params::{ChromaDemod, ColorKillerMode, DecoderParams, EncoderParams, YcSeparation};
use crate::{Standard, TvStandard};

pub const WGSL: &str = include_str!("../../generated/composite.wgsl");

/// 入力を差し替えたときに 1 回だけ流すカーネル (両フィールドの行をまとめて作る)
pub const PREPARE_KERNEL: &str = "vhsPrepare";

/// フィールドごとにディスパッチ順に流すカーネル
pub const KERNELS: [&str; 8] =
    ["vhsEncode", "vhsSyncAfc", "vhsShift", "vhsVertical", "vhsSeparate", "vhsBurstLock", "vhsDemod", "vhsResolve"];

/// shaders/composite.slang の同名の定数と同じ値にすること
pub const CHUNK: u32 = 64;
pub const SERIAL_THREADS: u32 = 320;
pub const PREPARE_TILE_W: u32 = 32;
pub const PREPARE_TILE_R: u32 = 4;
pub const RING_FIELDS: usize = 3;
pub const STATE_FLOATS: usize = 48;
/// シェーダーが使うストレージバッファの数 (WebGPU の既定の上限 8 を超える)
pub const STORAGE_BUFFERS: u32 = 10;

/// 次のフィールドの色の搬送波のずれ ([`crate::field::Field::chroma_skew`]) を受像機に渡す。
/// `lines` は [`GpuComposite::line_buffer`]。受像機は使ったあと 0 に戻すので、書かなければずれなしになる
pub fn write_chroma_skew(queue: &wgpu::Queue, lines: &wgpu::Buffer, skew: &[f32]) {
    // composite.slang の LineInfo。ほかの値は受像機がフィールドごとに書いてから読む
    let info: Vec<[f32; 8]> = skew.iter().map(|&v| [0.0, 0.0, v, 0.0, 0.0, 0.0, 0.0, 0.0]).collect();
    queue.write_buffer(lines, 0, bytemuck::cast_slice(&info));
}

/// リングバッファのライン数
pub fn ring_lines(s: &Standard) -> usize {
    RING_FIELDS * s.raster_lines
}

/// カーネルごとのワークグループ数
pub fn dispatch_size(kernel: &str, s: &Standard) -> (u32, u32, u32) {
    let lines = s.field_lines as u32;
    let raster = s.raster_lines as u32;
    let ls = s.line_samples as u32;
    match kernel {
        "vhsEncode" | "vhsSeparate" => ((raster * ls.div_ceil(CHUNK)).div_ceil(64), 1, 1),
        "vhsShift" => ((raster * ls).div_ceil(64), 1, 1),
        "vhsSyncAfc" | "vhsVertical" | "vhsBurstLock" => (1, 1, 1),
        "vhsDemod" => ((lines * (s.active_width as u32).div_ceil(CHUNK)).div_ceil(64), 1, 1),
        "vhsPrepare" => ((s.active_width as u32).div_ceil(PREPARE_TILE_W), (2 * lines).div_ceil(PREPARE_TILE_R), 1),
        "vhsResolve" => ((s.active_width as u32).div_ceil(8), lines.div_ceil(8), 1),
        _ => unreachable!("unknown kernel {kernel}"),
    }
}

/// `CompositeParams` (shaders/composite.slang) と同じ並び。4 バイトのスカラーだけ、196 バイト
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CompositeParams {
    pub standard: u32,
    pub parity: u32,
    pub frame_no: u32,
    pub field_index: u32,
    pub src_width: u32,
    pub src_height: u32,
    pub input_linear: u32,
    pub yc_mode: u32,
    pub luma_bw_mhz: f32,
    pub i_bw_mhz: f32,
    pub q_bw_mhz: f32,
    pub uv_bw_mhz: f32,
    pub chroma_gain: f32,
    pub chroma_bw_mhz: f32,
    pub h_pll: f32,
    pub burst_pll: f32,
    pub contrast: f32,
    pub brightness: f32,
    pub saturation: f32,
    pub hue_deg: f32,
    pub acc: u32,
    /// 0: なし、1: バーストの振幅、2: バーストの位相
    pub color_killer: u32,
    pub pal_delay_line: u32,
    pub output_linear: u32,
    pub vcxo_offset_hz: f32,
    pub enc_black: f32,
    pub burst_level: f32,
    pub tx_exp: f32,
    pub dec_black: f32,
    pub rx_exp: f32,
    pub chroma_bw_b_mhz: f32,
    pub luma_shelf_mhz: f32,
    pub luma_shelf_db: f32,
    pub chroma_shelf_mhz: f32,
    pub chroma_shelf_db: f32,
    /// NTSC の色差マトリクス (R, G, B の行 × 検波出力 a, b)
    pub matrix: [f32; 6],
    pub v_period: f32,
    pub v_sync_window: f32,
    pub v_alpha: f32,
    pub vertical_position: f32,
    /// 以下の 3 つはフィールドごとにホストが書く
    pub start_slot: u32,
    pub valid_before: u32,
    pub reset: u32,
    /// カラーキラーの検出閾値 [IRE]
    pub killer_threshold_ire: f32,
}

const _: () = assert!(std::mem::size_of::<CompositeParams>() == 196);

impl CompositeParams {
    /// GPU 版が扱う範囲のパラメータを写す。3 次元・2 次元適応 Y/C 分離は未対応なのでラインくし形にする
    pub fn new(standard: TvStandard, enc: &EncoderParams, dec: &DecoderParams) -> Self {
        let s = standard.spec();
        let pal = standard == TvStandard::Pal;
        let demod = if pal { ChromaDemod::Iq } else { dec.chroma_demod };
        let (bw_a, bw_b) = match demod {
            ChromaDemod::Iq => (dec.chroma_bw_mhz, dec.chroma_bw_mhz),
            ChromaDemod::IqWide => (dec.chroma_bw_mhz, dec.narrow_bw_mhz),
            ChromaDemod::RyBy | ChromaDemod::Xz => (dec.narrow_bw_mhz, dec.narrow_bw_mhz),
        };
        let m = crate::decoder::chroma_matrix(demod, dec);
        let alpha = 1.0 - (-1.0 / (dec.v_integrator_us.max(1.0) * 1e-6 * s.fs)).exp();
        Self {
            standard: u32::from(pal),
            parity: 0,
            frame_no: 0,
            field_index: 0,
            src_width: 0,
            src_height: 0,
            input_linear: 0,
            yc_mode: u32::from(dec.yc_separation != YcSeparation::Notch),
            luma_bw_mhz: enc.luma_bw_mhz,
            i_bw_mhz: enc.i_bw_mhz,
            q_bw_mhz: enc.q_bw_mhz,
            uv_bw_mhz: enc.uv_bw_mhz,
            chroma_gain: enc.chroma_gain,
            chroma_bw_mhz: bw_a,
            h_pll: dec.h_pll,
            burst_pll: dec.burst_pll,
            contrast: dec.contrast,
            brightness: dec.brightness,
            saturation: dec.saturation,
            hue_deg: dec.hue_deg,
            acc: u32::from(dec.acc),
            color_killer: match (dec.color_killer, dec.color_killer_mode) {
                (false, _) => 0,
                (true, ColorKillerMode::Amplitude) => 1,
                (true, ColorKillerMode::Phase) => 2,
            },
            pal_delay_line: u32::from(dec.pal_delay_line),
            output_linear: 0,
            // GPU 版は発振器の固定のずれだけを扱う (ドリフト・ワウ・フラッタ・ジッタ・水平/垂直発振器は未対応)
            vcxo_offset_hz: dec.clocks.chroma.offset_ppm * 1e-6 * s.fsc,
            enc_black: s.ire.with_setup(enc.setup).black,
            burst_level: enc.burst_level_pct / 100.0,
            tx_exp: 2.2 / enc.gamma.max(0.1),
            dec_black: s.ire.with_setup(dec.setup).black,
            rx_exp: dec.gamma.max(0.1) / 2.2,
            chroma_bw_b_mhz: bw_b,
            luma_shelf_mhz: dec.luma_shelf_mhz,
            luma_shelf_db: dec.luma_shelf_db,
            chroma_shelf_mhz: dec.chroma_shelf_mhz,
            chroma_shelf_db: dec.chroma_shelf_db,
            matrix: [m[0][0], m[0][1], m[1][0], m[1][1], m[2][0], m[2][1]],
            v_period: (s.total_lines_per_field / (1.0 + dec.v_hold_pct.clamp(-50.0, 50.0) as f64 / 100.0)) as f32,
            v_sync_window: dec.v_sync_window,
            v_alpha: alpha,
            vertical_position: dec.vertical_position,
            start_slot: 0,
            valid_before: 0,
            reset: 0,
            killer_threshold_ire: dec.color_killer_threshold_ire,
        }
    }
}

pub struct GpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
    /// カーネルごとの時間を測れる (TIMESTAMP_QUERY が使える)
    pub timestamps: bool,
}

impl GpuContext {
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let info = adapter.get_info();
        let features = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        // フィールド単位の逐次カーネルは SERIAL_THREADS (= 320) スレッドのワークグループを使う
        let adapter_limits = adapter.limits();
        if adapter_limits.max_compute_invocations_per_workgroup < SERIAL_THREADS {
            return Err(format!(
                "adapter allows only {} invocations per workgroup",
                adapter_limits.max_compute_invocations_per_workgroup
            ));
        }
        if adapter_limits.max_storage_buffers_per_shader_stage < STORAGE_BUFFERS {
            return Err(format!(
                "adapter allows only {} storage buffers per stage",
                adapter_limits.max_storage_buffers_per_shader_stage
            ));
        }
        let limits = wgpu::Limits {
            max_compute_invocations_per_workgroup: SERIAL_THREADS,
            max_compute_workgroup_size_x: SERIAL_THREADS,
            max_storage_buffers_per_shader_stage: STORAGE_BUFFERS,
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rarvs-ntsc-gpu"),
            required_features: features,
            required_limits: limits,
            ..Default::default()
        }))
        .map_err(|e| format!("device request failed: {e}"))?;
        Ok(Self {
            device,
            queue,
            adapter_name: format!("{} ({:?})", info.name, info.backend),
            timestamps: !features.is_empty(),
        })
    }
}

/// 1 回の submit にまとめるフィールド数の上限 (フィールドごとのパラメータを別々の場所に置く)
const PARAM_SLOTS: usize = 64;
/// ストレージバッファのオフセットの揃え (WebGPU の既定の上限)
const PARAM_STRIDE: u64 = 256;

/// 1 つの映像系列の GPU 側の状態 (AFC の位置など、フィールドをまたぐ値を持つ)
pub struct GpuComposite {
    std: &'static Standard,
    params: CompositeParams,
    pipelines: Vec<wgpu::ComputePipeline>,
    prepare: wgpu::ComputePipeline,
    /// 送った入力をまだ vhsPrepare に通していない
    input_dirty: bool,
    layout: wgpu::BindGroupLayout,
    param_buffer: wgpu::Buffer,
    /// video, signal, aligned, ycRing, detected, lineRefs, lines, state (バインディング 3..=10)
    buffers: [wgpu::Buffer; 8],
    /// VBI のデータ・試験信号 (バインディング 11、フィールドごとにホストが書く)
    vbi_buffer: wgpu::Buffer,
    /// エンコーダが VBI に載せるもの (None なら載せない)
    vbi: Option<crate::params::VbiParams>,
    output: wgpu::Texture,
    input: Option<wgpu::Texture>,
    readback: wgpu::Buffer,
    readback_row: u32,
    field_index: u64,
    /// 次に来るはずの通算ライン (途切れたら受像機の状態を初期化する)
    next_stream: Option<u64>,
    /// これより前のラインは途切れているので参照しない
    valid_from: u64,
}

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

impl GpuComposite {
    pub fn new(gpu: &GpuContext, standard: TvStandard, params: CompositeParams) -> Self {
        let device = &gpu.device;
        let std = standard.spec();
        let (aw, ah) = std.image_size();
        let (aw, ah) = (aw as u32, ah as u32);

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vhs-composite"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });

        // バインディング番号は slangc が宣言順に振ったもの (generated/composite.wgsl を参照)
        let mut entries = vec![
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
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba32Float,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
        ];
        entries.extend((3..=10).map(|b| storage_entry(b, false)));
        entries.push(storage_entry(11, true));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vhs-composite"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vhs-composite"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |name: &str, zero_workgroup_memory: bool| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: zero_workgroup_memory,
                    ..Default::default()
                },
                cache: None,
            })
        };
        let pipelines = KERNELS.iter().map(|name| make(name, true)).collect();
        // vhsPrepare は groupshared のタイル (20 KB) を読む前に必ず書くので、0 埋めを省く。
        // wgpu の既定ではワークグループごとに 0 で埋め、数千のワークグループでは 1 回に数十 ms かかる (Apple M4 で約 26 ms)
        let prepare = make(PREPARE_KERNEL, false);

        let param_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("params"),
            size: PARAM_STRIDE * PARAM_SLOTS as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let signal = (std.raster_lines * std.line_samples * 4) as u64;
        let ring = (ring_lines(std) * std.line_samples * 4) as u64;
        let active = (std.field_lines * std.active_width * 4) as u64;
        let lines = (std.raster_lines * 32) as u64;
        let refs = (ring_lines(std) * 16) as u64;
        let state = (STATE_FLOATS * 4) as u64;
        let sizes = [8 * active, signal, ring, 2 * ring, 2 * active, refs, lines, state];
        let names = ["video", "signal", "aligned", "ycRing", "detected", "lineRefs", "lines", "state"];
        let buffers = std::array::from_fn(|i| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(names[i]),
                size: sizes[i],
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        });
        // 先頭のラインごとの番号は「なし」(-1) にしておく
        let vbi_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vbi"),
            size: ((std.raster_lines + 2 * std.raster_lines * std.line_samples) * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue.write_buffer(&vbi_buffer, 0, bytemuck::cast_slice(&vec![-1f32; std.raster_lines]));

        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("vhs-output"),
            size: wgpu::Extent3d { width: aw, height: ah, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let readback_row = (aw * 16).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vhs-readback"),
            size: (readback_row * ah) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Self {
            std,
            params,
            pipelines,
            prepare,
            input_dirty: false,
            layout,
            param_buffer,
            buffers,
            vbi_buffer,
            vbi: None,
            output,
            input: None,
            readback,
            readback_row,
            field_index: 0,
            next_stream: None,
            valid_from: 0,
        }
    }

    /// パラメータを差し替える。テレビ方式は作ったときのままであること
    pub fn set_params(&mut self, params: CompositeParams) {
        self.params = params;
        self.input_dirty = self.input.is_some();
    }

    /// 出力画像の大きさ (有効映像の幅 × フレームの有効ライン数)
    pub fn output_size(&self) -> (usize, usize) {
        self.std.image_size()
    }

    /// 入力画像 (RGBA float、幅 × 高さ × 4) を GPU へ送る
    pub fn upload_input(&mut self, gpu: &GpuContext, rgba: &[f32], width: u32, height: u32) {
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        if self.input.as_ref().is_none_or(|t| t.width() != width || t.height() != height) {
            self.input = Some(gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("vhs-input"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
        }
        let input = self.input.as_ref().unwrap();
        self.input_dirty = true;
        gpu.queue.write_texture(
            input.as_image_copy(),
            bytemuck::cast_slice(rgba),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 16), rows_per_image: None },
            input.size(),
        );
    }

    /// GPU 上のテクスチャ (RGBA32F、TEXTURE_BINDING 付き) をそのまま入力にする。
    /// [`GpuCamera::output_texture`] を渡すと、撮像管カメラの出力をエンコーダに流せる
    /// (`params.input_linear = 0`。カメラの出力は表示用の値で、有効映像と同じ大きさなので縮小しない)。
    /// 中身が毎フィールド変わる前提で、次の `run` で必ず vhsPrepare を流し直す
    pub fn set_input_texture(&mut self, texture: &wgpu::Texture) {
        self.input = Some(texture.clone());
        self.input_dirty = true;
    }

    /// フィールドごとのパラメータを書き、そのスロットを指すバインドグループを作る
    fn prepare_fields(&mut self, gpu: &GpuContext, fields: usize) -> Vec<wgpu::BindGroup> {
        let ring = ring_lines(self.std) as u64;
        let mut stream = Vec::with_capacity(fields);
        for slot in 0..fields {
            let index = self.field_index + slot as u64;
            let (frame, parity) = (index / 2, (index & 1) as u8);
            let start = self.std.stream_line(0, frame, parity);
            let reset = self.next_stream != Some(start);
            if reset {
                self.valid_from = start;
            }
            self.next_stream = Some(start + self.std.stream_lines(parity) as u64);
            stream.push(((start % ring) as u32, (start - self.valid_from).min(1 << 30) as u32, u32::from(reset)));
        }
        let input = self.input.as_ref().expect("input uploaded");
        let input_view = input.create_view(&Default::default());
        let output_view = self.output.create_view(&Default::default());
        (0..fields)
            .map(|slot| {
                let index = self.field_index + slot as u64;
                let mut p = self.params;
                p.parity = (index & 1) as u32;
                p.frame_no = (index / 2) as u32;
                p.field_index = index as u32;
                (p.start_slot, p.valid_before, p.reset) = stream[slot];
                p.src_width = input.width();
                p.src_height = input.height();
                let offset = slot as u64 * PARAM_STRIDE;
                gpu.queue.write_buffer(&self.param_buffer, offset, bytemuck::bytes_of(&p));
                let mut entries = vec![
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.param_buffer,
                            offset,
                            size: wgpu::BufferSize::new(std::mem::size_of::<CompositeParams>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&input_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&output_view) },
                ];
                for (i, b) in self.buffers.iter().enumerate() {
                    entries.push(wgpu::BindGroupEntry { binding: 3 + i as u32, resource: b.as_entire_binding() });
                }
                entries.push(wgpu::BindGroupEntry { binding: 11, resource: self.vbi_buffer.as_entire_binding() });
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("vhs-composite"),
                    layout: &self.layout,
                    entries: &entries,
                })
            })
            .collect()
    }

    /// RGB(A) float の入力画像 (幅 × 高さ × 4) を `fields` フィールドぶん処理し、出力画像を RGBA float で返す。
    /// 入力は `params.input_linear` に従って表示用の値かシーンリニアとして読む
    pub fn process(&mut self, gpu: &GpuContext, rgba: &[f32], width: u32, height: u32, fields: usize) -> Vec<f32> {
        self.upload_input(gpu, rgba, width, height);
        self.run(gpu, fields);
        self.read_output(gpu)
    }

    /// 送ってある入力で `fields` フィールドぶん進める (読み戻しなし)。
    /// パラメータのスロットぶんずつ 1 回の submit にまとめる
    pub fn run(&mut self, gpu: &GpuContext, fields: usize) {
        self.run_inner(gpu, fields, None);
    }

    /// `run` と同じだが、GPU 上でかかった時間 (ミリ秒) をタイムスタンプで測って返す。
    /// CPU 側のコマンド作成の時間を含まない、エンジンの GPU タイムラインに乗る分の目安
    pub fn run_timed(&mut self, gpu: &GpuContext, fields: usize) -> Option<f64> {
        if !gpu.timestamps {
            return None;
        }
        let batches = fields.div_ceil(PARAM_SLOTS) as u32;
        let count = 2 * batches;
        let query_set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("vhs-run"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        self.run_inner(gpu, fields, Some(&query_set));
        let ticks = read_timestamps(gpu, &query_set, count)?;
        let period = gpu.queue.get_timestamp_period() as f64;
        let total: u64 = ticks.chunks(2).map(|t| t[1].saturating_sub(t[0])).sum();
        Some(total as f64 * period * 1e-6)
    }

    fn run_inner(&mut self, gpu: &GpuContext, fields: usize, timing: Option<&wgpu::QuerySet>) {
        self.run_fields(gpu, fields, timing, None);
    }

    /// `fields` フィールドぶん進める。`hook` があれば、フィールドごとにエンコーダの後・受像機の前で呼ぶ
    /// (テープなど、`signal_buffer` のコンポジット信号を書き換える処理を挟む)。引数はフィールドの通算番号。
    /// VBI を載せるときと hook があるときは、フィールドごとに submit する (フィールドごとにホストがバッファを書くため)
    pub fn run_fields(
        &mut self,
        gpu: &GpuContext,
        fields: usize,
        timing: Option<&wgpu::QuerySet>,
        mut hook: Option<&mut dyn FnMut(&GpuContext, &mut wgpu::CommandEncoder, u64)>,
    ) {
        let per_field = hook.is_some() || self.vbi.is_some();
        let mut left = fields;
        let mut batch_no = 0u32;
        while left > 0 {
            let batch = if per_field { 1 } else { left.min(PARAM_SLOTS) };
            if self.vbi.is_some() {
                self.write_vbi(gpu, self.field_index);
            }
            let groups = self.prepare_fields(gpu, batch);
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            let begin = timing.map(|query_set| wgpu::ComputePassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: Some(2 * batch_no),
                end_of_pass_write_index: None,
            });
            let end = timing.map(|query_set| wgpu::ComputePassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: None,
                end_of_pass_write_index: Some(2 * batch_no + 1),
            });
            {
                let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("vhs-prepare"),
                    timestamp_writes: begin,
                });
                if self.input_dirty {
                    // 入力の縮小・色変換は入力 1 枚につき 1 回 (フィールドに依らない)
                    pass.set_bind_group(0, &groups[0], &[]);
                    pass.set_pipeline(&self.prepare);
                    let (x, y, z) = dispatch_size(PREPARE_KERNEL, self.std);
                    pass.dispatch_workgroups(x, y, z);
                    self.input_dirty = false;
                }
            }
            for (k, group) in groups.iter().enumerate() {
                let index = self.field_index + k as u64;
                let run = |cmd: &mut wgpu::CommandEncoder, kernels: std::ops::Range<usize>| {
                    let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("vhs-composite"), timestamp_writes: None });
                    pass.set_bind_group(0, group, &[]);
                    for i in kernels {
                        pass.set_pipeline(&self.pipelines[i]);
                        let (x, y, z) = dispatch_size(KERNELS[i], self.std);
                        pass.dispatch_workgroups(x, y, z);
                    }
                };
                // vhsEncode の後に hook を挟む
                run(&mut cmd, 0..1);
                if let Some(h) = hook.as_mut() {
                    h(gpu, &mut cmd, index);
                }
                run(&mut cmd, 1..KERNELS.len());
            }
            cmd.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("vhs-end"), timestamp_writes: end });
            gpu.queue.submit([cmd.finish()]);
            self.field_index += batch as u64;
            left -= batch;
            batch_no += 1;
        }
    }

    /// エンコーダが VBI に載せるデータ・試験信号 (None なら載せない)
    pub fn set_vbi(&mut self, gpu: &GpuContext, vbi: Option<crate::params::VbiParams>) {
        self.vbi = vbi.filter(|v| v.enabled);
        if self.vbi.is_none() {
            gpu.queue.write_buffer(&self.vbi_buffer, 0, bytemuck::cast_slice(&vec![-1f32; self.std.raster_lines]));
        }
    }

    /// 次のフィールドの VBI のラインを CPU で描いて送る (映像のないラインだけなので数十ライン)
    fn write_vbi(&self, gpu: &GpuContext, index: u64) {
        let Some(vbi) = &self.vbi else { return };
        let s = self.std;
        let ls = s.line_samples;
        let (frame, parity) = (index / 2, (index & 1) as u8);
        let mut slots = vec![-1f32; s.raster_lines];
        let mut data = Vec::new();
        let (mut y, mut c) = (vec![0f32; ls], vec![0f32; ls]);
        for (l, slot) in slots.iter_mut().enumerate() {
            let sl = s.stream_line(l, frame, parity);
            let info = crate::raster::line_info(s, sl);
            if info.video == crate::raster::Video::Full {
                continue;
            }
            y.fill(0.0);
            c.fill(0.0);
            if crate::vbi::render_line(s, &info, vbi, s.line_phase_base_at(sl), &mut y, &mut c) {
                *slot = (data.len() / (2 * ls)) as f32;
                data.extend_from_slice(&y);
                data.extend_from_slice(&c);
            }
        }
        gpu.queue.write_buffer(&self.vbi_buffer, 0, bytemuck::cast_slice(&slots));
        if !data.is_empty() {
            gpu.queue.write_buffer(&self.vbi_buffer, (s.raster_lines * 4) as u64, bytemuck::cast_slice(&data));
        }
    }

    /// エンコーダが書いたコンポジット信号 (rasterLines × lineSamples の f32)。hook はここを書き換える
    pub fn signal_buffer(&self) -> &wgpu::Buffer {
        &self.buffers[1]
    }

    /// 受像機がラインごとの値を置くバッファ。hook は [`write_chroma_skew`] で色の搬送波のずれを書ける
    pub fn line_buffer(&self) -> &wgpu::Buffer {
        &self.buffers[6]
    }

    /// 出力画像 (RGBA32F、有効映像の幅 × フレームのライン数。TEXTURE_BINDING 付き)
    pub fn output_texture(&self) -> &wgpu::Texture {
        &self.output
    }

    /// 次に処理するフィールドの通算番号
    pub fn field_index(&self) -> u64 {
        self.field_index
    }

    /// 処理が終わるまで待つ (時間を測るとき用)
    pub fn wait(&self, gpu: &GpuContext) {
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU wait failed");
    }

    /// 1 フィールドぶんを、カーネルごとに別のパスにしてタイムスタンプを取る。
    /// 先頭は入力 1 枚ぶんの vhsPrepare (フィールドごとにはかからない)。
    /// 返り値は (カーネル名, ミリ秒)。TIMESTAMP_QUERY が使えなければ None
    pub fn profile_field(&mut self, gpu: &GpuContext) -> Option<Vec<(&'static str, f64)>> {
        if !gpu.timestamps {
            return None;
        }
        let groups = self.prepare_fields(gpu, 1);
        let names: Vec<&'static str> = std::iter::once(PREPARE_KERNEL).chain(KERNELS).collect();
        let pipelines: Vec<&wgpu::ComputePipeline> = std::iter::once(&self.prepare).chain(&self.pipelines).collect();
        let count = names.len() as u32 * 2;
        let query_set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("vhs-profile"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        for (k, (pipeline, name)) in pipelines.iter().zip(&names).enumerate() {
            let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(name),
                timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                    query_set: &query_set,
                    beginning_of_pass_write_index: Some(2 * k as u32),
                    end_of_pass_write_index: Some(2 * k as u32 + 1),
                }),
            });
            pass.set_bind_group(0, &groups[0], &[]);
            pass.set_pipeline(pipeline);
            let (x, y, z) = dispatch_size(name, self.std);
            pass.dispatch_workgroups(x, y, z);
        }
        gpu.queue.submit([cmd.finish()]);
        self.field_index += 1;
        let ticks = read_timestamps(gpu, &query_set, count)?;
        let period = gpu.queue.get_timestamp_period() as f64;
        let result = names
            .iter()
            .enumerate()
            .map(|(k, name)| (*name, ticks[2 * k + 1].saturating_sub(ticks[2 * k]) as f64 * period * 1e-6))
            .collect();
        Some(result)
    }

    /// 出力テクスチャを読み戻す (RGBA float、有効映像の幅 × フレームのライン数 × 4)
    pub fn read_output(&self, gpu: &GpuContext) -> Vec<f32> {
        let (aw, ah) = self.std.image_size();
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        cmd.copy_texture_to_buffer(
            self.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.readback_row),
                    rows_per_image: None,
                },
            },
            self.output.size(),
        );
        gpu.queue.submit([cmd.finish()]);
        let slice = self.readback.slice(..);
        let (tx, rx) = channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU wait failed");
        rx.recv().expect("map callback dropped").expect("readback map failed");
        let mut out = Vec::with_capacity(aw * ah * 4);
        {
            let data = slice.get_mapped_range().expect("mapped range");
            for y in 0..ah {
                let start = y * self.readback_row as usize;
                out.extend_from_slice(bytemuck::cast_slice(&data[start..start + aw * 16]));
            }
        }
        self.readback.unmap();
        out
    }
}

/// タイムスタンプのクエリを読み戻す (ティック。`queue.get_timestamp_period()` を掛けるとナノ秒)
pub fn read_timestamps(gpu: &GpuContext, query_set: &wgpu::QuerySet, count: u32) -> Option<Vec<u64>> {
    let size = count as u64 * 8;
    let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("vhs-timestamps-resolve"),
        size,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("vhs-timestamps-read"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut cmd = gpu.device.create_command_encoder(&Default::default());
    cmd.resolve_query_set(query_set, 0..count, &resolve, 0);
    cmd.copy_buffer_to_buffer(&resolve, 0, &read, 0, size);
    gpu.queue.submit([cmd.finish()]);
    let slice = read.slice(..);
    let (tx, rx) = channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    rx.recv().ok()?.ok()?;
    let data = slice.get_mapped_range().ok()?;
    Some(bytemuck::cast_slice::<u8, u64>(&data).to_vec())
}


/// 比較テスト・エンジン側の確認用の共通部品 (テストパターンと CPU 版の参照出力)
pub mod reference {
    use crate::decoder::Decoder;
    use crate::encoder::encode_field;
    use crate::frame::{Field, RgbaFrame, VideoFrame};
    use crate::params::{DecoderParams, EncoderParams};
    use crate::TvStandard;

    /// カラーバー・ランプ・細かい縦縞・斜めの境界を並べたパターン (表示用の値、0..1)
    pub fn test_pattern(w: usize, h: usize) -> Vec<[f32; 3]> {
        const BARS: [[f32; 3]; 8] = [
            [0.75, 0.75, 0.75],
            [0.75, 0.75, 0.0],
            [0.0, 0.75, 0.75],
            [0.0, 0.75, 0.0],
            [0.75, 0.0, 0.75],
            [0.75, 0.0, 0.0],
            [0.0, 0.0, 0.75],
            [0.0, 0.0, 0.0],
        ];
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let u = x as f32 / w as f32;
                let c = match y * 4 / h {
                    0 => BARS[(x * 8 / w).min(7)],
                    1 => [u, 1.0 - u, (u * 6.0).fract()],
                    2 => {
                        let v = if (x / (1 + y % 7)) % 2 == 0 { 0.9 } else { 0.1 };
                        [v, v * 0.8, 0.2]
                    }
                    _ => {
                        if x + y < w { [0.2, 0.4, 0.9] } else { [0.95, 0.6, 0.1] }
                    }
                };
                px.push(c);
            }
        }
        px
    }

    /// CPU 版 (rarvs-ntsc) でエンコード → デコードを `fields` フィールドぶん回し、最後の出力を返す
    pub fn cpu_decode(
        standard: TvStandard,
        enc: &EncoderParams,
        dec: &DecoderParams,
        px: &[[f32; 3]],
        fields: usize,
    ) -> RgbaFrame {
        let std = standard.spec();
        let (w, h) = std.image_size();
        let mut frame = VideoFrame::new(w, h);
        for (i, c) in px.iter().enumerate() {
            frame.data[i * 3..i * 3 + 3].copy_from_slice(c);
        }
        let mut field = Field::new(std);
        let mut decoder = Decoder::new(std);
        let mut out = RgbaFrame::new(w, h);
        for index in 0..fields as u64 {
            field.set_index(index);
            encode_field(&frame, &mut field, enc);
            decoder.decode_field(&field, dec, false, &mut out);
        }
        out
    }
}
