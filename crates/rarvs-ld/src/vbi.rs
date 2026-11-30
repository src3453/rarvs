//! LaserDisc の垂直帰線区間コード。
//!
//! - 24-bit バイフェーズコード: CAV のピクチャ番号、CLV の時間・ピクチャ、チャプタ、ステータス。
//!   1 ビット 2 µs、0/100 IRE、立ち上がり 225 ns。開始は通常 0.188H、ステータスと CLV コードは 0.172H。
//! - NTSC 40-bit FM コード: ライン 10/273。開始 0.215H、1 ビット 1 µs。
//! - NTSC ホワイトフラグ: ライン 11、開始 0.160H、長さ 0.790H、100 IRE。
//!
//! 値の出典は IEC 60857:1986 + Amd 2、IEC 60856:1986 + Amd 2、
//! 金丸「レーザディスクの規格」テレビジョン学会誌 45-12。

use crate::format::{LdTime, spec, time_code};
use crate::params::{LdDiscParams, LdDiscSize, LdDiscType, LdSide};
use rarvs_composite::field::Field;
use rarvs_composite::timing::Standard;

/// ステータスコード X4 の (8,4) ハミング。戻り値は X5。
pub fn hamming_x5(x4: u8) -> u8 {
    let d1 = (x4 >> 3) & 1;
    let d2 = (x4 >> 2) & 1;
    let d3 = (x4 >> 1) & 1;
    let d4 = x4 & 1;
    ((d1 ^ d2 ^ d4) << 3) | ((d1 ^ d3 ^ d4) << 2) | ((d2 ^ d3 ^ d4) << 1) | (d1 ^ d2 ^ d3)
}

fn bcd5(n: u32) -> u32 {
    let n = n.min(99_999);
    let a = (n / 10_000) % 10;
    let b = (n / 1_000) % 10;
    let c = (n / 100) % 10;
    let d = (n / 10) % 10;
    let e = n % 10;
    (a << 16) | (b << 12) | (c << 8) | (d << 4) | e
}

/// CAV のピクチャ番号 (24-bit コード)。
pub fn cav_picture(picture: u32) -> u32 {
    0xF0_0000 | bcd5(picture.max(1))
}

/// CLV の時間コード (24-bit)。`0xF00000 | h<<16 | 0xDD00 | m/10<<4 | m%10`。
pub fn clv_time(t: LdTime) -> u32 {
    0xF0_0000
        | ((t.hours as u32) << 16)
        | 0xDD00
        | (((t.minutes / 10) as u32) << 4)
        | (t.minutes % 10) as u32
}

/// CLV のピクチャコード。`8AE???` の形。
pub fn clv_picture(seconds: u8, frame: u8) -> u32 {
    0x80_0000
        | ((0xA + (seconds / 10) as u32) << 16)
        | 0xE000
        | (((seconds % 10) as u32) << 8)
        | (((frame / 10) as u32) << 4)
        | (frame % 10) as u32
}

/// CLV コード (ライン 280)。
pub const CLV_CODE: u32 = 0x87_FFFF;

/// チャプタコード。ストップビット 1 を含む。
pub fn chapter_code(chapter: u8) -> u32 {
    let c = chapter.min(79);
    0x80_0000 | (((0x8 | (c / 10)) as u32) << 16) | (((c % 10) as u32) << 12) | 0x0DDD
}

/// ステータスコード。
pub fn status_code(p: &LdDiscParams) -> u32 {
    let x3 = ((p.size == LdDiscSize::Inch8) as u32) << 3
        | ((p.side == LdSide::Side2) as u32) << 2
        | ((p.teletext as u32) << 1)
        | (p.copy_permitted as u32);
    let x4 = p.audio_mode.x4() as u32;
    let x5 = hamming_x5(x4 as u8) as u32;
    0x80_0000 | (((if p.cx { 0xDC } else { 0xBA }) as u32) << 12) | (x3 << 8) | (x4 << 4) | x5
}

fn start_sample(s: &Standard, status: bool) -> usize {
    let h = if status {
        spec(s.is_pal()).code_start_status_h
    } else {
        spec(s.is_pal()).code_start_h
    };
    (h * s.line_samples as f32).round() as usize
}

/// 1 本のラインに 24-bit バイフェーズコードを書く。
pub fn write_24(line: &mut [f32], s: &Standard, value: u32, start: usize) {
    let sp = spec(s.is_pal());
    let bit_samples = sp.code_bit_s * s.fs;
    let edge = sp.code_edge_s * s.fs;
    let (lo, hi) = (0.0, 100.0);
    let mut transitions = Vec::with_capacity(48);
    let mut t = start as f32;
    // セル前半 = !bit、後半 = bit。セル境界では必ず遷移する (同じビットが続くとき)
    for i in 0..24 {
        let bit = (value >> (23 - i)) & 1 == 1;
        let first = if bit { lo } else { hi };
        let second = if bit { hi } else { lo };
        transitions.push((t, first));
        transitions.push((t + bit_samples * 0.5, second));
        t += bit_samples;
    }
    render(line, start as f32, t, &transitions, lo, edge);
}

fn render(
    line: &mut [f32],
    start: f32,
    end: f32,
    transitions: &[(f32, f32)],
    initial: f32,
    edge: f32,
) {
    let len = line.len() as f32;
    let fill = |line: &mut [f32], a: f32, b: f32, level: f32| {
        let a = a.max(0.0).min(len);
        let b = b.max(0.0).min(len);
        if b > a {
            let ia = (a.floor() as usize).min(line.len());
            let ib = (b.ceil() as usize).min(line.len());
            for v in &mut line[ia..ib] {
                *v = level;
            }
        }
    };
    let mut prev_t = start - edge * 0.5;
    let mut level = initial;
    for &(t, new) in transitions {
        fill(line, prev_t + edge * 0.5, t - edge * 0.5, level);
        let a = t - edge * 0.5;
        let b = t + edge * 0.5;
        let ia = (a.floor().max(0.0) as usize).min(line.len());
        let ib = (b.ceil().max(0.0) as usize).min(line.len());
        for (n, v) in line.iter_mut().enumerate().take(ib).skip(ia) {
            let x = n as f32 + 0.5;
            let u = ((x - a) / edge.max(1e-6)).clamp(0.0, 1.0);
            let w = 0.5 - 0.5 * (std::f32::consts::PI * u).cos();
            *v = level + (new - level) * w;
        }
        prev_t = t;
        level = new;
    }
    fill(line, prev_t + edge * 0.5, end.min(len), level);
}

/// 1 本のラインに NTSC 40-bit FM コードを書く。
pub fn write_40(line: &mut [f32], s: &Standard, bits: &[bool; 40], start: usize) {
    let bit_samples = 1e-6 * s.fs;
    let edge = 135e-9 * s.fs;
    let (lo, hi) = (0.0, 100.0);
    let mut transitions = Vec::with_capacity(80);
    let mut level = hi;
    let mut t = start as f32;
    transitions.push((t, hi));
    for &bit in bits {
        let mid = t + bit_samples * 0.5;
        let end = t + bit_samples;
        if bit {
            let mid_level = if level == hi { lo } else { hi };
            transitions.push((mid, mid_level));
            transitions.push((end, level));
        } else {
            let next = if level == hi { lo } else { hi };
            transitions.push((end, next));
            level = next;
        }
        t = end;
    }
    render(line, start as f32, t, &transitions, lo, edge);
}

/// NTSC の 40-bit 値。CAV はピクチャ番号、CLV は X1X2=分, X3X4=秒, X5=0xD。
pub fn code_40(value: u32, field: u8) -> [bool; 40] {
    let mut bits = [false; 40];
    bits[2] = true;
    bits[3] = true;
    bits[4] = field & 1 == 1;
    for (i, b) in [true, true, true, false, false, true, false]
        .iter()
        .enumerate()
    {
        bits[5 + i] = *b;
    }
    for k in 0..5 {
        let nibble = (value >> (4 * k)) & 0xF;
        for j in 0..4 {
            bits[12 + 4 * k + j] = (nibble >> j) & 1 == 1;
        }
    }
    let ones = bits[12..32].iter().filter(|&&b| b).count();
    bits[32] = ones % 2 == 0;
    for (i, b) in [false, false, false, true, true, false, true]
        .iter()
        .enumerate()
    {
        bits[33 + i] = *b;
    }
    bits
}

fn find_line(field: &Field, number: usize) -> Option<usize> {
    (0..field.lines()).find(|&l| {
        rarvs_composite::raster::line_info(field.std, field.stream_line(l)).number == number
    })
}

fn write_24_line(s: &Standard, field: &mut Field, number: usize, value: u32, status: bool) {
    if let Some(l) = find_line(field, number) {
        let start = start_sample(s, status);
        write_24(field.line_mut(l), s, value, start);
    }
}

fn write_40_line(s: &Standard, field: &mut Field, number: usize, bits: &[bool; 40]) {
    if let Some(l) = find_line(field, number) {
        let start = (0.215 * s.line_samples as f32).round() as usize;
        write_40(field.line_mut(l), s, bits, start);
    }
}

fn write_white_flag(s: &Standard, field: &mut Field, number: usize) {
    if let Some(l) = find_line(field, number) {
        let a = (0.160 * s.line_samples as f32).round() as usize;
        let b = a + (0.790 * s.line_samples as f32).round() as usize;
        let edge = 135e-9 * s.fs;
        let line = field.line_mut(l);
        let b = b.min(line.len());
        for n in a..b {
            let u = if n < a + edge as usize {
                (n as f32 - a as f32 + 0.5) / edge
            } else if n + 1 > b - edge as usize {
                (b as f32 - n as f32 - 0.5) / edge
            } else {
                1.0
            };
            line[n] = 100.0 * (0.5 - 0.5 * (std::f32::consts::PI * u.clamp(0.0, 1.0)).cos());
        }
    }
}

/// フィールドの VBI に 24-bit / 40-bit コードとホワイトフラグを書く。
/// 書き込みはコンポジット信号を作った後 (VBI 無効) に行う。
pub fn write_field(s: &Standard, field: &mut Field, frame: u64, parity: u8, p: &LdDiscParams) {
    let pal = s.is_pal();
    let t = time_code(frame, pal);
    let chapter = chapter_code(p.chapter);
    let status = status_code(p);
    let time = clv_time(t);
    let pic24 = cav_picture(p.start_picture.max(1).saturating_add(frame as u32));
    let clv_pic = clv_picture(t.seconds, t.frame);

    let field2 = if pal {
        (329, 330, 331)
    } else {
        (279, 280, 281)
    };
    match p.disc_type {
        LdDiscType::Cav => {
            if parity == 0 {
                write_24_line(s, field, 16, status, true);
                write_24_line(s, field, 17, pic24, false);
                write_24_line(s, field, 18, pic24, false);
            } else {
                write_24_line(s, field, field2.0, status, true);
                write_24_line(s, field, field2.1, chapter, false);
                write_24_line(s, field, field2.2, chapter, false);
            }
        }
        LdDiscType::Clv => {
            if parity == 0 {
                write_24_line(s, field, 16, clv_pic, false);
                write_24_line(s, field, 17, time, false);
                write_24_line(s, field, 18, time, false);
            } else {
                write_24_line(s, field, field2.0, status, true);
                write_24_line(s, field, field2.1, CLV_CODE, true);
                write_24_line(s, field, field2.2, chapter, false);
            }
        }
    }

    if !pal {
        let value = match p.disc_type {
            LdDiscType::Cav => {
                let current = p.start_picture.max(1).saturating_add(frame as u32);
                let pic = if frame == 0 {
                    current
                } else if parity == 0 {
                    current.saturating_sub(1)
                } else {
                    current
                };
                pic.min(79_999)
            }
            LdDiscType::Clv => {
                (((t.minutes / 10) as u32) << 16)
                    | (((t.minutes % 10) as u32) << 12)
                    | (((t.seconds / 10) as u32) << 8)
                    | (((t.seconds % 10) as u32) << 4)
                    | 0xD
            }
        };
        let bits = code_40(value, parity);
        write_40_line(s, field, if parity == 0 { 10 } else { 273 }, &bits);
        if parity == 0 {
            write_white_flag(s, field, 11);
        }
    }
}

/// テスト用の 24-bit デコーダ。2 µs セルの前半・後半を 50 IRE で判定する。
pub fn read_24bit(s: &Standard, line: &[f32], start_sample: usize) -> Option<u32> {
    let cell = spec(s.is_pal()).code_bit_s * s.fs;
    let at = |t: f32| -> f32 {
        let i = t.round() as isize;
        if i < 0 || i as usize >= line.len() {
            0.0
        } else {
            line[i as usize]
        }
    };
    let mut v = 0u32;
    for i in 0..24 {
        let t0 = start_sample as f32 + i as f32 * cell;
        let first = at(t0 + cell * 0.25) > 50.0;
        let second = at(t0 + cell * 0.75) > 50.0;
        let bit = !first && second;
        v = (v << 1) | bit as u32;
    }
    Some(v)
}

/// テスト用の 40-bit FM デコーダ。遷移間隔 0.5 µs の対を 1、1 µs を 0 とする。
pub fn read_40bit(s: &Standard, line: &[f32], start_sample: usize) -> Option<[bool; 40]> {
    let bit = 1e-6 * s.fs;
    let a = (start_sample as f32 - 4.0).max(0.0) as usize;
    let b = ((start_sample as f32 + 40.0 * bit + 8.0) as usize).min(line.len());
    let mut crossings = Vec::new();
    let at = |n: usize| line[n];
    for n in a + 1..b {
        let x0 = at(n - 1) - 50.0;
        let x1 = at(n) - 50.0;
        if (x0 < 0.0) != (x1 < 0.0) {
            let t = (n - 1) as f32 + x0.abs() / (x0.abs() + x1.abs()).max(1e-6);
            crossings.push(t);
        }
    }
    let mut out = [false; 40];
    let mut k = 0usize;
    let mut i = 0usize;
    while i + 1 < crossings.len() && k < 40 {
        let dt = crossings[i + 1] - crossings[i];
        if dt < 0.75 * bit {
            out[k] = true;
            i += 2;
        } else {
            out[k] = false;
            i += 1;
        }
        k += 1;
    }
    (k == 40).then_some(out)
}

#[cfg(test)]
fn line_of(field: &Field, number: usize) -> &[f32] {
    field.line(find_line(field, number).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::{LdAudioMode, LdDiscParams, LdDiscSize, LdDiscType, LdSide};
    use rarvs_composite::timing::{NTSC, PAL};

    fn field(std: &'static Standard, parity: u8) -> Field {
        let mut f = Field::new(std);
        f.set_index(parity as u64);
        f
    }

    #[test]
    fn hamming_status_values() {
        let mut p = LdDiscParams::default();
        assert_eq!(status_code(&p), 0x8D_C000);
        p.size = LdDiscSize::Inch8;
        p.side = LdSide::Side2;
        p.teletext = true;
        p.copy_permitted = true;
        assert_eq!(status_code(&p), 0x8D_CF00);
        p.size = LdDiscSize::Inch12;
        p.side = LdSide::Side1;
        p.teletext = false;
        p.copy_permitted = false;
        p.audio_mode = LdAudioMode::Ch1MonoDump;
        assert_eq!(status_code(&p), 0x8D_C08D);
    }

    #[test]
    fn cav_frame_zero_codes() {
        let mut p = LdDiscParams::default();
        let mut f = field(&NTSC, 0);
        write_field(&NTSC, &mut f, 0, 0, &p);
        assert_eq!(
            read_24bit(&NTSC, line_of(&f, 16), start_sample(&NTSC, true)),
            Some(0x8D_C000)
        );
        assert_eq!(
            read_24bit(&NTSC, line_of(&f, 17), start_sample(&NTSC, false)),
            Some(0xF0_0001)
        );
        assert_eq!(
            read_24bit(&NTSC, line_of(&f, 18), start_sample(&NTSC, false)),
            Some(0xF0_0001)
        );
        let mut f2 = field(&NTSC, 1);
        write_field(&NTSC, &mut f2, 0, 1, &p);
        assert_eq!(
            read_24bit(&NTSC, line_of(&f2, 279), start_sample(&NTSC, true)),
            Some(0x8D_C000)
        );
        assert_eq!(
            read_24bit(&NTSC, line_of(&f2, 280), start_sample(&NTSC, false)),
            Some(0x88_1DDD)
        );
        assert_eq!(
            read_24bit(&NTSC, line_of(&f2, 281), start_sample(&NTSC, false)),
            Some(0x88_1DDD)
        );
        p.cx = false;
        assert_eq!(status_code(&p), 0x8B_A000);
    }

    #[test]
    fn clv_frame_zero_codes() {
        let mut p = LdDiscParams::default();
        p.disc_type = LdDiscType::Clv;
        let mut f = field(&NTSC, 0);
        write_field(&NTSC, &mut f, 0, 0, &p);
        assert_eq!(
            read_24bit(&NTSC, line_of(&f, 16), start_sample(&NTSC, false)),
            Some(0x8A_E000)
        );
        assert_eq!(
            read_24bit(&NTSC, line_of(&f, 17), start_sample(&NTSC, false)),
            Some(0xF0_DD00)
        );
        assert_eq!(
            read_24bit(&NTSC, line_of(&f, 18), start_sample(&NTSC, false)),
            Some(0xF0_DD00)
        );
        let mut f2 = field(&NTSC, 1);
        write_field(&NTSC, &mut f2, 0, 1, &p);
        assert_eq!(
            read_24bit(&NTSC, line_of(&f2, 279), start_sample(&NTSC, true)),
            Some(0x8D_C000)
        );
        assert_eq!(
            read_24bit(&NTSC, line_of(&f2, 280), start_sample(&NTSC, true)),
            Some(0x87_FFFF)
        );
        assert_eq!(
            read_24bit(&NTSC, line_of(&f2, 281), start_sample(&NTSC, false)),
            Some(0x88_1DDD)
        );
    }

    #[test]
    fn pal_codes() {
        let p = LdDiscParams::default();
        let mut f = field(&PAL, 0);
        write_field(&PAL, &mut f, 0, 0, &p);
        assert_eq!(
            read_24bit(&PAL, line_of(&f, 16), start_sample(&PAL, true)),
            Some(0x8D_C000)
        );
        assert_eq!(
            read_24bit(&PAL, line_of(&f, 17), start_sample(&PAL, false)),
            Some(0xF0_0001)
        );
        let mut f2 = field(&PAL, 1);
        write_field(&PAL, &mut f2, 0, 1, &p);
        assert_eq!(
            read_24bit(&PAL, line_of(&f2, 329), start_sample(&PAL, true)),
            Some(0x8D_C000)
        );
        assert_eq!(
            read_24bit(&PAL, line_of(&f2, 330), start_sample(&PAL, false)),
            Some(0x88_1DDD)
        );
        assert_eq!(
            read_24bit(&PAL, line_of(&f2, 331), start_sample(&PAL, false)),
            Some(0x88_1DDD)
        );
    }

    #[test]
    fn fm_40bit_roundtrip() {
        let mut p = LdDiscParams::default();
        p.start_picture = 12_345;
        let mut f = field(&NTSC, 1);
        write_field(&NTSC, &mut f, 0, 1, &p);
        let bits = read_40bit(
            &NTSC,
            line_of(&f, 273),
            (0.215 * NTSC.line_samples as f32).round() as usize,
        )
        .expect("read 40 bit");
        assert_eq!(&bits[..4], &[false, false, true, true]);
        assert!(bits[4]);
    }

    #[test]
    fn white_flag_length() {
        let p = LdDiscParams::default();
        let mut f = field(&NTSC, 0);
        write_field(&NTSC, &mut f, 0, 0, &p);
        let line = line_of(&f, 11);
        let on = line.iter().filter(|&&v| v > 50.0).count();
        let expect = 0.790 * NTSC.line_samples as f32;
        assert!((on as f32 - expect).abs() <= 2.0);
    }
}
