//! 磁気テープ (Simple モデル) の GPU 版のホスト。シェーダーは shaders/tape.slang (generated/tape.wgsl)。
//!
//! [`GpuComposite`] のエンコーダと受像機の間に挟み、エンコーダが書いたコンポジット信号を記録・再生した信号で置き換える
//! ([`GpuComposite::run_fields`] の hook から [`GpuTape::encode`] を呼ぶ)。
//!
//! フィールドごとの欠陥のタイムライン・ラインごとの乱数の初期状態と係数・走行系の時間軸のずれは CPU 版
//! ([`TapeSim`]) と同じコードで求め、サンプルごとの処理だけを GPU で回す。乱数は CPU 版と同じ splitmix64 なので、
//! 浮動小数点の丸めの差を除けば CPU 版と同じ出力になる。
//!
//! 対応しているのは Simple の輝度モデルと、表を使わない磁性体のモデル (線形・tanh) だけ ([`GpuTape::supports`])。

use super::*;
use crate::params::MagneticModel;
use rarvs_composite::{GpuComposite, GpuContext, wgpu};

const WGSL: &str = include_str!("../../generated/tape.wgsl");
const KERNELS: [&str; 4] = ["tapeLine", "tapeDropouts", "tapeComb", "tapeTransport"];
/// 1 フィールドで扱うドロップアウトの数の上限 (超えたぶんは捨てる)
const MAX_DROPS: usize = 8192;
const WORKGROUP: u32 = 64;

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    rec_notch: [f32; 5],
    rec_lp0: [f32; 5],
    rec_lp1: [f32; 5],
    pre: [f32; 5],
    de: [f32; 5],
    nl_bp: [f32; 5],
    noise_lp: [f32; 5],
    sharp: [f32; 5],
    eq: [[f32; 5]; crate::params::LUMA_EQ_BANDS],
    c_bp: [f32; 5],
    c_lp: [f32; 5],
    cn_lp: [f32; 5],
    luma_noise_norm: f32,
    luma_noise_ire: f32,
    luma_noise_diff: f32,
    luma_noise_slope: f32,
    nl_a0: f32,
    nl_a: f32,
    nl_c: f32,
    nl_surface: f32,
    rf_noise_gain: f32,
    rf_imd: f32,
    rf_dcu: f32,
    white_clip: f32,
    sync_floor: f32,
    beard_threshold: f32,
    beard_strength: f32,
    delay: i32,
    sm_speed: f32,
    sm_f_sync: f32,
    sm_hz_per_ire: f32,
    sm_sync_ire: f32,
    mag_sat: f32,
    norm_scale: f32,
    blank: f32,
    raster_lines: u32,
    cur: u32,
    prev_valid: u32,
    prev_lines: u32,
    hs_start: u32,
    v_cur: i32,
    v_next: i32,
    hs_from: u32,
    drop_count: u32,
    standard: u32,
    comb_lag: u32,
    surface_a: f32,
    surface_luma: f32,
    surface_chroma: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct LineGpu {
    rng_lo: u32,
    rng_hi: u32,
    base: i32,
    noise_gain: f32,
    spacing: f32,
    cn: f32,
    cd: f32,
    sd: f32,
    video_cd: f32,
    video_sd: f32,
    video: i32,
    cu_phase: f32,
    offset: f32,
    next_offset: f32,
    chroma_lag: f32,
    next_chroma_lag: f32,
    surface_rng_lo: u32,
    surface_rng_hi: u32,
    leak: f32,
    leak_from: u32,
    leak_turns: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct DropGpu {
    line: u32,
    start: u32,
    end: u32,
    mode: u32,
    depth: f32,
    cu_loss: f32,
    rng_lo: u32,
    rng_hi: u32,
}

/// 1 段の biquad の係数 (Cascade は段数ぶん。足りない段は恒等)
fn section(c: &Cascade, k: usize) -> [f32; 5] {
    c.sections().get(k).copied().unwrap_or(Biquad::IDENTITY).coefficients()
}

fn split(v: u64) -> (u32, u32) {
    (v as u32, (v >> 32) as u32)
}

/// 1 フィールドぶんのホスト側の計算結果
struct FieldPlan {
    params: Params,
    lines: Vec<LineGpu>,
    drops: Vec<DropGpu>,
    hs_noise: Vec<f32>,
    /// 受像機に渡す色の搬送波のずれ
    skew: Vec<f32>,
}

pub struct GpuTape {
    std: &'static Standard,
    /// 欠陥のタイムラインと走行系の状態 (CPU 版と同じもの。信号のバッファは使わない)
    sim: TapeSim,
    pipelines: Vec<wgpu::ComputePipeline>,
    group: wgpu::BindGroup,
    params: wgpu::Buffer,
    lines: wgpu::Buffer,
    drops: wgpu::Buffer,
    hs_noise: wgpu::Buffer,
    /// 受像機に色の搬送波のずれを渡すバッファ
    rx_lines: wgpu::Buffer,
    /// 再生信号を書く側 (0 / 1)
    cur: u32,
    /// 前のフィールドの再生信号の偶奇 (なければ None)
    prev_parity: Option<u8>,
}

impl GpuTape {
    /// GPU 版で処理できる設定か
    pub fn supports(tp: &TapeParams) -> bool {
        tp.luma_model == LumaModel::Simple && tp.magnetic_model != MagneticModel::JilesAtherton
    }

    /// `composite` の信号バッファを書き換えるテープを作る
    pub fn new(gpu: &GpuContext, composite: &GpuComposite, std: &'static Standard) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vhs-tape"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let entry = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        // バインディング番号は slangc が振ったもの (generated/tape.wgsl を参照)
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vhs-tape"),
            entries: &[
                entry(0, true),
                entry(1, true),
                entry(2, true),
                entry(3, true),
                entry(4, false),
                entry(5, false),
                entry(6, false),
                entry(7, false),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vhs-tape"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = KERNELS
            .iter()
            .map(|name| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    cache: None,
                })
            })
            .collect();
        let buffer = |label: &str, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(4) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let (rl, ls) = (std.raster_lines, std.line_samples);
        let params = buffer("tape-params", std::mem::size_of::<Params>());
        let lines = buffer("tape-lines", rl * std::mem::size_of::<LineGpu>());
        let drops = buffer("tape-drops", MAX_DROPS * std::mem::size_of::<DropGpu>());
        let hs_noise = buffer("tape-hs-noise", ls * 4);
        let tape_y = buffer("tape-y", 2 * rl * ls * 4);
        let tape_c = buffer("tape-c", 2 * rl * ls * 4);
        let tape_deck = buffer("tape-deck", 2 * rl * ls * 4);
        let bufs = [&params, &lines, &drops, &hs_noise, &tape_y, &tape_c, &tape_deck, composite.signal_buffer()];
        let entries: Vec<wgpu::BindGroupEntry> = bufs
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("vhs-tape"), layout: &layout, entries: &entries });
        Self { std, sim: TapeSim::new(std), pipelines, group, params, lines, drops, hs_noise, rx_lines: composite.line_buffer().clone(), cur: 0, prev_parity: None }
    }

    /// フィールド `index` の欠陥・ラインごとの値・時間軸のずれを CPU 版と同じ手順で求める
    fn plan(&mut self, index: u64, tp: &TapeParams, tr: &TransportParams, seed: u64) -> FieldPlan {
        let s = self.std;
        let (rl, ls) = (s.raster_lines, s.line_samples);
        let parity = (index & 1) as u8;
        let sm = SpacingModel::new(tp, s);
        let sim = &mut self.sim;
        sim.defects.step(&defect_config(tp, tr, sim.tape_speed, s), seed, index, parity);
        sim.lock_color(s, parity, tp);
        let path = SimplePath::new(tp, s, sm, sim.tape_speed);

        // ---- ドロップアウト (区間は CPU 版と同じ doc_spans。乱数は区間ごとの開始状態を数えて渡す) ----
        let mut drops = Vec::new();
        let mut rng = Rng::derive(seed, index, 0, STREAM_DROPOUT_NOISE);
        let mut last = 0;
        for d in doc_spans(&sim.defects, tp, &sm, s, seed, index) {
            if d.line != last {
                last = d.line;
                rng = Rng::derive(seed, index, last as u64, STREAM_DROPOUT_NOISE);
            }
            let (rng_lo, rng_hi) = split(rng.state());
            if drops.len() < MAX_DROPS {
                drops.push(DropGpu {
                    line: d.line as u32,
                    start: d.start as u32,
                    end: d.end as u32,
                    mode: match d.mode {
                        DropMode::Shallow => 0,
                        DropMode::Raw => 1,
                        DropMode::Replaced => 2,
                        DropMode::Gray => 3,
                    },
                    depth: d.depth,
                    cu_loss: sm.loss(sm.f_cu, d.depth),
                    rng_lo,
                    rng_hi,
                });
            }
            if matches!(d.mode, DropMode::Shallow | DropMode::Raw) {
                for _ in d.start..d.end {
                    rng.next_u64();
                }
            }
        }

        // ---- 走行系 ----
        let plan = sim.transport_plan(s, index, parity, tr, super::Drum::of(tp.format), seed);
        // シェーダーはライン末尾までパルスを足すので、残りは 0 で埋める
        let mut hs_noise = TapeSim::head_switch_click(s, index, tp, tr, seed, sim.tape_speed);
        hs_noise.resize(ls, 0.0);

        let surface = SurfaceNoise::new(tp, s, &sm);
        let xt = Crosstalk::new(tp, sim.tape_speed, s).zip(self.prev_parity);
        let lines = (0..rl)
            .map(|l| {
                let line = path.line(s, &sim.defects, &sim.chroma_phase, &[], seed, index, l);
                let (surface_rng_lo, surface_rng_hi) = split(Rng::derive(seed, index, l as u64, STREAM_SURFACE).state());
                let leak = xt.as_ref().and_then(|(xt, pp)| sim.crosstalk_line(s, index, xt, l, *pp));
                let (leak_from, leak_turns, leak) = leak.unwrap_or((0, 0, 0.0));
                let (rng_lo, rng_hi) = split(line.rng.state());
                LineGpu {
                    rng_lo,
                    rng_hi,
                    base: line.base as i32,
                    noise_gain: line.noise_gain,
                    spacing: line.spacing,
                    cn: line.cn,
                    cd: line.cd,
                    sd: line.sd,
                    video_cd: line.video_cd,
                    video_sd: line.video_sd,
                    video: line.video,
                    cu_phase: line.cu_phase,
                    offset: sim.offsets[l],
                    next_offset: if l == plan.hs_start { plan.hs_offset } else { sim.offsets[l] },
                    chroma_lag: if l > plan.hs_start { plan.c_next } else { plan.c_cur },
                    next_chroma_lag: plan.c_next,
                    surface_rng_lo,
                    surface_rng_hi,
                    leak,
                    leak_from: leak_from as u32,
                    leak_turns: leak_turns as u32,
                }
            })
            .collect();

        let mag_sat = if path.mag.is_linear() { 0.0 } else { path.mag.saturation() };
        let params = Params {
            rec_notch: path.rec_notch.coefficients(),
            rec_lp0: section(&path.rec_lp, 0),
            rec_lp1: section(&path.rec_lp, 1),
            pre: path.pre.coefficients(),
            de: path.de.coefficients(),
            nl_bp: path.nl.map_or([0.0; 5], |e| e.bp),
            noise_lp: section(&path.noise_lp, 0),
            sharp: path.sharp.coefficients(),
            eq: std::array::from_fn(|k| section(&path.eq, k)),
            c_bp: section(&path.c_bp, 0),
            c_lp: section(&path.c_lp, 0),
            cn_lp: section(&path.cn_lp, 0),
            luma_noise_norm: path.luma_noise_norm,
            luma_noise_ire: path.luma_noise_ire,
            luma_noise_diff: path.luma_noise_diff,
            luma_noise_slope: path.luma_noise_slope,
            nl_a0: path.nl.map_or(0.0, |e| e.a0),
            nl_a: path.nl.map_or(0.0, |e| e.a),
            nl_c: path.nl.map_or(1.0, |e| e.c),
            nl_surface: surface.map_or(0.0, |q| q.luma) * sm.carrier(50.0),
            rf_noise_gain: path.rf.noise_gain,
            rf_imd: path.rf.imd,
            rf_dcu: path.rf.dcu,
            white_clip: path.white_clip,
            sync_floor: path.sync_floor,
            beard_threshold: path.beard_threshold,
            beard_strength: path.beard_strength,
            delay: path.delay,
            sm_speed: sm.speed,
            sm_f_sync: sm.f_sync,
            sm_hz_per_ire: sm.hz_per_ire,
            sm_sync_ire: sm.sync_ire,
            mag_sat,
            norm_scale: 1.0 / (65536.0 * 0.577_350_3),
            blank: s.ire.blank,
            raster_lines: rl as u32,
            cur: self.cur,
            prev_valid: u32::from(self.prev_parity.is_some()),
            prev_lines: self.prev_parity.map_or(0, |pp| s.stream_lines(pp) as u32),
            hs_start: plan.hs_start as u32,
            v_cur: plan.v_cur as i32,
            v_next: plan.v_next as i32,
            hs_from: plan.hs_from as u32,
            drop_count: drops.len() as u32,
            standard: u32::from(s.kind == TvStandard::Pal),
            comb_lag: comb_lag(tp, s) as u32,
            surface_a: surface.map_or(0.0, |q| q.a),
            surface_luma: surface.map_or(0.0, |q| q.luma),
            surface_chroma: surface.map_or(0.0, |q| q.chroma),
        };
        let skew = sim.chroma_skew(&plan);
        FieldPlan { params, lines, drops, hs_noise, skew }
    }

    /// 録画時のテープ速度
    pub fn set_tape_speed(&mut self, speed: TapeSpeed) {
        self.sim.set_tape_speed(speed);
    }

    /// フィールド `index` の記録・再生を `cmd` に積む (エンコーダの後、受像機の前に呼ぶ)。
    /// バッファへの書き込みは queue に積むので、`cmd` はこのフィールドだけを含む submit で送ること
    pub fn encode(&mut self, gpu: &GpuContext, cmd: &mut wgpu::CommandEncoder, index: u64, tp: &TapeParams, tr: &TransportParams, seed: u64) {
        self.encode_timed(gpu, cmd, index, tp, tr, seed, None);
    }

    /// `encode` と同じだが、`timing` があればカーネルごとに別のパスにして、
    /// k 番目のカーネルの始まりと終わりを 2k, 2k + 1 番のタイムスタンプに書く
    fn encode_timed(
        &mut self,
        gpu: &GpuContext,
        cmd: &mut wgpu::CommandEncoder,
        index: u64,
        tp: &TapeParams,
        tr: &TransportParams,
        seed: u64,
        timing: Option<&wgpu::QuerySet>,
    ) {
        let s = self.std;
        let FieldPlan { params, lines, drops, hs_noise, skew } = self.plan(index, tp, tr, seed);
        let q = &gpu.queue;
        q.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        q.write_buffer(&self.lines, 0, bytemuck::cast_slice(&lines));
        if !drops.is_empty() {
            q.write_buffer(&self.drops, 0, bytemuck::cast_slice(&drops));
        }
        q.write_buffer(&self.hs_noise, 0, bytemuck::cast_slice(&hs_noise));
        rarvs_composite::gpu::write_chroma_skew(q, &self.rx_lines, &skew);
        let rl = s.raster_lines as u32;
        let samples = rl * s.line_samples as u32;
        let groups = [rl.div_ceil(WORKGROUP), 1, samples.div_ceil(WORKGROUP), samples.div_ceil(WORKGROUP)];
        if let Some(query_set) = timing {
            for (k, (pipeline, n)) in self.pipelines.iter().zip(groups).enumerate() {
                let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some(KERNELS[k]),
                    timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                        query_set,
                        beginning_of_pass_write_index: Some(2 * k as u32),
                        end_of_pass_write_index: Some(2 * k as u32 + 1),
                    }),
                });
                pass.set_bind_group(0, &self.group, &[]);
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(n, 1, 1);
            }
        } else {
            let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("vhs-tape"), timestamp_writes: None });
            pass.set_bind_group(0, &self.group, &[]);
            for (pipeline, n) in self.pipelines.iter().zip(groups) {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(n, 1, 1);
            }
        }
        self.cur ^= 1;
        self.prev_parity = Some((index & 1) as u8);
    }

    /// フィールド `index` を 1 つ処理して、カーネルごとの GPU 時間 (ミリ秒) を返す。
    /// エンコーダの出力 (信号バッファ) はそのとき入っているものを使う。TIMESTAMP_QUERY が使えなければ None
    pub fn profile(&mut self, gpu: &GpuContext, index: u64, tp: &TapeParams, tr: &TransportParams, seed: u64) -> Option<Vec<(&'static str, f64)>> {
        if !gpu.timestamps {
            return None;
        }
        let count = 2 * KERNELS.len() as u32;
        let query_set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("vhs-tape"), ty: wgpu::QueryType::Timestamp, count });
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        self.encode_timed(gpu, &mut cmd, index, tp, tr, seed, Some(&query_set));
        gpu.queue.submit([cmd.finish()]);
        let ticks = rarvs_composite::gpu::read_timestamps(gpu, &query_set, count)?;
        let period = gpu.queue.get_timestamp_period() as f64;
        Some(KERNELS.iter().enumerate().map(|(k, n)| (*n, ticks[2 * k + 1].saturating_sub(ticks[2 * k]) as f64 * period * 1e-6)).collect())
    }
}
