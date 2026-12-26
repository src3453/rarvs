//! 針の接触力学。
//!
//! 針 (質量 `m`) は、アームのばねの力 `F` でディスクに押さえられ、塩化ビニルの弾性 `k` で支えられる。
//! ```text
//! m z'' = max(0, k p + c p') - F      p = 面の高さ + 挟まったゴミの厚さ - z  (めり込み)
//! ```
//! `p < 0` の間は針が宙に浮いていて、浮きが電極と溝の間隔に加わる。静電容量の読み取りは間隔に
//! 指数関数的に弱いので、サブミクロンの浮きでも搬送波が消える。レコード針のモデル (質量・
//! コンプライアンス・針圧) を縦方向だけに使ったもの。
//!
//! 出典: 針圧 65 mg は RCA Engineer 26-9 (1981)。弾性による沈み 250 nm は D. L. Ross "Coatings for VideoDisc"
//! (RCA Review 39-1 (1978) pp. 136–161)。ゴミを踏んだときの跳ね・挟まり・溝飛びの係数は、同じ記事の
//! 「2–5 µm の粒は 1 µm 以下より針を浮かせやすく、20–30 µm の粒は溝飛びを起こす」という実験結果に合わせた仮定。

use crate::format::line_time;
use crate::groove::{Disc, Hit, WAVES};
use crate::params::CedStylusParams;
use rarvs_core::rng::Rng;
use rarvs_core::timing::Standard;
use std::f64::consts::TAU;

/// 可動部の実効質量 [kg] (仮定)。針圧との比で、5 G の上下動まで溝に付いていける。
pub const MASS_KG: f64 = 13e-6;
/// 針先と塩化ビニルの接触のばね定数 [N/m] (65 mg で 250 nm 沈む)。
pub const CONTACT_K: f64 = 65e-6 * 9.80665 / 250e-9;
/// 接触の減衰比。
const CONTACT_ZETA: f64 = 0.4;
/// 針先の接地面の長さ [m]。
const SHOE_M: f64 = 5e-6;
/// 1 ラインあたりの計算回数。
pub const STEPS: usize = 56;

const STREAM_HIT: u64 = 0x4345_4404;

/// 粒が針の下を通る間だけ間隔が開く区間。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    /// バッファの先頭からの位置 [ライン]
    pub start: f64,
    pub end: f64,
    pub gap_m: f32,
}

/// 溝飛び。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skip {
    pub line: usize,
    /// 進む溝の数 (負なら戻る)
    pub grooves: i32,
}

/// 1 フィールドぶんの針の動き。
#[derive(Clone, Debug, Default)]
pub struct Motion {
    /// 溝の面からの浮き [m]。1 ラインに [`STEPS`] 点
    pub lift: Vec<f32>,
    pub covers: Vec<Cover>,
    pub skip: Option<Skip>,
}

impl Motion {
    pub fn peak_lift(&self) -> f32 {
        self.lift.iter().copied().fold(0.0, f32::max)
    }
}

#[derive(Clone, Copy, Debug)]
struct State {
    z: f64,
    vz: f64,
    prev_pen: f64,
    shim: f64,
    /// 挟まったゴミが外れるまでの距離 [m]
    shim_left: f64,
}

pub struct Stylus {
    state: Option<State>,
    hits: Vec<Hit>,
}

/// 1 フィールドぶんの条件。
pub struct Pass {
    /// バッファの先頭の、番組の先頭からの回転数
    pub rev: f64,
    /// 1 ラインで進む回転数
    pub rev_per_line: f64,
    /// 溝との相対速度 [m/s]
    pub velocity: f64,
    /// 状態を次のフィールドへ渡すライン
    pub handover: usize,
    pub lines: usize,
    pub waviness_m: f64,
    /// 再生したフィールドの通し番号 (同じゴミを踏み直したときに結果を変える)
    pub visit: u64,
}

impl Stylus {
    pub fn new() -> Self {
        Self { state: None, hits: Vec::new() }
    }

    pub fn reset(&mut self) {
        self.state = None;
    }

    pub fn run(&mut self, s: &Standard, disc: &Disc, p: &CedStylusParams, pass: &Pass, seed: u64, out: &mut Motion) {
        let dt = line_time(s) / STEPS as f64;
        let force = p.tracking_force_mg.max(1.0) as f64 * 9.80665e-6;
        let damping = 2.0 * CONTACT_ZETA * (CONTACT_K * MASS_KG).sqrt();
        out.lift.clear();
        out.lift.resize(pass.lines * STEPS, 0.0);
        out.covers.clear();
        out.skip = None;
        let mut hits = std::mem::take(&mut self.hits);
        disc.hits(pass.rev, pass.rev + pass.lines as f64 * pass.rev_per_line, &mut hits);
        let mut next = hits.iter().peekable();

        // うねり: 24 個の回転子を 1 点ごとに回す
        let step_rev = pass.rev_per_line / STEPS as f64;
        let wavy = pass.waviness_m > 0.0;
        let (mut re, mut im) = ([0f64; WAVES], [0f64; WAVES]);
        let (mut dr, mut di) = ([0f64; WAVES], [0f64; WAVES]);
        for (i, &(n, a, ph, drift)) in disc.waves.iter().enumerate() {
            let (sin, cos) = (TAU * (n * pass.rev.fract() + ph + drift * pass.rev)).sin_cos();
            (re[i], im[i]) = (a * cos * pass.waviness_m, a * sin * pass.waviness_m);
            (di[i], dr[i]) = (TAU * (n + drift) * step_rev).sin_cos();
        }
        let mut surface = || {
            if !wavy {
                return 0.0;
            }
            let mut h = 0.0;
            for i in 0..WAVES {
                let (a, b) = (re[i], im[i]);
                h += b;
                re[i] = a * dr[i] - b * di[i];
                im[i] = a * di[i] + b * dr[i];
            }
            h
        };

        let rest = force / CONTACT_K;
        let mut w = surface();
        let mut st = self.state.unwrap_or(State { z: w - rest, vz: 0.0, prev_pen: rest, shim: 0.0, shim_left: 0.0 });
        // 面の高さは続いているので、めり込みの続きから始める
        st.z = w + st.shim - st.prev_pen;
        for i in 0..out.lift.len() {
            if i == pass.handover * STEPS {
                self.state = Some(st);
            }
            let rev = pass.rev + i as f64 * step_rev;
            while let Some(h) = next.next_if(|h| h.rev < rev + step_rev) {
                let line = (h.rev - pass.rev) / pass.rev_per_line;
                strike(h, line, line_time(s), pass, p, seed, &mut st, out);
            }
            let pen = w + st.shim - st.z;
            let contact = (CONTACT_K * pen + damping * (pen - st.prev_pen) / dt).max(0.0);
            let contact = if pen > 0.0 { contact } else { 0.0 };
            st.prev_pen = pen;
            out.lift[i] = (st.shim + (-pen).max(0.0)) as f32;
            st.vz += (contact - force) / MASS_KG * dt;
            st.z += st.vz * dt;
            w = surface();
            if st.shim > 0.0 {
                st.shim_left -= pass.velocity * dt;
                if st.shim_left <= 0.0 {
                    // 挟まっていたものが抜け、針はその高さから落ちる
                    st.prev_pen -= st.shim;
                    st.shim = 0.0;
                }
            }
        }
        self.hits = hits;
    }
}

impl Default for Stylus {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(clippy::too_many_arguments)]
fn strike(
    h: &Hit,
    line: f64,
    line_s: f64,
    pass: &Pass,
    p: &CedStylusParams,
    seed: u64,
    st: &mut State,
    out: &mut Motion,
) {
    let mut rng = Rng::derive(seed, h.id, pass.visit, STREAM_HIT);
    let d = h.size_um as f64;
    let lines = (SHOE_M + d * 1e-6) / pass.velocity / line_s;
    out.covers.push(Cover { start: line - 0.5 * lines, end: line + 0.5 * lines, gap_m: (0.4e-6 * d) as f32 });
    if h.loose {
        // 2–5 µm の粒は砕けずに針の下へ入りやすい
        let x = (d / 3.2).ln() / 0.4;
        if (rng.uniform() as f64) < 0.5 * (-0.5 * x * x).exp() {
            st.shim = d * 1e-6 * (0.03 + 0.22 * rng.uniform() as f64);
            st.shim_left = rng.exponential(8e-3) as f64;
        }
    }
    if d > 8.0 {
        st.vz += 0.0009 * d;
    }
    let light = 65.0 / p.tracking_force_mg.max(1.0);
    if (rng.uniform() as f64) < ((d - 15.0) / 25.0).clamp(0.0, 1.0) * light as f64 && out.skip.is_none() {
        let n = if rng.uniform() < 0.7 { 1 } else { 2 };
        let grooves = if rng.uniform() < 0.5 { -n } else { n };
        out.skip = Some(Skip { line: line.max(0.0) as usize, grooves });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::CedParams;
    use rarvs_core::timing::NTSC;

    fn pass(waviness_m: f64) -> Pass {
        Pass { rev: 100.0, rev_per_line: 1.0 / 2100.0, velocity: 5.0, handover: 262, lines: 263, waviness_m, visit: 0 }
    }

    fn disc(hits: Vec<Hit>) -> Disc {
        let mut p = CedParams::default();
        p.defects.dust = 0;
        Disc::new(&NTSC, &p, 1).with_dust(hits)
    }

    fn run(d: &Disc, p: &CedStylusParams, waviness_m: f64) -> Motion {
        let (mut m, mut st) = (Motion::default(), Stylus::new());
        for _ in 0..3 {
            st.run(&NTSC, d, p, &pass(waviness_m), 1, &mut m);
        }
        m
    }

    #[test]
    fn rests_on_a_smooth_disc() {
        let m = run(&disc(vec![]), &CedStylusParams::default(), 0.0);
        assert_eq!(m.peak_lift(), 0.0);
        // 普通のうねりにも追従する
        let m = run(&disc(vec![]), &CedStylusParams::default(), 0.05e-6);
        assert_eq!(m.peak_lift(), 0.0);
    }

    #[test]
    fn light_tracking_force_loses_contact_on_a_rough_disc() {
        let share = |mg: f32| {
            let m = run(&disc(vec![]), &CedStylusParams { tracking_force_mg: mg, ..Default::default() }, 0.4e-6);
            m.lift.iter().filter(|x| **x > 20e-9).count() as f64 / m.lift.len() as f64
        };
        assert!(share(20.0) > 2.0 * share(65.0) && share(20.0) > 0.05, "{} {}", share(20.0), share(65.0));
    }

    /// 衝撃で跳ねた針は、v²/2a の高さまで上がり 2v/a 後に戻る (a = F/m)
    #[test]
    fn a_struck_stylus_follows_a_ballistic_arc() {
        let d = disc(vec![Hit { rev: 100.02, size_um: 14.0, loose: false, id: 7 }]);
        let (mut m, mut st) = (Motion::default(), Stylus::new());
        st.run(&NTSC, &d, &CedStylusParams::default(), &pass(0.0), 1, &mut m);
        let v = 0.0009 * 14.0;
        let height = v * v / (2.0 * 49.0);
        assert!((m.peak_lift() as f64 / height - 1.0).abs() < 0.2, "{} {height}", m.peak_lift());
        let up = m.lift.iter().filter(|x| **x > 0.0).count() as f64 * line_time(&NTSC) / STEPS as f64;
        // 着地後に小さく弾むぶん長い
        assert!(up > 1.7 * v / 49.0 && up < 4.0 * v / 49.0, "{up}");
        assert_eq!(m.covers.len(), 1);
    }
}
