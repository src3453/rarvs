use super::*;

const DT: f32 = 1.0 / 60.0;
/// A host without HDR and motion blur.
const GAME: Features = Features(31);

fn still() -> Input {
    Input { dt: DT, on_ground: true, ..Input::default() }
}

fn camera(change: impl FnOnce(&mut Settings)) -> Camera {
    let mut s = Settings::default();
    change(&mut s);
    Camera::new(s, GAME, 1)
}

/// Mean speed of the picture [degrees / s] over ten seconds.
fn wobble(camera: &mut Camera, input: Input) -> f32 {
    let (mut sum, mut last) = (0.0, *camera.step(&input));
    for _ in 0..600 {
        let now = *camera.step(&input);
        sum += (now.pitch - last.pitch).hypot(now.yaw - last.yaw);
        last = now;
    }
    sum / 10.0
}

#[test]
fn walking_shakes_and_the_stabiliser_helps() {
    let walk = Input { ground_speed: 3.8, ..still() };
    let free = wobble(&mut camera(|s| s.steady = false), walk);
    assert!(free > 2.0 * wobble(&mut camera(|s| s.steady = false), still()));
    let steady = wobble(&mut camera(|_| {}), walk);
    assert!(steady < 0.5 * free, "{steady} of {free}");
    assert_eq!(wobble(&mut camera(|s| s.hand_shake = 0.0), walk), 0.0);
}

#[test]
fn the_stabiliser_moves_the_dirt() {
    let walk = |frame: i32| Input { ground_speed: 3.8, aim_yaw: frame as f32 * 0.05, ..still() };
    let mut off = camera(|s| s.steady = false);
    let mut on = camera(|_| {});
    let mut most = 0.0f32;
    for frame in 0..300 {
        let (off, on) = (*off.step(&walk(frame)), *on.step(&walk(frame)));
        assert_eq!((off.lens_x.abs(), off.lens_y.abs()), (0.0, 0.0));
        // Both have the same hand, so the difference is the stabiliser. What looks
        // further right and up shows the lens further left and down.
        let half = (on.fov.to_radians() / 2.0).tan() * 0.75;
        assert!((on.lens_x * half + (on.yaw - off.yaw).to_radians().tan()).abs() < 1e-3);
        assert!((on.lens_y * half - (on.pitch - off.pitch).to_radians().tan()).abs() < 1e-3);
        most = most.max(on.lens_x.hypot(on.lens_y));
    }
    assert!(most > 0.03 && most < 0.2, "{most}");
}

#[test]
fn the_view_lags_behind_a_turn() {
    // To the right and up, across the end of the circle.
    let mut c = camera(|s| s.steady = false);
    c.step(&Input { aim_yaw: 178.0, ..still() });
    let out = *c.step(&Input { aim_yaw: -178.0, aim_pitch: 4.0, ..still() });
    assert!(out.yaw < -2.0 && out.pitch < -2.0, "{out:?}");
    for _ in 0..120 {
        c.step(&Input { aim_yaw: -178.0, aim_pitch: 4.0, ..still() });
    }
    assert!(c.output().yaw.abs() < 1.5 && c.output().pitch.abs() < 1.5);
}

#[test]
fn a_landing_kicks_once() {
    let mut c = camera(|_| {});
    c.step(&still());
    c.step(&Input { on_ground: false, fall_speed: 8.0, ..still() });
    c.take_mic();
    c.step(&still());
    assert!(c.take_mic().bump > 0.3 && c.take_mic().bump == 0.0);
    let lowest = (0..30).map(|_| c.step(&still()).down).fold(0.0, f32::max);
    assert!(lowest > 0.005, "{lowest}");
}

#[test]
fn zooms_from_end_to_end() {
    let mut c = camera(|s| s.digital_zoom = 2.0);
    let long = Input { zoom: 1.0, ..still() };
    for _ in 0..(3.55 / DT) as usize {
        c.step(&long);
    }
    // The lens ends at 12x, the digital zoom at 24x.
    assert!((c.output().magnification - 12.0).abs() < 1.0, "{:?}", c.output());
    for _ in 0..200 {
        c.step(&long);
    }
    let out = *c.output();
    assert!((out.magnification - 24.0).abs() < 1e-3 && (out.digital - 2.0).abs() < 1e-3);
    assert_eq!(c.take_mic().motor, 0.0);
    let tangent = |fov: f32| (fov.to_radians() / 2.0).tan();
    assert!((tangent(60.0) / tangent(out.fov) - 12.0).abs() < 0.3);
    for _ in 0..600 {
        c.step(&Input { zoom: -1.0, ..still() });
    }
    assert_eq!(c.output().magnification, 1.0);
}

fn probes(metres: f32, light: f32) -> [Probe; 9] {
    [Probe { metres, light }; 9]
}

#[test]
fn focuses_on_what_is_there() {
    for (seed, metres) in [(1, 0.5), (2, 1.0), (3, 3.0), (4, 20.0)] {
        let mut c = Camera::new(Settings { hunt: 0.0, ..Settings::default() }, GAME, seed);
        c.set_probes(&probes(metres, 0.5));
        c.step(&still());
        assert!(c.output().searching);
        for _ in 0..600 {
            c.step(&still());
        }
        let out = c.output();
        let blur = (out.focus - 1.0 / metres).abs() * out.blur;
        assert!(!out.searching && blur < 0.004, "{metres} m: {out:?}");
        // A new subject, and it goes again.
        c.set_probes(&probes(0.3, 0.5));
        assert!((0..60).any(|_| c.step(&still()).searching));
    }
}

#[test]
fn the_autofocus_can_be_faster_or_slower() {
    let time = |speed: f32, metres: f32| {
        let mut sum = 0;
        for seed in 0..20 {
            let mut c = Camera::new(Settings { hunt: 0.0, focus_speed: speed, ..Settings::default() }, GAME, seed);
            c.set_probes(&probes(metres, 0.5));
            c.step(&still());
            let frames = (1..6000).find(|_| !c.step(&still()).searching).unwrap();
            let out = c.output();
            assert!((out.focus - 1.0 / metres).abs() * out.blur < 0.006, "{speed} % {metres} m: {out:?}");
            sum += frames;
        }
        sum as f32 / 20.0 / 60.0
    };
    for metres in [0.5, 2.0, 20.0] {
        let (slow, usual, fast, fastest) = (time(25.0, metres), time(100.0, metres), time(200.0, metres), time(500.0, metres));
        println!("{metres} m: {slow:.2} {usual:.2} {fast:.2} {fastest:.2} s");
        assert!(slow > 2.5 * usual && fast < 0.7 * usual && fastest < 0.4 * usual);
    }
}

#[test]
fn the_focus_can_be_set_by_hand() {
    let mut c = camera(|s| (s.manual_focus, s.osd) = (true, 1));
    let turn = |c: &mut Camera, focus: f32, frames: usize| {
        for _ in 0..frames {
            c.step(&Input { focus, ..still() });
        }
        for _ in 0..60 {
            c.step(&still());
        }
        *c.output()
    };
    c.set_probes(&probes(0.5, 0.5));
    // It stays where it is, however blurred the picture gets.
    let start = turn(&mut c, 0.0, 600);
    assert!(!start.searching && (start.focus - 1.0 / 3.0).abs() < 1e-6 && start.blur > 0.0, "{start:?}");
    assert!(!c.osd((754, 480)).unwrap().display.contains("FOCUS"));
    let near = turn(&mut c, -1.0, 4);
    assert!(near.focus > 1.0 && c.osd((754, 480)).unwrap().display.contains("FOCUS 0."), "{near:?}");
    assert!(c.osd((754, 480)).unwrap().display.contains(">MF<"));
    // From one end to the other, and no further.
    let nearest = turn(&mut c, -1.0, 300).focus;
    assert!((nearest - 10.0).abs() < 0.01, "{nearest}");
    assert!(turn(&mut c, 1.0, 300).focus < 0.001);
    // The autofocus once, and what it found stays when the subject goes.
    c.refocus();
    assert!(c.step(&still()).searching);
    let found = turn(&mut c, 0.0, 600);
    assert!(!found.searching && (found.focus - 2.0).abs() * found.blur < 0.004, "{found:?}");
    c.set_probes(&probes(5.0, 0.5));
    assert_eq!(turn(&mut c, 0.0, 600).focus, found.focus);
    // Put away and taken up again; the ring stops a search.
    c.rest();
    c.set_probes(&probes(5.0, 0.5));
    assert_eq!(turn(&mut c, 0.0, 60).focus, found.focus);
    c.refocus();
    c.step(&still());
    assert!(!c.step(&Input { focus: 0.1, ..still() }).searching);
    // Back to automatic.
    c.set_settings(Settings { hunt: 0.0, ..Settings::default() });
    let out = turn(&mut c, 1.0, 600);
    assert!(!out.searching && (out.focus - 0.2).abs() * out.blur < 0.004, "{out:?}");
}

#[test]
fn the_autofocus_can_look_at_everything() {
    // Something near in the middle of a wall far behind it.
    let mut scene = probes(5.0, 0.5);
    scene[0].metres = 0.6;
    for (whole, wanted) in [(false, 1.0 / 0.6), (true, 0.2)] {
        // The nine points of the frame in the middle all see what is near.
        let seen = if whole { scene } else { probes(0.6, 0.5) };
        let mut c = camera(|s| (s.af_whole, s.hunt) = (whole, 0.0));
        c.set_probes(&seen);
        for _ in 0..900 {
            c.step(&still());
        }
        let out = c.output();
        assert!(!out.searching && (out.focus - wanted).abs() * out.blur < 0.004, "{out:?}");
        assert!((out.af_reach > 0.5) == whole);
    }
}

#[test]
fn lamps_help_the_autofocus() {
    let contrast = |change: fn(&mut Settings)| {
        let mut c = camera(change);
        c.step(&still());
        c.set_probes(&probes(2.0, 0.0));
        c.focus.look(&probes(2.0, 0.0), |_| 0.0);
        let dark = c.step(&still()).searching;
        (dark, *c.output())
    };
    assert_eq!(contrast(|_| {}).1.light, 0.0);
    let lit = contrast(|s| s.light = true).1;
    assert!(lit.light == 1.0 && lit.infrared == 0.0);
    let night = contrast(|s| s.night = true).1;
    assert!(night.infrared == 1.0 && night.night);
    assert!(exposure::LIGHT.at(1.0) > exposure::LIGHT.at(4.0) && exposure::LIGHT.at(50.0) == 0.0);
}

/// Films something of this brightness, seeing each picture a few frames late.
fn film(c: &mut Camera, scene: f32, frames: usize) -> f32 {
    let mut late = std::collections::VecDeque::from([scene.min(1.0); 4]);
    for _ in 0..frames {
        let level = late.pop_front();
        let gain = c.step(&Input { level, ..still() }).gain;
        late.push_back((scene * gain).min(1.0));
    }
    c.output().gain
}

#[test]
fn exposure_settles() {
    let mut c = camera(|_| {});
    assert!((film(&mut c, 0.17, 300) - 1.0).abs() < 0.05);
    let dark = film(&mut c, 0.02, 600);
    assert!(dark > 2.0 && dark < 4.01 && c.output().noise > 0.0, "{dark}");
    assert!((film(&mut c, 0.02, 60) - dark).abs() < 0.02);
    let bright = film(&mut c, 0.8, 600);
    assert!(bright < 0.6 && c.output().noise == 0.0, "{bright}");
    // Without a measurement it stays.
    c.step(&still());
    assert!((c.output().gain - bright).abs() < 1e-3);

    let mut night = camera(|s| s.night = true);
    assert!(film(&mut night, 0.001, 600) > 50.0);
    assert!((film(&mut night, 0.8, 600) - 2.4).abs() < 0.01);
    let mut fixed = camera(|s| s.auto_exposure = false);
    assert_eq!(film(&mut fixed, 0.01, 60), 1.0);
}

#[test]
fn the_display_shows_what_is_on() {
    let mut c = camera(|s| (s.light, s.night, s.clock) = (true, true, 2));
    c.step(&Input { recording: true, tape_seconds: Some(3725.0), zoom: 1.0, ..still() });
    let osd = c.osd((754, 480)).unwrap();
    for part in ["REC", "1:02:05", "NIGHTVISION", "LIGHT", "110min", "<pos=377,176>", "■"] {
        assert!(osd.display.contains(part), "{part} in {}", osd.display);
    }
    assert!(osd.stamp.ends_with("OCT. 31 1998"));
    // In PAL the same places are further down.
    assert!(c.osd((768, 576)).unwrap().display.contains("<pos=57,48>"));
    c.set_settings(Settings { osd: 0, ..Settings::default() });
    assert!(c.osd((754, 480)).is_none());
}

#[test]
fn the_display_can_be_chosen() {
    let show = |json: &str| {
        let mut c = Camera::new(Settings::from_json(json).unwrap(), Features::ALL, 1);
        c.step(&Input { recording: true, tape_seconds: Some(61.0), ..still() });
        c.osd((754, 480)).unwrap()
    };
    let all = show("{}").display;
    assert!(all.contains("min") && all.contains("0:01:01") && all.contains("steadyshot") && all.contains("SP"));
    let less = show(r#"{"osd_battery":false,"osd_tape":false,"osd_steady":false,"osd_date":false}"#);
    assert!(!less.display.contains("min") && !less.display.contains("steadyshot") && less.display.contains("0:01:01"));
    assert!(less.stamp.is_empty());

    let own = show(r#"{"osd":3,"clock":2,"osd_text":"<pos=10,20>{counter} CAM 1\n{light}\n{night}","osd_tape_text":"{Y}/{M}/{D}\n{h}:{m}"}"#);
    assert_eq!((own.display.as_str(), own.stamp.as_str()), ("<pos=10,20>0:01:01 CAM 1\n", "1998/10/31\n21:34"));
    // Where the user starts from shows the same.
    let first = show(r#"{"osd":3,"light":true,"ae_whole":false,"iris":2.8,"clock":2}"#);
    for part in ["battery_full", "110min", "REC</color>", "0:01:01", "119min", "steadyshot", "LIGHT\nF2.8\nSPOT AE\n"] {
        let part = part.replace("REC</color>", "</color> REC");
        assert!(first.display.contains(&part), "{part} in {}", first.display);
    }
    assert_eq!(first.stamp, show(r#"{"clock":2}"#).stamp);
    let long = Settings::from_json(&format!(r#"{{"osd_text":"{}"}}"#, "あ".repeat(9000))).unwrap();
    assert_eq!(long.osd_text.unwrap().chars().count(), 4000);
}

/// Every word comes in both languages, and the built-in font can draw it.
#[test]
fn the_display_speaks_japanese() {
    let face = rarvs_composite::osd::face::vcr(1.0);
    let show = |japanese: bool, s: &str| {
        let s = format!(r#"{{"osd_japanese":{japanese},"ae_whole":false,"manual_focus":true,"clock":2,{s}}}"#);
        let mut c = Camera::new(Settings::from_json(&s).unwrap(), Features::ALL, 1);
        c.step(&still());
        let new = Settings { iris: if c.settings().iris > 0.0 { 0.0 } else { 2.8 }, ..c.settings().clone() };
        c.set_settings(new);
        c.step(&Input { recording: s.contains("light"), focus: 1.0, ..still() });
        c.osd((754, 480)).unwrap().display
    };
    for (settings, japanese, english) in [
        (r#""night":true"#, ["ｽﾀﾝﾊﾞｲ", "110分", "ﾅｲﾄﾋﾞｼﾞｮﾝ", "ｽﾎﾟｯﾄ ｿｯｺｳ", "ｼﾎﾞﾘ ｶｲﾎｳ"], ["STBY", "110min", "NIGHTVISION", "SPOT AE", "IRIS OPEN"]),
        (r#""light":true,"iris":2.8"#, ["ﾛｸｶﾞ", "120分", "ﾗｲﾄ", "ﾋﾟﾝﾄ ", "ｼﾎﾞﾘ ｼﾞﾄﾞｳ"], ["REC", "120min", "LIGHT", "FOCUS ", "IRIS AUTO"]),
    ] {
        // The items, and the text that the user starts from.
        for osd in [1, 3] {
            let settings = format!(r#"{settings},"osd":{osd}"#);
            for (on, words, others) in [(true, japanese, english), (false, english, japanese)] {
                let text = show(on, &settings);
                for (word, other) in words.iter().zip(others) {
                    assert!(text.contains(word) && !text.contains(other), "{word} {other} in {text}");
                }
                assert!(text.chars().all(|c| c == '\n' || face.has(c)), "{text}");
            }
        }
    }
}

#[test]
fn the_light_empties_the_battery() {
    let minutes = |light| {
        let mut c = camera(|s| s.light = light);
        for _ in 0..60 * 60 * 10 {
            c.step(&still());
        }
        c.osd((754, 480)).unwrap().display
    };
    assert!(minutes(false).contains(" 100min") || minutes(false).contains(" 101min"));
    assert!(minutes(true).contains(" 92min") || minutes(true).contains(" 93min"));
}

#[test]
fn survives_nonsense() {
    let mut c = Camera::new(Settings::from_json(r#"{"zoom_max":1e30,"fov_wide":-5,"month":99}"#).unwrap(), Features::ALL, 1);
    for v in [f32::NAN, f32::INFINITY, -1e30, 1e30] {
        c.set_probes(&probes(v, v));
        let all = Input {
            dt: v, aim_pitch: v, aim_yaw: v, ground_speed: v, fall_speed: v, air_speed: v, facing: v, zoom: v, focus: v,
            level: Some(v), impact: v, clock: v as f64, tape_seconds: Some(v as f64), ..Input::default()
        };
        for input in [all, still(), Input { on_ground: true, ..all }] {
            let out = *c.step(&input);
            for n in [out.pitch, out.yaw, out.roll, out.down, out.fov, out.focus, out.blur, out.gain, out.noise] {
                assert!(n.is_finite(), "{v}: {out:?}");
            }
            c.osd((754, 480));
        }
    }
    assert!(Settings::from_json(r#"{"no_such":1}"#).is_err());
}

#[test]
fn a_full_host_gets_more_and_a_poor_one_less() {
    let mut full = Camera::new(Settings::default(), Features::ALL, 1);
    assert!((full.step(&still()).shutter - 1.0 / 60.0).abs() < 1e-6);
    let slow = Settings { motion_blur: 200.0, ..Settings::default() };
    assert!((Camera::new(slow, Features::ALL, 1).step(&still()).shutter - 1.0 / 30.0).abs() < 1e-6);
    // The sun outside: the iris closes, then the shutter gets shorter.
    let mut gain = 1.0;
    for _ in 0..900 {
        gain = full.step(&Input { level: Some(200.0 * gain), ..still() }).gain;
    }
    assert!(gain < 0.03 && full.output().shutter < 1.0 / 100.0, "{:?}", full.output());

    let s = Settings { night: true, light: true, digital_zoom: 4.0, ..Settings::default() };
    let mut poor = Camera::new(s, Features(0), 1);
    let out = *poor.step(&still());
    let expected = Output { pitch: out.pitch, yaw: out.yaw, roll: out.roll, fov: out.fov, focus: out.focus,
        magnification: 1.0, digital: 1.0, gain: 1.0, iris: 1.0, iris_blades: 2, shock_time: 1.0, af_reach: out.af_reach, ..Output::default() };
    assert_eq!(out, expected);
    assert!(!poor.osd((754, 480)).unwrap().display.contains("LIGHT"));
}

#[test]
fn the_iris_can_be_set() {
    let run = |iris: f32, auto: bool, scene: f32| {
        let s = Settings { iris, auto_exposure: auto, ..Settings::default() };
        let mut c = Camera::new(s, Features(Features::ALL.0 & !Features::HDR), 1);
        c.set_probes(&probes(3.0, 0.5));
        film(&mut c, scene, 600);
        (*c.output(), c.osd((754, 480)).unwrap().display)
    };
    // By hand alone: two stops, a quarter of the light and half the blur.
    let ((open, _), (closed, text)) = (run(1.6, false, 0.2), run(3.2, false, 0.2));
    assert!((open.gain - 1.0).abs() < 1e-6 && (closed.gain - 0.25).abs() < 1e-6 && closed.noise == 0.0);
    assert!(closed.iris == 0.5 && text.contains("F3.2"), "{closed:?} {text}");
    // The focus differs a little, and the angle of view with it.
    assert!((closed.blur / open.blur - 0.5).abs() < 0.02, "{open:?} {closed:?}");
    // The amplifier makes up for it, with noise, and the shutter for too much light.
    let ((auto, text), (kept, _)) = (run(0.0, true, 0.2), run(5.6, true, 0.2));
    assert!((kept.gain / auto.gain - 1.0).abs() < 0.02 && kept.noise > auto.noise && !text.contains('F'), "{auto:?} {kept:?}");
    let (bright, _) = run(1.6, true, 0.9);
    assert!(bright.gain < 0.8 && bright.iris == 1.0 && (bright.shutter * 60.0 - bright.gain).abs() < 1e-3);
    // As far as it goes.
    assert!(run(16.0, true, 0.05).0.gain < 0.17);
    // Night vision needs all the light.
    let mut night = camera(|s| (s.iris, s.night) = (16.0, true));
    assert_eq!(night.step(&still()).iris, 1.0);
}

#[test]
fn hdr_can_come_and_go() {
    let mut c = Camera::new(Settings::default(), Features(Features::ALL.0 & !Features::HDR), 1);
    let mut gain = |hdr: bool| {
        c.set_hdr(hdr);
        film(&mut c, 20.0, 600);
        c.output().gain
    };
    // What is brighter than white can be turned down further.
    let (clipped, hdr, again) = (gain(false), gain(true), gain(false));
    assert!(hdr < 0.2 && clipped > 0.3 && again == clipped, "{clipped} {hdr} {again}");
}

#[test]
fn the_iris_has_as_many_blades_as_set() {
    let blades = |json: &str| Camera::new(Settings::from_json(json).unwrap(), Features::ALL, 1).step(&still()).iris_blades;
    assert_eq!(blades("{}"), 2);
    assert_eq!(blades(r#"{"iris_blades":6}"#), 6);
    assert_eq!((blades(r#"{"iris_blades":0}"#), blades(r#"{"iris_blades":99}"#)), (2, 12));
}

#[test]
fn a_new_iris_is_shown_for_a_moment() {
    let mut c = camera(|_| {});
    let mut shown = |iris: f32, frames: usize| {
        c.set_settings(Settings { iris, ..Settings::default() });
        for _ in 0..frames {
            c.step(&still());
        }
        c.osd((754, 480)).unwrap().display
    };
    assert!(!shown(0.0, 10).contains("IRIS"));
    assert!(shown(2.8, 5).contains("IRIS F2.8"));
    // Then only the small sign is left.
    let later = shown(2.8, 180);
    assert!(!later.contains("IRIS") && later.contains("F2.8"));
    assert!(shown(0.0, 5).contains("IRIS AUTO"));
    assert!(!shown(0.0, 180).contains("IRIS"));
}

#[test]
fn hard_hits_reach_the_tape_once() {
    // Falls until the ground stops it at this speed [m/s].
    let land = |shock: f32, speed: f32| {
        let mut c = camera(|s| s.shock = shock);
        for i in 0..=20 {
            let v = speed * i as f32 / 20.0;
            assert_eq!(c.step(&Input { on_ground: false, fall_speed: v, air_speed: v, ..still() }).shock, 0.0);
        }
        let hit = c.step(&still()).shock;
        assert_eq!(c.step(&still()).shock, 0.0);
        hit
    };
    // A jump on the spot does nothing.
    assert_eq!(land(100.0, 3.8), 0.0);
    let (low, high) = (land(100.0, 6.5), land(100.0, 11.0));
    assert!(low > 0.1 && low < 0.4 && high > 0.5 && high < 0.9, "{low} {high}");
    assert_eq!((land(0.0, 14.0), land(200.0, 14.0)), (0.0, 1.0));

    let mut c = camera(|_| {});
    // Braking hard is no crash, a wall is.
    for i in 0..=30 {
        assert_eq!(c.step(&Input { air_speed: 20.0 - 0.5 * i as f32, ..still() }).shock, 0.0);
    }
    c.step(&Input { air_speed: 20.0, ..still() });
    assert_eq!(c.step(&still()).shock, 1.0);
    assert_eq!(c.step(&Input { impact: 0.4, ..still() }).shock, 0.4);
    // Taken up again elsewhere.
    c.step(&Input { air_speed: 20.0, ..still() });
    c.rest();
    assert_eq!(c.step(&still()).shock, 0.0);
}
