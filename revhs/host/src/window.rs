//! 部屋を映すウィンドウ。OS の WebView (Windows では WebView2) に、このプロセスが配る画面を開く。

use std::path::PathBuf;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Fullscreen, Theme, WindowBuilder};
use wry::{DragDropEvent, WebContext, WebViewBuilder};

/// 画面が出るまでの下地。ページの背景と同じ色にして、白く光らせない
const BACKGROUND: (u8, u8, u8, u8) = (7, 8, 10, 255);

/// ページから届く頼みごと
enum Ask {
    /// F11 が押された
    Fullscreen,
    /// 箱のラベルの「貼り付け」が押された (macOS だけ。ほかではページが自分で読む)
    #[cfg(target_os = "macos")]
    Paste,
}

/// macOS では、⌘C や ⌘V はメニューの項目として届く。メニューがないと、入力欄で何も起きない。
/// 「終了」(terminate:) は巻き位置を書き留めずに終わるので、ウィンドウを閉じる項目だけを置く
#[cfg(target_os = "macos")]
fn menu() -> muda::Result<muda::Menu> {
    use crate::words::say;
    use muda::{Menu, PredefinedMenuItem as Item, Submenu};
    let app = Submenu::with_items("reVHS", true, &[&Item::close_window(Some(say("reVHS を閉じる", "Close reVHS")))])?;
    let edit = Submenu::with_items(
        say("編集", "Edit"),
        true,
        &[
            &Item::undo(Some(say("取り消す", "Undo"))),
            &Item::redo(Some(say("やり直す", "Redo"))),
            &Item::separator(),
            &Item::cut(Some(say("カット", "Cut"))),
            &Item::copy(Some(say("コピー", "Copy"))),
            &Item::paste(Some(say("ペースト", "Paste"))),
            &Item::select_all(Some(say("すべてを選択", "Select All"))),
        ],
    )?;
    let menu = Menu::with_items(&[&app, &edit])?;
    menu.init_for_nsapp();
    Ok(menu)
}

/// メニューの「ペースト」と同じことをする。WebView のページからは、確認なしにクリップボードを読めない
#[cfg(target_os = "macos")]
fn paste() {
    let Some(main) = objc2::MainThreadMarker::new() else { return };
    let app = objc2_app_kit::NSApplication::sharedApplication(main);
    // SAFETY: paste: は送り手を見ない標準の操作で、宛先はいま入力を受けているもの
    unsafe { app.sendAction_to_from(objc2::sel!(paste:), None, None) };
}

/// ウィンドウを開き、閉じられるまで戻らない。ファイルを落とされたら `drop` に渡し、
/// 閉じたら `quit` を呼んでからプロセスを終える
pub fn run(port: u16, data: PathBuf, drop: impl Fn(Vec<PathBuf>) + 'static, quit: impl FnOnce() + 'static) -> Result<(), Box<dyn std::error::Error>> {
    let events = EventLoopBuilder::<Ask>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("reVHS")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 360.0))
        .with_theme(Some(Theme::Dark))
        .with_background_color(BACKGROUND)
        .build(&events)?;
    #[cfg(target_os = "macos")]
    let menu = menu()?;

    let home = format!("http://127.0.0.1:{port}/");
    let (start, proxy) = (home.clone(), events.create_proxy());
    let mut context = WebContext::new(Some(data));
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_background_color(BACKGROUND)
        // ページからはファイルの場所が分からないので、こちらで受ける
        .with_drag_drop_handler(move |e| {
            if let DragDropEvent::Drop { paths, .. } = e {
                drop(paths);
            }
            true
        })
        // ほかのページへは移らない
        .with_navigation_handler(move |url| url.starts_with(&home))
        .with_ipc_handler(move |m| {
            let ask = match m.body().as_str() {
                "fullscreen" => Ask::Fullscreen,
                #[cfg(target_os = "macos")]
                "paste" => Ask::Paste,
                _ => return,
            };
            let _ = proxy.send_event(ask);
        })
        .with_url(start);
    #[cfg(windows)]
    let webview = {
        use wry::WebViewBuilderExtWindows;
        // 印刷やページ内検索など、ブラウザのキーは使わない
        builder.with_browser_accelerator_keys(false).build(&window)?
    };
    #[cfg(target_os = "macos")]
    let webview = builder.build(&window)?;
    #[cfg(not(any(windows, target_os = "macos")))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().ok_or_else(|| crate::words::say("ウィンドウの中身を作れません", "Cannot create the window contents"))?)?
    };
    let _ = webview.focus();

    let mut quit = Some(quit);
    events.run(move |event, _, flow| {
        // WebView は、ウィンドウを閉じるまで持っておく
        let _keep = (&webview, &context);
        #[cfg(target_os = "macos")]
        let _keep = &menu;
        *flow = ControlFlow::Wait;
        match event {
            #[cfg(target_os = "macos")]
            Event::UserEvent(Ask::Paste) => paste(),
            Event::UserEvent(Ask::Fullscreen) => {
                let next = window.fullscreen().is_none().then_some(Fullscreen::Borderless(None));
                window.set_fullscreen(next);
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                window.set_visible(false);
                if let Some(q) = quit.take() {
                    q();
                }
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    })
}
