//! Client for YouTube Music's private InnerTube API plus lyrics lookup.

pub mod auth;
pub mod client;
pub mod lyrics;
pub mod model;
pub mod parse;

pub use auth::{AccountInfo, Auth};
pub use client::{is_blocked, Blocked, Client, SearchFilter};
pub use model::*;

impl Client {
    pub fn lyrics(
        &self,
        title: &str,
        artist: &str,
        album: Option<&str>,
        duration: Option<u32>,
    ) -> anyhow::Result<Option<Lyrics>> {
        lyrics::fetch(self.http(), title, artist, album, duration)
    }
}
