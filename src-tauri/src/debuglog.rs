//! デバッグコンソール用のログ。ffmpeg の標準エラーなどを溜め、画面のタブへ流す。
//!
//! 直近 [`CAP`] 行をリングバッファに残す (タブを開く前の出力もさかのぼれる)。
//! 新しい行は `debug-log` イベントで画面へ送る。

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const CAP: usize = 2000;

#[derive(Clone, Serialize)]
pub struct LogLine {
    /// 通し番号 (欠けや重複の判定用)
    pub id: u64,
    /// UNIX 時刻 [ms]
    pub t: u64,
    /// 出どころ (例: "ffmpeg")
    pub source: String,
    pub text: String,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static BUF: Mutex<VecDeque<LogLine>> = Mutex::new(VecDeque::new());
static APP: OnceLock<AppHandle> = OnceLock::new();

pub fn init(app: AppHandle) {
    let _ = APP.set(app);
    rarvs_livein::set_log(push);
}

/// 1 行を記録する (標準エラーにも出す)
pub fn push(source: &str, text: &str) {
    let text = text.trim_end_matches(['\r', '\n']);
    if text.trim().is_empty() {
        return;
    }
    eprintln!("[{source}] {text}");
    let line = LogLine {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        t: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64),
        source: source.to_owned(),
        text: text.to_owned(),
    };
    {
        let mut b = BUF.lock().unwrap();
        if b.len() >= CAP {
            b.pop_front();
        }
        b.push_back(line.clone());
    }
    if let Some(app) = APP.get() {
        let _ = app.emit("debug-log", line);
    }
}

pub fn snapshot() -> Vec<LogLine> {
    BUF.lock().unwrap().iter().cloned().collect()
}

pub fn clear() {
    BUF.lock().unwrap().clear();
}
