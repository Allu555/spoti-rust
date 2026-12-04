//! App side of the web player: spawns `spot-rust --web-player` and mirrors its state.

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub enum WebEvent {
    Ready,
    Info { signed_in: bool },
    Ended,
    Error(String),
    Tick(Value),
}

#[derive(Clone, Default)]
pub struct WebState {
    pub id: String,
    pub t: f64,
    pub d: f64,
    pub paused: bool,
    pub ad: bool,
    pub seen: bool, // a tick for the requested track has arrived
}

pub struct WebPlayer {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<WebEvent>,
    pub state: WebState,
    pub want: Option<String>,
    pub ended: bool,
    pub requested_at: Instant,
    pub volume: f32,
}

impl WebPlayer {
    pub fn spawn(ctx: eframe::egui::Context, volume: f32) -> anyhow::Result<Self> {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg("--web-player").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn()?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow::anyhow!("no stdout"))?;
        let stdin = child.stdin.take();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let ev = match v["e"].as_str() {
                    Some("ready") => WebEvent::Ready,
                    Some("info") => WebEvent::Info { signed_in: v["signed_in"].as_bool().unwrap_or(false) },
                    Some("ended") => WebEvent::Ended,
                    Some("error") => WebEvent::Error(v["m"].as_str().unwrap_or("web player error").to_string()),
                    Some("tick") => WebEvent::Tick(v),
                    _ => continue,
                };
                if tx.send(ev).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
            let _ = tx.send(WebEvent::Error("the web player process exited".into()));
            ctx.request_repaint();
        });
        let mut me = Self {
            child,
            stdin,
            rx,
            state: WebState::default(),
            want: None,
            ended: false,
            requested_at: Instant::now(),
            volume,
        };
        me.send(&format!("volume {volume}"));
        Ok(me)
    }

    pub fn send(&mut self, line: &str) {
        if let Some(s) = self.stdin.as_mut() {
            let _ = writeln!(s, "{line}");
            let _ = s.flush();
        }
    }

    pub fn load(&mut self, id: &str) {
        self.want = Some(id.to_string());
        self.state = WebState::default();
        self.ended = false;
        self.requested_at = Instant::now();
        self.send(&format!("load {id}"));
    }

    pub fn stop_track(&mut self) {
        if self.want.take().is_some() {
            self.send("stop");
        }
        self.state = WebState::default();
        self.ended = false;
    }

    /// Drain pending events; returns the non-tick ones for the app to act on.
    pub fn poll(&mut self) -> Vec<WebEvent> {
        let mut out = vec![];
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WebEvent::Tick(v) => {
                    if self.want.as_deref() == v["id"].as_str() {
                        self.state = WebState {
                            id: v["id"].as_str().unwrap_or("").to_string(),
                            t: v["t"].as_f64().unwrap_or(0.0),
                            d: v["d"].as_f64().unwrap_or(0.0),
                            paused: v["paused"].as_bool().unwrap_or(true),
                            ad: v["ad"].as_bool().unwrap_or(false),
                            seen: true,
                        };
                    }
                }
                WebEvent::Ended => {
                    self.ended = true;
                    out.push(WebEvent::Ended);
                }
                other => out.push(other),
            }
        }
        out
    }
}

impl Drop for WebPlayer {
    /// Closing stdin makes the child exit; wait briefly so its browser profile is released
    /// (sign-out and sign-in delete/replace that folder), then force it if it hangs.
    fn drop(&mut self) {
        self.stdin = None;
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(3) {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
