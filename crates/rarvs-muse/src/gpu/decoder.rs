//! MUSE デコーダの GPU 版 (`shaders/muse.slang`) を wgpu で動かすホスト。
//!
//! CPU 版 [`crate::decoder::Decoder`] と同じ設定 ([`DecoderConfig`]) で、同じ順に処理する。
//! 1 フレームの伝送信号 (1125 × 480 の f32) を送ると、処理格子 (1122 × 1032) の R'G'B' を
//! rgba8 のテクスチャ ([`GpuMuseDecoder::output_texture`]) に書く。
//!
//! 制御信号の復号・レベル推定も GPU で行うので、フレームの途中で CPU に読み戻すことはない。
//! 復号情報 (制御語・訂正数など) は [`GpuMuseDecoder::read_info`] で必要なときだけ読む。

use super::{map_read, read_buffer, read_timestamps, GpuContext};
use crate::control::{self, ControlWord};
use crate::decoder::{DecoderConfig, DecoderMode};
use crate::format::{CLOCKS_PER_LINE, DECODED_HEIGHT, DECODED_WIDTH, LINES_PER_FRAME};
use crate::lattice::Convention;
use crate::signal::MuseFrame;

pub const MUSE_WGSL: &str = include_str!("../../generated/muse.wgsl");

// shaders/muse.slang の同名の定数と同じ値にすること
const ROWS: usize = 516;
const YM_N: usize = 374;
const C_N: usize = 94;
const GRID32: usize = 748;
const GRID16: usize = 374;
const GRID8: usize = 188;
const CQ_ROWS: usize = 258;
const W: usize = DECODED_WIDTH;
const H: usize = DECODED_HEIGHT;
const PIXELS: usize = W * H;
const THREADS: u32 = 256;
const SLOT_SIZE: usize = 2 * ROWS * (YM_N + C_N + GRID32);
const QK_COUNT: usize = 144;
const W_Y32SRC: usize = 512;
const W_CGRID: usize = W_Y32SRC + 2 * ROWS * GRID32;
const W_CGRIDF: usize = W_CGRID + 4 * CQ_ROWS * GRID8;
const W_STILLY: usize = W_CGRIDF + 4 * CQ_ROWS * GRID8;
const W_STILLC: usize = W_STILLY + PIXELS;
const W_STILLCK: usize = W_STILLC + 2 * H * GRID16;
const W_ROWHAS: usize = W_STILLCK + 2 * H * GRID16;
const W_RGB: usize = W_ROWHAS + 2 * H;
const WORK_SIZE: usize = W_RGB + 3 * PIXELS;
const PLANES: usize = 6;
const MOTION_SIZE: usize = 2 * (2 * ROWS * GRID16) + 4 * PIXELS;
const STATE_SIZE: usize = 32;
const S_INFO: usize = 16;

/// カーネル名と、1 回のディスパッチで受け持つ要素数 (ワークグループの大きさ)
const CONTROL: [(&str, usize, u32); 1] = [("museDecControl", 1, 1)];
const INTRA: [(&str, usize, u32); 7] = [
    ("museDemod", 2 * ROWS * (YM_N + C_N), THREADS),
    ("musePlaceY32", 2 * ROWS * GRID32, THREADS),
    ("museFillY32", 2 * ROWS * GRID32, THREADS),
    ("museIntraY", PIXELS, THREADS),
    ("musePlaceIntraC", 4 * CQ_ROWS * GRID8, THREADS),
    ("museFillIntraC", 4 * CQ_ROWS * GRID8, THREADS),
    ("museIntraC", 2 * PIXELS, THREADS),
];
const STILL: [(&str, usize, u32); 6] = [
    ("museStillYPlace", PIXELS, THREADS),
    ("museStillYFill", PIXELS, THREADS),
    ("museStillCScatter", 2 * H, 64),
    ("museStillCFillH", 2 * H * GRID16, THREADS),
    ("museStillCFillV", 2 * H * GRID16, THREADS),
    ("museStillC", 2 * PIXELS, THREADS),
];
const MOTION: [(&str, usize, u32); 5] = [
    ("museMotionDiff", 2 * ROWS * GRID16, THREADS),
    ("museMotionBoxH", 2 * ROWS * GRID16, THREADS),
    ("museMotionThreshold", PIXELS, THREADS),
    ("museMotionDilateH", PIXELS, THREADS),
    ("museMotionFinal", PIXELS, THREADS),
];
const RESOLVE: [(&str, usize, u32); 1] = [("museResolve", PIXELS, THREADS)];

/// `MuseDecodeParams` (shaders/muse.slang) と同じ並び
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct MuseDecodeParams {
    cur_slot: u32,
    prev1_slot: u32,
    prev2_slot: u32,
    has_prev1: u32,
    has_prev2: u32,
    mode: u32,
    emphasis: u32,
    estimate_levels: u32,
    convention: u32,
    motion_read: u32,
    motion_write: u32,
    motion_t0: f32,
    motion_t1: f32,
}

/// 1 フレームの復号情報 ([`crate::decoder::FrameInfo`] のうち GPU で求めるもの)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuFrameInfo {
    /// 推定したレベル (測定値 = a × 符号値 + b) の (a, b)
    pub levels: (f32, f32),
    /// 第 1・第 2 フィールドに含まれていた制御信号の復号結果
    pub control: [control::Decoded; 2],
    /// 第 1 フィールドの位相を、前フレームの制御信号ではなく第 2 フィールドから推定した
    pub first_field_phase_inferred: bool,
}

struct Kernel {
    name: &'static str,
    pipeline: wgpu::ComputePipeline,
    groups: u32,
}

/// GPU 版の MUSE デコーダ。前フレームなどの状態は GPU 上に持つ
pub struct GpuMuseDecoder {
    cfg: DecoderConfig,
    control: Vec<Kernel>,
    intra: Vec<Kernel>,
    still: Vec<Kernel>,
    motion: Vec<Kernel>,
    resolve: Vec<Kernel>,
    bind_group: wgpu::BindGroup,
    param_buffer: wgpu::Buffer,
    signal: wgpu::Buffer,
    state: wgpu::Buffer,
    work: wgpu::Buffer,
    output: wgpu::Texture,
    /// これまでに復号したフレーム数
    frames: u64,
    /// 前フレームの動き量を置いたスロット (0 / 1)
    motion_slot: u32,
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

impl GpuMuseDecoder {
    pub fn new(gpu: &GpuContext, cfg: DecoderConfig) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("muse"),
            source: wgpu::ShaderSource::Wgsl(MUSE_WGSL.into()),
        });
        // バインディング番号は slangc が宣言順に振ったもの (generated/muse.wgsl を参照)
        let mut entries = vec![storage_entry(0, true)];
        entries.extend((1..=6).map(|b| storage_entry(b, false)));
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 7,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: wgpu::TextureFormat::Rgba8Unorm,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("muse"), entries: &entries });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("muse"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |list: &[(&'static str, usize, u32)]| -> Vec<Kernel> {
            list.iter()
                .map(|&(name, n, threads)| Kernel {
                    name,
                    pipeline: device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(name),
                        layout: Some(&pipeline_layout),
                        module: &module,
                        entry_point: Some(name),
                        compilation_options: Default::default(),
                        cache: None,
                    }),
                    groups: (n as u32).div_ceil(threads),
                })
                .collect()
        };

        let buffer = |label: &str, floats: usize, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (floats * 4) as u64,
                usage: wgpu::BufferUsages::STORAGE | usage,
                mapped_at_creation: false,
            })
        };
        let copy = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let param_buffer = buffer("muse-params", 64, wgpu::BufferUsages::COPY_DST);
        let signal = buffer("muse-signal", LINES_PER_FRAME as usize * CLOCKS_PER_LINE as usize, copy);
        let samples = buffer("muse-samples", 3 * SLOT_SIZE, copy);
        let state = buffer("muse-state", STATE_SIZE, copy);
        let work = buffer("muse-work", WORK_SIZE, copy);
        let planes = buffer("muse-planes", PLANES * PIXELS, copy);
        let motion = buffer("muse-motion", MOTION_SIZE, copy);

        // 五の目補間の核は CPU 版と同じ値・同じ順
        let qk: Vec<f32> = crate::interp::quincunx_kernel().iter().flat_map(|&(m, n, k)| [m as f32, n as f32, k]).collect();
        assert_eq!(qk.len(), 3 * QK_COUNT, "quincunx kernel size changed; update QK_COUNT in muse.slang");
        gpu.queue.write_buffer(&work, 0, bytemuck::cast_slice(&qk));

        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("muse-output"),
            size: wgpu::Extent3d { width: W as u32, height: H as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let output_view = output.create_view(&Default::default());
        let mut bind = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &param_buffer,
                offset: 0,
                size: wgpu::BufferSize::new(std::mem::size_of::<MuseDecodeParams>() as u64),
            }),
        }];
        for (i, b) in [&signal, &samples, &state, &work, &planes, &motion].into_iter().enumerate() {
            bind.push(wgpu::BindGroupEntry { binding: 1 + i as u32, resource: b.as_entire_binding() });
        }
        bind.push(wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&output_view) });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("muse"), layout: &layout, entries: &bind });

        Self {
            cfg,
            control: make(&CONTROL),
            intra: make(&INTRA),
            still: make(&STILL),
            motion: make(&MOTION),
            resolve: make(&RESOLVE),
            bind_group,
            param_buffer,
            signal,
            state,
            work,
            output,
            frames: 0,
            motion_slot: 0,
        }
    }

    /// 設定を変える (前フレームなどの状態は保つ)
    pub fn set_config(&mut self, cfg: DecoderConfig) {
        self.cfg = cfg;
    }

    /// 前フレームなどの状態を捨てる (次のフレームは最初のフレームとして扱う)
    pub fn reset(&mut self, gpu: &GpuContext) {
        gpu.queue.write_buffer(&self.state, 0, &[0u8; STATE_SIZE * 4]);
        self.frames = 0;
        self.motion_slot = 0;
    }

    /// 出力 (処理格子 1122 × 1032 の R'G'B'、rgba8unorm、TEXTURE_BINDING 付き)
    pub fn output_texture(&self) -> &wgpu::Texture {
        &self.output
    }

    /// 1 フレームを復号する (送って積むだけで待たない)。前フレームが無い最初のフレームは、フィールド内補間だけで作る
    pub fn decode(&mut self, gpu: &GpuContext, frame: &MuseFrame) {
        self.decode_signal(gpu, &frame.data);
    }

    /// [`Self::decode`] と同じだが、1 フレーム分の標本列 (`MuseFrame::data` と同じ並び) を直接渡す
    pub fn decode_signal(&mut self, gpu: &GpuContext, data: &[f32]) {
        assert_eq!(data.len(), LINES_PER_FRAME as usize * CLOCKS_PER_LINE as usize);
        gpu.queue.write_buffer(&self.signal, 0, bytemuck::cast_slice(data));
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        self.encode_decode(gpu, &mut cmd, None);
        gpu.queue.submit([cmd.finish()]);
    }

    /// 入力の伝送信号のバッファ (1125 × 480 の f32)。GPU 版エンコーダはここへ直接書く
    pub fn signal_buffer(&self) -> &wgpu::Buffer {
        &self.signal
    }

    /// [`Self::signal_buffer`] に入っている信号を復号するディスパッチを `cmd` に積む
    pub fn decode_resident(&mut self, gpu: &GpuContext, cmd: &mut wgpu::CommandEncoder) {
        self.encode_decode(gpu, cmd, None);
    }

    /// 入力の伝送信号を読み戻す (書き出し・確認用)
    pub fn read_signal(&self, gpu: &GpuContext) -> MuseFrame {
        let data = read_buffer(gpu, &self.signal, 0, (LINES_PER_FRAME as usize * CLOCKS_PER_LINE as usize * 4) as u64);
        MuseFrame { data: bytemuck::cast_slice(&data).to_vec() }
    }

    /// 復号のディスパッチを `cmd` に積む (伝送信号は `signal` バッファに入っている前提)。
    /// `timing` があればカーネルごとに別のパスにしてタイムスタンプを書く。流したカーネル名を返す
    fn encode_decode(&mut self, gpu: &GpuContext, cmd: &mut wgpu::CommandEncoder, timing: Option<&wgpu::QuerySet>) -> Vec<&'static str> {
        let n = self.frames;
        let has_prev1 = n >= 1;
        let mode = self.cfg.mode;
        let run_still = has_prev1 && mode != DecoderMode::IntraField;
        let run_motion = has_prev1 && mode == DecoderMode::Full;
        let (t0, t1) = self.cfg.motion_threshold;
        let p = MuseDecodeParams {
            cur_slot: (n % 3) as u32,
            prev1_slot: ((n + 2) % 3) as u32,
            prev2_slot: ((n + 1) % 3) as u32,
            has_prev1: has_prev1 as u32,
            has_prev2: (n >= 2) as u32,
            mode: match mode {
                DecoderMode::Full => 0,
                DecoderMode::IntraField => 1,
                DecoderMode::InterFrame => 2,
            },
            emphasis: self.cfg.emphasis as u32,
            estimate_levels: self.cfg.estimate_levels as u32,
            convention: match self.cfg.convention {
                Convention::Musecpp => 0,
                Convention::SpecText => 1,
            },
            motion_read: self.motion_slot,
            motion_write: 1 - self.motion_slot,
            motion_t0: t0,
            motion_t1: t1,
        };
        gpu.queue.write_buffer(&self.param_buffer, 0, bytemuck::bytes_of(&p));

        let mut kernels: Vec<&Kernel> = self.control.iter().chain(&self.intra).collect();
        if run_still {
            kernels.extend(&self.still);
        }
        if run_motion {
            kernels.extend(&self.motion);
        }
        kernels.extend(&self.resolve);
        match timing {
            None => {
                let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("muse-decode"), timestamp_writes: None });
                pass.set_bind_group(0, &self.bind_group, &[]);
                for k in &kernels {
                    pass.set_pipeline(&k.pipeline);
                    pass.dispatch_workgroups(k.groups, 1, 1);
                }
            }
            Some(query_set) => {
                for (i, k) in kernels.iter().enumerate() {
                    let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some(k.name),
                        timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                            query_set,
                            beginning_of_pass_write_index: Some(2 * i as u32),
                            end_of_pass_write_index: Some(2 * i as u32 + 1),
                        }),
                    });
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_pipeline(&k.pipeline);
                    pass.dispatch_workgroups(k.groups, 1, 1);
                }
            }
        }
        let names = kernels.iter().map(|k| k.name).collect();
        if run_motion {
            self.motion_slot = 1 - self.motion_slot;
        }
        self.frames += 1;
        names
    }

    /// 処理が終わるまで待つ
    pub fn wait(&self, gpu: &GpuContext) {
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU wait failed");
    }

    /// [`Self::decode`] と同じだが、カーネルごとにタイムスタンプを取る。返り値は (カーネル名, ミリ秒)。
    /// TIMESTAMP_QUERY が使えなければ普通に復号して None
    pub fn decode_profiled(&mut self, gpu: &GpuContext, frame: &MuseFrame) -> Option<Vec<(&'static str, f64)>> {
        if !gpu.timestamps {
            self.decode(gpu, frame);
            return None;
        }
        gpu.queue.write_buffer(&self.signal, 0, bytemuck::cast_slice(&frame.data));
        let count = 2 * (CONTROL.len() + INTRA.len() + STILL.len() + MOTION.len() + RESOLVE.len()) as u32;
        let query_set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("muse-profile"), ty: wgpu::QueryType::Timestamp, count });
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        let names = self.encode_decode(gpu, &mut cmd, Some(&query_set));
        gpu.queue.submit([cmd.finish()]);
        let ticks = read_timestamps(gpu, &query_set, 2 * names.len() as u32)?;
        let period = gpu.queue.get_timestamp_period() as f64;
        Some(names.iter().enumerate().map(|(i, n)| (*n, ticks[2 * i + 1].saturating_sub(ticks[2 * i]) as f64 * period * 1e-6)).collect())
    }

    /// 出力を RGBA8 (1122 × 1032 × 4) で読み戻す
    pub fn read_rgba8(&self, gpu: &GpuContext) -> Vec<u8> {
        let row = (W as u32 * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("muse-readback"),
            size: (row as usize * H) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        cmd.copy_texture_to_buffer(
            self.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            self.output.size(),
        );
        gpu.queue.submit([cmd.finish()]);
        let data = map_read(gpu, &buffer);
        let mut out = Vec::with_capacity(PIXELS * 4);
        for y in 0..H {
            out.extend_from_slice(&data[y * row as usize..y * row as usize + W * 4]);
        }
        out
    }

    /// 出力を f32 の R'G'B' (1122 × 1032 × 3、クリップ前) で読み戻す (CPU 版との比較用)
    pub fn read_rgb(&self, gpu: &GpuContext) -> Vec<[f32; 3]> {
        let data = read_buffer(gpu, &self.work, (W_RGB * 4) as u64, (3 * PIXELS * 4) as u64);
        bytemuck::cast_slice::<u8, f32>(&data).chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect()
    }

    /// 直前に復号したフレームの情報を読む
    pub fn read_info(&self, gpu: &GpuContext) -> GpuFrameInfo {
        let data = read_buffer(gpu, &self.state, 0, (STATE_SIZE * 4) as u64);
        let s: &[u32] = bytemuck::cast_slice(&data);
        let decoded = |fp: usize| control::Decoded {
            word: ControlWord::from_bits(s[S_INFO + fp]),
            corrected: s[S_INFO + 2 + fp],
            uncorrectable: s[S_INFO + 4 + fp],
            lost_groups: s[S_INFO + 6 + fp],
        };
        GpuFrameInfo {
            levels: (f32::from_bits(s[0]), f32::from_bits(s[1])),
            control: [decoded(0), decoded(1)],
            first_field_phase_inferred: s[S_INFO + 8] != 0,
        }
    }
}
