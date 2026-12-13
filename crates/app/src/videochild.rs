//! The video window: `spot-rust --video-window <videoId>`. Opens a window with the song's official
//! music video in YouTube's own player (with its own sound and controls). It uses a separate browser
//! profile from the web player, so both can run at once. Closing the window ends the process; so does
//! the app going away (stdin closing).

use crate::secure;
use std::io::BufRead;

enum Ev {
    Quit,
}

pub fn run(id: &str) -> i32 {
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::WindowBuilder;
    use wry::{WebContext, WebViewBuilder, WebViewBuilderExtWindows};

    // only a plain video id ever reaches the URL
    let id: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    if id.is_empty() {
        return 2;
    }
    let dir = secure::data_dir().join("video-profile");
    if std::fs::create_dir_all(&dir).is_err() {
        return 2;
    }
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            if line.is_err() {
                break;
            }
        }
        let _ = proxy.send_event(Ev::Quit);
    });
    let Ok(window) = WindowBuilder::new()
        .with_title("Spot-Rust · Music video")
        .with_inner_size(tao::dpi::LogicalSize::new(1100.0, 640.0))
        .build(&event_loop)
    else {
        return 2;
    };
    let mut ctx = WebContext::new(Some(dir));
    let Ok(_webview) = WebViewBuilder::with_web_context(&mut ctx)
        .with_url(format!("https://www.youtube.com/watch?v={id}"))
        .with_additional_browser_args("--autoplay-policy=no-user-gesture-required")
        .build(&window)
    else {
        return 2;
    };
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _keep = (&_webview, &ctx);
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(Ev::Quit) => {
                std::process::exit(0)
            }
            _ => {}
        }
    });
}
