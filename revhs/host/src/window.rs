//! 部屋を映すウィンドウ。OS の WebView (Windows では WebView2) に、このプロセスが配る画面を開く。

use std::path::PathBuf;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Fullscreen, Theme, WindowBuilder};
use wry::{DragDropEvent, WebContext, WebViewBuilder};

/// 画面が出るまでの下地。ページの背景と同じ色にして、白く光らせない
const BACKGROUND: (u8, u8, u8, u8) = (7, 8, 10, 255);

/// ウィンドウを開き、閉じられるまで戻らない。ファイルを落とされたら `drop` に渡し、
/// 閉じたら `quit` を呼んでからプロセスを終える
pub fn run(port: u16, data: PathBuf, drop: impl Fn(Vec<PathBuf>) + 'static, quit: impl FnOnce() + 'static) -> Result<(), Box<dyn std::error::Error>> {
    let events = EventLoopBuilder::<()>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("reVHS")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 360.0))
        .with_theme(Some(Theme::Dark))
        .with_background_color(BACKGROUND)
        .build(&events)?;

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
        // ページから届くのは、F11 が押された知らせだけ
        .with_ipc_handler(move |m| {
            if m.body() == "fullscreen" {
                let _ = proxy.send_event(());
            }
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
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(()) => {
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
