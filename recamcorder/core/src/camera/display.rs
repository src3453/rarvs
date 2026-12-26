//! What the camcorder writes into the picture, in the markup of
//! `rarvs_composite::osd`.

use super::{Input, Output, Settings, zoom::Zoom};
use crate::engine::Osd;

/// The coordinates below are for a picture of this size.
const LAYOUT: (u32, u32) = (754, 480);
const ZOOM_CELLS: usize = 10;
/// How long the iris stays in the middle after it was changed [s].
const IRIS_SHOWN: f64 = 2.0;
/// How long the zoom scale stays [s].
const ZOOM_SHOWN: f32 = 2.0;
/// The video light takes this much of the battery on top.
const LIGHT_DRAIN: f64 = 0.8;
const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

#[derive(Default)]
pub struct Display {
    /// Battery used, in seconds of plain filming.
    used: f64,
    time: f64,
    /// The iris as it was set last, and when that was changed.
    iris: Option<f32>,
    iris_at: Option<f64>,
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

fn stamp(s: &Settings, seconds: i64) -> String {
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let ((year, month, day), hour, minute) = (date_of(days), rest / 3600, rest / 60 % 60);
    let tail = if s.seconds { format!(":{:02}", rest % 60) } else { String::new() };
    let time = if s.clock_24h {
        format!("{hour:2}:{minute:02}{tail}")
    } else {
        format!("{} {:2}:{minute:02}{tail}", if hour < 12 { "AM" } else { "PM" }, (hour + 11) % 12 + 1)
    };
    let date = match s.date_format {
        1 => format!("{year}.{month:2}.{day:2}"),
        2 => format!("{day:2}.{month:2}.{year}"),
        _ => format!("{}. {day:2} {year}", MONTHS[month as usize - 1]),
    };
    match s.stamp {
        1 => date,
        2 => time,
        _ => format!("{time}\n{date}"),
    }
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

        let mut display = String::new();
        let mut put = |x: u32, y: u32, align: &str, text: &str| {
            let (x, y) = (x * size.0 / LAYOUT.0, y * size.1 / LAYOUT.1);
            display += &format!("<pos={x},{y}><align={align}><edge=black>{text}</edge>\n");
        };

        let left = 1.0 - self.used / 60.0 / s.battery_minutes as f64;
        let icon = match left {
            v if v > 0.8 => "{icon:battery_full}",
            v if v > 0.55 => "{icon:battery_75}",
            v if v > 0.3 => "{icon:battery_50}",
            v if v > 0.1 => "{icon:battery_25}",
            _ => "<blink>{icon:battery_empty}</blink>",
        };
        let minutes = (s.battery_minutes as i64 - (self.used / 60.0) as i64).max(0);
        put(56, 40, "left", &format!("{icon}  {minutes}min"));

        let tape = self.tape as i64;
        let mode = if self.recording { "<color=#ff4030>⏺</color> REC" } else { "<color=#40ff60>STBY</color>" };
        put(698, 40, "right", &format!("{mode}  {}:{:02}:{:02}", tape / 3600, tape / 60 % 60, tape % 60));
        let minutes = (s.tape_minutes as i64 - tape / 60).max(0);
        put(698, 72, "right", &format!("SP  {{icon:tape}} {minutes}min"));

        put(56, 72, "left", if s.steady { "{icon:steadyshot}" } else { "{icon:steady_off}" });
        // AF blinks while the lens looks for the subject.
        if out.searching && self.time * 3.0 % 1.0 < 0.6 {
            put(98, 72, "left", "{icon:af}");
        }
        let mut line = 104;
        let spot = !s.ae_whole && (s.auto_exposure || s.night);
        let iris = format!("F{:.1}", s.iris.max(super::exposure::OPEN));
        for (on, text) in [(s.night, "{icon:nightvision} NIGHTVISION"), (s.light, "LIGHT"), (s.iris > 0.0 && !s.night, iris.as_str()), (spot, "SPOT AE")] {
            if on {
                put(56, line, "left", text);
                line += 32;
            }
        }

        if self.iris_at.is_some_and(|at| self.time - at < IRIS_SHOWN) {
            let now = match s.iris {
                _ if s.night => "OPEN",
                0.0 => "AUTO",
                _ => &iris,
            };
            put(377, line + 8, "center", &format!("IRIS {now}"));
            line += 32;
        }
        if zoom.idle < ZOOM_SHOWN {
            // 1.0x to 9.9x, then 10x; always as wide, so that the scale stands still.
            let times = out.magnification;
            let times = if times < 9.95 { format!("{times:.1}x") } else { format!("{times:.0}x") };
            let cell = (zoom.at.min(1.0) * (ZOOM_CELLS - 1) as f32).round() as usize;
            let (before, after) = ("-".repeat(cell), "-".repeat(ZOOM_CELLS - 1 - cell));
            let end = if zoom.at > 1.0 { 'D' } else { 'T' };
            put(377, line + 8, "center", &format!("W{before}■{after}{end}{times:>5}"));
        }
        Some(Osd { display, stamp })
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
    fn stamps() {
        let mut s = Settings { clock: 2, ..Settings::default() };
        let now = Display::default().now(&s);
        assert_eq!(stamp(&s, now), "PM  9:34\nOCT. 31 1998");
        (s.date_format, s.stamp) = (1, 1);
        assert_eq!(stamp(&s, now), "1998.10.31");
        (s.clock_24h, s.stamp, s.seconds, s.hour) = (true, 2, true, 0);
        assert_eq!(stamp(&s, Display::default().now(&s)), " 0:34:00");
        // 31 February
        (s.month, s.stamp, s.date_format) = (2, 1, 2);
        assert_eq!(stamp(&s, Display::default().now(&s)), " 3. 3.1998");
    }
}
