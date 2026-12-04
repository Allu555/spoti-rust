//! The web player: `spot-rust --web-player`, a long-lived child process that plays a track through
//! YouTube Music's own web page, used when YouTube refuses to give the native client the audio
//! (its "confirm you're not a bot" check). It is the real YouTube player, running its own scripts,
//! signed in as the user via the browser profile that sign-in created. Nothing is extracted or
//! re-streamed: the page plays the audio itself.
//!
//! Protocol: one command per line on stdin, one JSON event per line on stdout. stdin closing
//! (the app quit or crashed) makes this process exit, so it can never outlive the app.
//!
//!   stdin : load <id> | play | pause | seek <secs> | volume <0..1> | stop | show | hide | quit
//!   stdout: {"e":"ready"} {"e":"info","signed_in":bool}
//!           {"e":"tick","id":..,"t":..,"d":..,"paused":..,"ad":..,"vol":..,"ready":..}
//!           {"e":"ended"} {"e":"error","m":..}

use crate::secure;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

const INIT_JS: &str = r#"
(function () {
  if (window.top !== window || location.hostname !== 'music.youtube.com' || window.__sr) return;
  window.__sr = 1;
  const post = (o) => { try { window.ipc.postMessage(JSON.stringify(o)); } catch (e) {} };
  // Ads play silently: mute while an ad is showing, restore as soon as the song starts.
  let mutedByUs = false;
  setInterval(() => {
    const v = document.querySelector('video');
    if (!v) return;
    const ad = !!document.querySelector('.ad-showing, .ytp-ad-player-overlay');
    if (ad && !v.muted) { v.muted = true; mutedByUs = true; }
    else if (!ad && mutedByUs) { v.muted = false; mutedByUs = false; }
  }, 50);
  setInterval(() => {
    // Press the player's own "Skip" button when YouTube offers one on a skippable ad (as a user would).
    const skip = document.querySelector('.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button-container button');
    if (skip) { try { skip.click(); } catch (e) {} }
    const v = document.querySelector('video');
    const id = new URL(location.href).searchParams.get('v');
    post({
      e: 'tick', id: id, t: v ? v.currentTime : 0, d: v && isFinite(v.duration) ? v.duration : 0,
      paused: v ? v.paused : true, vol: v ? v.volume : 1, ready: v ? v.readyState : 0,
      ad: !!document.querySelector('.ad-showing, .ytp-ad-player-overlay')
    });
  }, 400);
})();
"#;

enum Ev {
    Cmd(String),
    Tick(Value),
    Quit,
}

fn emit(v: Value) {
    let out = std::io::stdout();
    let mut o = out.lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

fn log(line: &str) {
    let dir = secure::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("web-player.log")) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn run() -> i32 {
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::WindowBuilder;
    use wry::{WebContext, WebViewBuilder, WebViewBuilderExtWindows};

    let dir = secure::webview_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return 2;
    }
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // stdin → events; EOF means the app is gone.
    {
        let p = proxy.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                match line {
                    Ok(l) => {
                        let _ = p.send_event(Ev::Cmd(l));
                    }
                    Err(_) => break,
                }
            }
            let _ = p.send_event(Ev::Quit);
        });
    }

    let Ok(window) = WindowBuilder::new()
        .with_title("Spot-Rust web player")
        .with_inner_size(tao::dpi::LogicalSize::new(1000.0, 650.0))
        .with_visible(false)
        .build(&event_loop)
    else {
        emit(json!({"e":"error","m":"couldn't create the player window"}));
        return 2;
    };
    let mut ctx = WebContext::new(Some(dir));
    let p = proxy.clone();
    let built = WebViewBuilder::with_web_context(&mut ctx)
        .with_url("https://music.youtube.com/")
        .with_initialization_script(INIT_JS)
        .with_ipc_handler(move |req| {
            if let Ok(v) = serde_json::from_str::<Value>(req.body()) {
                let _ = p.send_event(Ev::Tick(v));
            }
        })
        // Play without a click; keep timers/rendering running while the window is hidden; and leave the
        // system media keys / overlay to the main app instead of registering a second one.
        .with_additional_browser_args(
            "--autoplay-policy=no-user-gesture-required \
             --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,HardwareMediaKeyHandling,MediaSessionService \
             --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows",
        )
        .build(&window);
    let webview = match built {
        Ok(w) => w,
        Err(e) => {
            emit(json!({"e":"error","m":format!("WebView2 is not available: {e}")}));
            return 2;
        }
    };
    log("started");
    emit(json!({"e":"ready"}));

    let mut want: Option<String> = None;
    let mut playing = true; // what the app wants once a track is loaded
    let mut volume = 1.0f64;
    let mut ended_sent = false;
    let mut seen = false; // the requested track has been on the page
    let mut last_kick = Instant::now();
    let mut ticks = 0u64;
    let mut checked_signin = false;

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let eval = |js: &str| {
            let _ = webview.evaluate_script(js);
        };
        let Event::UserEvent(ev) = event else { return };
        match ev {
            Ev::Quit => std::process::exit(0),
            Ev::Cmd(line) => {
                let (cmd, arg) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                log(&format!("cmd {cmd}"));
                match cmd {
                    "load" => {
                        // only a plain video id ever reaches the URL
                        let id: String = arg.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
                        if id.is_empty() {
                            return;
                        }
                        want = Some(id.clone());
                        playing = true;
                        ended_sent = false;
                        seen = false;
                        let _ = webview.load_url(&format!("https://music.youtube.com/watch?v={id}"));
                    }
                    "play" => {
                        playing = true;
                        eval("(v=>v&&v.play())(document.querySelector('video'))");
                    }
                    "pause" => {
                        playing = false;
                        eval("(v=>v&&v.pause())(document.querySelector('video'))");
                    }
                    "seek" => {
                        if let Ok(s) = arg.trim().parse::<f64>() {
                            eval(&format!("(v=>{{if(v)v.currentTime={s}}})(document.querySelector('video'))"));
                        }
                    }
                    "volume" => {
                        if let Ok(v) = arg.trim().parse::<f64>() {
                            volume = v.clamp(0.0, 1.0);
                            eval(&format!("(v=>{{if(v)v.volume={volume}}})(document.querySelector('video'))"));
                        }
                    }
                    "stop" => {
                        want = None;
                        eval("(v=>v&&v.pause())(document.querySelector('video'))");
                        let _ = webview.load_url("https://music.youtube.com/");
                    }
                    "show" => window.set_visible(true),
                    "hide" => window.set_visible(false),
                    "quit" => std::process::exit(0),
                    _ => {}
                }
            }
            Ev::Tick(v) => {
                ticks += 1;
                if ticks % 25 == 1 {
                    log(&format!("tick {}", v.to_string().chars().take(160).collect::<String>()));
                }
                if !checked_signin {
                    checked_signin = true;
                    let signed = webview
                        .cookies_for_url("https://music.youtube.com/")
                        .map(|c| c.iter().any(|k| k.name() == "SAPISID" || k.name() == "__Secure-3PAPISID"))
                        .unwrap_or(false);
                    emit(json!({"e":"info","signed_in":signed}));
                }
                let id = v["id"].as_str().unwrap_or("").to_string();
                let Some(w) = want.clone() else { return };
                if id != w {
                    // Still loading, or YouTube Music moved on to its own next track: never let it.
                    if seen && !ended_sent {
                        eval("(v=>v&&v.pause())(document.querySelector('video'))");
                        ended_sent = true;
                        emit(json!({"e":"ended"}));
                    }
                    return;
                }
                seen = true;
                let (t, d) = (v["t"].as_f64().unwrap_or(0.0), v["d"].as_f64().unwrap_or(0.0));
                let ad = v["ad"].as_bool().unwrap_or(false);
                let paused = v["paused"].as_bool().unwrap_or(true);
                if !ad && d > 1.0 && t >= d - 0.6 && !ended_sent {
                    eval("(v=>v&&v.pause())(document.querySelector('video'))");
                    ended_sent = true;
                    emit(json!({"e":"ended"}));
                    return;
                }
                if (v["vol"].as_f64().unwrap_or(1.0) - volume).abs() > 0.01 {
                    eval(&format!("(v=>{{if(v)v.volume={volume}}})(document.querySelector('video'))"));
                }
                if playing && paused && !ended_sent && last_kick.elapsed() > Duration::from_secs(2) {
                    last_kick = Instant::now();
                    eval("(v=>v&&v.play())(document.querySelector('video'))");
                }
                emit(v);
            }
        }
    });
}
