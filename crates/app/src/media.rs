//! Windows System Media Transport Controls: hardware media keys, the volume-flyout
//! "now playing" card and lock-screen controls. Everything is best-effort: if SMTC
//! can't be created the app simply runs without it.

use audio::State as PlayState;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use ytm::Item;

pub enum MediaCmd {
    Play,
    Pause,
    Toggle,
    Next,
    Prev,
    Stop,
    SeekTo(f64),
    SeekBy(f64),
}

pub struct Media {
    controls: MediaControls,
    rx: Receiver<MediaCmd>,
    track: Option<String>,
    state: Option<PlayState>,
    pushed_at: Instant,
}

impl Media {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let hwnd = match cc.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => h.hwnd.get() as *mut std::ffi::c_void,
            _ => return None,
        };
        let mut controls = MediaControls::new(PlatformConfig {
            dbus_name: "spot_rust",
            display_name: "Spot-Rust",
            hwnd: Some(hwnd),
        })
        .ok()?;
        let (tx, rx) = channel();
        controls
            .attach(move |e: MediaControlEvent| {
                let cmd = match e {
                    MediaControlEvent::Play => MediaCmd::Play,
                    MediaControlEvent::Pause => MediaCmd::Pause,
                    MediaControlEvent::Toggle => MediaCmd::Toggle,
                    MediaControlEvent::Next => MediaCmd::Next,
                    MediaControlEvent::Previous => MediaCmd::Prev,
                    MediaControlEvent::Stop => MediaCmd::Stop,
                    MediaControlEvent::SetPosition(p) => MediaCmd::SeekTo(p.0.as_secs_f64()),
                    MediaControlEvent::SeekBy(dir, d) => {
                        let s = d.as_secs_f64();
                        MediaCmd::SeekBy(if matches!(dir, souvlaki::SeekDirection::Forward) { s } else { -s })
                    }
                    MediaControlEvent::Seek(dir) => {
                        MediaCmd::SeekBy(if matches!(dir, souvlaki::SeekDirection::Forward) { 5.0 } else { -5.0 })
                    }
                    _ => return,
                };
                let _ = tx.send(cmd);
            })
            .ok()?;
        Some(Self { controls, rx, track: None, state: None, pushed_at: Instant::now() })
    }

    pub fn poll(&self) -> Vec<MediaCmd> {
        self.rx.try_iter().collect()
    }

    /// Tell Windows what is playing. Cheap to call every frame: it only talks to the OS on change.
    pub fn sync(&mut self, now: Option<&Item>, state: PlayState, pos: f64, dur: f64) {
        let id = now.map(|n| n.id.clone());
        if id != self.track {
            self.track = id;
            self.state = None;
            if let Some(n) = now {
                let artist = n.artist_line();
                let _ = self.controls.set_metadata(MediaMetadata {
                    title: Some(&n.title),
                    artist: Some(&artist),
                    album: n.album.as_deref(),
                    cover_url: n.thumb.as_deref(),
                    duration: (dur > 0.0).then(|| Duration::from_secs_f64(dur)),
                });
            }
        }
        if self.state != Some(state) || self.pushed_at.elapsed() > Duration::from_secs(5) {
            self.state = Some(state);
            self.pushed_at = Instant::now();
            let progress = Some(MediaPosition(Duration::from_secs_f64(pos.max(0.0))));
            let _ = self.controls.set_playback(match state {
                PlayState::Playing => MediaPlayback::Playing { progress },
                PlayState::Paused => MediaPlayback::Paused { progress },
                _ => MediaPlayback::Stopped,
            });
        }
    }
}
