//! タイムコードの数え方と書式。

use crate::timing::{Standard, TvStandard};

/// タイムコードの 1 秒のフレーム数
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimecodeRate {
    /// 呼び値 (29.97 fps なら 30)
    fps: u8,
    /// ドロップフレームで数えられる (29.97 fps)
    can_drop: bool,
}

impl TimecodeRate {
    /// 1 秒のフレーム数から。1〜120 に収める
    pub fn new(frame_rate: f32) -> Self {
        let fps = frame_rate.round().clamp(1.0, 120.0) as u8;
        Self { fps, can_drop: fps == 30 && frame_rate < 29.99 }
    }

    pub fn fps(self) -> u8 {
        self.fps
    }
}

impl From<&Standard> for TimecodeRate {
    fn from(s: &Standard) -> Self {
        let ntsc = s.kind == TvStandard::Ntsc;
        Self { fps: if ntsc { 30 } else { 25 }, can_drop: ntsc }
    }
}

/// タイムコードの数え方と開始値
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimecodeClock {
    /// ドロップフレームで数える (29.97 fps のみ。ほかでは無視する)
    pub drop_frame: bool,
    /// 先頭のフレームの値 (時, 分, 秒, フレーム)。範囲を超えた値は上限に丸める
    pub start: [u8; 4],
}

impl Default for TimecodeClock {
    fn default() -> Self {
        Self { drop_frame: true, start: [0; 4] }
    }
}

impl TimecodeClock {
    /// `01:00:00:00` の形の開始値を読む。区切りは数字以外なら何でもよく、足りない後ろの桁は 0。読めなければ 0 から
    pub fn parse_start(text: &str) -> [u8; 4] {
        let mut v = [0; 4];
        let mut parts = text.split(|c: char| !c.is_ascii_digit()).filter(|t| !t.is_empty());
        for (v, t) in v.iter_mut().zip(&mut parts) {
            *v = t.parse().unwrap_or(u8::MAX);
        }
        v
    }

    /// 先頭から `frame` 枚目のタイムコード
    pub fn at(&self, rate: impl Into<TimecodeRate>, frame: u64) -> Timecode {
        let rate = rate.into();
        let fps = rate.fps as u64;
        let drop_frame = self.drop_frame && rate.can_drop;
        let [h, m, sec, f] = self.start;
        let start = Timecode {
            hours: h.min(23),
            minutes: m.min(59),
            seconds: sec.min(59),
            frames: f.min(rate.fps - 1),
            drop_frame,
        };
        let mut n = frame + start.frame_number(rate);
        if drop_frame {
            let (d, m) = (n / 17982, n % 17982);
            n += 18 * d + if m < 2 { 0 } else { 2 * ((m - 2) / 1798) };
        }
        Timecode {
            hours: (n / (3600 * fps) % 24) as u8,
            minutes: (n / (60 * fps) % 60) as u8,
            seconds: (n / fps % 60) as u8,
            frames: (n % fps) as u8,
            drop_frame,
        }
    }
}

/// タイムコードの値
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timecode {
    pub hours: u8,
    pub minutes: u8,
    pub seconds: u8,
    pub frames: u8,
    pub drop_frame: bool,
}

impl Timecode {
    /// 通しのフレーム番号から (NTSC はドロップフレーム)
    pub fn from_frame(rate: impl Into<TimecodeRate>, frame: u64) -> Self {
        TimecodeClock::default().at(rate, frame)
    }

    /// 00:00:00:00 から数えたフレーム数。ドロップフレームで飛ばされる番号は、次にある番号とみなす
    pub fn frame_number(&self, rate: impl Into<TimecodeRate>) -> u64 {
        let minutes = 60 * self.hours as u64 + self.minutes as u64;
        let skipped = self.drop_frame && self.seconds == 0 && self.frames < 2 && minutes % 10 != 0;
        let frames = if skipped { 2 } else { self.frames as u64 };
        let n = (60 * minutes + self.seconds as u64) * rate.into().fps as u64 + frames;
        if self.drop_frame { n - 2 * (minutes - minutes / 10) } else { n }
    }

    /// 置換の名前 (`{}` の中身) を値にする。知らない名前なら None。`parity`: 0 = 第 1 フィールド
    ///
    /// `tc` = 時:分:秒:フレーム、`hh` `mm` `ss` `ff` = 各桁 (2 桁)、`sep` = フレームの前の記号、
    /// `frame` = 通しのフレーム数、`field` = フレームの中のフィールド (1 / 2)、`tcr` = 見出しの `TCR`。
    /// `field:*` = スチルの第 2 フィールドの印の場所。ここでは空白で、印は [`Self::substitute_marked`] で付ける。
    /// 数には桁数を付けられる: `hh:1` = 1 桁以上 (ゼロ埋めなし)、`frame:6` = 6 桁にゼロ埋め、`hh:_2` = 2 桁に空白埋め
    pub fn expand(&self, rate: impl Into<TimecodeRate>, parity: u8, key: &str) -> Option<String> {
        let (name, digits) = match key.split_once(':') {
            Some((name, d)) => (name, Some(d)),
            None => (key, None),
        };
        let (value, width) = match name {
            "tc" if digits.is_none() => return Some(self.to_string()),
            "tcr" if digits.is_none() => return Some("TCR".into()),
            "sep" if digits.is_none() => return Some(self.separator().to_string()),
            "field" if digits == Some("*") => return Some(" ".into()),
            "hh" => (self.hours as u64, 2),
            "mm" => (self.minutes as u64, 2),
            "ss" => (self.seconds as u64, 2),
            "ff" => (self.frames as u64, 2),
            "frame" => (self.frame_number(rate), 1),
            "field" => (parity as u64 % 2 + 1, 1),
            _ => return None,
        };
        pad(value, digits, width)
    }

    /// 文の中の `{名前}` を [`Self::expand`] で置き換える。知らない名前と `\{` はそのまま残す
    pub fn substitute(&self, rate: impl Into<TimecodeRate>, parity: u8, text: &str) -> String {
        self.substitute_marked(rate, parity, "TCR", false, &|_| None, text)
    }

    /// 見出し `{tcr}` を `label` にし、`mark` なら `{field:*}` を第 2 フィールドで `*` にする [`Self::substitute`]。
    /// どちらもソニーのベータカムのデッキの表記。`extra` は、ほかの名前の値を返す (知らない名前なら None)
    pub fn substitute_marked(
        &self,
        rate: impl Into<TimecodeRate>,
        parity: u8,
        label: &str,
        mark: bool,
        extra: &dyn Fn(&str) -> Option<String>,
        text: &str,
    ) -> String {
        let rate = rate.into();
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(['{', '\\']) {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            let value = |key: &str| match key {
                "tcr" => Some(label.into()),
                "field:*" if mark && parity % 2 == 1 => Some("*".into()),
                _ => extra(key).or_else(|| self.expand(rate, parity, key)),
            };
            let value = rest.strip_prefix('{').and_then(|r| r.split_once('}')).and_then(|(key, after)| Some((value(key)?, after)));
            if let Some((v, after)) = value {
                out.push_str(&v);
                rest = after;
                continue;
            }
            // `\` は次の 1 文字と組にして写す
            let n = if rest.starts_with('{') { 1 } else { rest.chars().take(2).map(char::len_utf8).sum() };
            out.push_str(&rest[..n]);
            rest = &rest[n..];
        }
        out + rest
    }

    /// フレームの前の記号
    fn separator(&self) -> char {
        if self.drop_frame { ';' } else { ':' }
    }
}

/// 置換の桁数の指定 (`5` = ゼロ埋め、`_5` = 空白埋め、なければ `width` 桁にゼロ埋め) に従って数を書く。読めない指定なら None
pub fn pad(value: u64, digits: Option<&str>, width: usize) -> Option<String> {
    let Some(d) = digits else { return Some(format!("{value:0width$}")) };
    let (blank, d) = match d.strip_prefix('_') {
        Some(d) => (true, d),
        None => (false, d),
    };
    let width = d.parse::<usize>().ok().filter(|w| (1..=9).contains(w))?;
    Some(if blank { format!("{value:width$}") } else { format!("{value:0width$}") })
}

/// 時:分:秒:フレーム。ドロップフレームならフレームの前を `;` にする
impl std::fmt::Display for Timecode {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let sep = self.separator();
        write!(f, "{:02}:{:02}:{:02}{sep}{:02}", self.hours, self.minutes, self.seconds, self.frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::{NTSC, PAL};

    /// 開始値とノンドロップ。通しのフレーム数は値から戻せる
    #[test]
    fn timecode_clock() {
        let clock = |drop_frame, start| TimecodeClock { drop_frame, start: TimecodeClock::parse_start(start) };
        let at = |s: &Standard, drop, start, n| clock(drop, start).at(s, n).to_string();
        assert_eq!(at(&NTSC, true, "01:00:00:00", 0), "01:00:00;00");
        assert_eq!(at(&NTSC, true, "01:00:00:00", 1800), "01:01:00;02");
        assert_eq!(at(&NTSC, false, "01:00:00;00", 1800), "01:01:00:00");
        assert_eq!(at(&PAL, true, "10:00", 25), "10:00:01:00");
        assert_eq!(at(&PAL, true, "23:59:59:24", 1), "00:00:00:00");
        assert_eq!(at(&NTSC, true, "23:59:59:29", 1), "00:00:00;00");
        // 飛ばされる番号・範囲外・読めない文
        assert_eq!(at(&NTSC, true, "00:01:00:00", 0), "00:01:00;02");
        assert_eq!(at(&PAL, true, "99:99:999:99", 0), "23:59:59:24");
        assert_eq!(at(&NTSC, true, "abc", 5), "00:00:00;05");
        for s in [&NTSC, &PAL] {
            for drop in [true, false] {
                for n in (0..40_000).chain(1_000_000..1_002_000) {
                    assert_eq!(clock(drop, "").at(s, n).frame_number(s), n);
                }
            }
        }
    }

    #[test]
    fn timecode_substitution() {
        let tc = Timecode { hours: 1, minutes: 2, seconds: 3, frames: 4, drop_frame: false };
        let sub = |t| tc.substitute(&NTSC, 1, t);
        assert_eq!(sub("TCR {tc}"), "TCR 01:02:03:04");
        assert_eq!(sub("{tcr} {tc}"), "TCR 01:02:03:04");
        let deck = |parity, still| tc.substitute_marked(&NTSC, parity, "TCR", still, &|_| None, "{tcr}.{tc}{field:*}");
        assert_eq!([deck(0, true), deck(1, true)], ["TCR.01:02:03:04 ", "TCR.01:02:03:04*"]);
        assert_eq!([deck(0, false), deck(1, false)], ["TCR.01:02:03:04 "; 2]);
        assert_eq!(tc.substitute_marked(&NTSC, 1, "T*R", false, &|_| None, r"{tcr} {ss} TCR \{tcr}"), r"T*R 03 TCR \{tcr}");
        assert_eq!(sub("{hh:1}:{mm}:{ss}.{ff:3}"), "1:02:03.004");
        assert_eq!(sub("{hh:_2}時{sep}{field}"), " 1時:2");
        assert_eq!(sub("F{frame:7} {frame}"), "F0111694 111694");
        assert_eq!(sub(r"\{hh} \\{hh} {h} {hh:0} {hh:x} {tc:2} {hh"), r"\{hh} \\01 {h} {hh:0} {hh:x} {tc:2} {hh");
        assert_eq!(sub(r"{date}{ss}\"), r"{date}03\");
    }

    #[test]
    fn other_rates() {
        assert_eq!(TimecodeRate::new(30000.0 / 1001.0), (&NTSC).into());
        assert_eq!(TimecodeRate::new(25.0), (&PAL).into());
        assert_eq!(Timecode::from_frame(TimecodeRate::new(24.0), 24 * 60).to_string(), "00:01:00:00");
        assert_eq!(Timecode::from_frame(TimecodeRate::new(30.0), 1800).to_string(), "00:01:00:00");
        assert_eq!(Timecode::from_frame(TimecodeRate::new(60.0), 119).to_string(), "00:00:01:59");
    }
}
