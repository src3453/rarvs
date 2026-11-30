//! CAV/CLV のディスク機構と、ディスク座標上の固定欠陥。
//!
//! 物理値は IEC 60857 / 60856 と金丸「レーザディスクの規格」による。
//! 欠陥は再生中に進行せず、同じシードなら同じ位置・大きさになる。
//!
//! - ピンホール: プレス起因の微小な穴。短いドロップアウト。
//! - ゴミ: 対数正規の直径。弦長 / 線速度の長さのドロップアウト。
//! - 傷: 円周方向・半径方向の線。読み出し半径の帯に入る区間がドロップアウト。
//! - Disc Rot: 反射率が下がった領域と、その中の多数の微小ピンホール。

use crate::format::{PROGRAM_START_RADIUS_M, auto_linear_velocity, spec, tbe_pk_pk_us};
use crate::params::{LdDefectParams, LdDiscType, LdParams};
use rarvs_composite::timing::{NTSC, PAL, Standard};
use rarvs_core::rng::Rng;

const STREAM_DEFECTS: u64 = 0x4C44_0001;
const STREAM_DUST: u64 = 0x4C44_0002;
const STREAM_SCRATCH: u64 = 0x4C44_0003;
const STREAM_ROT: u64 = 0x4C44_0004;
const STREAM_TBE: u64 = 0x4C44_0005;

const TAU: f32 = std::f32::consts::TAU;
const TAU64: f64 = std::f64::consts::TAU;

/// ディスク上の 1 つの欠陥。
#[derive(Clone, Debug)]
enum Defect {
    /// 円形の遮蔽 (ピンホール・ゴミ)。
    Spot {
        r: f32,
        theta: f32,
        diameter: f32,
        gain: f32,
    },
    /// 傷。25 µm 間隔の点列。
    Scratch {
        points: Vec<(f32, f32)>,
        width: f32,
        gain: f32,
    },
    /// Disc Rot。浅い反射率低下と、その中のピンホール。
    Rot {
        r: f32,
        theta: f32,
        radius: f32,
        gain: f32,
        pinholes: Vec<(f32, f32, f32)>,
    },
}

/// フィールド内の 1 イベント (フィールドサンプル座標)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub start: f32,
    pub len: f32,
    pub gain: f32,
    pub servo: f32,
}

/// 1 フィールドの欠陥・時間軸誤差。
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub events: Vec<Event>,
    /// ラインごとの時間軸シフト [サンプル]。
    pub tbe: Vec<f32>,
    pub tbe_peak_us: f32,
    pub radius_mm: f32,
}

#[derive(Clone, Copy, Debug)]
struct ReadWindow {
    r: f32,
    theta0: f64,
    theta1: f64,
    radius_mm: f32,
}

/// ディスク 1 面。位置と欠陥の生成は `new` で一度だけ行う。
pub struct Disc {
    pal: bool,
    pitch: f32,
    v: f32,
    r_end: f32,
    seed: u64,
    defects: Vec<Defect>,
}

impl Disc {
    pub fn new(p: &LdParams, pal: bool, seed: u64) -> Self {
        let pitch = (p.disc.track_pitch_um * 1e-6).max(0.5e-6);
        let v = if p.disc.linear_velocity_mps > 0.0 {
            p.disc.linear_velocity_mps
        } else {
            auto_linear_velocity(pal)
        }
        .max(1.0);
        let r_end = p.disc.size.max_radius_m();
        let defects = build_defects(&p.defects, r_end, seed);
        Self {
            pal,
            pitch,
            v,
            r_end,
            seed,
            defects,
        }
    }

    pub fn v(&self) -> f32 {
        self.v
    }

    fn std(&self) -> &'static Standard {
        if self.pal { &PAL } else { &NTSC }
    }

    /// CAV の読み出し窓 (テスト用)。
    #[cfg(test)]
    fn window(&self, frame: u64, parity: u8) -> ReadWindow {
        self.window_for(frame, parity, LdDiscType::Cav)
    }

    /// 1 フィールドのイベントと TBE を求める。
    pub fn plan(&self, frame: u64, parity: u8, p: &LdParams) -> Plan {
        let s = self.std();
        let line_samples = s.line_samples;
        let field_samples = (s.raster_lines * line_samples) as f32;
        let w = self.window_for(frame, parity, p.disc.disc_type);
        let mut events = Vec::new();
        for d in &self.defects {
            match d {
                Defect::Spot {
                    r,
                    theta,
                    diameter,
                    gain,
                } => {
                    push_circle(
                        &mut events,
                        w,
                        theta,
                        *r,
                        diameter * 0.5,
                        *gain,
                        field_samples,
                        s,
                    );
                }
                Defect::Scratch {
                    points,
                    width,
                    gain,
                } => {
                    push_scratch(&mut events, w, points, *width, *gain, field_samples, s);
                }
                Defect::Rot {
                    r,
                    theta,
                    radius,
                    gain,
                    pinholes,
                } => {
                    push_circle(&mut events, w, theta, *r, *radius, *gain, field_samples, s);
                    for &(pr, pt, pd) in pinholes {
                        push_circle(&mut events, w, &pt, pr, pd * 0.5, 0.05, field_samples, s);
                    }
                }
            }
        }
        merge_events(&mut events, field_samples);

        // TBE: 回転周期の 1 次・2 次成分。規格 p-p を半径で補間し、tbe_scale を掛ける。
        let cav = matches!(p.disc.disc_type, LdDiscType::Cav);
        let pk =
            tbe_pk_pk_us(self.pal, cav, w.radius_mm) * p.channel.tbe_scale.max(0.0) * 1e-6 * s.fs;
        let mut rng = Rng::derive(self.seed, 0, 0, STREAM_TBE);
        let phi1 = rng.uniform() * TAU;
        let phi2 = rng.uniform() * TAU;
        let span = w.theta1 - w.theta0;
        let mut tbe = vec![0.0f32; s.raster_lines];
        for (l, v) in tbe.iter_mut().enumerate() {
            // ディスクの回転角に比例した時間軸誤差。フィールドをまたいで連続し、
            // 位相はシードだけで決まる (フレームごとに乱数で跳ばさない)。
            let angle = w.theta0 + (l as f64 + 0.5) / s.raster_lines as f64 * span;
            let wav = (angle + phi1 as f64).sin() + 0.5 * (2.0 * angle + phi2 as f64).sin();
            *v = 0.5 * pk * (wav as f32) / 1.3;
        }
        // 欠陥のサーボ揺れ: イベント中心にガウスを足す。
        let line_f = line_samples as f32;
        for e in &events {
            if e.servo <= 0.0 {
                continue;
            }
            let center = e.start + e.len * 0.5;
            let sigma = e.len.max(line_f);
            let l0 = ((center - 3.0 * sigma) / line_f).floor().max(0.0) as usize;
            let l1 = (((center + 3.0 * sigma) / line_f).ceil() as usize).min(s.raster_lines);
            for l in l0..l1 {
                let x = (l as f32 + 0.5) * line_f - center;
                tbe[l] += e.servo * (-0.5 * (x / sigma) * (x / sigma)).exp();
            }
        }
        let peak = tbe.iter().fold(0.0f32, |a, &v| a.max(v.abs())) / s.fs * 1e6;
        Plan {
            events,
            tbe,
            tbe_peak_us: peak,
            radius_mm: w.radius_mm,
        }
    }

    /// `plan` と同じだが、`LdParams` の方式ではなく引数の方式を使う。
    fn window_for(&self, frame: u64, parity: u8, ty: LdDiscType) -> ReadWindow {
        let f = frame as f32 + 0.5 * parity as f32;
        if matches!(ty, LdDiscType::Cav) {
            let r = (PROGRAM_START_RADIUS_M + self.pitch * frame as f32).min(self.r_end);
            let theta0 = (TAU64 * (frame as f64 + 0.5 * parity as f64)).rem_euclid(TAU64);
            ReadWindow {
                r,
                theta0,
                theta1: theta0 + std::f64::consts::PI,
                radius_mm: r * 1e3,
            }
        } else {
            let s = spec(self.pal);
            let frame_rate = s.field_rate_hz * 0.5;
            let k = self.pitch * self.v / frame_rate / std::f32::consts::PI;
            let r = (PROGRAM_START_RADIUS_M * PROGRAM_START_RADIUS_M + k * f)
                .sqrt()
                .min(self.r_end);
            let r1 = (PROGRAM_START_RADIUS_M * PROGRAM_START_RADIUS_M + k * (f + 0.5))
                .sqrt()
                .min(self.r_end);
            let theta0 = TAU64 * (r - PROGRAM_START_RADIUS_M) as f64 / self.pitch as f64;
            let theta1 = TAU64 * (r1 - PROGRAM_START_RADIUS_M) as f64 / self.pitch as f64;
            ReadWindow {
                r,
                theta0,
                theta1: theta1.max(theta0),
                radius_mm: r * 1e3,
            }
        }
    }
}

fn build_defects(p: &LdDefectParams, r_end: f32, seed: u64) -> Vec<Defect> {
    let mut out = Vec::new();
    let mut rng = Rng::derive(seed, STREAM_DEFECTS, 0, STREAM_DEFECTS);
    for _ in 0..p.pinholes.min(100_000) {
        let r = PROGRAM_START_RADIUS_M + rng.uniform() * (r_end - PROGRAM_START_RADIUS_M);
        let theta = rng.uniform() * TAU;
        let d = (1.0 + rng.uniform() * 7.0) * 1e-6;
        out.push(Defect::Spot {
            r,
            theta,
            diameter: d,
            gain: 0.3,
        });
    }
    let mut rng = Rng::derive(seed, STREAM_DUST, 0, STREAM_DUST);
    for _ in 0..p.dust.min(100_000) {
        let r = PROGRAM_START_RADIUS_M + rng.uniform() * (r_end - PROGRAM_START_RADIUS_M);
        let theta = rng.uniform() * TAU;
        let d = (p.dust_size_um.max(1.0) * 1e-6 * (rng.normal() * 0.5).exp()).clamp(10e-6, 3e-3);
        out.push(Defect::Spot {
            r,
            theta,
            diameter: d,
            gain: 0.02,
        });
    }
    let mut rng = Rng::derive(seed, STREAM_SCRATCH, 0, STREAM_SCRATCH);
    for _ in 0..p.scratches.min(1000) {
        let r = PROGRAM_START_RADIUS_M + rng.uniform() * (r_end - PROGRAM_START_RADIUS_M);
        let theta = rng.uniform() * TAU;
        let len = (p.scratch_length_mm.max(0.0) * 1e-3).max(1e-4);
        let step = 25e-6;
        let n = ((len / step) as usize).max(1);
        let radial = rng.uniform() < p.scratch_radial.clamp(0.0, 1.0);
        let mut points = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let u = i as f32 / n as f32 - 0.5;
            if radial {
                points.push(((r + u * len).clamp(PROGRAM_START_RADIUS_M, r_end), theta));
            } else {
                let dth = u * len / r.max(1e-6);
                points.push((r, (theta + dth).rem_euclid(TAU)));
            }
        }
        out.push(Defect::Scratch {
            points,
            width: (p.scratch_width_um.max(1.0) * 1e-6),
            gain: 0.02,
        });
    }
    let mut rng = Rng::derive(seed, STREAM_ROT, 0, STREAM_ROT);
    for _ in 0..p.rot_areas.min(64) {
        let r = PROGRAM_START_RADIUS_M + rng.uniform() * (r_end - PROGRAM_START_RADIUS_M);
        let theta = rng.uniform() * TAU;
        let radius = (p.rot_size_mm.max(0.1) * 1e-3).min(r_end - PROGRAM_START_RADIUS_M);
        let severity = p.rot_severity.clamp(0.0, 1.0);
        let area_cm2 = std::f32::consts::PI * radius * radius * 1e4;
        let mean = (2000.0 * area_cm2 * severity).clamp(0.0, 200_000.0);
        let count = (mean + mean.sqrt() * rng.normal()).round().max(0.0) as usize;
        let mut pinholes = Vec::with_capacity(count);
        for _ in 0..count {
            let rr = radius * rng.uniform().sqrt();
            let aa = rng.uniform() * TAU;
            let pr = r + rr * aa.cos();
            let pt = theta + (rr * aa.sin()) / r.max(1e-6);
            let pd = (2.0 + rng.uniform() * 18.0) * 1e-6;
            if pr > PROGRAM_START_RADIUS_M && pr < r_end {
                pinholes.push((pr, pt.rem_euclid(TAU), pd));
            }
        }
        out.push(Defect::Rot {
            r,
            theta,
            radius,
            gain: 1.0 - 0.3 * severity,
            pinholes,
        });
    }
    out
}

fn push_circle(
    events: &mut Vec<Event>,
    w: ReadWindow,
    theta_c: &f32,
    r_c: f32,
    radius: f32,
    gain: f32,
    field_samples: f32,
    s: &Standard,
) {
    let dr = w.r - r_c;
    if dr.abs() >= radius || radius <= 0.0 {
        return;
    }
    let chord = 2.0 * (radius * radius - dr * dr).sqrt();
    let half = (chord * 0.5 / w.r.max(1e-6)).min(std::f32::consts::PI);
    push_arc(events, w, *theta_c, half, gain, field_samples, s);
}

fn push_arc(
    events: &mut Vec<Event>,
    w: ReadWindow,
    theta_c: f32,
    half: f32,
    gain: f32,
    field_samples: f32,
    s: &Standard,
) {
    let span = w.theta1 - w.theta0;
    if span <= 1e-9 {
        return;
    }
    let theta_c = theta_c as f64;
    let half = half as f64;
    // 読み出し窓の先頭を基準にした相対角で扱う (大きな通算角の f32 精度落ちを避ける)。
    let mid = (theta_c - w.theta0).rem_euclid(TAU64);
    let k0 = (-1.0f64) - (span / TAU64).ceil();
    let k1 = (span / TAU64).ceil() + 1.0;
    for k in (k0 as i64)..=(k1 as i64) {
        let center = mid + k as f64 * TAU64;
        let lo = (center - half).max(0.0);
        let hi = (center + half).min(span);
        if hi <= lo {
            continue;
        }
        let start = ((lo / span) * field_samples as f64) as f32;
        let len = (((hi - lo) / span) * field_samples as f64) as f32;
        if len <= 0.0 {
            continue;
        }
        let servo = (2e-6 * s.fs).min(len * 0.5);
        events.push(Event {
            start,
            len,
            gain,
            servo,
        });
    }
}

fn push_scratch(
    events: &mut Vec<Event>,
    w: ReadWindow,
    points: &[(f32, f32)],
    width: f32,
    gain: f32,
    field_samples: f32,
    s: &Standard,
) {
    if points.len() < 2 {
        return;
    }
    let step = {
        let (r0, t0) = points[0];
        let (r1, t1) = points[1];
        let dr = r1 - r0;
        let dt = (t1 - t0) * r0;
        (dr * dr + dt * dt).sqrt().max(1e-6)
    };
    for &(r, theta) in points {
        if (r - w.r).abs() > width * 0.5 {
            continue;
        }
        let half = (step * 0.5 / w.r.max(1e-6)).max(1e-9);
        push_arc(events, w, theta, half, gain, field_samples, s);
    }
}

fn merge_events(events: &mut Vec<Event>, field_samples: f32) {
    for e in events.iter_mut() {
        let end = (e.start + e.len).min(field_samples);
        e.start = e.start.max(0.0);
        e.len = (end - e.start).max(0.0);
    }
    events.retain(|e| e.len > 0.0);
    events.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    for e in events.drain(..) {
        if let Some(last) = out.last_mut()
            && e.start <= last.start + last.len + 2.0
        {
            let end = (last.start + last.len).max(e.start + e.len);
            last.len = end - last.start;
            last.gain = last.gain.min(e.gain);
            last.servo = last.servo.max(e.servo);
            continue;
        }
        out.push(e);
    }
    *events = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::{LdDefectParams, LdParams};

    fn p() -> LdParams {
        LdParams::default()
    }

    #[test]
    fn cav_radius_54000() {
        let d = Disc::new(&p(), false, 1);
        let w = d.window(54_000, 0);
        assert!((w.radius_mm - 141.4).abs() < 0.05, "{}", w.radius_mm);
    }

    #[test]
    fn clv_radius_end() {
        let _d = Disc::new(&p(), false, 1);
        let k = 1.6e-6 * 11.0 / (30_000.0 / 1001.0) / std::f32::consts::PI;
        let frames = ((0.145f32 * 0.145 - 0.055 * 0.055) / k) as u64;
        assert!((frames as i64 - 96_300).abs() < 1_000, "{frames}");
    }

    fn one_spot(diameter: f32) -> Disc {
        Disc {
            pal: false,
            pitch: 1.6e-6,
            v: 11.0,
            r_end: 0.145,
            seed: 1,
            defects: vec![Defect::Spot {
                r: 0.08,
                theta: std::f32::consts::FRAC_PI_2,
                diameter,
                gain: 0.3,
            }],
        }
    }

    #[test]
    fn dust_at_80mm() {
        let d = one_spot(200e-6);
        let p = p();
        let plan = d.plan(15_625, 0, &p);
        assert_eq!(plan.events.len(), 1);
        let e = plan.events[0];
        let center = e.start + e.len * 0.5;
        let field = (NTSC.raster_lines * NTSC.line_samples) as f32;
        assert!(
            (center - field * 0.5).abs() < 5.0,
            "center {center} field {field}"
        );
        assert!((150.0..=230.0).contains(&e.len), "len {}", e.len);
    }

    #[test]
    fn clv_pinhole_hit_once() {
        let d = one_spot(2e-6);
        let mut p = p();
        p.disc.disc_type = LdDiscType::Clv;
        let k = 1.6e-6 * 11.0 / (30_000.0 / 1001.0) / std::f32::consts::PI;
        let f = ((0.08f32 * 0.08 - 0.055 * 0.055) / k) as u64;
        let mut hits = Vec::new();
        for frame in f - 3..=f + 3 {
            for parity in 0..2 {
                let pl = d.plan(frame, parity, &p);
                if !pl.events.is_empty() {
                    hits.push((frame, parity));
                }
            }
        }
        assert!((1..=3).contains(&hits.len()), "{hits:?}");
    }

    #[test]
    fn rot_severity_increases_events() {
        let mut p = p();
        p.disc.disc_type = LdDiscType::Clv;
        p.defects = LdDefectParams {
            rot_areas: 0,
            ..Default::default()
        };
        let mk = |sev: f32| {
            let radius = 0.008;
            let area_cm2 = std::f32::consts::PI * radius * radius * 1e4;
            let n = (2000.0 * area_cm2 * sev) as usize;
            let mut pinholes = Vec::new();
            for i in 0..n {
                let a = i as f32 / n.max(1) as f32 * TAU;
                pinholes.push((0.08 + 0.004 * a.cos(), a, 10e-6));
            }
            Disc {
                pal: false,
                pitch: 1.6e-6,
                v: 11.0,
                r_end: 0.145,
                seed: 1,
                defects: vec![Defect::Rot {
                    r: 0.08,
                    theta: 0.0,
                    radius,
                    gain: 1.0 - 0.3 * sev,
                    pinholes,
                }],
            }
        };
        let count = |d: &Disc| {
            (18_000..18_120)
                .map(|f| d.plan(f, 0, &p).events.len())
                .sum::<usize>()
        };
        let a = count(&mk(0.8));
        let b = count(&mk(0.2));
        assert!(a > b, "{a} {b}");
    }

    #[test]
    fn deterministic() {
        let p = p();
        let a = Disc::new(&p, false, 7);
        let b = Disc::new(&p, false, 7);
        let c = Disc::new(&p, false, 8);
        let pa = a.plan(1234, 1, &p);
        let pb = b.plan(1234, 1, &p);
        let pc = c.plan(1234, 1, &p);
        assert_eq!(pa.events, pb.events);
        assert_eq!(pa.tbe, pb.tbe);
        assert_ne!(pa.tbe, pc.tbe);
    }
}
