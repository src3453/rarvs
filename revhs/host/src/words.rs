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

/// 日本語の画面表示を、半角カナではなく漢字で書くか
static KANJI: AtomicBool = AtomicBool::new(false);

pub fn kanji() -> bool {
    #[cfg(test)]
    return TESTING.get() && TESTING_KANJI.get();
    #[cfg(not(test))]
    return japanese().load(Ordering::Relaxed) && KANJI.load(Ordering::Relaxed);
}

pub fn set_kanji(on: bool) {
    KANJI.store(on, Ordering::Relaxed);
}

/// 部屋のページの接続先 (`/ws?lang=ja&osd=kanji`) から、言語と画面表示の字を受け取る
pub fn follow(path: &str) {
    match value(path, "osd") {
        Some("kanji") => set_kanji(true),
        Some("kana") => set_kanji(false),
        _ => {}
    }
    if let Some(ja) = asked(path) {
        japanese().store(ja, Ordering::Relaxed);
    }
}

fn value<'a>(path: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = path.split_once('?')?;
    query.split('&').find_map(|q| q.strip_prefix(key)?.strip_prefix('='))
}

/// 接続先に書かれた言語が日本語か。書かれていないか、知らない言語なら None
fn asked(path: &str) -> Option<bool> {
    match value(path, "lang")? {
        "ja" => Some(true),
        "en" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    /// テストで使う言語。OS の表示言語に左右されないように、決めなければ英語
    pub static TESTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub static TESTING_KANJI: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 今の言語の言葉を選ぶ
pub fn say<T>(ja: T, en: T) -> T {
    #[cfg(test)]
    return if TESTING.get() { ja } else { en };
    #[cfg(not(test))]
    if japanese().load(Ordering::Relaxed) { ja } else { en }
}

/// デッキとテレビの画面に出す言葉を選ぶ。日本語には、半角カナと漢字の 2 通りがある
pub fn caption<T>(kana: T, full: T, en: T) -> T {
    say(if kanji() { full } else { kana }, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_names_its_language() {
        assert_eq!((asked("/ws?lang=ja"), asked("/ws?a=1&lang=en")), (Some(true), Some(false)));
        assert_eq!((asked("/ws"), asked("/ws?lang=fr")), (None, None));
        assert_eq!((value("/ws?lang=ja&osd=kanji", "osd"), value("/ws?lang=ja", "osd")), (Some("kanji"), None));
    }
}
