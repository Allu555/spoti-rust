//! Discord Rich Presence ("Listening to ..."): track, artist, album, cover and a progress bar.
//!
//! All talking to Discord happens on a worker thread, so a missing or slow Discord client
//! can never stall the UI. If Discord isn't running it just retries every few seconds.

use discord_rich_presence::activity::{ActivityType, Assets, Timestamps};
use discord_rich_presence::{activity::Activity, DiscordIpc, DiscordIpcClient};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, PartialEq, Debug)]
pub struct Presence {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover: Option<String>,
    /// `Some((position_s, duration_s))` while playing: Discord draws the progress bar from it.
    pub progress: Option<(f64, f64)>,
}

enum Cmd {
    Set(Option<Presence>),
}

pub struct Discord {
    tx: Sender<Cmd>,
    pub app_id: String,
}

impl Discord {
    pub fn start(app_id: &str) -> Self {
        let (tx, rx) = channel::<Cmd>();
        let id = app_id.to_string();
        std::thread::spawn({
            let id = id.clone();
            move || {
                let mut client: Option<DiscordIpcClient> = None;
                let mut want: Option<Presence> = None;
                let mut sent: Option<Option<Presence>> = None;
                let mut next_try = Instant::now();
                loop {
                    match rx.recv_timeout(Duration::from_secs(3)) {
                        Ok(Cmd::Set(p)) => want = p,
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    if sent.as_ref() == Some(&want) {
                        continue;
                    }
                    if client.is_none() && Instant::now() >= next_try {
                        client = DiscordIpcClient::new(&id).ok().and_then(|mut c| c.connect().ok().map(|_| c));
                        if client.is_none() {
                            next_try = Instant::now() + Duration::from_secs(10);
                        }
                    }
                    let Some(c) = client.as_mut() else { continue };
                    let ok = match &want {
                        Some(p) => set(c, p),
                        None => c.clear_activity().is_ok(),
                    };
                    if ok {
                        sent = Some(want.clone());
                    } else {
                        // Discord went away; reconnect on the next round
                        client = None;
                        sent = None;
                    }
                }
                if let Some(mut c) = client {
                    let _ = c.clear_activity();
                    let _ = c.close();
                }
            }
        });
        Self { tx, app_id: id }
    }

    pub fn set(&self, p: Option<Presence>) {
        let _ = self.tx.send(Cmd::Set(p));
    }
}

/// Discord rejects text shorter than two characters.
fn pad(s: &str) -> String {
    let s: String = s.chars().take(120).collect();
    if s.chars().count() < 2 { format!("{s} \u{200b}") } else { s }
}

fn set(c: &mut DiscordIpcClient, p: &Presence) -> bool {
    let title = pad(&p.title);
    let artist = pad(&p.artist);
    let album = pad(p.album.as_deref().unwrap_or("Spot-Rust"));
    let mut assets = Assets::new().large_text(&album);
    if let Some(url) = p.cover.as_deref().filter(|u| u.len() <= 256) {
        assets = assets.large_image(url);
    }
    let mut a = Activity::new().activity_type(ActivityType::Listening).details(&title).assets(assets);
    let paused = pad("Paused");
    match p.progress {
        Some((pos, dur)) => {
            a = a.state(&artist);
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
            let start = (now - pos.max(0.0)) as i64;
            let ts = if dur > 0.0 { Timestamps::new().start(start).end(start + dur as i64) } else { Timestamps::new().start(start) };
            a = a.timestamps(ts);
        }
        None => a = a.state(&paused),
    }
    c.set_activity(a).is_ok()
}
