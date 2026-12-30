//! 再生機 → 受像機の AV ケーブル (コンポジット / S 映像 / コンポーネント) で乗るノイズ。
//!
//! ベースバンドの信号に加算する。チューナを通る RF 接続 (`rarvs-fx` の `rf`) と違い、AGC や包絡線検波は関わらない。
//! ケーブルの芯線ごとに計算するので、接続の種類で見え方が変わる:
//! - 白色雑音: シールドの弱い線が拾う広帯域の雑音。芯線ごとに独立
//! - ハム: 機器どうしのグラウンドの電位差 (グラウンドループ)。グラウンドは共通なので全部の芯線に同じ波形が乗る。
//!   電源周波数とフィールド周波数の差で、明暗の帯が上下に流れる。S 映像の C は受像機の入口で直流付近を通さないので乗らない
//! - 妨害波: 無線機やスイッチング電源からの正弦波。周波数がわずかに揺らぐ。芯線ごとに拾う量と位相が違う。
//!   コンポジットでは副搬送波の近くに来ると色にも化ける
//! - パルス: モーターやスイッチの火花。短い減衰振動が、すべての芯線の同じ時刻に入る
//!
//! 同期・バーストにも乗るので、量が多いと水平同期や色の同期も乱れる。

use crate::field::Field;
use crate::params::CableParams;
use rarvs_core::rng::Rng;
use rayon::prelude::*;
use std::f64::consts::TAU;

/// 雑音の乱数系列 (芯線の番号を足す)
const STREAM_CABLE: u64 = 0x4341_4200;
/// パルスの乱数系列
const STREAM_IMPULSE: u64 = STREAM_CABLE + 16;
/// 妨害波の周波数の揺らぎ: 位相の振れ [rad] と周期 [秒]
const WOBBLE_RAD: f64 = 40.0;
const WOBBLE_S: f64 = 4.4;

/// 芯線
#[derive(Clone, Copy)]
struct Wire {
    /// 乱数系列の番号
    id: u64,
    /// 妨害波を拾う量と位相 [周期]
    pickup: f32,
    phase: f64,
    /// ハムが受像機まで届くか
    hum: bool,
}

/// コンポジット、S 映像の Y、コンポーネントの Y
const MAIN: Wire = Wire { id: 0, pickup: 1.0, phase: 0.0, hum: true };
const SVIDEO_C: Wire = Wire { id: 1, pickup: 0.8, phase: 0.2, hum: false };
const PB: Wire = Wire { id: 1, pickup: 0.8, phase: 0.2, hum: true };
const PR: Wire = Wire { id: 2, pickup: 0.65, phase: 0.45, hum: true };

/// パルス 1 発
struct Impulse {
    /// フィールドの先頭からの位置 [サンプル]
    at: usize,
    amp: f32,
    /// 減衰振動の角周波数 [rad/サンプル] と 1 サンプルあたりの減衰
    w: f32,
    decay: f32,
}

/// 受像機の入力端子に届く信号 (`field` の接続の種類のまま) に、ケーブルのノイズを加える
pub fn process(field: &mut Field, p: &CableParams, seed: u64) {
    if !p.enabled {
        return;
    }
    let s = field.std;
    let (ls, fs) = (s.line_samples, s.fs as f64);
    let lines = s.stream_lines(field.parity).min(field.lines());
    // 通算の時刻なので、位相はフィールド・ラインをまたいで続く
    let t0 = field.stream_line(0) as f64 * ls as f64 / fs;
    let index = field.index;
    let impulses = impulses(p, seed, index, lines * ls, s.fs, s.field_rate);

    let run = |data: &mut [f32], wire: Wire| {
        let data = &mut data[..lines * ls];
        data.par_chunks_mut(ls).enumerate().for_each(|(l, line)| {
            let t = t0 + (l * ls) as f64 / fs;
            if p.hum_ire > 0.0 && wire.hum {
                // 1 ラインの間の変化は小さいので直線でつなぐ
                let (a, b) = (p.hum_ire * hum(p.mains_hz, t), p.hum_ire * hum(p.mains_hz, t + ls as f64 / fs));
                let step = (b - a) / ls as f32;
                line.iter_mut().enumerate().for_each(|(n, x)| *x += a + step * n as f32);
            }
            if p.interference_ire > 0.0 {
                let amp = p.interference_ire * wire.pickup;
                let wobble = WOBBLE_RAD * (TAU * t / WOBBLE_S).sin();
                let phase = (TAU * (p.interference_mhz as f64 * 1e6 * t + wire.phase) + wobble).rem_euclid(TAU);
                // 揺らぎの傾きも入れて、ラインの境目で位相がつながるようにする
                let w = TAU * p.interference_mhz as f64 * 1e6 / fs
                    + WOBBLE_RAD * TAU / WOBBLE_S * (TAU * t / WOBBLE_S).cos() / fs;
                line.iter_mut().enumerate().for_each(|(n, x)| *x += amp * (phase + w * n as f64).sin() as f32);
            }
            if p.noise_ire > 0.0 {
                let mut rng = Rng::derive(seed, index, l as u64, STREAM_CABLE + wire.id);
                line.iter_mut().for_each(|x| *x += p.noise_ire * rng.normal());
            }
        });
        for i in &impulses {
            let mut amp = i.amp * wire.pickup;
            for (n, x) in data[i.at..].iter_mut().enumerate() {
                if amp.abs() < 0.2 {
                    break;
                }
                *x += amp * (i.w * n as f32).cos();
                amp *= i.decay;
            }
        }
    };
    run(&mut field.data, MAIN);
    if field.component {
        run(&mut field.chroma, PB);
        run(&mut field.chroma_r, PR);
    } else if field.separate {
        run(&mut field.chroma, SVIDEO_C);
    }
}

/// ハムの波形 (基本波の振幅 1)。電源の整流で高調波が混じり、正弦波から崩れる
fn hum(hz: f32, t: f64) -> f32 {
    let x = (TAU * (hz as f64 * t).fract()) as f32;
    x.sin() + 0.25 * (2.0 * x + 0.5).sin() + 0.12 * (3.0 * x).sin()
}

/// このフィールドに入るパルス (時刻はポアソン過程)
fn impulses(p: &CableParams, seed: u64, index: u64, len: usize, fs: f32, field_rate: f32) -> Vec<Impulse> {
    let mut out = Vec::new();
    if p.impulse_ire <= 0.0 || p.impulse_rate <= 0.0 {
        return out;
    }
    let mut rng = Rng::derive(seed, index, 0, STREAM_IMPULSE);
    let mean = len as f32 * field_rate / p.impulse_rate;
    let mut at = rng.exponential(mean);
    while (at as usize) < len {
        let sign = if rng.uniform() < 0.5 { -1.0 } else { 1.0 };
        let amp = sign * p.impulse_ire * (0.4 + 0.6 * rng.uniform());
        let hz = 0.3e6 + 1.7e6 * rng.uniform();
        let tau = (0.3e-6 + 1.7e-6 * rng.uniform()) * fs;
        out.push(Impulse { at: at as usize, amp, w: std::f32::consts::TAU * hz / fs, decay: (-1.0 / tau).exp() });
        at += rng.exponential(mean).max(1.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::{NTSC, PAL};

    fn quiet() -> CableParams {
        CableParams { enabled: true, noise_ire: 0.0, hum_ire: 0.0, interference_ire: 0.0, impulse_ire: 0.0, ..Default::default() }
    }

    fn field(connection: u8, index: u64) -> Field {
        let mut f = Field::new(&NTSC);
        f.set_index(index);
        match connection {
            0 => {}
            1 => f.set_separate(true),
            _ => f.set_component(),
        }
        f
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn noise_is_independent_per_wire_and_repeatable() {
        let p = CableParams { noise_ire: 3.0, ..quiet() };
        let make = || {
            let mut f = field(2, 4);
            process(&mut f, &p, 9);
            f
        };
        let (a, b) = (make(), make());
        assert_eq!((&a.data, &a.chroma, &a.chroma_r), (&b.data, &b.chroma, &b.chroma_r));
        for v in [&a.data, &a.chroma, &a.chroma_r] {
            assert!((rms(v) - 3.0).abs() < 0.1, "{}", rms(v));
        }
        let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(a, b)| a * b).sum::<f32>() / x.len() as f32 / 9.0;
        assert!(dot(&a.data, &a.chroma).abs() < 0.02 && dot(&a.chroma, &a.chroma_r).abs() < 0.02);
    }

    /// ハムはグラウンド共通で同じ波形。S 映像の C には乗らない
    #[test]
    fn hum_is_common_to_the_wires_except_svideo_chroma() {
        let p = CableParams { hum_ire: 5.0, ..quiet() };
        let mut c = field(2, 0);
        process(&mut c, &p, 1);
        assert_eq!(c.data, c.chroma);
        assert_eq!(c.data, c.chroma_r);
        let mut s = field(1, 0);
        process(&mut s, &p, 1);
        assert!(rms(&s.data) > 3.0 && s.chroma.iter().all(|&x| x == 0.0));
    }

    /// ハムと妨害波は、ラインとフィールドの境目で途切れない
    #[test]
    fn phase_continues_across_lines_and_fields() {
        for std in [&NTSC, &PAL] {
            let p = CableParams { hum_ire: 5.0, interference_ire: 5.0, interference_mhz: 0.1, ..quiet() };
            let mut all = Vec::new();
            for index in 200..203 {
                let mut f = Field::new(std);
                f.set_index(index);
                process(&mut f, &p, 1);
                all.extend_from_slice(&f.data[..std.stream_lines(f.parity) * std.line_samples]);
            }
            let step = all.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max);
            assert!(step < 0.3, "{step}");
        }
    }

    #[test]
    fn impulse_count_follows_the_rate() {
        let p = CableParams { impulse_ire: 40.0, impulse_rate: 120.0, ..quiet() };
        let len = NTSC.raster_lines * NTSC.line_samples;
        let n: usize = (0..600).map(|i| impulses(&p, 3, i, len, NTSC.fs, NTSC.field_rate).len()).sum();
        assert!((1000..1400).contains(&n), "{n}");
    }
}
