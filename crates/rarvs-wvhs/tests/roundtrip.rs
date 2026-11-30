use rarvs_wvhs::format::*;
use rarvs_wvhs::signal::rgb_to_ypbpr;
use rarvs_wvhs::*;

/// 滑らかなグラデーションと色の画像 (768 × 1032)
fn test_picture() -> Picture {
    Picture::from_fn(DECODED_WIDTH, DECODED_HEIGHT, |x, y| {
        let u = x as f32 / DECODED_WIDTH as f32;
        let v = y as f32 / DECODED_HEIGHT as f32;
        let s = (u * 6.0).sin() * 0.5 + 0.5;
        [0.1 + 0.8 * u, 0.1 + 0.8 * v, 0.1 + 0.8 * s * (1.0 - v)]
    })
}

/// 縁を除いた輝度・色差の PSNR [dB] (振幅 1 に対して)
fn psnr(a: &Picture, b: &Picture, ch: usize) -> f32 {
    let (w, h) = (a.width, a.height);
    let mut se = 0f64;
    let mut n = 0usize;
    for y in 8..h - 8 {
        for x in 16..w - 16 {
            let pa = rgb_to_ypbpr(a.data[y * w + x])[ch];
            let pb = rgb_to_ypbpr(b.data[y * w + x])[ch];
            se += ((pa - pb) as f64).powi(2);
            n += 1;
        }
    }
    (10.0 * (1.0 / (se / n as f64)).log10()) as f32
}

fn run(pic: &Picture, mut tape: Option<&mut Tape>, dec_cfg: DecoderConfig, frames: usize) -> (Picture, Decoder) {
    let mut enc = Encoder::new(EncoderConfig::default());
    let mut dec = Decoder::new(dec_cfg);
    let mut out = None;
    for f in 0..frames {
        let mut fields = enc.encode_frame(pic);
        if let Some(t) = tape.as_deref_mut() {
            fields = [0, 1].map(|i| t.process(&fields[i], 7, (2 * f + i) as u64));
        }
        out = Some(dec.decode_frame(&fields));
    }
    (out.unwrap(), dec)
}

#[test]
fn baseband_roundtrip() {
    let pic = test_picture();
    let (out, _) = run(&pic, None, DecoderConfig::default(), 2);
    let (y, pb, pr) = (psnr(&pic, &out, 0), psnr(&pic, &out, 1), psnr(&pic, &out, 2));
    println!("baseband PSNR Y {y:.1} Pb {pb:.1} Pr {pr:.1}");
    assert!(y > 45.0 && pb > 40.0 && pr > 40.0);
}

#[test]
fn blanking_data_line_shows_at_top() {
    let pic = Picture::filled(DECODED_WIDTH, DECODED_HEIGHT, [0.5, 0.5, 0.5]);
    let (plain, _) = run(&pic, None, DecoderConfig::default(), 2);
    let (shown, _) = run(&pic, None, DecoderConfig { show_blanking: true, ..Default::default() }, 2);
    let w = DECODED_WIDTH;
    // 上端の 1 行だけが DATA ラインに置き換わり、残りは同じ画
    assert!(plain.data[w..] == shown.data[w..], "active picture changed");
    let row = &shown.data[..w];
    let bright = row.iter().map(|p| p[0]).fold(0.0, f32::max);
    let dark = row.iter().map(|p| p[0]).fold(1.0, f32::min);
    assert!(bright > 0.9, "DATA line should be white: {bright}");
    assert!(dark < 0.1, "DATA line should have black ticks: {dark}");
    // 明るい行は 1 本だけ (太らない)
    let bright_rows = (0..16)
        .filter(|&r| shown.data[r * w..(r + 1) * w].iter().map(|p| p[0]).fold(0.0, f32::max) > 0.9)
        .count();
    assert_eq!(bright_rows, 1, "DATA line should be one row");
    // 出さないときは上端も平坦な灰色のまま
    assert!(plain.data[..w].iter().all(|p| (p[0] - 0.5).abs() < 0.02));
}

#[test]
fn fm_roundtrip_without_noise() {
    let pic = test_picture();
    let mut tape = Tape::new(TapeConfig { noise: 0.0, ..Default::default() });
    let (out, _) = run(&pic, Some(&mut tape), DecoderConfig::default(), 2);
    let (y, pb, pr) = (psnr(&pic, &out, 0), psnr(&pic, &out, 1), psnr(&pic, &out, 2));
    println!("FM PSNR Y {y:.1} Pb {pb:.1} Pr {pr:.1}");
    assert!(y > 35.0 && pb > 35.0 && pr > 35.0);
}

#[test]
fn cal_corrects_channel_mismatch() {
    let pic = test_picture();
    let cfg = TapeConfig { noise: 0.0, gain: [1.08, 0.95], offset: [3.0, -2.0], ..Default::default() };
    let (with_cal, dec) = run(&pic, Some(&mut Tape::new(cfg)), DecoderConfig::default(), 1);
    let (without, _) = run(&pic, Some(&mut Tape::new(cfg)), DecoderConfig { cal: false, ..Default::default() }, 1);
    let (a, b) = (psnr(&pic, &with_cal, 0), psnr(&pic, &without, 0));
    println!("CAL on {a:.1} dB, off {b:.1} dB, measured {:?}", dec.cal());
    assert!(a > 33.0 && a > b + 8.0);
}

#[test]
fn temporal_emphasis_reduces_noise() {
    let pic = Picture::filled(DECODED_WIDTH, DECODED_HEIGHT, [0.5, 0.5, 0.5]);
    let mut tape = Tape::new(TapeConfig { noise: 0.15, ..Default::default() });
    let mut off = DecoderConfig::default();
    off.temporal.enabled = false;
    let mut enc_off = Encoder::new(EncoderConfig { temporal: off.temporal });
    let mut dec_off = Decoder::new(off);
    let mut enc_on = Encoder::new(EncoderConfig::default());
    let mut dec_on = Decoder::new(DecoderConfig::default());
    let (mut p_on, mut p_off) = (None, None);
    for f in 0..8u64 {
        let a = enc_on.encode_frame(&pic).map(|x| x);
        let a = [0, 1].map(|i| tape.process(&a[i], 11, 2 * f + i as u64));
        p_on = Some(dec_on.decode_frame(&a));
        let b = enc_off.encode_frame(&pic);
        let b = [0, 1].map(|i| tape.process(&b[i], 11, 2 * f + i as u64));
        p_off = Some(dec_off.decode_frame(&b));
    }
    let (on, off) = (psnr(&pic, &p_on.unwrap(), 0), psnr(&pic, &p_off.unwrap(), 0));
    println!("noise: temporal emphasis on {on:.1} dB, off {off:.1} dB");
    assert!(on > off + 3.0);
}

#[test]
fn track_split_follows_paper() {
    // 1 本の横線 (フレームの行 0 = 第 1 フィールドの 1 番目のライン) は Sub トラックに載る
    assert_eq!(Track::of_row(0), Track::Sub);
    assert_eq!(Track::Sub.row(0), 0);
    assert_eq!(Track::Main.row(0), 1);
    assert_eq!(CHANNEL_LINES, 262);
    assert!((Y_COMPRESSION - 0.569).abs() < 0.001);
}

/// 縦縞 (水平方向に細かい変化) がある画像。時間軸のずれが輝度の誤差として見える
fn stripes() -> Picture {
    Picture::from_fn(DECODED_WIDTH, DECODED_HEIGHT, |x, _| {
        let v = 0.5 + 0.35 * (x as f32 * 0.15).sin();
        [v, v, v]
    })
}

#[test]
fn tbc_removes_timebase_errors() {
    let pic = stripes();
    let cfg = TapeConfig { noise: 0.0, wow_ns: 600.0, jitter_ns: 4.0, head_jitter_ns: 15.0, skew_ns: 120.0, ..Default::default() };
    let (on, dec) = run(&pic, Some(&mut Tape::new(cfg)), DecoderConfig::default(), 2);
    let (off, _) = run(&pic, Some(&mut Tape::new(cfg)), DecoderConfig { tbc: false, ..Default::default() }, 2);
    let (a, b) = (psnr(&pic, &on, 0), psnr(&pic, &off, 0));
    println!("TBC on {a:.1} dB, off {b:.1} dB, correction rms {:?}", dec.tbc_correction());
    assert!(a > 35.0 && a > b + 10.0);

    // RF ノイズ (FM のクリック) があっても同期の後縁を見誤らない: 時間軸誤差がないときと同じ画質
    let noisy = TapeConfig { noise: 0.03, ..cfg };
    let (on, _) = run(&pic, Some(&mut Tape::new(noisy)), DecoderConfig::default(), 4);
    let (still, _) = run(&pic, Some(&mut Tape::new(TapeConfig { noise: 0.03, ..Default::default() })), DecoderConfig::default(), 4);
    let (a, b) = (psnr(&pic, &on, 0), psnr(&pic, &still, 0));
    println!("with noise: timebase errors {a:.1} dB, none {b:.1} dB");
    assert!(a > b - 1.5);
}

#[test]
fn dropouts_are_concealed() {
    let pic = test_picture();
    let cfg = TapeConfig { noise: 0.0, dropouts_per_field: 40.0, dropout_us: 15.0, ..Default::default() };
    let (on, _) = run(&pic, Some(&mut Tape::new(cfg)), DecoderConfig::default(), 1);
    let (off, _) = run(&pic, Some(&mut Tape::new(cfg)), DecoderConfig { doc: false, ..Default::default() }, 1);
    let (a, b) = (psnr(&pic, &on, 0), psnr(&pic, &off, 0));
    println!("DOC on {a:.1} dB, off {b:.1} dB");
    assert!(a > b + 6.0);
}

#[test]
fn lost_sub_track_halves_resolution_and_drops_pb() {
    let pic = test_picture();
    let cfg = TapeConfig { noise: 0.0, rf_level: [0.0, 1.0], ..Default::default() };
    let (out, dec) = run(&pic, Some(&mut Tape::new(cfg)), DecoderConfig::default(), 1);
    assert_eq!(dec.dead_tracks(), [true, false]);
    let (y, pb, pr) = (psnr(&pic, &out, 0), psnr(&pic, &out, 1), psnr(&pic, &out, 2));
    println!("Sub lost: Y {y:.1} Pb {pb:.1} Pr {pr:.1}");
    // 輝度は相手のトラックから補えるが、Pb は消える
    assert!(y > 35.0 && pr > 35.0 && pb < 25.0);
    let mean_pb: f32 = out.data.iter().map(|&p| rarvs_wvhs::signal::rgb_to_ypbpr(p)[1].abs()).sum::<f32>() / out.data.len() as f32;
    assert!(mean_pb < 0.02, "Pb should be gone: {mean_pb}");
}

/// バッファを使い回す経路 (`*_into`、2 フィールド並列のテープ) は、毎回作り直す経路とビット単位で同じ結果になる
#[test]
fn buffer_reuse_matches_fresh_path() {
    let pic = test_picture();
    let cfg = TapeConfig { jitter_ns: 3.0, head_jitter_ns: 2.0, dropouts_per_field: 20.0, clog_rate: 0.2, ..Default::default() };
    let (mut enc_a, mut enc_b) = (Encoder::new(EncoderConfig::default()), Encoder::new(EncoderConfig::default()));
    let (mut tape_a, mut tape_b) = (Tape::new(cfg), Tape::new(cfg));
    let (mut dec_a, mut dec_b) = (Decoder::new(DecoderConfig::default()), Decoder::new(DecoderConfig::default()));
    let mut rec = [TciField::blank(0), TciField::blank(1)];
    let mut play = [TciField::blank(0), TciField::blank(1)];
    let mut out = Picture { width: 0, height: 0, data: Vec::new() };
    for f in 0..4u64 {
        let a = enc_a.encode_frame(&pic);
        let a = [0, 1].map(|i| tape_a.process(&a[i], 5, 2 * f + i as u64));
        let a = dec_a.decode_frame(&a);
        enc_b.encode_frame_into(&pic, &mut rec);
        tape_b.process_frame_into(&rec, 5, 2 * f, &mut play);
        dec_b.decode_frame_into(&play, &mut out);
        assert!(a.data == out.data, "frame {f} differs");
    }
}
