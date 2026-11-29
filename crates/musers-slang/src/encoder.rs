//! MUSE エンコーダと伝送路の GPU 版 (`shaders/museenc.slang`) を wgpu で動かすホスト。
//!
//! CPU 版 [`musers::encoder::Encoder::push`] と同じく 1 フレーム先読みする。出力の伝送信号は
//! デコーダ ([`GpuMuseDecoder`]) の入力バッファへ直接書くので、[`GpuMuseChain`] で
//! エンコード → 伝送路 → デコードを 1 回の submit で回せる。

use crate::decoder::GpuMuseDecoder;
use crate::GpuContext;
use musers::control::ControlWord;
use musers::decoder::DecoderConfig;
use musers::encoder::{EncoderConfig, VectorMode};
use musers::emphasis::DEEMPHASIS_TAPS;
use musers::format::{level, CLOCKS_PER_LINE, C_SAMPLES_PER_LINE, DECODED_HEIGHT, DECODED_WIDTH, LINES_PER_FRAME, YM_SAMPLES_PER_LINE};
use musers::lattice::{Convention, Phases};
use musers::signal::MuseFrame;

pub const MUSE_ENC_WGSL: &str = include_str!("../generated/museenc.wgsl");

// shaders/museenc.slang の同名の定数と同じ値にすること
const W: usize = DECODED_WIDTH;
const H: usize = DECODED_HEIGHT;
const PIXELS: usize = W * H;
const ROWS: usize = 516;
const THREADS: u32 = 256;
const ENC_PLANES: usize = 10;
const H_TAPS: usize = 25;
const V_TAPS: usize = 13;
const EW_HTAPS: usize = 0;
const EW_VTAPS: usize = 32;
const EW_LU_YM: usize = 64;
const EW_LU_C: usize = EW_LU_YM + 7 * YM_SAMPLES_PER_LINE;
const SAD_BLOCKS: u32 = 25;
const EW_SAD: usize = EW_LU_C + 7 * C_SAMPLES_PER_LINE;
const EW_MAD: usize = EW_SAD + 128 * SAD_BLOCKS as usize;
const EW_TYM: usize = EW_MAD + H;
const EW_TC: usize = EW_TYM + 2 * ROWS * YM_SAMPLES_PER_LINE;
const EW_EYM: usize = EW_TC + 2 * ROWS * C_SAMPLES_PER_LINE;
const EW_EC: usize = EW_EYM + 2 * ROWS * YM_SAMPLES_PER_LINE;
const ENC_WORK_SIZE: usize = EW_EC + 2 * ROWS * C_SAMPLES_PER_LINE;
const ENC_STATE_SIZE: usize = 16;
const ES_PREV_LAST: usize = 8;
const FRAME_SAMPLES: usize = LINES_PER_FRAME as usize * CLOCKS_PER_LINE as usize;

/// `MuseEncodeParams` (shaders/museenc.slang) と同じ並び
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct MuseEncodeParams {
    src_width: u32,
    src_height: u32,
    src_format: u32,
    new_slot: u32,
    pend_slot: u32,
    motion_cur: u32,
    motion_next: u32,
    vector_mode: u32,
    fixed_h: i32,
    fixed_v: i32,
    auto_info: u32,
    emphasis: u32,
    convention: u32,
    phase0: u32,
    phase1: u32,
    control0: u32,
    control1: u32,
    prev_last_read: u32,
    prev_last_write: u32,
    gain: f32,
    noise: f32,
    channel_mhz: f32,
    seed: u32,
    frame_no: u32,
}

/// 入力画像
#[derive(Clone, Copy)]
pub enum MuseInput<'a> {
    /// 8 ビットの R'G'B' (1 画素 3 バイト、行の詰め物なし)
    Rgb8 { data: &'a [u8], width: u32, height: u32 },
    /// シーンリニアの RGB (1 画素 3 個の f32)。白を超える分はクリップし、BT.709 の OETF で R'G'B' にする
    LinearRgb { data: &'a [f32], width: u32, height: u32 },
}

/// 伝送路 (利得の誤差と白色雑音)
#[derive(Clone, Copy, Debug)]
pub struct Transmission {
    /// 利得 (1 = 誤差なし)。グレー (128) を中心に掛ける
    pub gain: f32,
    /// 白色雑音の標準偏差 [符号値]
    pub noise: f32,
    /// 伝送路帯域 [MHz]。0 は制限なし
    pub channel_mhz: f32,
    pub seed: u32,
}

impl Default for Transmission {
    fn default() -> Self {
        Self { gain: 1.0, noise: 0.0, channel_mhz: 0.0, seed: 1 }
    }
}

struct Kernel {
    pipeline: wgpu::ComputePipeline,
    groups: u32,
}

/// GPU 版の MUSE エンコーダ
pub struct GpuMuseEncoder {
    cfg: EncoderConfig,
    layout: wgpu::BindGroupLayout,
    prepare: Vec<Kernel>,
    motion: Vec<Kernel>,
    encode: Vec<Kernel>,
    params: wgpu::Buffer,
    src: wgpu::Buffer,
    planes: wgpu::Buffer,
    work: wgpu::Buffer,
    state: wgpu::Buffer,
    frame: wgpu::Buffer,
    signal: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// 次にエンコードするフレームの通し番号
    frame_index: u64,
    /// 先読みで待っているフレームのスロット
    pending: Option<u32>,
    /// このフレームの (ベクトル, 動き情報) を置いた state のスロット
    motion_cur: u32,
    prev_last: u32,
}

/// 線形エンファシスの係数行列 (対称な帯行列、半帯幅 3) を、`emphasize_section` と同じ順で消去した LU。
/// 点 i ごとに [L(i−3), L(i−2), L(i−1), U(対角), U(+1), U(+2), U(+3)]
fn emphasis_lu(n: usize) -> Vec<f32> {
    const BW: usize = 3;
    let mut band = vec![[0.0f64; 2 * BW + 1]; n];
    for (i, row) in band.iter_mut().enumerate() {
        for d in -(BW as isize)..=(BW as isize) {
            let j = i as isize + d;
            if j >= 0 && (j as usize) < n {
                row[(d + BW as isize) as usize] = DEEMPHASIS_TAPS[d.unsigned_abs()] as f64;
            }
        }
    }
    let mut l = vec![[0.0f64; BW]; n];
    for k in 0..n {
        let pivot = band[k][BW];
        for i in k + 1..(k + BW + 1).min(n) {
            let f = band[i][BW + k - i] / pivot;
            l[i][BW - (i - k)] = f;
            if f == 0.0 {
                continue;
            }
            for j in k..(k + BW + 1).min(n) {
                band[i][BW + j - i] -= f * band[k][BW + j - k];
            }
        }
    }
    (0..n).flat_map(|i| [l[i][0], l[i][1], l[i][2], band[i][3], band[i][4], band[i][5], band[i][6]].map(|v| v as f32)).collect()
}

fn phase_bits(p: Phases) -> u32 {
    p.b1 as u32 | (p.b9 as u32) << 1 | (p.b10 as u32) << 2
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

impl GpuMuseEncoder {
    /// `signal` はエンコードした信号 (伝送路を通した後) を書くバッファ。普通は [`GpuMuseDecoder::signal_buffer`]
    pub fn new(gpu: &GpuContext, cfg: EncoderConfig, signal: &wgpu::Buffer) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("museenc"),
            source: wgpu::ShaderSource::Wgsl(MUSE_ENC_WGSL.into()),
        });
        let mut entries = vec![storage_entry(0, true)];
        entries.extend((1..=6).map(|b| storage_entry(b, false)));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("museenc"), entries: &entries });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("museenc"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |list: &[(&str, u32)]| -> Vec<Kernel> {
            list.iter()
                .map(|&(name, groups)| Kernel {
                    pipeline: device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(name),
                        layout: Some(&pipeline_layout),
                        module: &module,
                        entry_point: Some(name),
                        compilation_options: Default::default(),
                        cache: None,
                    }),
                    groups,
                })
                .collect()
        };
        let g = |n: usize, t: u32| (n as u32).div_ceil(t);
        let prepare = make(&[
            ("museEncPrepare", g(PIXELS, THREADS)),
            ("museEncChromaH", g(2 * PIXELS, THREADS)),
            ("museEncChromaV", g(2 * PIXELS, THREADS)),
        ]);
        let motion = make(&[("museEncSad", 128 * SAD_BLOCKS), ("museEncMad", H as u32), ("museEncPick", 1)]);
        let encode = make(&[
            ("museEncTargetsYM", g(2 * ROWS * YM_SAMPLES_PER_LINE, THREADS)),
            ("museEncTargetsC", g(2 * ROWS * C_SAMPLES_PER_LINE, THREADS)),
            ("museEncEmphYM", g(2 * ROWS, 64)),
            ("museEncEmphC", g(2 * ROWS, 64)),
            ("museEncAssemble", g(FRAME_SAMPLES, THREADS)),
            ("museEncEdges", g(LINES_PER_FRAME as usize, 64)),
            ("museEncTransmit", g(FRAME_SAMPLES, THREADS)),
        ]);

        let buffer = |label: &str, floats: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (floats * 4) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let params = buffer("museenc-params", 64);
        let src = buffer("museenc-src", 4);
        let planes = buffer("museenc-planes", ENC_PLANES * PIXELS);
        let work = buffer("museenc-work", ENC_WORK_SIZE);
        let state = buffer("museenc-state", ENC_STATE_SIZE);
        let frame = buffer("museenc-frame", FRAME_SAMPLES);

        // 色差の帯域制限のタップ (CPU 版と同じ)、エンファシスの LU
        let htaps = musers::interp::lowpass_taps(1.0 / 6.0, 12);
        let vtaps = musers::interp::lowpass_taps(0.25, 6);
        assert_eq!((htaps.len(), vtaps.len()), (H_TAPS, V_TAPS));
        gpu.queue.write_buffer(&work, (EW_HTAPS * 4) as u64, bytemuck::cast_slice(&htaps));
        gpu.queue.write_buffer(&work, (EW_VTAPS * 4) as u64, bytemuck::cast_slice(&vtaps));
        gpu.queue.write_buffer(&work, (EW_LU_YM * 4) as u64, bytemuck::cast_slice(&emphasis_lu(YM_SAMPLES_PER_LINE)));
        gpu.queue.write_buffer(&work, (EW_LU_C * 4) as u64, bytemuck::cast_slice(&emphasis_lu(C_SAMPLES_PER_LINE)));

        let bind_group = Self::bind(gpu, &layout, [&params, &src, &planes, &work, &state, &frame, signal]);
        let mut enc = Self {
            cfg,
            layout,
            prepare,
            motion,
            encode,
            params,
            src,
            planes,
            work,
            state,
            frame,
            signal: signal.clone(),
            bind_group,
            frame_index: 0,
            pending: None,
            motion_cur: 0,
            prev_last: 0,
        };
        enc.reset(gpu);
        enc
    }

    fn bind(gpu: &GpuContext, layout: &wgpu::BindGroupLayout, buffers: [&wgpu::Buffer; 7]) -> wgpu::BindGroup {
        let entries: Vec<wgpu::BindGroupEntry> = buffers
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: if i == 0 {
                    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: b,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<MuseEncodeParams>() as u64),
                    })
                } else {
                    b.as_entire_binding()
                },
            })
            .collect();
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("museenc"), layout, entries: &entries })
    }

    /// 先読みしているフレームなどの状態を捨てる
    pub fn reset(&mut self, gpu: &GpuContext) {
        self.frame_index = 0;
        self.pending = None;
        self.motion_cur = 0;
        self.prev_last = 0;
        // 最初のフレームの (ベクトル, 動き情報) は前フレームが無いときの値: 固定ベクトルならそれ、動き情報は「通常」
        let v = match self.cfg.vectors {
            VectorMode::Fixed(v) => v,
            _ => Default::default(),
        };
        let mut s = [0u32; ENC_STATE_SIZE];
        s[0] = v.h as i32 as u32;
        s[1] = v.v as i32 as u32;
        s[ES_PREV_LAST] = level::GRAY.to_bits();
        gpu.queue.write_buffer(&self.state, 0, bytemuck::cast_slice(&s));
    }

    /// 次にエンコードするフレームの通し番号
    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    fn upload(&mut self, gpu: &GpuContext, input: MuseInput) -> (u32, u32, u32) {
        let (bytes, w, h, format): (&[u8], u32, u32, u32) = match input {
            MuseInput::Rgb8 { data, width, height } => {
                assert_eq!(data.len(), (width * height * 3) as usize);
                (data, width, height, 0)
            }
            MuseInput::LinearRgb { data, width, height } => {
                assert_eq!(data.len(), (width * height * 3) as usize);
                (bytemuck::cast_slice(data), width, height, 1)
            }
        };
        let size = (bytes.len() as u64).div_ceil(4) * 4;
        if self.src.size() < size {
            self.src = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("museenc-src"),
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.bind_group =
                Self::bind(gpu, &self.layout, [&self.params, &self.src, &self.planes, &self.work, &self.state, &self.frame, &self.signal]);
        }
        if bytes.len() % 4 == 0 {
            gpu.queue.write_buffer(&self.src, 0, bytes);
        } else {
            let mut padded = bytes.to_vec();
            padded.resize(size as usize, 0);
            gpu.queue.write_buffer(&self.src, 0, &padded);
        }
        (w, h, format)
    }

    /// 1 フレームのエンコードのパラメータ (待っているフレーム `pend` をエンコードする)
    fn encode_params(&self, pend: u32, has_next: bool, t: Transmission) -> MuseEncodeParams {
        let ph = |fi: u64| self.cfg.phases.phases(fi);
        let control = |target: u64| {
            let p = ph(target);
            ControlWord {
                ym_field_phase: p.b1,
                ym_frame_phase: p.b9,
                c_frame_phase: p.b10,
                motion_h: 0,
                motion_v: 0,
                ..self.cfg.control
            }
            .to_bits()
        };
        let fi = 2 * self.frame_index;
        let (vector_mode, fixed) = match self.cfg.vectors {
            VectorMode::Off => (0, Default::default()),
            VectorMode::Estimate => (1, Default::default()),
            VectorMode::Fixed(v) => (2, v),
        };
        MuseEncodeParams {
            pend_slot: pend,
            motion_cur: self.motion_cur,
            // 次のフレームが無ければ (finish) このフレームの値で代用する
            motion_next: if has_next { 1 - self.motion_cur } else { self.motion_cur },
            vector_mode,
            fixed_h: fixed.h as i32,
            fixed_v: fixed.v as i32,
            auto_info: self.cfg.auto_motion_info as u32,
            emphasis: self.cfg.emphasis as u32,
            convention: match self.cfg.convention {
                Convention::Musecpp => 0,
                Convention::SpecText => 1,
            },
            phase0: phase_bits(ph(fi)),
            phase1: phase_bits(ph(fi + 1)),
            control0: control(fi + 1),
            control1: control(fi + 2),
            prev_last_read: self.prev_last,
            prev_last_write: 1 - self.prev_last,
            gain: t.gain,
            noise: t.noise,
            channel_mhz: t.channel_mhz,
            seed: t.seed,
            frame_no: self.frame_index as u32,
            ..Default::default()
        }
    }

    fn run(&self, cmd: &mut wgpu::CommandEncoder, lists: &[&[Kernel]]) {
        let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("museenc"), timestamp_writes: None });
        pass.set_bind_group(0, &self.bind_group, &[]);
        for list in lists {
            for k in *list {
                pass.set_pipeline(&k.pipeline);
                pass.dispatch_workgroups(k.groups, 1, 1);
            }
        }
    }

    fn finish_frame(&mut self, has_next: bool) {
        if has_next {
            self.motion_cur = 1 - self.motion_cur;
        }
        self.prev_last = 1 - self.prev_last;
        self.frame_index += 1;
    }

    /// 画像を 1 枚渡す。先読みで待っていたフレームをエンコードしたら true (信号は `signal` に書いてある)。
    /// 最初の呼び出しは待つだけで false
    pub fn push(&mut self, gpu: &GpuContext, cmd: &mut wgpu::CommandEncoder, input: MuseInput, t: Transmission) -> bool {
        let (w, h, format) = self.upload(gpu, input);
        let new_slot = self.pending.map_or(0, |p| 1 - p);
        let mut p = match self.pending {
            Some(pend) => self.encode_params(pend, true, t),
            None => MuseEncodeParams::default(),
        };
        p.src_width = w;
        p.src_height = h;
        p.src_format = format;
        p.new_slot = new_slot;
        gpu.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let produced = self.pending.is_some();
        if produced {
            self.run(cmd, &[&self.prepare, &self.motion, &self.encode]);
            self.finish_frame(true);
        } else {
            self.run(cmd, &[&self.prepare]);
        }
        self.pending = Some(new_slot);
        produced
    }

    /// 先読みで待っている最後のフレームをエンコードする。待っていなければ false
    pub fn finish(&mut self, gpu: &GpuContext, cmd: &mut wgpu::CommandEncoder, t: Transmission) -> bool {
        let Some(pend) = self.pending.take() else { return false };
        let p = self.encode_params(pend, false, t);
        gpu.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        self.run(cmd, &[&self.encode]);
        self.finish_frame(false);
        true
    }

    /// エンコードした信号 (伝送路の前) を読み戻す
    pub fn read_frame(&self, gpu: &GpuContext) -> MuseFrame {
        let data = crate::read_buffer(gpu, &self.frame, 0, (FRAME_SAMPLES * 4) as u64);
        MuseFrame { data: bytemuck::cast_slice(&data).to_vec() }
    }
}

/// エンコーダ → 伝送路 → デコーダを GPU 上でつないだもの
pub struct GpuMuseChain {
    pub enc: GpuMuseEncoder,
    pub dec: GpuMuseDecoder,
}

impl GpuMuseChain {
    pub fn new(gpu: &GpuContext, enc: EncoderConfig, dec: DecoderConfig) -> Self {
        let dec = GpuMuseDecoder::new(gpu, dec);
        let enc = GpuMuseEncoder::new(gpu, enc, dec.signal_buffer());
        Self { enc, dec }
    }

    /// 画像を 1 枚通す。復号したフレームができたら true ([`GpuMuseDecoder::output_texture`] に入っている)。
    /// エンコーダが 1 フレーム先読みするので、出力は 1 フレーム遅れる (最初は false)
    pub fn push(&mut self, gpu: &GpuContext, input: MuseInput, t: Transmission) -> bool {
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        let produced = self.enc.push(gpu, &mut cmd, input, t);
        if produced {
            self.dec.decode_resident(gpu, &mut cmd);
        }
        gpu.queue.submit([cmd.finish()]);
        produced
    }

    /// 先読みで待っている最後のフレームを通す
    pub fn finish(&mut self, gpu: &GpuContext, t: Transmission) -> bool {
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        let produced = self.enc.finish(gpu, &mut cmd, t);
        if produced {
            self.dec.decode_resident(gpu, &mut cmd);
        }
        gpu.queue.submit([cmd.finish()]);
        produced
    }
}
