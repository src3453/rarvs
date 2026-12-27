//! What the camcorder writes into the picture, in the markup of
//! `rarvs_composite::osd`.
//!
//! The user can write it, too (`Settings::osd` = 3): the same markup, with
//! `<pos=x,y>` for a picture of 754x480, and with these words:
//!
//! - `{battery}` icon, `{battery_min}`, `{battery_pct}`
//! - `{mode}` REC or STBY in colour, `{rec}` and `{stby}` only one of them
//! - `{counter}` 0:12:34, `{tape_min}` minutes left, `{min}` the unit after them
//! - `{steady}` icon, `{af}` icon that blinks while the autofocus searches
//! - `{mf}` MF while it is focused by hand
//! - `{night}`, `{light}`, `{iris}`, `{spot}`: only while they are on
//! - `{iris_change}`, `{focus_change}`, `{zoom}`: for a moment after they were changed
//! - `{zoom_x}` magnification, `{focus}` distance in focus
//! - `{stamp}`, `{date}`, `{time}` as set for the clock, and its parts `{Y}` `{M}`
//!   `{MON}` `{D}` `{h}` `{h12}` `{ampm}` `{m}` `{s}`
//!
//! The words are in the language of `Settings::osd_japanese`.
//!
//! A line whose words are all empty takes no room, and neither does one that
//! has only tags. What is unknown here is left to the markup, like `{icon:tape}`.

use super::{Input, Output, Settings, zoom::Zoom};
use crate::engine::Osd;

/// The coordinates below are for a picture of this size.
const LAYOUT: (u32, u32) = (754, 480);
const ZOOM_CELLS: usize = 10;
/// How long the iris and the focus stay in the middle after they were changed [s].
const IRIS_SHOWN: f64 = 2.0;
/// How long the zoom scale stays [s].
const ZOOM_SHOWN: f32 = 2.0;
/// The video light takes this much of the battery on top.
const LIGHT_DRAIN: f64 = 0.8;
/// Longest text that the user can write [characters].
pub const LONGEST: usize = 4000;
/// What the user starts from: it looks like `Settings::osd` = 1.
pub const TEXT: &str = "\
<edge=black><pos=56,40><align=left>{battery}  {battery_min}{min}
<pos=698,40><align=right>{mode}  {counter}
<pos=698,72><align=right>SP  {icon:tape} {tape_min}{min}
<pos=56,72><align=left>{steady}
<pos=98,72><align=left>{af}{mf}
<pos=56,104><align=left>
{night}
{light}
{iris}
{spot}
<pos=377,224><align=center>{focus_change}
<pos=377,256><align=center>{iris_change}
<pos=377,288><align=center>{zoom}";
pub const TAPE_TEXT: &str = "{stamp}";
const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

#[derive(Default)]
pub struct Display {
    /// Battery used, in seconds of plain filming.
    used: f64,
    time: f64,
    /// The iris as it was set last, and when that was changed.
    iris: Option<f32>,
    iris_at: Option<f64>,
    /// When the focus ring was turned last.
    focus_at: Option<f64>,
    recording: bool,
    tape: f64,
    /// Local time of the host, and the seconds since the own clock was set.
    clock: f64,
    since_set: f64,
}

/// Days since 1970 of the first day of a month (Howard Hinnant's algorithm).
fn days_before(year: i64, month: i64) -> i64 {
    let y = year - (month <= 2) as i64;
    let era = y.div_euclid(400);
    let (yoe, doy) = (y - era * 400, (153 * ((month + 9) % 12) + 2) / 5);
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Year, month and day of a day since 1970.
fn date_of(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (month <= 2) as i64, month, doy - (153 * mp + 2) / 5 + 1)
}

/// The time and the date, as they are set to look.
fn time_and_date(s: &Settings, seconds: i64) -> (String, String) {
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let ((year, month, day), hour, minute) = (date_of(days), rest / 3600, rest / 60 % 60);
    let tail = if s.seconds { format!(":{:02}", rest % 60) } else { String::new() };
    let time = if s.date_format >= 3 {
        format!("{hour:02}:{minute:02}{tail}")
    } else if s.clock_24h {
        format!("{hour:2}:{minute:02}{tail}")
    } else {
        format!("{} {:2}:{minute:02}{tail}", if hour < 12 { "AM" } else { "PM" }, (hour + 11) % 12 + 1)
    };
    let date = match s.date_format {
        1 => format!("{year}.{month:2}.{day:2}"),
        2 => format!("{day:2}.{month:2}.{year}"),
        3.. => format!("{year}.{month:02}.{day:02}"),
        _ if s.osd_japanese => format!("{year}年{month:2}月{day:2}日"),
        _ => format!("{}. {day:2} {year}", MONTHS[month as usize - 1]),
    };
    (time, date)
}

fn stamp(s: &Settings, seconds: i64) -> String {
    let (time, date) = time_and_date(s, seconds);
    match s.stamp {
        1 => date,
        2 => time,
        _ if s.date_format == 3 => format!("{date} {time}"),
        _ if s.date_format > 3 => format!("{date}\n{time}"),
        _ => format!("{time}\n{date}"),
    }
}

fn times(magnification: f32) -> String {
    if magnification < 9.95 { format!("{magnification:.1}x") } else { format!("{magnification:.0}x") }
}

/// Puts the words of `word` into a text of the user, and moves its places to a
/// picture of `size`.
fn fill(text: &str, size: (u32, u32), word: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    for line in text.lines() {
        // The line, its tags alone, and whether anything of it is to be seen.
        let (mut full, mut tags) = (String::new(), String::new());
        let (mut words, mut filled, mut plain) = (false, false, false);
        let mut rest = line;
        while let Some(c) = rest.chars().next() {
            let end = match c {
                '<' => rest.find('>'),
                '{' => rest.find('}'),
                _ => None,
            };
            let Some(end) = end else {
                // `\\{` and the like are the sign itself.
                let taken = if c == '\\' { rest.chars().take(2).map(char::len_utf8).sum() } else { c.len_utf8() };
                full += &rest[..taken];
                plain |= !c.is_whitespace();
                rest = &rest[taken..];
                continue;
            };
            let (whole, inner) = (&rest[..=end], &rest[1..end]);
            rest = &rest[end + 1..];
            if c == '<' {
                let place = inner.trim().strip_prefix("pos=").and_then(|p| p.split_once(','));
                let tag = match place.map(|(x, y)| (x.trim().parse::<i64>(), y.trim().parse::<i64>())) {
                    Some((Ok(x), Ok(y))) => {
                        let on = |v: i64, to: u32, of: u32| v.clamp(-9999, 9999) * to as i64 / of as i64;
                        format!("<pos={},{}>", on(x, size.0, LAYOUT.0), on(y, size.1, LAYOUT.1))
                    }
                    _ => whole.to_string(),
                };
                full += &tag;
                tags += &tag;
            } else if let Some(value) = word(inner.trim()) {
                words = true;
                filled |= !value.is_empty();
                full += &value;
            } else {
                plain = true;
                full += whole;
            }
        }
        let shows = if words { filled } else { plain || line.trim().is_empty() };
        if shows {
            out += &full;
            out.push('\n');
        } else {
            out += &tags;
        }
    }
    out
}

impl Display {
    pub fn set_clock(&mut self) {
        self.since_set = 0.0;
    }

    pub fn step(&mut self, s: &Settings, input: &Input) {
        let dt = input.dt as f64;
        self.time += dt;
        self.since_set += dt;
        if self.iris.replace(s.iris).is_some_and(|before| before != s.iris) {
            self.iris_at = Some(self.time);
        }
        if s.manual_focus && s.autofocus && input.focus != 0.0 {
            self.focus_at = Some(self.time);
        }
        self.used += dt * (1.0 + if s.light { LIGHT_DRAIN * s.light_power as f64 / 100.0 } else { 0.0 });
        self.recording = input.recording;
        self.tape = match input.tape_seconds {
            Some(seconds) => seconds.max(0.0),
            None => self.tape + if input.recording { dt } else { 0.0 },
        };
        self.clock = input.clock;
    }

    fn now(&self, s: &Settings) -> i64 {
        if s.clock == 0 {
            return self.clock as i64;
        }
        // A day that the month does not have runs over into the next one.
        let days = days_before(s.year as i64, s.month as i64) + s.day as i64 - 1;
        let set = days * 86_400 + s.hour as i64 * 3600 + s.minute as i64 * 60;
        set + if s.clock == 1 { self.since_set as i64 } else { 0 }
    }

    pub fn text(&self, s: &Settings, zoom: &Zoom, out: &Output, size: (u32, u32)) -> Option<Osd> {
        if s.osd == 0 {
            return None;
        }
        let stamp = stamp(s, self.now(s));
        if s.osd == 2 {
            return Some(Osd { display: String::new(), stamp });
        }
        if s.osd >= 3 {
            let show = |text: &Option<String>, usual: &str| {
                fill(text.as_deref().unwrap_or(usual), size, |name| self.word(name, s, zoom, out))
            };
            // The end of the last line would move the date up.
            let tape = show(&s.osd_tape_text, TAPE_TEXT).trim_end_matches('\n').to_string();
            return Some(Osd { display: show(&s.osd_text, TEXT), stamp: tape });
        }

        let mut display = String::new();
        let mut put = |x: u32, y: u32, align: &str, text: &str| {
            let (x, y) = (x * size.0 / LAYOUT.0, y * size.1 / LAYOUT.1);
            display += &format!("<pos={x},{y}><align={align}><edge=black>{text}</edge>\n");
        };

        let word = |name: &str| self.word(name, s, zoom, out).unwrap_or_default();
        if s.osd_battery {
            put(56, 40, "left", &format!("{}  {}{}", word("battery"), word("battery_min"), word("min")));
        }
        if s.osd_counter {
            put(698, 40, "right", &format!("{}  {}", word("mode"), word("counter")));
        }
        if s.osd_tape {
            put(698, 72, "right", &format!("SP  {{icon:tape}} {}{}", word("tape_min"), word("min")));
        }
        if s.osd_steady {
            put(56, 72, "left", &word("steady"));
        }
        let af = word("af") + &word("mf");
        if s.osd_af && !af.is_empty() {
            put(if s.osd_steady { 98 } else { 56 }, 72, "left", &af);
        }
        let mut line = 104;
        for text in ["night", "light", "iris", "spot"].map(word) {
            if s.osd_modes && !text.is_empty() {
                put(56, line, "left", &text);
                line += 32;
            }
        }
        for (on, text) in [(s.osd_af, word("focus_change")), (s.osd_iris, word("iris_change")), (s.osd_zoom, word("zoom"))] {
            if on && !text.is_empty() {
                put(377, line + 8, "center", &text);
                line += 32;
            }
        }
        Some(Osd { display, stamp: if s.osd_date { stamp } else { String::new() } })
    }

    fn zoom_scale(&self, zoom: &Zoom, out: &Output) -> String {
        if zoom.idle < ZOOM_SHOWN {
            // 1.0x to 9.9x, then 10x; always as wide, so that the scale stands still.
            let times = times(out.magnification);
            let cell = (zoom.at.min(1.0) * (ZOOM_CELLS - 1) as f32).round() as usize;
            let (before, after) = ("-".repeat(cell), "-".repeat(ZOOM_CELLS - 1 - cell));
            let end = if zoom.at > 1.0 { 'D' } else { 'T' };
            format!("W{before}■{after}{end}{times:>5}")
        } else {
            String::new()
        }
    }

    /// What a word in braces stands for now; None = no word of the camcorder.
    fn word(&self, name: &str, s: &Settings, zoom: &Zoom, out: &Output) -> Option<String> {
        let only = |on: bool, text: &str| if on { text.to_string() } else { String::new() };
        let say = |ja: &'static str, en: &'static str| if s.osd_japanese { ja } else { en };
        let left = 1.0 - self.used / 60.0 / s.battery_minutes as f64;
        let tape = self.tape as i64;
        let rec = say("<color=#ff4030>⏺</color> ﾛｸｶﾞ", "<color=#ff4030>⏺</color> REC");
        let stby = say("<color=#40ff60>ｽﾀﾝﾊﾞｲ</color>", "<color=#40ff60>STBY</color>");
        let iris = format!("F{:.1}", s.iris.max(super::exposure::OPEN));
        let now = self.now(s);
        let ((year, month, day), rest) = (date_of(now.div_euclid(86_400)), now.rem_euclid(86_400));
        let hour = rest / 3600;
        Some(match name {
            "battery" => match left {
                v if v > 0.8 => "{icon:battery_full}",
                v if v > 0.55 => "{icon:battery_75}",
                v if v > 0.3 => "{icon:battery_50}",
                v if v > 0.1 => "{icon:battery_25}",
                _ => "<blink>{icon:battery_empty}</blink>",
            }
            .into(),
            "battery_min" => (s.battery_minutes as i64 - (self.used / 60.0) as i64).max(0).to_string(),
            "battery_pct" => format!("{:.0}", left.max(0.0) * 100.0),
            "mode" => if self.recording { rec } else { stby }.into(),
            "rec" => only(self.recording, rec),
            "stby" => only(!self.recording, stby),
            "counter" => format!("{}:{:02}:{:02}", tape / 3600, tape / 60 % 60, tape % 60),
            "tape_min" => (s.tape_minutes as i64 - tape / 60).max(0).to_string(),
            "min" => say("分", "min").into(),
            "steady" => if s.steady { "{icon:steadyshot}" } else { "{icon:steady_off}" }.into(),
            // It blinks while the lens looks for the subject.
            "af" => only(out.searching && self.time * 3.0 % 1.0 < 0.6, "{icon:af}"),
            "mf" => only(s.manual_focus && s.autofocus && !out.searching, "MF"),
            "night" => only(s.night, say("{icon:nightvision} ﾅｲﾄﾋﾞｼﾞｮﾝ", "{icon:nightvision} NIGHTVISION")),
            "light" => only(s.light, say("ﾗｲﾄ", "LIGHT")),
            "iris" => only(s.iris > 0.0 && !s.night, &iris),
            "spot" => only(!s.ae_whole && (s.auto_exposure || s.night), say("ｽﾎﾟｯﾄ ｿｯｺｳ", "SPOT AE")),
            "iris_change" => {
                let now = match s.iris {
                    _ if s.night => say("ｶｲﾎｳ", "OPEN"),
                    0.0 => say("ｼﾞﾄﾞｳ", "AUTO"),
                    _ => &iris,
                };
                only(self.iris_at.is_some_and(|at| self.time - at < IRIS_SHOWN), &format!("{} {now}", say("ｼﾎﾞﾘ", "IRIS")))
            }
            "zoom" => self.zoom_scale(zoom, out),
            "zoom_x" => times(out.magnification),
            // Farther than this it is sharp to the horizon.
            "focus" if out.focus < 0.02 => say("ﾑｹﾞﾝ", "INF").into(),
            "focus" => {
                let metres = 1.0 / out.focus;
                if metres < 0.995 { format!("{metres:.2}m") } else { format!("{metres:.1}m") }
            }
            "focus_change" => {
                let turned = self.focus_at.is_some_and(|at| self.time - at < IRIS_SHOWN);
                let metres = self.word("focus", s, zoom, out).unwrap_or_default();
                only(turned && s.manual_focus && s.autofocus, &format!("{} {metres}", say("ﾋﾟﾝﾄ", "FOCUS")))
            }
            "stamp" => stamp(s, now),
            "time" => time_and_date(s, now).0,
            "date" => time_and_date(s, now).1,
            "Y" => year.to_string(),
            "M" => format!("{month:02}"),
            "MON" if s.osd_japanese => format!("{month}月"),
            "MON" => MONTHS[month as usize - 1].into(),
            "D" => format!("{day:02}"),
            "h" => format!("{hour:02}"),
            "h12" => ((hour + 11) % 12 + 1).to_string(),
            "ampm" => if hour < 12 { "AM" } else { "PM" }.into(),
            "m" => format!("{:02}", rest / 60 % 60),
            "s" => format!("{:02}", rest % 60),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_there_and_back() {
        for days in (-200_000..200_000).step_by(17) {
            let (y, m, d) = date_of(days);
            assert_eq!(days_before(y, m) + d - 1, days);
        }
        assert_eq!(date_of(0), (1970, 1, 1));
        assert_eq!(date_of(11_016), (2000, 2, 29));
    }

    #[test]
    fn a_text_is_filled_in() {
        let word = |name: &str| match name {
            "on" => Some("ON".into()),
            "off" => Some(String::new()),
            _ => None,
        };
        let fill = |text: &str| fill(text, LAYOUT, word);
        assert_eq!(fill("a {on} {icon:af}"), "a ON {icon:af}\n");
        // Lines without anything to say take no room, but keep their tags.
        assert_eq!(fill("<pos=5,6>\n{off}\n<align=left>x {off}\n{on}{off}"), "<pos=5,6><align=left>ON\n");
        assert_eq!(fill("a\n\nb"), "a\n\nb\n");
        // Signs, and what is not finished.
        assert_eq!(fill(r"\{on} \\ 日本 {on"), "\\{on} \\\\ 日本 {on\n");
        assert_eq!(super::fill("<pos=377,240>x", (768, 576), word), "<pos=384,288>x\n");
        assert_eq!(fill("<pos=a,b>x<"), "<pos=a,b>x<\n");
    }

    #[test]
    fn stamps() {
        let mut s = Settings { clock: 2, ..Settings::default() };
        let now = Display::default().now(&s);
        assert_eq!(stamp(&s, now), "PM  9:34\nOCT. 31 1998");
        s.osd_japanese = true;
        assert_eq!(stamp(&s, now), "PM  9:34\n1998年10月31日");
        (s.date_format, s.stamp) = (1, 1);
        assert_eq!(stamp(&s, now), "1998.10.31");
        (s.clock_24h, s.stamp, s.seconds, s.hour) = (true, 2, true, 0);
        assert_eq!(stamp(&s, Display::default().now(&s)), " 0:34:00");
        (s.date_format, s.stamp, s.seconds, s.clock_24h, s.hour, s.month) = (3, 0, false, false, 21, 1);
        assert_eq!(stamp(&s, Display::default().now(&s)), "1998.01.31 21:34");
        s.date_format = 4;
        assert_eq!(stamp(&s, Display::default().now(&s)), "1998.01.31\n21:34");
        // 31 February
        (s.month, s.stamp, s.date_format) = (2, 1, 2);
        assert_eq!(stamp(&s, Display::default().now(&s)), " 3. 3.1998");
    }
}
