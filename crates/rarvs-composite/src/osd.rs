//! OSD ([`rarvs_osd`]) を、コンポジット方式の信号に重ねる処理。
//!
//! - [`insert`]: 再生後のコンポジット信号に差し込む。同期分離で得たタイミングに文字発生器を同期させ、映像ミキサーで
//!   出力へ重ねる VCR の OSD を再現する。文字はテープ処理を受けないが、後段の RF・復調処理を受け、同期に残るジッタで位置も揺れる。
//! - [`burn_into_yiq`]: エンコード前の YIQ のテスト信号に焼き込む。RGB の画像には [`Overlay::burn_into`] を使う。

use crate::frame::{Field, YiqFrame};
use crate::timing::*;
use rarvs_core::sync::find_sync_edge;
use rarvs_osd::Overlay;

const IQ_ROT: f32 = 33.0 * std::f32::consts::PI / 180.0;

/// 再生後のコンポジット信号に差し込む。各ラインの同期位置に追従する。
pub fn insert(osd: &Overlay, field: &mut Field, opacity: f32) {
    if osd.is_empty() {
        return;
    }
    let s = field.std;
    debug_assert_eq!(osd.size(), s.image_size());
    let (w, lv) = (s.active_width, s.ire);
    let span = lv.span();
    let pal = s.is_pal();
    // キャラクタジェネレータは再生信号の H 同期でタイミングを取る
    let sync_offset = |line: &[f32]| {
        find_sync_edge(line, s).map(|e| e - s.sync_end as f32).filter(|d| d.abs() < 40.0).unwrap_or(0.0)
    };
    // PAL: 再生信号のバーストから PAL スイッチの向きを決める (テープの垂直揺れでライン順がずれるため)
    let s0 = if pal {
        let mus: Vec<Option<f32>> = (0..s.field_lines)
            .map(|l| {
                let l = field.active_index(l);
                let line = field.line(l);
                // S 映像ならバーストは C 側にある
                // 映像と一緒にずれた色の搬送波の回転を除く ([`Field::chroma_skew`])
                let turn = std::f32::consts::FRAC_PI_2 * field.chroma_skew.get(l).copied().unwrap_or(0.0);
                Some(burst_phase(field.chroma_line(l).unwrap_or(line), sync_offset(line), s) + turn)
            })
            .collect();
        crate::pal::ident(&mus, s.line_phase_step() as f32 * std::f32::consts::FRAC_PI_2)
    } else {
        1.0
    };
    let parity = field.parity as usize;
    for (row, src) in osd.rows().filter(|(row, _)| row % 2 == parity) {
        let l = row / 2;
        let (line, mut c_line) = field.lines_mut(field.active_index(l));
        let d = sync_offset(line);
        let sv = if pal { s0 * crate::pal::switch(l as u64) } else { s0 };
        // バーストの位相 μ から副搬送波位相 φ へ (PAL は μ = φ - 45°·sV)
        let burst_src: &[f32] = match &c_line {
            Some(c) => c,
            None => line,
        };
        let mu = burst_phase(burst_src, d, s);
        let psi = if pal { crate::pal::burst_phase(mu, sv) } else { mu };
        for x in 0..w {
            // 文字発生器の立ち上がり (≒100 ns) を 3 タップで近似
            let at = |i: isize| src[i.clamp(0, w as isize - 1) as usize];
            let (a, b, c) = (at(x as isize - 1), at(x as isize), at(x as isize + 1));
            let mut o = [0f32; 4];
            for k in 0..4 {
                o[k] = (0.25 * a[k] + 0.5 * b[k] + 0.25 * c[k]) * opacity;
            }
            if o[3] <= 1e-4 {
                continue;
            }
            let pos = s.active_start as f32 + x as f32 + d;
            let m = pos.round() as isize;
            if m < 0 || m >= s.line_samples as isize {
                continue;
            }
            let (r, g, bb) = (o[0], o[1], o[2]);
            let y = lv.black * o[3] + span * (0.299 * r + 0.587 * g + 0.114 * bb);
            // NTSC: (i, q) = (I, Q)、PAL: (i, q) = (±V, U)。どちらも i は cos 側、q は sin 側
            let (i, q, rot) = if pal {
                (sv * span * (0.615 * r - 0.515 * g - 0.100 * bb), span * (-0.147 * r - 0.289 * g + 0.436 * bb), 0.0)
            } else {
                (span * (0.5959 * r - 0.2746 * g - 0.3213 * bb), span * (0.2115 * r - 0.5227 * g + 0.3112 * bb), IQ_ROT)
            };
            // 色副搬送波は再生バーストに位相同期させる (デッキ内の APC 出力を使う想定)
            let theta = m as f32 * std::f32::consts::FRAC_PI_2 + psi + rot;
            let m = m as usize;
            match c_line.as_deref_mut() {
                // S 映像: Y と C に分けて重ねる
                Some(c) => {
                    line[m] = line[m] * (1.0 - o[3]) + y;
                    c[m] = c[m] * (1.0 - o[3]) + i * theta.cos() + q * theta.sin();
                }
                None => {
                    let s = y + i * theta.cos() + q * theta.sin();
                    line[m] = line[m] * (1.0 - o[3]) + s;
                }
            }
        }
    }
}

/// YIQ のテスト信号に焼き込む
pub fn burn_into_yiq(osd: &Overlay, frame: &mut YiqFrame, opacity: f32) {
    let w = frame.width;
    debug_assert_eq!((w, frame.height), osd.size());
    for (o, px) in osd.rows().flat_map(|(y, src)| src.iter().enumerate().map(move |(x, o)| (o, y * w + x))) {
        let px = &mut frame.data[px];
        let [r, g, b, a] = o.map(|v| v * opacity);
        if a <= 0.0 {
            continue;
        }
        let yiq = [
            0.299 * r + 0.587 * g + 0.114 * b,
            0.5959 * r - 0.2746 * g - 0.3213 * b,
            0.2115 * r - 0.5227 * g + 0.3112 * b,
        ];
        for k in 0..3 {
            px[k] = px[k] * (1.0 - a) + yiq[k];
        }
    }
}

/// ラインのバーストから副搬送波位相 φ0 を求める (バースト = -sin(nπ/2 + φ0))。
/// テープの輝度経路の遅延で同期位置とバースト位相の関係は崩れるので、同期からは求めない。
fn burst_phase(line: &[f32], d: f32, s: &Standard) -> f32 {
    let start = (s.burst_start as f32 + d).round().max(0.0) as usize & !3;
    let end = ((s.burst_end + 16) as f32 + d).round().clamp(0.0, s.active_start as f32) as usize;
    let (mut zr, mut zi) = (0f32, 0f32);
    // 4 サンプル (1 周期) 単位で足して直流 (ブランキング) を打ち消す
    for n in (start..end.saturating_sub(3)).step_by(4).flat_map(|c| c..c + 4) {
        zr += line[n] * COS4[n & 3];
        zi -= line[n] * SIN4[n & 3];
    }
    zi.atan2(zr) - std::f32::consts::FRAC_PI_2
}
