//! 画面とコンソールに出す言葉の言語。はじめは OS の表示言語で、部屋のページがつながると、そこで選んだ言語に合わせる。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

fn japanese() -> &'static AtomicBool {
    static JAPANESE: OnceLock<AtomicBool> = OnceLock::new();
    JAPANESE.get_or_init(|| AtomicBool::new(system_is_japanese()))
}

#[cfg(windows)]
fn system_is_japanese() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    const PRIMARY: u16 = 0x3FF;
    const JAPANESE: u16 = 0x11;
    // SAFETY: 引数がなく、番号を返すだけ
    unsafe { GetUserDefaultUILanguage() & PRIMARY == JAPANESE }
}

#[cfg(not(windows))]
fn system_is_japanese() -> bool {
    let set = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG")).is_some_and(|l| l.starts_with("ja"))
}

/// 部屋のページの接続先 (`/ws?lang=en`) から、言語を受け取る
pub fn follow(path: &str) {
    if let Some(ja) = asked(path) {
        japanese().store(ja, Ordering::Relaxed);
    }
}

/// 接続先に書かれた言語が日本語か。書かれていないか、知らない言語なら None
fn asked(path: &str) -> Option<bool> {
    let (_, query) = path.split_once('?')?;
    match query.split('&').find_map(|q| q.strip_prefix("lang="))? {
        "ja" => Some(true),
        "en" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    /// テストで使う言語。OS の表示言語に左右されないように、決めなければ英語
    pub static TESTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 今の言語の言葉を選ぶ
pub fn say<T>(ja: T, en: T) -> T {
    #[cfg(test)]
    return if TESTING.get() { ja } else { en };
    #[cfg(not(test))]
    if japanese().load(Ordering::Relaxed) { ja } else { en }
}

/// 日本語の部屋で、デッキとテレビの画面の文字も日本語にするか。
/// 日本語のフォント (`crates/rarvs-composite/fonts`) を描き終えるまでの間、英語にしておく。
/// 戻すときは `web/src/words.ts` の同じ名前の値も変える
const JAPANESE_OSD: bool = cfg!(test);

/// デッキとテレビの画面に出す言葉を選ぶ
pub fn osd<T>(ja: T, en: T) -> T {
    if JAPANESE_OSD { say(ja, en) } else { en }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_names_its_language() {
        assert_eq!((asked("/ws?lang=ja"), asked("/ws?a=1&lang=en")), (Some(true), Some(false)));
        assert_eq!((asked("/ws"), asked("/ws?lang=fr")), (None, None));
    }
}
