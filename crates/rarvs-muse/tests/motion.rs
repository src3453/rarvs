//! Phase 2: 動き適応と動き補償。

use rarvs_muse::decoder::{Decoder, DecoderConfig, DecoderMode};
use rarvs_muse::encoder::{Encoder, EncoderConfig, VectorMode};
use rarvs_muse::motion::{info, Vector};
use rarvs_muse::signal::Picture;

/// 背景: 静止部でしか解像できない細かい縦縞（約 17 MHz）を含む模様。
fn background(x: f32, y: f32) -> [f32; 3] {
    let fine = 0.12 * (2.0 * std::f32::consts::PI * 0.35 * x).sin();
    let coarse = 0.1 * (x * 0.02).sin() * (y * 0.03).cos();
    let v = 0.5 + fine + coarse;
    [v, v * 0.9 + 0.05, v * 0.8 + 0.1]
}

/// 物体: 縦縞の入った四角形（静止部として 2 フレームを重ねると二重像になる）。
fn object(x: f32, y: f32) -> [f32; 3] {
    let v = 0.45 + 0.25 * (x * 0.3).sin() + 0.1 * (y * 0.08).cos();
    [v, v * 0.95, v * 0.85 + 0.1]
}

const OBJ: (usize, usize, usize, usize) = (300, 400, 200, 200); // (x, y, w, h)

fn moving_object_frame(t: usize) -> Picture {
    let ox = OBJ.0 + 9 * t; // 1 フレームに 9 列（= 6 クロック @32.4 MHz）
    Picture::from_fn(|x, y| {
        if (ox..ox + OBJ.2).contains(&x) && (OBJ.1..OBJ.1 + OBJ.3).contains(&y) {
            object((x - ox) as f32, (y - OBJ.1) as f32)
        } else {
            background(x as f32, y as f32)
        }
    })
}

fn psnr_region(a: &Picture, b: &Picture, x0: usize, x1: usize, y0: usize, y1: usize) -> f64 {
    let mut se = 0.0f64;
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            for c in 0..3 {
                let d = (a.at(x, y)[c] - b.at(x, y)[c]) as f64;
                se += d * d;
                n += 1;
            }
        }
    }
    10.0 * (1.0 / (se / n as f64)).log10()
}

/// `frames` を 1 フレーム先読みでエンコードして復号し、最後のフレームの復号結果とデコーダを返す。
fn run(enc_cfg: EncoderConfig, mode: DecoderMode, frames: &[Picture]) -> (Picture, Decoder, Encoder) {
    let mut enc = Encoder::new(enc_cfg);
    let mut dec = Decoder::new(DecoderConfig { mode, ..Default::default() });
    let mut out = None;
    for f in frames {
        if let Some(m) = enc.push(f) {
            out = dec.decode(&m);
        }
    }
    out = dec.decode(&enc.finish().unwrap()).or(out);
    (out.unwrap(), dec, enc)
}

#[test]
fn moving_object_uses_intra_field_while_background_stays_sharp() {
    let frames: Vec<Picture> = (0..5).map(moving_object_frame).collect();
    let last = frames.last().unwrap();
    let cfg = EncoderConfig::default();
    let (full, dec, _) = run(cfg, DecoderMode::Full, &frames);
    let (intra, _, _) = run(cfg, DecoderMode::IntraField, &frames);
    let (inter, _, _) = run(cfg, DecoderMode::InterFrame, &frames);

    // 背景（物体の通り道から離れた所）: 静止部の解像度を保つ
    let bg = |p: &Picture| psnr_region(p, last, 700, 1080, 100, 300);
    // 物体（現在位置の内側）: 二重像にならない
    let ox = OBJ.0 + 9 * 4;
    let obj = |p: &Picture| psnr_region(p, last, ox + 20, ox + OBJ.2 - 20, OBJ.1 + 20, OBJ.1 + OBJ.3 - 20);
    let (bf, bi, bs) = (bg(&full), bg(&intra), bg(&inter));
    let (of, oi, os) = (obj(&full), obj(&intra), obj(&inter));
    eprintln!("background: full {bf:.1} intra {bi:.1} inter {bs:.1} / object: full {of:.1} intra {oi:.1} inter {os:.1}");
    assert!(bf > bi + 6.0, "background full {bf:.1} vs intra {bi:.1}");
    assert!(bf > bs - 1.0, "background full {bf:.1} vs inter {bs:.1}");
    assert!(of > os + 6.0, "object full {of:.1} vs inter {os:.1}");
    assert!(of > oi - 1.0, "object full {of:.1} vs intra {oi:.1}");
    let frac = dec.last_info().unwrap().moving_fraction;
    assert!(frac > 0.01 && frac < 0.3, "moving fraction {frac}");
}

fn pan_frame(t: usize) -> Picture {
    // 1 フレームに右へ 3 列（= 2 クロック @32.4 MHz）
    let shift = 3.0 * t as f32;
    Picture::from_fn(|x, y| {
        let xs = x as f32 - shift;
        let ys = y as f32;
        // フィールド内補間（ダイヤモンド形の帯域）では出せず、フレーム間補間なら出せる斜めの細かい模様（輝度だけ）。
        // 水平 0.2 サイクル/列 ≈ 9.7 MHz、垂直 0.125 サイクル/行。12.15 MHz を超える成分は 24.3 MHz の
        // フィールドオフセットで折り返し、ずらす量が 4 クロックの倍数でないとフレーム間で重ねられないので使わない
        let fine = 0.1 * (2.0 * std::f32::consts::PI * 0.2 * xs).sin() * (2.0 * std::f32::consts::PI * 0.125 * ys).sin();
        let v = 0.5 + 0.1 * (xs * 0.21).sin() * (ys * 0.13).cos() + fine;
        let tint = 0.08 * (xs * 0.01).sin();
        [v + tint, v, v - tint]
    })
}

#[test]
fn global_vector_compensates_pan() {
    let frames: Vec<Picture> = (0..5).map(pan_frame).collect();
    let last = frames.last().unwrap();
    let est = EncoderConfig::default();
    let off = EncoderConfig { vectors: VectorMode::Off, ..Default::default() };
    let wrong = EncoderConfig { vectors: VectorMode::Fixed(Vector { h: -2, v: 0 }), ..Default::default() };
    let (p_est, d_est, enc) = run(est, DecoderMode::Full, &frames);
    let (p_off, d_off, _) = run(off, DecoderMode::Full, &frames);
    let (p_wrong_still, _, _) = run(wrong, DecoderMode::InterFrame, &frames);
    let (p_est_still, _, _) = run(est, DecoderMode::InterFrame, &frames);

    assert_eq!(enc.last_motion().0, Vector { h: 2, v: 0 });
    assert_eq!(d_est.last_info().unwrap().vectors, [Vector { h: 2, v: 0 }; 2]);
    let region = |p: &Picture| psnr_region(p, last, 60, 1060, 60, 970);
    let m_est = d_est.last_info().unwrap().moving_fraction;
    let m_off = d_off.last_info().unwrap().moving_fraction;
    eprintln!(
        "pan: estimate {:.1} dB (moving {m_est:.2}), off {:.1} dB (moving {m_off:.2}), still+estimate {:.1}, still+wrong {:.1}",
        region(&p_est),
        region(&p_off),
        region(&p_est_still),
        region(&p_wrong_still)
    );
    // 補償すると動き検出が静止部を選べ、細かい縞が残る
    assert!(m_est < 0.2 && m_off > 0.8, "moving fraction est {m_est} off {m_off}");
    assert!(region(&p_est) > region(&p_off) + 6.0);
    // 補償した静止部は原画に近く、逆向きのベクトルでは崩れる
    assert!(region(&p_est_still) > 35.0);
    assert!(region(&p_est_still) > region(&p_wrong_still) + 10.0);
}

#[test]
fn scene_change_is_flagged_and_not_mixed() {
    let a = Picture::from_fn(|x, y| background(x as f32, y as f32));
    let b = Picture::from_fn(|x, y| {
        let v = 0.3 + 0.4 * ((x as f32 * 0.01).sin() * (y as f32 * 0.02).cos()).abs();
        [v * 0.5, v, 0.9 - v]
    });
    let frames = [a.clone(), a.clone(), a, b.clone()];
    let (out, dec, enc) = run(EncoderConfig::default(), DecoderMode::Full, &frames);
    assert_eq!(enc.last_motion().1, info::SCENE_CHANGE);
    // 先読みしたので、切り替わったフレームの両フィールドにシーンチェンジが適用される
    assert_eq!(dec.last_info().unwrap().moving_fraction, 1.0);
    let p = psnr_region(&out, &b, 20, 1100, 20, 1010);
    assert!(p > 25.0, "PSNR after scene change {p:.1}");
}

