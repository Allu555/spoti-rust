# Spot-Rust

<img src="assets/logo.png" width="96" align="right" alt="Spot-Rust logo">

A native Windows YouTube Music client in Rust.

A native Windows YouTube Music client written in Rust: one `.exe`, no browser, no Electron,
no JavaScript runtime. It's a ground-up Rust re-implementation of the behaviour of
[BitChord](https://github.com/kushagrasinghx/BitChord) (Android/web). How the original
works, and how this maps onto it: **[docs/ANALYSIS.md](docs/ANALYSIS.md)**.

## Look
![Demo: Home, Browse, Library, Liked Songs, Now Playing](docs/demo/demo.gif)

*A quick tour (also as [MP4](docs/demo/demo.mp4)): Home → Browse → Library → Liked Songs → Now Playing.*

A dark, neutral, Apple Music-style interface: no bright theme colours, soft hover lifts on cards, a floating player bar and a wavy seek bar that moves while music plays.

| | |
|---|---|
| ![Home](docs/screenshots/home.png) **Home** | ![Browse](docs/screenshots/browse.png) **Browse** |
| ![Album](docs/screenshots/album.png) **Album page** | ![Liked Songs](docs/screenshots/liked.png) **Liked Songs** |
| ![Library](docs/screenshots/library.png) **Library & your playlists** | ![Lyrics](docs/screenshots/lyrics.png) **Synced lyrics** |

![Now Playing](docs/screenshots/now.png)
**Now Playing** takes its colours from the cover art and glows around it.

## Features
- Search (all / songs / albums / artists / playlists) with live suggestions
- Home, Browse (charts, new releases, moods & genres)
- Album, artist and playlist pages in the Apple Music style
- Playback of YouTube Music audio (AAC, decoded natively → WASAPI), gapless-ish with
  next-track prefetch, seek, volume, shuffle, repeat, queue with automatic radio
- Time-synced lyrics (LRCLIB) in a side panel; click a line to seek
- Full-screen **Now Playing** themed by the cover art, with a glow
- **Liked Songs** and your own **playlists**: create them from the sidebar, add songs with right-click → *Add to playlist*, rename, shuffle, delete. Covers are built from the songs (2×2 collage). Stored on this PC.
- Long playlists load fully (continuation paging), the queue can be reordered by dragging, and the last queue and position are restored on start (paused until you press play)
- Crossfade (2–12 s), a 10-band equalizer with presets, and a sleep timer (minutes or end of song), all in Settings
- Import your YouTube Music liked songs, playlists and albums (Settings, when signed in)
- Saved albums/playlists/artists and history (`%APPDATA%\SpotRust\library.json`)
- Optional Google sign-in (see below) and a web-player fallback for tracks YouTube blocks; ads there are muted
- Windows media keys + system media overlay (SMTC)
- Non-Latin titles use Windows' own fallback fonts. CJK should render properly; Indic and Arabic show glyphs but egui does no text shaping, so conjuncts/joining may look wrong

## Run
```
spot-rust.exe                         # normal start
spot-rust.exe --search "daft punk"    # open a search
spot-rust.exe --play "get lucky"      # search and play the first song
spot-rust.exe --play-id dQw4w9WgXcQ   # play a video id
spot-rust.exe --open MPREb_7ltM34kr0mH --lyrics     # open an album / artist (UC…) / playlist, lyrics panel on
spot-rust.exe --page library          # home | browse | library | liked | queue | settings
```
Keys: `Space` play/pause · `←/→` seek 5 s · `Ctrl+←/→` previous/next · `↑/↓` volume · `Ctrl+K` or `/` search.

## Build
Requires Rust (stable). With the GNU toolchain you also need MinGW's assembler on `PATH`
(MSYS2 `mingw64` works); `build.ps1` does that for you:
```
./build.ps1
```
Build output goes to a folder outside OneDrive, set in a local, git-ignored `.cargo/config.toml` (copy `.cargo/config.toml.example`; OneDrive
locks files in build folders; change or delete that line for a normal `target/`).
Tests: `cargo test -p ytm` (parsers against real captured responses),
network integration: `cargo test -p ytm -- --ignored`.
`bccli` is a headless harness: `bccli search <q>`, `bccli play <q|id:VIDEOID> [secs]`, `bccli lyrics <title> <artist>`.

## Layout
| crate | role |
|---|---|
| `crates/ytm` | InnerTube client, strict parsers (fixtures in `crates/ytm/fixtures`), stream resolution + ranged download, LRCLIB |
| `crates/audio` | symphonia decode → ring buffer → cpal/WASAPI; resampler, seek, device-loss recovery |
| `crates/app` | egui UI, queue/prefetch/radio logic, persistence, Windows media session |

## Limitations (honest list)
- YouTube sometimes answers anonymous requests with *"Sign in to confirm you're not a bot"*
  (per network/session). Spot-Rust does not try to evade it; it falls back to playing the track
  through YouTube Music's own page (below). Signing in does not clear the bot check for the direct audio path.
- Ads on that fallback path cannot be skipped (only muted); YouTube Premium on the signed-in account removes them.
- Importing from your YouTube Music account is a one-way copy; Liked Songs and playlists stay local afterwards.
- Crossfade and the equalizer apply only to natively played tracks, not the web-player fallback.
- AAC only (no Opus/WebM). No Automix, downloads/offline, Listen Together,
  Discord presence, Spotify import, scrobbling, bit-perfect output, installer.
- Unofficial API: not affiliated with YouTube/Google; using it may conflict with their Terms of Service.

License: GPL-3.0-or-later (same as the project it re-implements).

## Signing in (optional)
Settings → Account → *Sign in with Google*. Your password goes only to Google's own page; the session cookies are stored encrypted with Windows DPAPI at `%APPDATA%\SpotRust\session.bin` and sent only to youtube.com. The sign-in browser profile is kept for the web player. *Sign out* deletes both.

## When YouTube blocks a track
If YouTube's bot check refuses the direct audio, Spot-Rust plays that track through YouTube Music's own page in a hidden window (Settings → *Web player* can show it for troubleshooting). Sign in for your own account there; free accounts may hear ads.
