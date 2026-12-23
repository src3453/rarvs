//! 最初から棚にあるテープの中身。
//!
//! 映像も音もトラック番号 (時刻) だけの関数にしてある。早送りやスチルでは 1 走査の中で何本ものトラックを
//! 読むので、好きなトラックの好きな行だけを描けるようにするため。

use rarvs_core::font::{GLYPH_H, GLYPH_W, glyph};
use std::f32::consts::{PI, TAU};

const W: usize = crate::media::WIDTH;
const H: usize = crate::media::HEIGHT;

type Rgb = [f32; 3];
/// 1 フィールドの絵。行の番号と、その行の画素 (RGB) を受け取る
pub type Painter<'a> = Box<dyn Fn(usize, &mut [u8]) + Send + Sync + 'a>;

pub trait Program: Send + Sync {
    fn seconds(&self) -> f64;
    fn painter(&self, track: i64) -> Painter<'_>;
    /// 時刻 `t` [秒] の音声 (左右、-1..1)
    fn sample(&self, t: f64) -> [f32; 2];
}

pub fn by_name(name: &str) -> Option<Box<dyn Program>> {
    Some(match name {
        "bars" => Box::new(Bars),
        "fireworks" => Box::new(Fireworks),
        "highway" => Box::new(Highway),
        "sunset" => Box::new(Sunset),
        "cg" => Box::new(ComputerGraphics),
        "weather" => Box::new(Weather),
        "aquarium" => Box::new(Aquarium),
        _ => return None,
    })
}

// ---- 道具 ----

fn seconds(track: i64) -> f32 {
    (track as f64 / crate::media::FIELD_RATE) as f32
}

fn hash(n: i64, salt: u32) -> f32 {
    let mut x = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (salt as u64).wrapping_mul(0xD1B5_4A32_D192_ED03);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

fn hash2(x: i32, y: i32, salt: u32) -> f32 {
    hash(x as i64 * 7919 + y as i64 * 104_729, salt)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn noise(x: f32, y: f32, salt: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (smooth(0.0, 1.0, x - ix), smooth(0.0, 1.0, y - iy));
    let g = |dx: i32, dy: i32| hash2(ix as i32 + dx, iy as i32 + dy, salt);
    let a = g(0, 0) + (g(1, 0) - g(0, 0)) * fx;
    let b = g(0, 1) + (g(1, 1) - g(0, 1)) * fx;
    a + (b - a) * fy
}

fn fbm(mut x: f32, mut y: f32, octaves: u32, salt: u32) -> f32 {
    let (mut sum, mut amp) = (0.0, 0.5);
    for i in 0..octaves {
        sum += amp * noise(x, y, salt + i);
        (x, y, amp) = (x * 2.03 + 17.1, y * 2.01 + 5.3, amp * 0.5);
    }
    sum
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn add(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + b[i] * k)
}

fn put(px: &mut [u8], c: Rgb) {
    for (p, v) in px.iter_mut().zip(c) {
        *p = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    }
}

/// 画面の座標: 中央が 0、上下が ±1、左右が ±4/3
fn py(line: usize) -> f32 {
    1.0 - 2.0 * (line as f32 + 0.5) / H as f32
}

fn px(x: usize) -> f32 {
    (2.0 * (x as f32 + 0.5) / W as f32 - 1.0) * 4.0 / 3.0
}

fn shade(out: &mut [u8], f: impl Fn(f32) -> Rgb) {
    for (x, p) in out.chunks_exact_mut(3).enumerate() {
        put(p, f(px(x)));
    }
}

/// 5×7 ドットの文字。`x` `y` は左上の画素、`dot` は 1 ドットの (幅, 高さ)
struct Text {
    x: i32,
    y: i32,
    dot: (i32, i32),
    color: Rgb,
    text: String,
}

impl Text {
    fn new(x: i32, y: i32, dot: (i32, i32), color: Rgb, text: impl Into<String>) -> Self {
        Self { x, y, dot, color, text: text.into() }
    }

    fn centered(y: i32, dot: (i32, i32), color: Rgb, text: impl Into<String>) -> Self {
        let text = text.into();
        let w = text.chars().count() as i32 * (GLYPH_W as i32 + 1) * dot.0 - dot.0;
        Self { x: (W as i32 - w) / 2, y, dot, color, text }
    }

    fn row(&self, line: usize, out: &mut [u8]) {
        let r = (line as i32 - self.y).div_euclid(self.dot.1);
        if !(0..GLYPH_H as i32).contains(&r) {
            return;
        }
        for (i, c) in self.text.chars().enumerate() {
            let bits = glyph(c)[r as usize];
            for b in 0..GLYPH_W {
                if bits >> (GLYPH_W - 1 - b) & 1 == 1 {
                    let x = self.x + ((i * (GLYPH_W + 1) + b) as i32) * self.dot.0;
                    for x in x.max(0)..(x + self.dot.0).min(W as i32) {
                        put(&mut out[x as usize * 3..][..3], self.color);
                    }
                }
            }
        }
    }
}

fn captions(texts: &[Text], line: usize, out: &mut [u8]) {
    texts.iter().for_each(|t| t.row(line, out));
}

fn sine(hz: f64, t: f64) -> f32 {
    ((hz * t).fract() as f32 * TAU).sin()
}

fn midi(n: f32) -> f64 {
    440.0 * 2f64.powf((n as f64 - 69.0) / 12.0)
}

/// 時刻で決まる雑音。サンプルごとに独立
fn hiss(t: f64, salt: u32) -> f32 {
    2.0 * hash((t * 48_000.0).round() as i64, salt) - 1.0
}

/// 高域の丸い雑音 (`hz` ごとの値を滑らかにつなぐ)
fn rumble(t: f64, hz: f64, salt: u32) -> f32 {
    let x = t * hz;
    let (i, f) = (x.floor() as i64, smooth(0.0, 1.0, x.fract() as f32));
    2.0 * (hash(i, salt) * (1.0 - f) + hash(i + 1, salt) * f) - 1.0
}

/// 和音を `bar` 秒ごとに切り替える、柔らかい持続音
fn pad(t: f64, bar: f64, chords: &[&[f32]]) -> [f32; 2] {
    let n = (t / bar).floor();
    let into = (t - n * bar) as f32;
    let mut out = [0.0; 2];
    // 前の和音の余韻を重ねる
    for (k, gain) in [(n, smooth(0.0, 0.5, into)), (n - 1.0, 1.0 - smooth(0.0, 0.9, into))] {
        if k < 0.0 || gain <= 0.0 {
            continue;
        }
        let chord = chords[k as usize % chords.len()];
        for (i, note) in chord.iter().enumerate() {
            let f = midi(*note);
            let l = sine(f * 0.9985, t) + 0.35 * sine(f * 2.001, t) + 0.12 * sine(f * 3.0, t);
            let r = sine(f * 1.0015, t) + 0.35 * sine(f * 1.999, t) + 0.12 * sine(f * 3.004, t);
            let trem = 1.0 + 0.15 * sine(0.23 + 0.07 * i as f64, t);
            out[0] += gain * trem * l / chord.len() as f32;
            out[1] += gain * trem * r / chord.len() as f32;
        }
    }
    out
}

/// 一定間隔の音符の列。`note(番号)` の音を、直前の数個まで余韻ごと鳴らす
fn pluck(t: f64, step: f64, decay: f32, fm: f32, note: impl Fn(i64) -> Option<f32>) -> f32 {
    let n = (t / step).floor() as i64;
    let mut out = 0.0;
    for k in (n - 3).max(0)..=n {
        let Some(m) = note(k) else { continue };
        let dt = t - k as f64 * step;
        let env = (-dt as f32 / decay).exp() * smooth(0.0, 0.004, dt as f32);
        let f = midi(m);
        out += env * ((f * dt).fract() as f32 * TAU + fm * env * sine(f * 3.5, dt)).sin();
    }
    out
}

/// 光る点をぼかして足す
#[derive(Clone, Copy)]
struct Spark {
    x: f32,
    y: f32,
    r: f32,
    color: Rgb,
}

fn sparks(list: &[Spark], line: usize, sum: &mut [Rgb]) {
    let y = line as f32 + 0.5;
    for s in list {
        let dy = (y - s.y) / s.r;
        if dy.abs() > 3.0 {
            continue;
        }
        let ey = (-dy * dy).exp();
        let lo = ((s.x - 3.0 * s.r).max(0.0)) as usize;
        let hi = ((s.x + 3.0 * s.r).clamp(0.0, W as f32)) as usize;
        for (x, o) in sum.iter_mut().enumerate().take(hi).skip(lo) {
            let dx = (x as f32 + 0.5 - s.x) / s.r;
            *o = add(*o, s.color, ey * (-dx * dx).exp());
        }
    }
}

// ---- 試験信号 ----

struct Bars;

impl Program for Bars {
    fn seconds(&self) -> f64 {
        300.0
    }

    fn painter(&self, track: i64) -> Painter<'_> {
        const TOP: [Rgb; 7] = [
            [0.75, 0.75, 0.75], [0.75, 0.75, 0.0], [0.0, 0.75, 0.75], [0.0, 0.75, 0.0],
            [0.75, 0.0, 0.75], [0.75, 0.0, 0.0], [0.0, 0.0, 0.75],
        ];
        let f = track / 2;
        let texts = [
            Text::centered(250, (4, 4), [0.05; 3], "RARVS / reVHS"),
            Text::centered(286, (2, 3), [0.05; 3], format!("ALIGNMENT TAPE  {:02}:{:02}:{:02}", f / 1800, f / 30 % 60, f % 30)),
        ];
        Box::new(move |line, out| {
            let v = line as f32 / H as f32;
            for (x, p) in out.chunks_exact_mut(3).enumerate() {
                let u = x as f32 / W as f32;
                let i = ((u * 7.0) as usize).min(6);
                let c = if v < 0.67 {
                    TOP[i]
                } else if v < 0.75 {
                    if i.is_multiple_of(2) { TOP[6 - i] } else { [0.02; 3] }
                } else {
                    match u * 7.0 {
                        u if u < 1.25 => [0.0, 0.13, 0.3],
                        u if u < 2.5 => [1.0; 3],
                        u if u < 3.75 => [0.2, 0.0, 0.42],
                        u if u < 5.0 => [0.02; 3],
                        u if u < 5.33 => [0.0; 3],
                        u if u < 5.67 => [0.02; 3],
                        u if u < 6.0 => [0.06; 3],
                        _ => [0.02; 3],
                    }
                };
                put(p, c);
            }
            if (244..312).contains(&line) {
                out[180 * 3..574 * 3].fill(191);
            }
            captions(&texts, line, out);
        })
    }

    fn sample(&self, t: f64) -> [f32; 2] {
        // 左だけ 4 秒ごとに途切れる (左右の見分け)
        let s = 0.12 * sine(1000.0, t);
        [if t % 4.0 < 0.25 { 0.0 } else { s }, s]
    }
}

// ---- 花火大会 (家庭用カメラで撮ったもの) ----

struct Fireworks;

impl Fireworks {
    const STEP: f32 = 1.35;
    const HORIZON: f32 = 350.0;

    /// `k` 発目の (開く時刻, 横, 高さ, 大きさ, 色)
    fn shell(k: i64) -> (f32, f32, f32, f32, Rgb) {
        const COLORS: [Rgb; 6] =
            [[1.0, 0.45, 0.2], [1.0, 0.8, 0.35], [0.35, 0.9, 0.5], [0.45, 0.6, 1.0], [1.0, 0.35, 0.6], [0.95, 0.9, 0.8]];
        let at = k as f32 * Self::STEP + hash(k, 1) * 0.9 + 1.6;
        let size = 70.0 + 95.0 * hash(k, 4) * hash(k, 5);
        (at, 130.0 + 500.0 * hash(k, 2), 80.0 + 130.0 * hash(k, 3), size, COLORS[(hash(k, 6) * 6.0) as usize % 6])
    }
}

impl Program for Fireworks {
    fn seconds(&self) -> f64 {
        260.0
    }

    fn painter(&self, track: i64) -> Painter<'_> {
        let t = seconds(track);
        let mut list = Vec::new();
        let mut flash = [0.0; 3];
        let last = (t / Self::STEP) as i64;
        for k in (last - 5).max(0)..=last {
            let (at, x, y, size, color) = Self::shell(k);
            let age = t - at;
            if (-1.4..0.0).contains(&age) {
                // 昇っていく光
                let u = 1.0 + age / 1.4;
                let h = Self::HORIZON + (y - Self::HORIZON) * (1.0 - (1.0 - u) * (1.0 - u));
                for j in 0..6 {
                    let (dy, f) = (j as f32 * 6.0 * (1.0 - u), 1.0 - j as f32 / 6.0);
                    list.push(Spark { x: x + 2.0 * (u * 30.0).sin(), y: h + dy, r: 1.8, color: [0.5 * f, 0.35 * f, 0.2 * f] });
                }
            } else if (0.0..3.2).contains(&age) {
                let fade = (1.0 - age / 3.2).powf(1.4);
                flash = add(flash, color, 0.16 * (-age * 5.0).exp());
                list.push(Spark { x, y, r: 26.0, color: color.map(|c| 0.9 * c * (-age * 6.0).exp()) });
                for i in 0..90 {
                    let a = hash(k * 100 + i, 7) * TAU;
                    let e = (hash(k * 100 + i, 8) * 2.0 - 1.0).asin();
                    let speed = e.cos() * (0.9 + 0.1 * hash(k * 100 + i, 9));
                    let twinkle = if age > 1.6 { 0.3 + 0.9 * hash(k * 100 + i + track / 4 * 977, 10) } else { 1.0 };
                    for j in 0..5 {
                        let s = (age - j as f32 * 0.05).max(0.0);
                        let d = size * (1.0 - (-1.9 * s).exp());
                        let f = fade * twinkle * (1.0 - j as f32 / 5.5) * 0.8;
                        list.push(Spark {
                            x: x + d * speed * a.cos() * 1.18,
                            y: y + d * speed * a.sin() + 17.0 * s * s,
                            r: 1.7,
                            color: mix([1.0, 0.95, 0.85], color, smooth(0.0, 0.5, s)).map(|c| c * f),
                        });
                    }
                }
            }
        }
        // 手持ちの揺れ
        let (sx, sy) = (7.0 * (rumble(t as f64, 1.1, 11) + 0.4 * rumble(t as f64, 4.0, 12)), 5.0 * rumble(t as f64, 0.9, 13));
        for s in &mut list {
            (s.x, s.y) = (s.x + sx, s.y + sy);
        }
        let horizon = Self::HORIZON + sy;
        let clock = 42 + (t / 60.0) as i32;
        let texts = [
            Text::new(470, 396, (3, 3), [1.0, 0.62, 0.2], format!("PM  7:{clock:02}")),
            Text::new(470, 426, (3, 3), [1.0, 0.62, 0.2], "AUG.10.1991"),
        ];
        Box::new(move |line, out| {
            let y = line as f32;
            let mut sum = vec![[0.0; 3]; W];
            let water = y > horizon;
            if water {
                // 川面: 上下を返し、さざ波で行ごとにずらす
                let depth = y - horizon;
                let wave = 9.0 * (depth * 0.55 + t * 5.0).sin() * (depth / 40.0).min(1.0);
                let from = (horizon - depth * 1.9 + wave).max(0.0) as usize;
                sparks(&list, from, &mut sum);
                sum.iter_mut().for_each(|c| *c = c.map(|v| v * 0.42));
            } else {
                sparks(&list, line, &mut sum);
            }
            let sky = 0.035 + 0.05 * (y / horizon).min(1.0);
            for (x, (p, s)) in out.chunks_exact_mut(3).zip(&sum).enumerate() {
                let xf = x as f32 - sx;
                let mut c = add([sky * 0.55, sky * 0.6, sky * 1.1], flash, 1.0);
                // 対岸の明かり
                if (0.0..5.0).contains(&(horizon - y)) && hash((xf / 7.0).floor() as i64, 14) > 0.62 {
                    c = add(c, [0.5, 0.4, 0.22], 0.7);
                }
                let mut c = add(c, *s, 1.0);
                // 見物客の頭
                let head = 452.0 - 22.0 * noise(xf / 34.0, 0.0, 15) - 17.0 * (1.0 - ((xf / 41.0).fract() * 2.0 - 1.0).powi(2)).max(0.0).sqrt();
                if y > head {
                    c = add([0.012, 0.012, 0.018], flash, 0.15);
                }
                put(p, c.map(|v| 1.0 - (-1.35 * v).exp()));
            }
            captions(&texts, line, out);
        })
    }

    fn sample(&self, t: f64) -> [f32; 2] {
        let mut s = 0.022 * rumble(t, 900.0, 20) * (1.0 + 0.6 * rumble(t, 0.7, 21));
        // 虫の声
        s += 0.012 * sine(4300.0, t) * (sine(27.0, t) * 0.5 + 0.5) * smooth(0.0, 0.3, sine(0.9, t));
        let mut pan = 0.0;
        let last = (t as f32 / Self::STEP) as i64;
        for k in (last - 5).max(0)..=last {
            let (at, x, _, size, _) = Self::shell(k);
            // 音は 0.7 秒遅れて届く
            let dt = t - (at + 0.7) as f64;
            if !(0.0..3.0).contains(&dt) {
                continue;
            }
            let (d, g) = (dt as f32, size / 150.0);
            let boom = (TAU * (46.0 * d + 5.0 * (1.0 - (-9.0 * d).exp()))).sin() * (-4.2 * d).exp();
            let crack = hiss(t, 22) * (-26.0 * d).exp() * 0.6 + rumble(t, 700.0, 23) * (-5.0 * d).exp() * 0.5;
            let pops = if d > 1.0 && hash((t * 140.0) as i64, 24) > 0.88 { hiss(t, 25) * 0.16 * (3.0 - d) * 0.5 } else { 0.0 };
            s += g * (0.75 * boom + 0.45 * crack + pops);
            pan += (x / W as f32 - 0.5) * 0.3 * g * boom;
        }
        [(s - pan) * 0.8, (s + pan) * 0.8].map(|v| v.tanh())
    }
}

// ---- 夜の首都高 ----

struct Highway;

impl Program for Highway {
    fn seconds(&self) -> f64 {
        480.0
    }

    fn painter(&self, track: i64) -> Painter<'_> {
        let t = seconds(track);
        let travel = t * 26.0;
        // 道は緩やかに曲がる
        let curve = 0.55 * (t * 0.11).sin() + 0.3 * (t * 0.047 + 1.0).sin();
        let to_screen = move |x: f32, y: f32, z: f32| {
            let bend = curve * z * z * 0.00028;
            let (sx, sy) = ((x / z + bend) * 1.55, (y / z) * 1.55 + 0.04);
            ((sx * 0.75 + 1.0) * 0.5 * W as f32, (1.0 - sy) * 0.5 * H as f32)
        };
        let mut lights = Vec::new();
        // ナトリウム灯
        let first = (travel / 22.0).floor();
        for i in 1..14 {
            let z = (first + i as f32) * 22.0 - travel;
            for side in [-1.0, 1.0] {
                let (x, y) = to_screen(side * 7.0, 5.6, z.max(1.5));
                let r = (52.0 / z).clamp(1.2, 24.0);
                lights.push(Spark { x, y, r, color: [1.0, 0.56, 0.16] });
                lights.push(Spark { x, y, r: r * 3.4, color: [0.2, 0.09, 0.02] });
            }
        }
        // 前を行く車と、対向車
        for k in 0..5i64 {
            let z = 24.0 + 60.0 * (0.5 + 0.5 * (t * (0.05 + 0.02 * k as f32) + k as f32 * 2.1).sin());
            let lane = [-3.2, 0.0, 3.2][(k % 3) as usize];
            for d in [-0.75, 0.75] {
                let (x, y) = to_screen(lane + d, -0.75, z);
                lights.push(Spark { x, y, r: (24.0 / z).max(1.1), color: [1.0, 0.07, 0.04] });
            }
            let z = (k as f32 * 61.0 - t * 58.0 + 6000.0).rem_euclid(300.0) + 6.0;
            for d in [-0.75, 0.75] {
                let (x, y) = to_screen(-11.5 + d, -0.7, z);
                lights.push(Spark { x, y, r: (40.0 / z).max(1.0), color: [0.95, 0.95, 0.85] });
            }
        }
        let texts = [
            Text::centered(60, (3, 4), [0.95; 3].map(|c: f32| c * smooth(0.0, 1.0, t - 2.0) * (1.0 - smooth(7.0, 8.0, t))), "MIDNIGHT LOOP LINE"),
            Text::centered(100, (2, 2), [0.8; 3].map(|c: f32| c * smooth(0.0, 1.0, t - 3.0) * (1.0 - smooth(7.0, 8.0, t))), "a drive with no destination"),
        ];
        Box::new(move |line, out| {
            let y = py(line) - 0.04;
            let mut sum = vec![[0.0; 3]; W];
            sparks(&lights, line, &mut sum);
            for (xi, (p, s)) in out.chunks_exact_mut(3).zip(&sum).enumerate() {
                let x = px(xi);
                let mut c;
                if y < -0.012 {
                    let z = 1.35 * 1.55 / -y;
                    let rx = (x / 1.55 - curve * z * z * 0.00028) * z;
                    let glow = 0.5 + 0.5 * ((travel + z) / 22.0 * TAU).cos();
                    let near = (12.0 / z).min(1.0);
                    let asphalt = 0.05 + 0.02 * noise(rx * 3.0, (travel + z) * 1.2, 30);
                    c = [asphalt * 1.1, asphalt * 0.95, asphalt];
                    c = add(c, [0.32, 0.17, 0.05], glow * (0.25 + 0.4 * near) * (-rx * rx / 60.0).exp());
                    let dash = (travel + z).rem_euclid(9.0) < 4.5;
                    let edge = 0.10 + 0.004 * z;
                    if (dash && ((rx - 1.6).abs() < edge || (rx + 1.6).abs() < edge)) || (rx.abs() - 5.0).abs() < edge {
                        c = add(c, [0.5, 0.42, 0.3], (30.0 / z).min(1.0));
                    }
                    // 側壁
                    if rx.abs() > 5.8 {
                        c = add([0.05, 0.045, 0.05], [0.4, 0.2, 0.07], glow * 0.45);
                    }
                } else {
                    // ビルの影と窓
                    let u = x + curve * 1.8 + t * 0.004;
                    c = mix([0.13, 0.06, 0.10], [0.015, 0.015, 0.045], smooth(0.0, 0.8, y));
                    for (k, scale) in [(0u32, 9.0f32), (1, 5.0)] {
                        let cell = (u * scale).floor();
                        let h = 0.12 + (0.28 + 0.22 * k as f32) * hash(cell as i64, 31 + k);
                        if y < h {
                            c = [0.018, 0.018, 0.03];
                            let (wx, wy) = (((u * scale - cell) * 7.0).floor(), (y * 34.0).floor());
                            let (fx, fy) = ((u * scale * 7.0).rem_euclid(1.0), (y * 34.0).rem_euclid(1.0));
                            if hash2(cell as i32 * 8 + wx as i32, wy as i32, 33 + k) > 0.68 && (0.2..0.8).contains(&fx) && (0.25..0.75).contains(&fy) {
                                c = if hash2(wx as i32 + cell as i32, wy as i32, 35) > 0.4 { [0.62, 0.52, 0.3] } else { [0.35, 0.5, 0.6] };
                            }
                            // 屋上の赤い航空灯
                            if h - y < 0.012 && (0.44..0.56).contains(&(u * scale - cell)) && (t * 0.7 + cell).rem_euclid(2.0) < 1.0 {
                                c = [1.0, 0.1, 0.06];
                            }
                        }
                    }
                }
                put(p, add(c, *s, 1.0));
            }
            captions(&texts, line, out);
        })
    }

    fn sample(&self, t: f64) -> [f32; 2] {
        const CHORDS: [&[f32]; 4] = [&[57.0, 60.0, 64.0, 67.0], &[53.0, 57.0, 60.0, 64.0], &[55.0, 59.0, 62.0, 64.0], &[52.0, 55.0, 59.0, 62.0]];
        const ROOTS: [f32; 4] = [33.0, 29.0, 31.0, 28.0];
        let beat = 60.0 / 92.0;
        let bar = beat * 4.0;
        let p = pad(t, bar, &CHORDS);
        let duck = 0.55 + 0.45 * smooth(0.0, 0.32, (t % beat) as f32);
        let bass = pluck(t, beat / 2.0, 0.22, 1.2, |k| Some(ROOTS[(k / 8 % 4) as usize] + if k % 8 == 6 { 12.0 } else { 0.0 }));
        let arp = pluck(t, beat / 4.0, 0.16, 0.7, |k| {
            let c = CHORDS[(k / 16 % 4) as usize];
            (t > 20.0).then(|| c[[0, 2, 1, 3, 2, 1, 3, 0][(k % 8) as usize]] + 12.0)
        });
        let kick = {
            let d = (t % beat) as f32;
            (TAU * (48.0 * d + 6.0 * (1.0 - (-30.0 * d).exp()))).sin() * (-9.0 * d).exp()
        };
        let hat = hiss(t, 40) * (-55.0 * ((t + beat / 2.0) % beat) as f32).exp() * 0.10;
        let snare = hiss(t, 41) * (-14.0 * ((t + beat) % (2.0 * beat)) as f32).exp() * 0.16;
        let drums = if t > 10.0 { 0.42 * kick + hat + snare } else { 0.0 };
        let road = 0.03 * rumble(t, 260.0, 42);
        let mono = 0.26 * bass * duck + drums + road;
        [mono + 0.26 * p[0] * duck + 0.10 * arp, mono + 0.26 * p[1] * duck + 0.07 * arp].map(|v| (0.9 * v).tanh())
    }
}

// ---- 環境ビデオ「海」 ----

struct Sunset;

impl Program for Sunset {
    fn seconds(&self) -> f64 {
        600.0
    }

    fn painter(&self, track: i64) -> Painter<'_> {
        let t = seconds(track);
        let sun_y = 0.34 - 0.30 * (t / 600.0);
        let dusk = smooth(200.0, 600.0, t);
        let horizon = -0.08;
        let texts = [Text::centered(388, (3, 3), [1.0, 0.97, 0.9].map(|c| c * (1.0 - smooth(6.0, 8.0, t)) + 0.0001), "SEA  -  SUNSET")];
        Box::new(move |line, out| {
            let y = py(line);
            shade(out, |x| {
                if y > horizon {
                    let h = (y - horizon) / (1.0 - horizon);
                    let warm = mix([1.0, 0.55, 0.22], [0.75, 0.22, 0.25], dusk);
                    let mut c = mix(warm, [0.16, 0.17, 0.42], smooth(0.0, 0.85, h.sqrt()));
                    let n = fbm(x * 1.4 + t * 0.012, y * 6.0 + 3.0, 4, 50);
                    let cloud = smooth(0.46, 0.68, n) * smooth(0.02, 0.25, h);
                    let lit = (-((x - 0.15).powi(2) + (y - sun_y).powi(2)) * 1.8).exp();
                    c = mix(c, mix([0.34, 0.20, 0.32], [1.0, 0.62, 0.40], lit), cloud * 0.75);
                    let d = ((x - 0.15).powi(2) + (y - sun_y).powi(2)).sqrt();
                    c = add(c, [1.0, 0.62, 0.28], 0.55 * (-d * 4.5).exp());
                    mix(c, [1.0, 0.93, 0.72], (1.0 - smooth(0.115, 0.125, d)) * (1.0 - 0.5 * cloud))
                } else {
                    let depth = horizon - y;
                    let z = 0.35 / (depth + 0.02);
                    let w = fbm(x * z * 2.2, z * 5.0 + t * 0.9, 3, 54) - 0.44 + 0.10 * (z * 7.0 + t * 1.5 + x * 2.0).sin();
                    let base = mix(mix([0.62, 0.34, 0.26], [0.36, 0.14, 0.22], dusk), [0.03, 0.07, 0.15], smooth(0.0, 0.7, depth));
                    let path = (-((x - 0.15 + w * 0.35) / (0.10 + 0.42 * depth)).powi(2)).exp();
                    let glint = smooth(-0.02, 0.12, w) * path * (1.0 - 0.35 * dusk);
                    let mut c = add(base, [0.10, 0.09, 0.12], w * 1.4);
                    c = mix(c, [1.0, 0.74, 0.42], glint * 0.9);
                    // 寄せる波
                    let shore = -0.80 + 0.05 * (t * 0.42).sin() + 0.035 * noise(x * 2.4, t * 0.3, 57);
                    if y < shore {
                        let foam = 1.0 - smooth(0.0, 0.03, shore - y);
                        c = mix(mix([0.20, 0.13, 0.11], [0.36, 0.24, 0.18], fbm(x * 40.0, y * 60.0, 2, 58)), [0.95, 0.86, 0.80], foam);
                    }
                    c
                }
            });
            captions(&texts, line, out);
        })
    }

    fn sample(&self, t: f64) -> [f32; 2] {
        const CHORDS: [&[f32]; 4] = [&[50.0, 57.0, 62.0, 66.0], &[47.0, 54.0, 59.0, 62.0], &[43.0, 50.0, 59.0, 62.0], &[45.0, 52.0, 57.0, 61.0]];
        let p = pad(t, 9.0, &CHORDS);
        let swell = 0.5 + 0.5 * sine(0.42 / TAU as f64, t);
        let surf = |salt| (0.25 * hiss(t, salt) + 0.75 * rumble(t, 5200.0, salt + 1)) * (0.05 + 0.16 * swell * swell);
        let bell = pluck(t, 4.5, 1.6, 0.5, |k| (hash(k, 63) > 0.35).then(|| [74.0, 78.0, 81.0, 69.0, 76.0][(hash(k, 64) * 5.0) as usize % 5]));
        [surf(60) + 0.2 * p[0] + 0.07 * bell, surf(65) + 0.2 * p[1] + 0.05 * bell]
    }
}

// ---- コンピュータグラフィックス ----

struct ComputerGraphics;

type V3 = [f32; 3];
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: V3) -> V3 {
    let k = 1.0 / dot(a, a).sqrt();
    a.map(|v| v * k)
}

struct Scene {
    balls: [(V3, f32, Rgb); 4],
    t: f32,
}

impl Scene {
    fn hit(&self, o: V3, d: V3) -> Option<(f32, usize)> {
        let mut best: Option<(f32, usize)> = None;
        for (i, (c, r, _)) in self.balls.iter().enumerate() {
            let oc = [o[0] - c[0], o[1] - c[1], o[2] - c[2]];
            let b = dot(oc, d);
            let h = b * b - dot(oc, oc) + r * r;
            if h > 0.0 {
                let k = -b - h.sqrt();
                if k > 1e-3 && best.is_none_or(|(m, _)| k < m) {
                    best = Some((k, i));
                }
            }
        }
        best
    }

    fn trace(&self, mut o: V3, mut d: V3) -> Rgb {
        const LIGHT: V3 = [-0.48, 0.76, -0.44];
        let (mut sum, mut weight) = ([0.0; 3], [1.0; 3]);
        for _ in 0..4 {
            if let Some((k, i)) = self.hit(o, d) {
                let (c, r, color) = self.balls[i];
                let p = [0, 1, 2].map(|j| o[j] + d[j] * k);
                let n = [0, 1, 2].map(|j| (p[j] - c[j]) / r);
                let facing = dot(n, d);
                let spec = {
                    let l = 2.0 * dot(LIGHT, n);
                    let h = [0, 1, 2].map(|j| LIGHT[j] - n[j] * l);
                    dot(h, d).max(0.0).powi(60)
                };
                let diffuse = dot(n, LIGHT).max(0.0);
                sum = [0, 1, 2].map(|j| sum[j] + weight[j] * (color[j] * (0.05 + 0.25 * diffuse) + spec));
                weight = [0, 1, 2].map(|j| weight[j] * (0.35 + 0.45 * color[j]));
                d = [0, 1, 2].map(|j| d[j] - 2.0 * facing * n[j]);
                o = p;
                continue;
            }
            let c = if d[1] < -1e-3 {
                let k = -o[1] / d[1];
                let (x, z) = (o[0] + d[0] * k, o[2] + d[2] * k);
                let check = (x.floor() as i32 + (z + self.t * 0.9).floor() as i32) & 1 == 0;
                let shadow = if self.hit([x, 0.001, z], LIGHT).is_some() { 0.32 } else { 1.0 };
                let tile = if check { [0.92, 0.90, 0.95] } else { [0.62, 0.06, 0.30] };
                mix(tile.map(|v| v * shadow), [0.75, 0.52, 0.72], 1.0 - (-k * 0.035).exp())
            } else {
                let h = d[1].max(0.0);
                let sky = mix([0.98, 0.62, 0.62], [0.10, 0.12, 0.45], h.sqrt());
                add(sky, [1.0; 3], 0.0f32.max(dot(d, LIGHT)).powi(200))
            };
            return [0, 1, 2].map(|j| sum[j] + weight[j] * c[j]);
        }
        sum
    }
}

impl Program for ComputerGraphics {
    fn seconds(&self) -> f64 {
        240.0
    }

    fn painter(&self, track: i64) -> Painter<'_> {
        // 当時の CG は 1 秒 30 コマより粗い
        let t = seconds(track / 4 * 4);
        let bounce = |phase: f32, h: f32| h * ((t * 1.7 + phase).sin()).abs();
        let around = |k: f32, r: f32| [r * (t * 0.6 + k * TAU / 3.0).cos(), 0.0, 5.0 + r * (t * 0.6 + k * TAU / 3.0).sin()];
        let ball = |k: f32, r: f32, c: Rgb| {
            let p = around(k, 2.3);
            ([p[0], r + bounce(k * 1.3, 1.5), p[2]], r, c)
        };
        let scene = Scene {
            balls: [
                ([0.0, 1.35 + 0.12 * (t * 0.8).sin(), 5.0], 1.1, [0.85, 0.87, 0.95]),
                ball(0.0, 0.55, [1.0, 0.72, 0.18]),
                ball(1.0, 0.55, [0.15, 0.75, 0.85]),
                ball(2.0, 0.55, [0.9, 0.22, 0.35]),
            ],
            t,
        };
        let on = smooth(1.0, 1.4, t) * (1.0 - smooth(9.0, 9.4, t));
        let texts = if on > 0.5 {
            vec![
                Text::centered(54, (6, 6), [1.0, 0.9, 0.3], "RENDER '87"),
                Text::centered(112, (2, 3), [1.0; 3], "RAY TRACED ON 16 PROCESSORS"),
            ]
        } else {
            vec![]
        };
        Box::new(move |line, out| {
            // 横は 2 画素ごと
            let y = py(line & !1);
            for (x, pair) in out.chunks_mut(6).enumerate() {
                let c = scene.trace([0.0, 1.9, -0.8], norm([px(x * 2) * 0.62, y * 0.62 - 0.10, 1.0]));
                pair.chunks_exact_mut(3).for_each(|p| put(p, c));
            }
            captions(&texts, line, out);
        })
    }

    fn sample(&self, t: f64) -> [f32; 2] {
        const SCALE: [f32; 8] = [60.0, 64.0, 67.0, 71.0, 72.0, 74.0, 76.0, 79.0];
        let step = 0.166;
        let shift = |k: i64| [0.0, 0.0, 5.0, -2.0][(k / 32 % 4) as usize];
        let a = pluck(t, step, 0.30, 2.6, |k| (hash(k % 32, 70) > 0.25).then(|| SCALE[(hash(k % 32, 71) * 8.0) as usize % 8] + shift(k)));
        let b = pluck(t, step * 2.0, 0.55, 1.6, |k| Some(SCALE[(hash(k % 16, 72) * 8.0) as usize % 8] + 12.0 + shift(k * 2)));
        let bass = pluck(t, step * 4.0, 0.5, 1.8, |k| Some(36.0 + shift(k * 4)));
        [0.17 * a + 0.08 * b + 0.22 * bass, 0.10 * a + 0.14 * b + 0.22 * bass]
    }
}

// ---- 天気予報 ----

struct Weather;

impl Weather {
    const PAGE: f32 = 15.0;
    /// (名前, 横, 縦, 天気, 気温)
    const CITIES: [(&'static str, i32, i32, u8, i32); 6] = [
        ("NORTH CAPE", 520, 86, 3, -2),
        ("PORT ELM", 560, 176, 1, 6),
        ("GREY HARBOR", 440, 226, 0, 9),
        ("CENTRAL", 330, 262, 1, 11),
        ("OLD BRIDGE", 214, 300, 2, 12),
        ("SOUTH ISLE", 116, 372, 0, 18),
    ];

    /// 天気の印。0 晴 1 曇 2 雨 3 雪
    fn icon(kind: u8, x: f32, y: f32, t: f32) -> Option<Rgb> {
        let r = (x * x + y * y).sqrt();
        if kind == 0 {
            let rays = ((y.atan2(x) + t * 0.6) * 8.0 / TAU).rem_euclid(1.0);
            return (r < 10.0 || (13.0..19.0).contains(&r) && rays < 0.42).then_some([1.0, 0.55, 0.12]);
        }
        let cloud = [(-8.0, 1.0, 8.0), (2.0, -4.0, 10.0), (11.0, 2.0, 7.0)].iter().any(|(cx, cy, cr)| (x - cx).powi(2) + (y - cy).powi(2) < cr * cr)
            || (x.abs() < 14.0 && (0.0..8.0).contains(&y));
        if cloud {
            return Some(if kind == 1 { [0.92, 0.93, 0.96] } else { [0.70, 0.74, 0.82] });
        }
        if kind >= 2 && (11.0..24.0).contains(&y) && x.abs() < 14.0 {
            let fall = y - t * if kind == 2 { 40.0 } else { 12.0 };
            let u = x + if kind == 2 { y * 0.4 } else { 2.0 * (y * 0.5 + t).sin() };
            if u.rem_euclid(8.0) < 2.4 && fall.rem_euclid(9.0) < if kind == 2 { 5.5 } else { 2.6 } {
                return Some(if kind == 2 { [0.35, 0.65, 1.0] } else { [1.0; 3] });
            }
        }
        None
    }
}

impl Program for Weather {
    fn seconds(&self) -> f64 {
        360.0
    }

    fn painter(&self, track: i64) -> Painter<'_> {
        let t = seconds(track);
        let page = (t / Self::PAGE) as i32 % 3;
        let white = [0.96; 3];
        let mut texts = vec![
            Text::new(40, 34, (3, 4), white, ["WEATHER MAP", "SATELLITE", "TOMORROW"][page as usize]),
            Text::new(590, 34, (3, 4), [1.0, 0.86, 0.3], format!("{:2}:{:02}", 6, 30 + (t / 60.0) as i32)),
        ];
        let ticker = "SMALL CRAFT ADVISORY IN THE STRAIT ...  RAIN CLEARING BY EVENING ...  RETURN YOUR TAPES REWOUND ...  ";
        let wide = ticker.len() as i32 * 18;
        let at = 754 - (t * 110.0) as i32 % (wide + 754);
        texts.push(Text::new(at, 440, (3, 3), white, ticker));
        match page {
            0 => {
                for (name, x, y, _, deg) in Self::CITIES {
                    texts.push(Text::new(x + 26, y - 12, (2, 2), white, name));
                    texts.push(Text::new(x + 26, y + 6, (2, 2), [1.0, 0.86, 0.3], format!("{deg}\u{b0}")));
                }
            }
            2 => {
                for (i, (name, _, _, kind, deg)) in Self::CITIES.iter().enumerate() {
                    let y = 108 + i as i32 * 50;
                    texts.push(Text::new(70, y, (3, 3), white, *name));
                    texts.push(Text::new(400, y, (3, 3), [0.75, 0.86, 1.0], ["FAIR", "CLOUDY", "RAIN", "SNOW"][*kind as usize]));
                    texts.push(Text::new(620, y, (3, 3), [1.0, 0.86, 0.3], format!("{deg:3}\u{b0}")));
                }
            }
            _ => {}
        }
        Box::new(move |line, out| {
            let y = line as f32;
            for (xi, p) in out.chunks_exact_mut(3).enumerate() {
                let x = xi as f32;
                let mut c = if line < 74 {
                    mix([0.10, 0.16, 0.50], [0.05, 0.08, 0.30], y / 74.0)
                } else if line >= 428 {
                    [0.52, 0.08, 0.16]
                } else if page == 2 {
                    let band = ((line - 74 + 16) / 50) % 2;
                    mix([0.08, 0.22, 0.46], [0.12, 0.30, 0.56], band as f32)
                } else {
                    // 右上から左下に伸びる島
                    let along = (x - 60.0) / 560.0;
                    let ridge = 392.0 - 330.0 * along + 40.0 * (along * 7.0).sin();
                    let half = 34.0 + 46.0 * fbm(along * 5.0, 2.0, 3, 80);
                    let land = (0.0..1.0).contains(&along) && (y - ridge + 60.0 * (fbm(x / 40.0, y / 40.0, 3, 81) - 0.45)).abs() < half * (along * (1.0 - along) * 4.0).sqrt();
                    let shade = fbm(x / 28.0, y / 28.0, 3, 82);
                    if land { mix([0.16, 0.42, 0.20], [0.42, 0.52, 0.24], shade) } else { mix([0.07, 0.22, 0.52], [0.10, 0.32, 0.64], shade) }
                };
                if (74..428).contains(&line) && page == 0 {
                    // 等圧線
                    let f = 9.0 * fbm(x / 210.0 - t * 0.02, y / 210.0, 2, 84);
                    if (f.fract() - 0.5).abs() < 0.035 {
                        c = mix(c, [0.9, 0.95, 1.0], 0.55);
                    }
                    for (_, cx, cy, kind, _) in Self::CITIES {
                        if let Some(i) = Self::icon(kind, x - cx as f32, y - cy as f32, t) {
                            c = i;
                        }
                    }
                } else if (74..428).contains(&line) && page == 1 {
                    // 1 時間ごとの雲の写真
                    let hour = (t * 2.0).floor() * 0.16;
                    let swirl = fbm(x / 95.0 - hour + 0.6 * fbm(y / 60.0, hour, 2, 86), y / 70.0 + hour * 0.35, 4, 87);
                    let grey = c.iter().sum::<f32>() / 3.0;
                    c = mix(c, [grey; 3], 0.6);
                    c = mix(c, [0.95; 3], smooth(0.44, 0.68, swirl));
                    if line % 88 == 0 || xi % 94 == 0 {
                        c = add(c, [0.25; 3], 0.6);
                    }
                }
                if line == 74 || line == 427 {
                    c = [0.9; 3];
                }
                put(p, c);
            }
            captions(&texts, line, out);
        })
    }

    fn sample(&self, t: f64) -> [f32; 2] {
        const CHORDS: [&[f32]; 4] = [&[53.0, 57.0, 60.0, 64.0], &[52.0, 55.0, 59.0, 62.0], &[50.0, 53.0, 57.0, 60.0], &[48.0, 53.0, 55.0, 58.0]];
        const ROOTS: [f32; 4] = [41.0, 40.0, 38.0, 36.0];
        let beat = 60.0 / 112.0;
        let p = pad(t, beat * 4.0, &CHORDS);
        let lead = pluck(t, beat / 2.0, 0.34, 1.1, |k| {
            (hash(k % 64, 90) > 0.45).then(|| CHORDS[(k / 8 % 4) as usize][(hash(k % 64, 91) * 4.0) as usize % 4] + 12.0)
        });
        let bass = pluck(t, beat, 0.3, 0.8, |k| Some(ROOTS[(k / 4 % 4) as usize] + [0.0, 7.0, 12.0, 7.0][(k % 4) as usize]));
        let brush = hiss(t, 92) * (-26.0 * ((t + beat) % (2.0 * beat)) as f32).exp() * 0.09 + hiss(t, 93) * (-60.0 * (t % (beat / 2.0)) as f32).exp() * 0.035;
        [0.13 * p[0] + 0.12 * lead + 0.2 * bass + brush, 0.13 * p[1] + 0.09 * lead + 0.2 * bass + brush]
    }
}

// ---- 熱帯魚 ----

struct Aquarium;

impl Program for Aquarium {
    fn seconds(&self) -> f64 {
        600.0
    }

    fn painter(&self, track: i64) -> Painter<'_> {
        const COLORS: [(Rgb, Rgb); 5] = [
            ([1.0, 0.48, 0.08], [1.0, 0.95, 0.9]),
            ([1.0, 0.86, 0.16], [0.12, 0.12, 0.2]),
            ([0.16, 0.44, 1.0], [1.0, 0.85, 0.2]),
            ([0.85, 0.85, 0.92], [0.15, 0.15, 0.22]),
            ([0.95, 0.22, 0.32], [1.0, 0.7, 0.72]),
        ];
        let t = seconds(track);
        struct Fish {
            x: f32,
            y: f32,
            size: f32,
            dir: f32,
            wag: f32,
            look: (Rgb, Rgb),
        }
        let mut fish: Vec<Fish> = (0..11i64)
            .map(|k| {
                let size = 0.055 + 0.09 * hash(k, 100);
                let speed = 0.06 + 0.10 * hash(k, 101);
                let span = 2.0 * (1.5 + size * 2.0);
                let phase = t * speed + hash(k, 102) * 2.0 * span;
                let lap = (phase / span).floor() as i64;
                let dir = if (lap + k) % 2 == 0 { 1.0 } else { -1.0 };
                Fish {
                    x: dir * (phase.rem_euclid(span) - span / 2.0),
                    y: -0.45 + 1.15 * hash(k * 31 + lap, 103) + 0.05 * (t * 0.7 + k as f32).sin(),
                    size,
                    dir,
                    wag: (t * (5.0 + 30.0 * speed) + k as f32).sin(),
                    look: COLORS[k as usize % 5],
                }
            })
            .collect();
        fish.sort_by(|a, b| a.size.total_cmp(&b.size));
        let bubbles: Vec<Spark> = (0..26i64)
            .map(|k| {
                let u = (t * (0.13 + 0.10 * hash(k, 104)) + hash(k, 105)).fract();
                let col = if k % 2 == 0 { 610.0 } else { 150.0 };
                Spark {
                    x: col + 14.0 * (hash(k, 106) - 0.5) + 9.0 * (u * 14.0 + k as f32).sin() * u,
                    y: 440.0 - 440.0 * u,
                    r: 1.4 + 2.6 * hash(k, 107) * (0.5 + u),
                    color: [0.35, 0.45, 0.5],
                }
            })
            .collect();
        Box::new(move |line, out| {
            let y = py(line);
            let mut sum = vec![[0.0; 3]; W];
            sparks(&bubbles, line, &mut sum);
            for (xi, (p, s)) in out.chunks_exact_mut(3).zip(&sum).enumerate() {
                let x = px(xi);
                let depth = (1.0 - y) * 0.5;
                let mut c = mix([0.12, 0.62, 0.72], [0.01, 0.10, 0.26], smooth(0.0, 1.0, depth));
                // 差し込む光
                let ray = fbm((x + depth * 0.5) * 3.4 + t * 0.05, t * 0.12, 2, 110);
                c = add(c, [0.20, 0.32, 0.30], smooth(0.36, 0.62, ray) * (1.0 - depth) * 0.8);
                // 水草
                for k in 0..9i64 {
                    let base = -1.25 + 2.5 * hash(k, 111);
                    let top = -0.55 + 0.75 * hash(k, 112);
                    let h = y + 1.0;
                    let sway = 0.07 * h * (t * 0.8 + k as f32 + h * 3.0).sin();
                    let width = 0.022 * (1.0 - (y + 1.0) / (top + 1.0)).max(0.0).sqrt() * (1.0 + 0.5 * (h * 34.0 + k as f32).sin());
                    if y < top && (x - base - sway).abs() < width {
                        c = mix([0.04, 0.26, 0.12], [0.22, 0.56, 0.20], h * 0.8);
                    }
                }
                // 砂
                let sand = -0.84 + 0.05 * noise(x * 2.0, 0.0, 113);
                if y < sand {
                    let caustic = noise(x * 9.0 + t * 0.5, y * 22.0 - t * 0.35, 114) * noise(x * 8.0 - t * 0.4, y * 20.0, 115);
                    c = add(mix([0.40, 0.36, 0.26], [0.26, 0.25, 0.22], noise(x * 90.0, y * 140.0, 116)), [0.5, 0.5, 0.4], caustic);
                }
                for f in &fish {
                    let (dx, dy) = ((x - f.x) * f.dir / f.size, (y - f.y) / f.size);
                    if !(-2.1..1.3).contains(&dx) || dy.abs() > 1.2 {
                        continue;
                    }
                    let bend = 0.10 * f.wag * (0.6 - dx).max(0.0);
                    let v = dy - bend;
                    let body = dx * dx / 1.15 + v * v / 0.30;
                    let tail = (-1.75..-0.85).contains(&dx) && v.abs() < (-dx - 0.75) * 0.62 && v.abs() > (-dx - 1.45) * 0.9;
                    let fin = (-0.4..0.3).contains(&dx) && (0.42..0.80 - 0.6 * dx.abs()).contains(&v);
                    if body < 1.0 || tail || fin {
                        let stripe = body < 1.0 && ((dx * 2.3 + 0.35).fract().abs() < 0.32);
                        let base = if stripe || fin { f.look.1 } else { f.look.0 };
                        let light = 0.62 + 0.45 * v.max(-0.6);
                        c = mix(base.map(|b| b * light), [0.05, 0.35, 0.5], 0.28 - f.size);
                        let eye = (dx - 0.68).powi(2) + (v - 0.10).powi(2);
                        if eye < 0.012 {
                            c = [0.02; 3];
                        } else if eye < 0.026 {
                            c = [0.95; 3];
                        }
                    }
                }
                put(p, add(c, *s, 1.0));
            }
        })
    }

    fn sample(&self, t: f64) -> [f32; 2] {
        const CHORDS: [&[f32]; 3] = [&[48.0, 55.0, 64.0, 71.0], &[45.0, 52.0, 60.0, 67.0], &[41.0, 48.0, 57.0, 64.0]];
        let p = pad(t, 11.0, &CHORDS);
        // 泡: 短く音程が上がる
        let mut bubble = 0.0;
        let step = 0.085;
        let n = (t / step).floor() as i64;
        for k in (n - 1).max(0)..=n {
            if hash(k, 120) > 0.55 {
                let d = (t - k as f64 * step) as f32;
                let f = 380.0 + 900.0 * hash(k, 121);
                bubble += (TAU * (f * d + 1600.0 * d * d)).sin() * (-34.0 * d).exp() * smooth(0.0, 0.004, d);
            }
        }
        let pump = 0.018 * sine(60.0, t) + 0.02 * rumble(t, 420.0, 122);
        let _ = PI;
        [0.2 * p[0] + 0.07 * bubble + pump, 0.2 * p[1] + 0.05 * bubble + pump]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const ALL: [&str; 7] = ["bars", "fireworks", "highway", "sunset", "cg", "weather", "aquarium"];

    #[test]
    fn sound_stays_in_range() {
        for name in ALL {
            let p = by_name(name).unwrap();
            let mut peak = 0.0f32;
            for i in 0..48_000 * 12 {
                let s = p.sample(40.0 + i as f64 / 48_000.0);
                assert!(s.iter().all(|v| v.is_finite()), "{name}");
                peak = peak.max(s[0].abs()).max(s[1].abs());
            }
            assert!((0.05..1.0).contains(&peak), "{name}: {peak}");
        }
    }

    #[test]
    fn every_line_can_be_drawn_alone() {
        for name in ALL {
            let p = by_name(name).unwrap();
            let paint = p.painter(1234);
            let mut a = vec![0; W * 3];
            for line in [0, 1, 239, 350, 479] {
                paint(line, &mut a);
            }
        }
    }
}
