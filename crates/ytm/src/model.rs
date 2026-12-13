use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Song,
    Album,
    Artist,
    Playlist,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArtistRef {
    pub name: String,
    pub id: Option<String>,
}

/// One thing you can see in a list: a track, album, artist or playlist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    /// `videoId` for songs, `browseId` for everything else.
    pub id: String,
    pub title: String,
    /// Display line under the title ("Artist • Album", "Album • Artist • 2001").
    pub subtitle: String,
    pub artists: Vec<ArtistRef>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub duration: Option<u32>,
    pub thumb: Option<String>,
    /// Playlist that should be played with this item (radio / album playlist).
    pub playlist_id: Option<String>,
    pub explicit: bool,
}

impl Item {
    pub fn artist_line(&self) -> String {
        if self.artists.is_empty() {
            self.subtitle.clone()
        } else {
            self.artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    }
    pub fn is_song(&self) -> bool {
        self.kind == Kind::Song
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Shelf {
    pub title: String,
    pub subtitle: String,
    pub items: Vec<Item>,
}

/// An album, artist or playlist page.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Page {
    pub kind: Option<Kind>,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub artists: Vec<ArtistRef>,
    pub thumb: Option<String>,
    pub description: String,
    /// Playlist id to hand to `next` to play the whole page.
    pub play_playlist_id: Option<String>,
    pub shelves: Vec<Shelf>,
    /// Token for the next batch of tracks (long playlists load ~100 at a time).
    pub continuation: Option<String>,
}

impl Page {
    /// The tracks of an album/playlist page (first shelf made of songs), or the
    /// artist's "Songs" shelf.
    pub fn tracks(&self) -> Vec<Item> {
        self.shelves
            .iter()
            .find(|s| !s.items.is_empty() && s.items.iter().all(|i| i.is_song()))
            .map(|s| s.items.clone())
            .unwrap_or_default()
    }
}

/// A "Moods & genres" tile.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Category {
    pub section: String,
    pub title: String,
    pub browse_id: String,
    pub params: Option<String>,
    /// ARGB stripe colour the web client shows beside the title.
    pub color: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct Home {
    pub shelves: Vec<Shelf>,
    pub continuation: Option<String>,
    /// The mood pills at the top of the feed ("Relax", "Workout"...), each with its browse `params`.
    pub chips: Vec<MoodChip>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MoodChip {
    pub label: String,
    pub params: String,
}

/// What the player endpoint told us about how to fetch the audio.
#[derive(Clone, Debug)]
pub struct StreamInfo {
    pub video_id: String,
    pub url: String,
    pub itag: u32,
    pub mime: String,
    pub bitrate: u32,
    pub content_length: Option<u64>,
    pub duration: Option<u32>,
    pub user_agent: String,
    pub client: &'static str,
    /// Unix time the URL stops working.
    pub expires: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Lyrics {
    /// (seconds, text), sorted by time. Empty when only plain lyrics exist.
    pub synced: Vec<(f64, String)>,
    pub plain: String,
    pub source: String,
}

impl Lyrics {
    pub fn is_empty(&self) -> bool {
        self.synced.is_empty() && self.plain.trim().is_empty()
    }
    /// Index of the line being sung at `t` seconds.
    pub fn line_at(&self, t: f64) -> Option<usize> {
        if self.synced.is_empty() || t < self.synced[0].0 {
            return None;
        }
        Some(self.synced.partition_point(|(ts, _)| *ts <= t) - 1)
    }
}
