//! The sign-in window. Runs as its own short-lived process (`spot-rust --login-window`) so that
//! its event loop, WebView2 profile and crashes are isolated from the player, and so the cookies
//! go straight from the browser into DPAPI-encrypted storage without crossing a pipe.
//!
//! The user types their password into Google's real login page; this program never sees it.
//! The session cookies for music.youtube.com are saved encrypted, and the browser profile is kept for the
//! web player (see webchild.rs); signing out deletes both.

use crate::secure;
use std::time::{Duration, Instant};

const LOGIN_URL: &str = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&prompt=select_account&continue=https%3A%2F%2Fmusic.youtube.com%2F";

const HANDOFF_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";

/// Exit code 0 = session saved, 1 = window closed without signing in, 2 = failed.
pub fn run() -> i32 {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, StartCause, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::WindowBuilder;
    use wry::{WebContext, WebViewBuilder};

    // Start from a clean profile so a leftover Google login can't be picked up silently,
    // and the user chooses the account explicitly. (Signing in is only offered while signed out.)
    let dir = secure::webview_dir();
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return 2;
    }

    let event_loop = EventLoop::new();
    let Ok(window) = WindowBuilder::new()
        .with_title("Sign in to YouTube Music — Spot-Rust")
        .with_inner_size(LogicalSize::new(520.0, 760.0))
        .build(&event_loop)
    else {
        return 2;
    };
    let mut ctx = WebContext::new(Some(dir.clone()));
    let Ok(webview) = WebViewBuilder::with_web_context(&mut ctx).with_url(LOGIN_URL).build(&window) else {
        return 2;
    };

    let mut good_polls = 0u32;
    let mut bare_polls = 0u32; // polls spent on YouTube Music without a session
    let mut handoffs = 0u32;
    let started = Instant::now();
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(1000));
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                let _ = std::fs::remove_dir_all(&dir);
                std::process::exit(1);
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if started.elapsed() > Duration::from_secs(15 * 60) {
                    let _ = std::fs::remove_dir_all(&dir);
                    std::process::exit(1);
                }
                // Done once the browser holds a YouTube session. Don't depend on which page it is on.
                let url = webview.url().unwrap_or_default();
                let cookies: Vec<(String, String)> = webview
                    .cookies_for_url("https://music.youtube.com/")
                    .map(|v| v.iter().map(|c| (c.name().to_string(), c.value().to_string())).collect())
                    .unwrap_or_default();
                // Diagnostics: page (no query string) and cookie NAMES only, never values.
                let page = url.split(['?', '#']).next().unwrap_or("");
                let names: Vec<&str> = cookies.iter().map(|c| c.0.as_str()).collect();
                log(&format!("page={page} cookies={}", names.join(",")));
                if ytm::Auth::from_cookies(&cookies, 0).is_some() {
                    good_polls += 1;
                    if good_polls >= 2 {
                        let code = match secure::save(&cookies, 0) {
                            Ok(()) => 0,
                            Err(e) => {
                                log(&format!("save failed: {e}"));
                                2
                            }
                        };
                        log(&format!("done code={code}"));
                        // Keep the profile: the web player reuses this signed-in browser profile.
                        if code != 0 {
                            let _ = std::fs::remove_dir_all(&dir);
                        }
                        std::process::exit(code);
                    }
                } else {
                    good_polls = 0;
                    // Signed in to Google but YouTube Music loaded signed-out (its own cookies were never
                    // issued). Ask YouTube's sign-in handoff to pick up the Google session. Tried twice at most.
                    if page.starts_with("https://music.youtube.com") {
                        bare_polls += 1;
                        if bare_polls >= 4 && handoffs < 2 {
                            bare_polls = 0;
                            handoffs += 1;
                            log("handoff to YouTube sign-in");
                            let _ = webview.load_url(HANDOFF_URL);
                        }
                    } else {
                        bare_polls = 0;
                    }
                }
            }
            _ => {}
        }
    });
}

fn log(line: &str) {
    use std::io::Write;
    let dir = secure::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("login.log")) {
        let _ = writeln!(f, "{line}");
    }
}
