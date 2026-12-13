//! Everything the user keeps: likes, saved albums/playlists, history, settings.
//! Stored as JSON in %APPDATA%\SpotRust\library.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use ytm::Item;

/// A playlist the user made inside Spot-Rust (kept on this PC).
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct UserPlaylist {
    pub id: String,
    pub name: String,
    pub tracks: Vec<Item>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Library {
    pub playlists: Vec<UserPlaylist>,
    pub liked: Vec<Item>,
    pub saved: Vec<Item>,
    pub recent: Vec<Item>,
    pub volume: f32,
    pub shuffle: bool,
    /// 0 = off, 1 = all, 2 = one
    pub repeat: u8,
    /// Crossfade length in seconds (0 = off).
    pub crossfade: u8,
    pub eq_on: bool,
    /// Gain in dB for each of the 10 equaliser bands.
    pub eq: [f32; 10],
    /// Custom accent colour (None = the default soft white).
    pub accent: Option<[u8; 3]>,
    /// Pure black surfaces for OLED screens.
    pub oled: bool,
    /// The window's close button hides to the tray instead of quitting.
    pub close_to_tray: bool,
    pub discord_on: bool,
    /// Discord application (client) id the presence is published under.
    pub discord_app_id: String,
}

impl Default for Library {
    fn default() -> Self {
        Self { playlists: vec![], liked: vec![], saved: vec![], recent: vec![], volume: 0.8, shuffle: false, repeat: 0, crossfade: 0, eq_on: false, eq: [0.0; 10], accent: None, oled: false, close_to_tray: true, discord_on: false, discord_app_id: String::new() }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("SpotRust")
}

fn path() -> PathBuf {
    data_dir().join("library.json")
}

impl Library {
    pub fn load() -> Self {
        // Carry over likes/history from the earlier "BitChord" folder name (library only; never the session).
        if !path().exists() {
            let old = data_dir().with_file_name("BitChord").join("library.json");
            if old.exists() {
                let _ = std::fs::create_dir_all(data_dir());
                let _ = std::fs::copy(old, path());
            }
        }
        std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(s) = serde_json::to_string(self) {
            // write-then-rename so a crash can't leave half a file
            let tmp = path().with_extension("tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, path());
            }
        }
    }

    pub fn is_liked(&self, id: &str) -> bool {
        self.liked.iter().any(|i| i.id == id)
    }
    pub fn is_saved(&self, id: &str) -> bool {
        self.saved.iter().any(|i| i.id == id)
    }

    pub fn toggle_like(&mut self, item: &Item) {
        if let Some(p) = self.liked.iter().position(|i| i.id == item.id) {
            self.liked.remove(p);
        } else {
            self.liked.insert(0, item.clone());
        }
        self.save();
    }

    pub fn toggle_saved(&mut self, item: &Item) {
        if let Some(p) = self.saved.iter().position(|i| i.id == item.id) {
            self.saved.remove(p);
        } else {
            self.saved.insert(0, item.clone());
        }
        self.save();
    }

    pub fn playlist(&self, id: &str) -> Option<&UserPlaylist> {
        self.playlists.iter().find(|p| p.id == id)
    }

    /// Creates an empty playlist and returns its id.
    pub fn new_playlist(&mut self, name: Option<String>) -> String {
        let n = self.playlists.len() + 1;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let id = format!("up{stamp}");
        let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("My playlist {n}"));
        self.playlists.push(UserPlaylist { id: id.clone(), name, tracks: vec![] });
        self.save();
        id
    }

    pub fn add_to_playlist(&mut self, id: &str, item: &Item) {
        if let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) {
            if !p.tracks.iter().any(|t| t.id == item.id) {
                p.tracks.push(item.clone());
            }
        }
        self.save();
    }

    pub fn remove_from_playlist(&mut self, id: &str, idx: usize) {
        if let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) {
            if idx < p.tracks.len() {
                p.tracks.remove(idx);
            }
        }
        self.save();
    }

    pub fn rename_playlist(&mut self, id: &str, name: &str) {
        if let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) {
            p.name = name.to_string();
        }
        self.save();
    }

    pub fn delete_playlist(&mut self, id: &str) {
        self.playlists.retain(|p| p.id != id);
        self.save();
    }

    pub fn push_recent(&mut self, item: &Item) {
        self.recent.retain(|i| i.id != item.id);
        self.recent.insert(0, item.clone());
        self.recent.truncate(100);
        self.save();
    }
}

/// What was playing when the app closed, so the next start can pick up where it left off.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Session {
    pub queue: Vec<Item>,
    pub cur: usize,
    pub pos: f64,
}

fn session_path() -> PathBuf {
    data_dir().join("session.json")
}

impl Session {
    pub fn load() -> Option<Session> {
        let s: Session = std::fs::read_to_string(session_path()).ok().and_then(|s| serde_json::from_str(&s).ok())?;
        (s.cur < s.queue.len()).then_some(s)
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(s) = serde_json::to_string(self) {
            let tmp = session_path().with_extension("tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, session_path());
            }
        }
    }
}
