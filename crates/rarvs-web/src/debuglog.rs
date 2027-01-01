//! デバッグコンソール用のログ。画面が `debug_log_snapshot` で読む。

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Mutex;
use web_time::{SystemTime, UNIX_EPOCH};

const CAP: usize = 500;

#[derive(Clone, Serialize)]
pub struct LogLine {
    id: u64,
    /// UNIX 時刻 [ms]
    t: u64,
    source: String,
    text: String,
}

static LOG: Mutex<(u64, VecDeque<LogLine>)> = Mutex::new((0, VecDeque::new()));

pub fn push(source: &str, text: &str) {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let (id, lines) = &mut *LOG.lock().unwrap();
    *id += 1;
    if lines.len() >= CAP {
        lines.pop_front();
    }
    lines.push_back(LogLine { id: *id, t, source: source.into(), text: text.into() });
}

pub fn snapshot() -> Vec<LogLine> {
    LOG.lock().unwrap().1.iter().cloned().collect()
}

pub fn clear() {
    LOG.lock().unwrap().1.clear();
}
