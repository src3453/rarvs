use super::*;

const DT: f64 = 1.0 / 60.0;

fn page(id: &str, when: OsdWhen) -> OsdPage {
    OsdPage { id: id.into(), when, ..Default::default() }
}

fn on(transport: &[OsdTransport]) -> OsdWhen {
    OsdWhen { transport: transport.to_vec(), ..Default::default() }
}

fn with(pages: Vec<OsdPage>) -> OsdParams {
    OsdParams { enabled: true, pages, ..Default::default() }
}

fn at(transport: OsdTransport) -> Signals {
    Signals { transport, ..Default::default() }
}

/// `seconds` 秒進めて、出しているページの id を返す
fn run(d: &mut Director, p: &OsdParams, s: Signals, seconds: f64) -> Vec<String> {
    for _ in 0..(seconds / DT).round().max(1.0) as usize {
        d.drive(p, s, DT);
    }
    d.status(p).shown
}

#[test]
fn pages_follow_the_transport() {
    use OsdTransport::*;
    let p = with(vec![page("play", on(&[Play])), page("search", on(&[Cue, Review])), page("stop", on(&[Stop])), page("clock", OsdWhen::default())]);
    let mut d = Director::default();
    for (t, id) in [(Play, "play"), (Cue, "search"), (Review, "search"), (Stop, "stop"), (Play, "play")] {
        assert_eq!(run(&mut d, &p, at(t), 0.0), [id, "clock"]);
    }
    assert_eq!(run(&mut d, &p, at(Still), 0.0), ["clock"]);
}

/// 録画・位置・残量の条件は、指定したものがすべて揃ったときに成り立つ
#[test]
fn conditions_are_combined() {
    let when = OsdWhen { recording: Some(true), from: Some(10.0), to: Some(20.0), ..Default::default() };
    let p = with(vec![page("title", when)]);
    let mut d = Director::default();
    let mut shown = |recording, position| {
        !run(&mut d, &p, Signals { recording, position: Some(position), ..Default::default() }, 0.0).is_empty()
    };
    assert_eq!([(true, 9.9), (true, 10.0), (false, 15.0), (true, 20.0)].map(|(r, t)| shown(r, t)), [false, true, false, false]);

    let mut p = with(vec![page("low", OsdWhen { tape_low: true, ..Default::default() })]);
    p.sim = OsdSim { tape_minutes: 10.0, tape_low: 5.0, rate: 60.0, ..Default::default() };
    let mut d = Director::default();
    assert!(run(&mut d, &p, Signals::default(), 4.0).is_empty());
    assert_eq!(run(&mut d, &p, Signals::default(), 1.5), ["low"]);
}

/// 時間で消えるページは、動作が変わるたびに出し直す
#[test]
fn hold_and_delay() {
    use OsdTransport::*;
    let p = with(vec![OsdPage { delay: 0.5, hold: 2.0, ..page("state", on(&[Play, Cue])) }]);
    let mut d = Director::default();
    assert!(run(&mut d, &p, at(Play), 0.4).is_empty());
    assert_eq!(run(&mut d, &p, at(Play), 0.3), ["state"]);
    assert!(run(&mut d, &p, at(Play), 2.0).is_empty());
    assert!(run(&mut d, &p, at(Cue), 0.4).is_empty());
    assert_eq!(run(&mut d, &p, at(Cue), 0.3), ["state"]);
}

/// 同じ組では先にあるものだけを出し、それが消えたら次を出す
#[test]
fn a_group_shows_one_page() {
    let p = with(vec![
        OsdPage { group: 1, hold: 1.0, ..page("first", on(&[OsdTransport::Play])) },
        OsdPage { group: 1, ..page("second", OsdWhen::default()) },
        OsdPage { group: 2, ..page("other", OsdWhen::default()) },
    ]);
    let mut d = Director::default();
    assert_eq!(run(&mut d, &p, Signals::default(), 0.5), ["first", "other"]);
    assert_eq!(run(&mut d, &p, Signals::default(), 1.0), ["second", "other"]);
}

#[test]
fn transitions_take_time_and_reverse() {
    let fade = OsdTransition { kind: OsdTransitionKind::Fade, seconds: 1.0 };
    let p = with(vec![OsdPage { enter: fade, leave: fade, ..page("a", on(&[OsdTransport::Stop])) }]);
    let mut d = Director::default();
    run(&mut d, &p, at(OsdTransport::Stop), 0.5);
    let half = d.playout().pages[0];
    assert!((half.amount - 0.5).abs() < 0.02 && !half.leaving, "{half:?}");
    run(&mut d, &p, at(OsdTransport::Play), 0.25);
    let out = d.playout().pages[0];
    assert!((out.amount - 0.25).abs() < 0.02 && out.leaving, "{out:?}");
    run(&mut d, &p, at(OsdTransport::Play), 0.5);
    assert!(d.playout().pages.is_empty());
}

#[test]
fn manual_cues() {
    let p = with(vec![page("title", OsdWhen { manual: true, ..Default::default() }), page("logo", OsdWhen::default())]);
    let mut d = Director::default();
    let mut shown = |cues: &[(&str, Cue)]| {
        cues.iter().for_each(|(id, c)| assert!(d.cue(id, *c)));
        run(&mut d, &p, Signals::default(), 0.0)
    };
    assert_eq!(shown(&[]), ["logo"]);
    assert_eq!(shown(&[("title", Cue::Show), ("logo", Cue::Hide)]), ["title"]);
    assert_eq!(shown(&[("title", Cue::Auto), ("logo", Cue::Auto)]), ["logo"]);
    assert!(!d.cue("nothing", Cue::Show));
}

/// 出し切ったページは、Show では出ず、Restart で出る
#[test]
fn restart_plays_a_timed_page_again() {
    let p = with(vec![OsdPage { hold: 1.0, ..page("a", OsdWhen { manual: true, ..Default::default() }) }]);
    let mut d = Director::default();
    run(&mut d, &p, Signals::default(), 0.0);
    d.cue("a", Cue::Restart);
    assert_eq!(run(&mut d, &p, Signals::default(), 0.5), ["a"]);
    assert!(run(&mut d, &p, Signals::default(), 1.0).is_empty());
    d.cue("a", Cue::Show);
    assert!(run(&mut d, &p, Signals::default(), 0.1).is_empty());
    d.cue("a", Cue::Restart);
    assert_eq!(run(&mut d, &p, Signals::default(), 0.1), ["a"]);
}

/// ページを並べ替えたり足したりしても、残っているページの状態は変わらない
#[test]
fn edits_keep_the_state() {
    let manual = || OsdWhen { manual: true, ..Default::default() };
    let mut p = with(vec![page("a", manual()), page("b", manual())]);
    let mut d = Director::default();
    run(&mut d, &p, Signals::default(), 0.0);
    d.cue("b", Cue::Show);
    p.pages.reverse();
    p.pages.insert(0, page("c", manual()));
    assert_eq!(run(&mut d, &p, Signals::default(), 0.0), ["b"]);
}

#[test]
fn preview_ignores_the_conditions() {
    let p = with(vec![page("stop", on(&[OsdTransport::Stop])), page("play", on(&[OsdTransport::Play]))]);
    let mut d = Director::default();
    d.set_preview(Some(Some("stop".into())));
    assert_eq!(run(&mut d, &p, Signals::default(), 0.0), ["stop"]);
    d.set_preview(Some(None));
    assert!(run(&mut d, &p, Signals::default(), 0.0).is_empty());
    d.set_preview(None);
    assert_eq!(run(&mut d, &p, Signals::default(), 0.0), ["play"]);
}

/// 使う側が進めているあいだは、描く側の呼び出しでは進まない
#[test]
fn a_driven_director_does_not_follow() {
    let p = with(vec![page("a", OsdWhen::default())]);
    let mut d = Director::default();
    assert!(d.follow(&p, DT).time > 0.0);
    assert!(!d.drive(&p, Signals::default(), DT));
    let time = d.playout().time;
    assert_eq!(d.follow(&p, DT).time, time);
    assert!(d.drive(&p, at(OsdTransport::Stop), DT) || d.playout().pages.len() == 1);
}

#[cfg(feature = "script")]
mod script {
    use super::*;

    fn scripted(source: &str) -> OsdParams {
        let manual = || OsdWhen { manual: true, ..Default::default() };
        OsdParams { script: source.into(), ..with(vec![page("a", manual()), page("b", manual())]) }
    }

    #[test]
    fn switches_pages_and_sets_values() {
        let p = scripted(
            r#"
            local n = 0
            function update(s)
              if s.changed then n = n + 1; print("changed", s.transport) end
              if s.transport == "review" then show("a"); hide("b") else auto("a"); show("b") end
              set("n", n)
              set("gone", nil)
            end"#,
        );
        let mut d = Director::default();
        assert_eq!(run(&mut d, &p, at(OsdTransport::Play), 0.1), ["b"]);
        assert_eq!(run(&mut d, &p, at(OsdTransport::Review), 0.1), ["a"]);
        assert_eq!(d.playout().vars.get("n").map(String::as_str), Some("2"));
        assert_eq!(d.status(&p).log, ["changed play", "changed review"]);
        assert_eq!(d.status(&p).script_error, None);
        // 消せば、指示も値も残らない
        assert!(run(&mut d, &scripted(""), at(OsdTransport::Review), 0.0).is_empty());
        assert!(d.playout().vars.is_empty());
    }

    /// エラーを出したスクリプトは止まり、指示は取り消される。直せばまた動く
    #[test]
    fn errors_stop_the_script() {
        let mut d = Director::default();
        for (source, message) in [
            ("function update(s) show('a') if s.time > 0.05 then error('x') end end", "script:1: x"),
            ("show('zzz')", "no page \"zzz\""),
            ("show('a') while true do end", "took too long"),
            ("function update(s) = end", "script:1:"),
            ("local t = {} for i = 1, 1e9 do t[i] = ('x'):rep(100000) .. i end", "memory"),
        ] {
            let p = scripted(source);
            assert!(run(&mut d, &p, Signals::default(), 0.2).is_empty(), "{source}");
            let error = d.status(&p).script_error.unwrap_or_default();
            assert!(error.contains(message) && !error.contains('\n'), "{source}: {error}");
        }
        assert_eq!(run(&mut d, &scripted("show('a')"), Signals::default(), 0.1), ["a"]);
    }

    /// 設定ファイルのスクリプトから、ファイルや OS に触れない
    #[test]
    fn nothing_outside_is_reachable() {
        for name in ["io", "os", "require", "package", "debug", "load", "loadfile", "dofile", "pcall", "xpcall", "coroutine"] {
            let p = scripted(&format!("if {name} ~= nil then show('a') end"));
            assert!(run(&mut Director::default(), &p, Signals::default(), 0.0).is_empty(), "{name}");
        }
    }
}
