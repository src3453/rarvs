use super::*;
use rarvs_core::timing::{NTSC, PAL, Standard};

fn input(std: &Standard, field_index: u64) -> SceneInput {
    SceneInput { field_index, timecode: Timecode::from_frame(std, field_index / 2), audio: None }
}

fn text(s: &str) -> OsdElement {
    OsdElement { content: OsdContent::Text(OsdText { text: s.into() }), ..Default::default() }
}

fn with(elements: Vec<OsdElement>) -> OsdParams {
    OsdParams { elements, ..Default::default() }
}

/// 描かれた画素の範囲 (左, 上, 右, 下)
fn ink(o: &Overlay) -> Rect {
    let hit: Vec<_> =
        (0..o.data.len()).filter(|&i| o.data[i][3] > 0.3).map(|i| ((i % o.w) as i32, (i / o.w) as i32)).collect();
    let (x, y) = (hit.iter().map(|p| p.0), hit.iter().map(|p| p.1));
    [x.clone().min().unwrap(), y.clone().min().unwrap(), x.max().unwrap() + 1, y.max().unwrap() + 1]
}

#[test]
fn stages_are_separate_layers() {
    let stages = [OsdMode::Tape, OsdMode::Composite, OsdMode::Capture, OsdMode::Direct];
    for on in stages {
        let mut s = OsdScene::new(&NTSC);
        s.update(&with(vec![OsdElement { stage: on, ..text("PLAY") }]), &input(&NTSC, 0), &Playout::default());
        for stage in stages {
            assert_eq!(s.layer(stage).is_some(), stage == on);
        }
        s.update(&with(vec![]), &input(&NTSC, 1), &Playout::default());
        assert!(s.layer(on).is_none());
    }
}

/// 基準点と画面の % で置いた位置が、方式によらず枠と一致する
#[test]
fn anchors_and_rects() {
    use OsdAnchor::*;
    for std in [&NTSC, &PAL] {
        let (w, h) = std.image_size();
        for (align, valign) in [(Start, End), (End, Start), (Center, Center)] {
            let p = with(vec![OsdElement {
                x: 50.0,
                y: 50.0,
                align,
                valign,
                width: 1.5,
                height: 2.0,
                edge: String::new(),
                bg: "blue".into(),
                ..text("AB\nC")
            }]);
            let mut s = OsdScene::new(std);
            let r = s.rects(&p, &input(std, 0), &Playout::default())[0].unwrap();
            s.update(&p, &input(std, 0), &Playout::default());
            assert_eq!(ink(s.layer(OsdMode::Composite).unwrap()), r);
            let at = |a: OsdAnchor, lo: i32, hi: i32| match a {
                Start => lo + 4,
                Center => (lo + hi) / 2,
                End => hi - 4,
            };
            assert!((at(align, r[0], r[2]) - w as i32 / 2).abs() <= 1, "{r:?}");
            assert!((at(valign, r[1], r[3]) - h as i32 / 2).abs() <= 1, "{r:?}");
        }
    }
}

#[test]
fn blinks_only_when_asked() {
    let mut p = with(vec![OsdElement { blink_hz: 1.0, blink_when: OsdBlinkWhen::BatteryLow, ..text("X") }]);
    let mut s = OsdScene::new(&NTSC);
    let mut lit = |p: &OsdParams, f: u64| {
        s.update(p, &input(&NTSC, f), &Playout::default());
        s.layer(OsdMode::Composite).is_some()
    };
    assert!(lit(&p, 0) && lit(&p, 45));
    p.sim.battery_start = 10.0;
    assert!(lit(&p, 0) && !lit(&p, 45) && lit(&p, 61));
}

fn dots(frames: &[&[&str]]) -> OsdGraphic {
    OsdGraphic {
        id: "g".into(),
        width: frames[0][0].len() as u32,
        height: frames[0].len() as u32,
        palette: vec!["fg".into(), "#00ff00".into()],
        frames: frames.iter().map(|f| f.iter().map(|r| r.to_string()).collect()).collect(),
        ..Default::default()
    }
}

fn graphic(drive: OsdDrive) -> OsdElement {
    OsdElement {
        edge: String::new(),
        content: OsdContent::Graphic(OsdGraphicUse { graphic: "g".into(), drive, ..Default::default() }),
        ..Default::default()
    }
}

/// バッテリーの残量に合わせてコマが変わる
#[test]
fn graphic_follows_the_battery() {
    let mut p = with(vec![graphic(OsdDrive::Battery)]);
    p.graphics = vec![dots(&[&["..."], &["0.."], &["00."], &["000"]])];
    let mut s = OsdScene::new(&NTSC);
    let mut width = |battery: f32| {
        p.sim.battery_start = battery;
        s.update(&p, &input(&NTSC, 0), &Playout::default());
        s.layer(OsdMode::Composite).filter(|o| o.data.iter().any(|v| v[3] > 0.3)).map_or(0, |o| {
            let r = ink(o);
            ((r[2] - r[0]) as f32 / (3.0 * NTSC.sample_aspect())).round() as i32
        })
    };
    assert_eq!([100.0, 67.0, 66.0, 34.0, 33.0, 1.0, 0.0].map(&mut width), [3, 3, 2, 2, 1, 1, 0]);
}

/// 縦横 2 倍の画面では、縁取り・影・余白まで含めて 2 倍に描く
#[test]
fn bigger_screens_scale_everything() {
    let mut p = with(vec![
        OsdElement { x: 20.0, y: 20.0, bg: "blue".into(), shadow: "red".into(), ..text("録画 REC") },
        OsdElement { x: 20.0, y: 60.0, font: "5x7".into(), ..text("PLAY") },
        OsdElement { x: 60.0, y: 60.0, content: OsdContent::Meter(OsdMeter::default()), ..Default::default() },
    ]);
    let rects = |p: &OsdParams, s: Screen| {
        let mut scene = OsdScene::new(s);
        scene.update(p, &input(&NTSC, 0), &Playout::default());
        let all = scene.rects(p, &input(&NTSC, 0), &Playout::default()).into_iter().flatten().collect::<Vec<_>>();
        (all, ink(scene.layer(OsdMode::Composite).unwrap()))
    };
    for size in [1, 2] {
        p.elements.iter_mut().for_each(|e| e.size = size);
        let (w, h) = NTSC.image_size();
        let (small, small_ink) = rects(&p, (&NTSC).into());
        let (big, big_ink) = rects(&p, Screen::interlaced(2 * w, 2 * h, (4, 3), NTSC.field_rate));
        for (a, b) in small.iter().chain([&small_ink]).zip(big.iter().chain([&big_ink])) {
            assert!(a.iter().zip(b).all(|(a, b)| (2 * a - b).abs() <= 8), "{a:?} {b:?}");
        }
    }
}

/// 漢字 ROM の字でも、倍角と字間が枠と描画の両方に効く
#[test]
fn kanji_double_size_and_spacing() {
    let size = |font: &str, e: OsdElement| {
        let p = with(vec![OsdElement { font: font.into(), bg: "blue".into(), bg_pad: 0, edge: String::new(), x: 20.0, y: 20.0, ..e }]);
        let mut s = OsdScene::new(&NTSC);
        let r = s.rects(&p, &input(&NTSC, 0), &Playout::default())[0].unwrap();
        s.update(&p, &input(&NTSC, 0), &Playout::default());
        assert_eq!(ink(s.layer(OsdMode::Composite).unwrap()), r);
        (r[2] - r[0], r[3] - r[1])
    };
    for font in ["", "jiskan16", "jiskan24"] {
        let (w, h) = size(font, text("日月"));
        assert_eq!(h, 24);
        assert_eq!(size(font, OsdElement { height: 2.0, ..text("日月") }), (w, 48));
        assert_eq!(size(font, text("<height=2>日</height>月")), (w, 48));
        assert!((size(font, OsdElement { width: 2.0, ..text("日月") }).0 - 2 * w).abs() <= 1);
        let gap = (8.0 * 1.5 * NTSC.sample_aspect()).round() as i32;
        assert_eq!(size(font, OsdElement { letter_spacing: 8.0, ..text("日月") }).0, w + gap);
    }
}

/// どの補間でも、隣り合う 2 色の境目が透けない
#[test]
fn colour_seams_stay_opaque() {
    for smoothing in OsdSmoothing::ALL {
        let e = OsdElement { size: 1, width: 0.77, smoothing, smoothing_scale: 5, ..graphic(OsdDrive::Fixed) };
        let mut p = with(vec![e]);
        p.graphics = vec![dots(&[&["00000000", "00011100", "00111000", "01110000", "00000000"]])];
        let mut s = OsdScene::new(&NTSC);
        let r = s.rects(&p, &input(&NTSC, 0), &Playout::default())[0].unwrap();
        s.update(&p, &input(&NTSC, 0), &Playout::default());
        let o = s.layer(OsdMode::Composite).unwrap();
        for y in r[1] + 2..r[3] - 2 {
            for x in r[0] + 2..r[2] - 2 {
                assert!(o.data[y as usize * o.w + x as usize][3] > 0.999, "{smoothing:?} ({x}, {y})");
            }
        }
    }
}

#[test]
fn meter_shows_the_audio_level() {
    let m = OsdMeter {
        segments: 0,
        length: 40,
        color_off: String::new(),
        color_high: "red".into(),
        peak_hold: false,
        gap: 4,
        ..Default::default()
    };
    let p = with(vec![OsdElement { edge: String::new(), content: OsdContent::Meter(m), ..Default::default() }]);
    let rect = OsdScene::new(&NTSC).rects(&p, &input(&NTSC, 0), &Playout::default())[0].unwrap();
    let mut s = OsdScene::new(&NTSC);
    // 左 -20 dB (半分)、右は無音
    s.update(&p, &SceneInput { audio: Some([0.1, 0.0]), ..input(&NTSC, 0) }, &Playout::default());
    let r = ink(s.layer(OsdMode::Composite).unwrap());
    assert!(((r[2] - r[0]) * 2 - (rect[2] - rect[0])).abs() <= 6, "{r:?} {rect:?}");
    assert!(r[3] < (rect[1] + rect[3]) / 2, "{r:?} {rect:?}");
}

#[test]
fn tape_and_battery_run_down() {
    let mut p = with(vec![]);
    (p.sim.tape_minutes, p.sim.tape_used, p.sim.rate) = (120.0, 0.0, 60.0);
    let at = |sec: f32| {
        let i = input(&NTSC, (sec * NTSC.field_rate) as u64);
        State::new(&p, &i, &Playout::default(), &(&NTSC).into(), Ballistics::default(), Ballistics::default())
    };
    assert!(at(0.0).tape == 1.0 && at(0.0).battery == 1.0);
    assert!((at(60.0).tape - 0.5).abs() < 0.01);
    assert!(at(100.0).battery == 0.0 && at(130.0).tape == 0.0 && at(116.0).tape_low);
}

/// 範囲外・壊れた値でも落ちない
#[test]
fn hostile_values_are_harmless() {
    let mut elements = vec![];
    for v in [f32::NAN, f32::INFINITY, -1e30, 1e30, 0.0] {
        for content in [
            OsdContent::Text(OsdText { text: "AAAA {remain} <pos=99999,99999>B".into() }),
            OsdContent::Graphic(OsdGraphicUse { graphic: "g".into(), drive: OsdDrive::Animate, frame: 99, fps: v }),
            OsdContent::Meter(OsdMeter {
                length: u32::MAX,
                segments: u32::MAX,
                thickness: 0,
                gap: 9999,
                min_db: v,
                high_from: v,
                ..Default::default()
            }),
        ] {
            elements.push(OsdElement {
                x: v,
                y: v,
                width: v,
                height: v,
                letter_spacing: v,
                line_spacing: v,
                size: 99,
                opacity: v,
                blink_hz: v,
                blink_duty: v,
                edge_width: 999,
                shadow_offset: 999,
                shadow: "red".into(),
                bg: "red".into(),
                bg_pad: u32::MAX,
                content,
                ..Default::default()
            });
        }
    }
    let mut p = with(elements);
    p.graphics = vec![OsdGraphic { width: 9999, frames: vec![vec!["0あz".into()], vec![]], height: 3, ..dots(&[&["0"]]) }];
    p.sim = OsdSim { tape_minutes: f32::NAN, tape_used: 1e30, rate: f32::NAN, battery_minutes: 0.0, ..Default::default() };
    let mut s = OsdScene::new(&NTSC);
    for f in [0, 1, 1000] {
        s.rects(&p, &input(&NTSC, f), &Playout::default());
        s.update(&p, &input(&NTSC, f), &Playout::default());
    }
}

fn paged(elements: Vec<OsdElement>) -> OsdParams {
    OsdParams { pages: vec![OsdPage { elements, ..Default::default() }], ..Default::default() }
}

fn view(amount: f32, age: f64) -> Playout {
    Playout { pages: vec![crate::director::PageView { page: 0, amount, leaving: false, age }], ..Default::default() }
}

fn block(w: f32, h: f32) -> OsdElement {
    let content = OsdContent::Box(OsdBox { w, h });
    OsdElement { x: 25.0, y: 50.0, edge: String::new(), content, ..Default::default() }
}

/// ページの要素は、選ばれたときだけ、いつも出す要素の手前に出る
#[test]
fn pages_are_drawn_over_the_common_elements() {
    let mut p = paged(vec![OsdElement { color: "red".into(), ..block(50.0, 20.0) }]);
    p.elements = vec![OsdElement { color: "blue".into(), ..block(50.0, 20.0) }];
    let mut s = OsdScene::new(&NTSC);
    let (w, h) = NTSC.image_size();
    let mut at = |v: &Playout| {
        s.update(&p, &input(&NTSC, 0), v);
        s.layer(OsdMode::Composite).unwrap().data[h * 6 / 10 * w + w / 2]
    };
    assert_eq!(at(&Playout::default()), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(at(&view(1.0, 0.0)), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(at(&Playout::default()), [0.0, 0.0, 1.0, 1.0]);
}

/// 四角は画面の % の大きさで、枠と一致する
#[test]
fn boxes_have_the_given_size() {
    let hd = Screen::progressive(1920, 1080, (16, 9), 30.0);
    for screen in [Screen::from(&NTSC), Screen::from(&PAL), hd] {
        let p = with(vec![block(50.0, 25.0)]);
        let mut s = OsdScene::new(screen);
        s.update(&p, &input(&NTSC, 0), &Playout::default());
        let r = s.rects(&p, &input(&NTSC, 0), &Playout::default())[0].unwrap();
        let got = ink(s.layer(OsdMode::Composite).unwrap());
        assert!(got.iter().zip(r).all(|(a, b)| (a - b).abs() <= 1), "{got:?} {r:?}");
        assert!((r[2] - r[0] - screen.width as i32 / 2).abs() <= 1 && (r[3] - r[1] - screen.height as i32 / 4).abs() <= 1);
    }
}

#[test]
fn transitions_move_fade_and_uncover() {
    let (w, h) = NTSC.image_size();
    let (w, h) = (w as i32, h as i32);
    let draw = |kind| {
        let mut p = paged(vec![block(50.0, 25.0)]);
        p.pages[0].enter.kind = kind;
        let mut s = OsdScene::new(&NTSC);
        s.update(&p, &input(&NTSC, 0), &view(0.5, 0.0));
        let o = s.layer(OsdMode::Composite).unwrap();
        (ink(o), o.data.iter().map(|p| p[3]).fold(0.0, f32::max))
    };
    use OsdTransitionKind::*;
    let near = |a: i32, b: i32| (a - b).abs() <= 1;
    let (rest, full) = draw(Cut);
    assert_eq!(full, 1.0);
    let (r, a) = draw(Fade);
    assert!(r == rest && (a - 0.5).abs() < 1e-3);
    // 半分まで進むと、残りは画面の 1/4
    assert!(near(draw(Left).0[2], rest[2] - w / 4) && near(draw(Right).0[0], rest[0] + w / 4));
    assert!(near(draw(Top).0[1], rest[1] - h / 4) && near(draw(Bottom).0[1], rest[1] + h / 4));
    let r = draw(Wipe).0;
    assert!(near(r[0], rest[0]) && near(r[2], (rest[0] + rest[2]) / 2));
}

/// 流れる要素は端の外から入り、画面より長くても最後まで出て、くり返す
#[test]
fn scrolling_text_crosses_the_screen() {
    let w = NTSC.image_size().0 as i32;
    let long = OsdElement { scroll: OsdScroll::Left, scroll_speed: 100.0, edge: String::new(), ..text(&"█".repeat(80)) };
    let mut p = paged(vec![long.clone()]);
    let mut s = OsdScene::new(&NTSC);
    let r = s.rects(&with(vec![long]), &input(&NTSC, 0), &Playout::default())[0].unwrap();
    let length = (r[2] - r[0]) as f64 / w as f64;
    assert!(length > 1.5, "{length}");
    let mut at = |p: &OsdParams, age: f64| {
        s.update(p, &input(&NTSC, 0), &view(1.0, age));
        s.layer(OsdMode::Composite).filter(|o| o.data.iter().any(|p| p[3] > 0.3)).map(ink)
    };
    assert_eq!(at(&p, 0.0), None);
    assert!((at(&p, 0.5).unwrap()[0] - w / 2).abs() <= 2);
    // 頭が左へ出ても、後ろが続く
    assert_eq!(at(&p, 1.2).map(|r| (r[0], r[2])), Some((0, w)));
    assert!((at(&p, length + 0.5).unwrap()[2] - w / 2).abs() <= 2);
    assert!((at(&p, length + 1.5).unwrap()[0] - w / 2).abs() <= 2);
    p.pages[0].elements[0].scroll_repeat = false;
    assert_eq!(at(&p, length + 1.5), None);
}

/// スクリプトの値と、いまの時刻を差し込める
#[test]
fn values_and_the_wall_clock() {
    let texts = |s: &str, playout: &Playout| {
        let p = with(vec![text(s)]);
        let i = input(&NTSC, 0);
        let state = State::new(&p, &i, playout, &(&NTSC).into(), Ballistics::default(), Ballistics::default());
        let Some(Drawing::Text(g)) = OsdScene::new(&NTSC).drawing(&p, &p.elements[0], &state) else { return String::new() };
        g.iter().map(|g| g.ch).collect()
    };
    let vars = [("name".to_string(), "山田 <b>".to_string())].into();
    let playout = Playout { vars: Arc::new(vars), now: Some(86_400 + 3600 * 9 + 60 * 5), ..Default::default() };
    assert_eq!(texts("[{var:name}{var:other}]", &playout), "[山田 <b>]");
    assert_eq!(texts("{time}", &playout), "09:05:00");
    // 値の中の改行も行を分ける
    let p = with(vec![text("{var:lines}")]);
    let i = input(&NTSC, 0);
    let playout = Playout { vars: Arc::new([("lines".to_string(), "A\r\nB".to_string())].into()), ..Default::default() };
    let state = State::new(&p, &i, &playout, &(&NTSC).into(), Ballistics::default(), Ballistics::default());
    let Some(Drawing::Text(g)) = OsdScene::new(&NTSC).drawing(&p, &p.elements[0], &state) else { panic!() };
    assert_eq!(g.iter().map(|g| g.ch).collect::<String>(), "AB");
    assert!(g[1].y > g[0].y && g[1].x == g[0].x);
    assert_eq!(texts("{time}", &Playout::default()), "14:30:00");
}

#[cfg(feature = "image")]
#[test]
fn pictures_keep_their_shape() {
    let path = std::env::temp_dir().join(format!("rarvs-osd-{}.png", std::process::id()));
    image::RgbaImage::from_pixel(40, 20, image::Rgba([0, 255, 0, 255])).save(&path).unwrap();
    let content = OsdContent::Image(OsdImage { path: path.to_string_lossy().into(), h: 25.0 });
    let p = with(vec![OsdElement { edge: String::new(), content, ..Default::default() }]);
    let mut s = OsdScene::new(Screen::progressive(1920, 1080, (16, 9), 30.0));
    s.update(&p, &input(&NTSC, 0), &Playout::default());
    let r = ink(s.layer(OsdMode::Composite).unwrap());
    std::fs::remove_file(&path).unwrap();
    assert_eq!((r[2] - r[0], r[3] - r[1]), (540, 270));
    let missing = OsdContent::Image(OsdImage { path: "no-such-file.png".into(), ..Default::default() });
    s.update(&with(vec![OsdElement { content: missing, ..Default::default() }]), &input(&NTSC, 0), &Playout::default());
    assert!(s.layer(OsdMode::Composite).is_none());
}
