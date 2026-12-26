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
            dt: v, aim_pitch: v, aim_yaw: v, ground_speed: v, fall_speed: v, air_speed: v, facing: v, zoom: v,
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
        magnification: 1.0, digital: 1.0, gain: 1.0, ..Output::default() };
    assert_eq!(out, expected);
    assert!(!poor.osd((754, 480)).unwrap().display.contains("LIGHT"));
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
