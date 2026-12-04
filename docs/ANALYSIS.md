# How BitChord works (and how this Rust port maps onto it)

Source analysed: `github.com/kushagrasinghx/BitChord` (GPL-3.0) and the hosted web
build `bitchord-8bw.pages.dev`. I cloned the repo and read the README, the web
docs, the Go backend README, the InnerTube client definitions and the player code
paths. Everything marked **(measured)** I verified myself against the live service
from this machine; everything else is from the repo's code/docs.

## 1. What it is

An *aesthetic YouTube Music client*. It is **not** a streaming service: it has no
catalogue and hosts no audio. It calls YouTube Music's private **InnerTube** API
(the same JSON API the music.youtube.com web player uses), then plays the audio
that YouTube's servers (`googlevideo.com`) hand back.

The repo is a monorepo with several front-ends over a shared core:

| Path | What | Language |
|---|---|---|
| `app/` | The Android app (Compose UI, media session, downloads, Discord RPC, Spotify, scrobbling, bit-perfect USB output) | Kotlin |
| `shared/` | Kotlin Multiplatform core: InnerTube client + parsers (`Innertube.kt`, `InnertubeParser.kt`), stream resolution (`StreamResolver.kt`, `PlayerClient.kt`, `InnerTubeXResolver.kt`), models, Automix planner, Listen-Together protocol/clock | Kotlin |
| `sharedUi/`, `tv/`, `wearos/` | Shared Compose UI, Android TV, Wear OS | Kotlin |
| `web/app` | The website (what `bitchord-8bw.pages.dev` serves): Vite + React 19 + TS, Zustand, TanStack Query, Shaka Player. UI is a deliberate Apple-Music-web look-alike | TypeScript |
| `web/extension` | Manifest-V3 browser extension that does what a web page isn't allowed to (see §3) | TypeScript |
| `backend/` | **Listen Together** + live "listening now" presence server | Go, WebSockets |
| `native/` | C++: beat/tempo/mel analysis, loop-mix renderer, ffmpeg + ONNX Runtime builds, Signalsmith stretch/FFT | C++ |
| `app/src/main/assets/*.onnx` | `beat_this` (beat tracking) and a vocal-separation model, used by Automix | ONNX |

## 2. The playback pipeline (the core of the app)

1. **Browse/search/lists** — `POST music.youtube.com/youtubei/v1/{browse,search,next}`
   with `clientName: WEB_REMIX` in a JSON `context`. No API key, no login needed for
   public data **(measured)**. Responses are a deep tree of "renderers"
   (`musicCarouselShelfRenderer`, `musicResponsiveListItemRenderer`,
   `musicTwoRowItemRenderer`, `playlistPanelVideoRenderer`, …). The parser walks that
   tree. Search filters are opaque base64 `params` strings.
2. **Queue / radio** — `next` with a `videoId` (+ `RDAMVM<id>` radio playlist) returns
   the "up next" list as `playlistPanelVideoRenderer`s **(measured)**.
3. **Getting audio** — `POST …/youtubei/v1/player` asking *as a native app client*.
   The reference walks a catalogue of client identities (`VISIONOS`, `ANDROID_VR`,
   `IOS`, `TVHTML5`, `WEB_REMIX`…). Native clients return **direct, un-ciphered
   `googlevideo` URLs** (no signature to decrypt); web clients need a PO token from
   BotGuard (a JS attestation) and sign-in for restricted content.
   - Measured: the direct URL fetches fine in 1 MB ranges, the whole 3.4 MB AAC file
     in ~1.5 s, with the minting client's `User-Agent` and **no** Origin/Referer.
   - Documented gotchas: sending `adPlaybackContext` caps the stream at ~70 s;
     googlevideo ties a URL to the minting client's headers (mismatch → throttle/403);
     URLs expire and are IP-bound, so on 403 you re-resolve and resume at the same
     position.
4. **Decode/output** — Android: ExoPlayer/Media3 + a custom FFmpeg audio renderer;
   web: Shaka + Web Audio graph (volume, crossfade, EQ).

### Bot checks (measured, important)
YouTube sometimes answers the player request with
`UNPLAYABLE: Sign in to confirm you're not a bot` (it is per-IP/session; it started
affecting this machine after a burst of anonymous requests). The reference app's
answer is the user's **own signed-in account** (cookies via an in-app WebView login).
This port reports the verdict plainly and does **not** try other client identities to
get around it.

## 3. Why the web version needs an extension

A web page can't send arbitrary `Origin`/`Referer`/`User-Agent`, can't read
cross-origin responses without CORS, and `youtubei` rejects CORS preflights. The
extension rewrites headers (declarativeNetRequest) and proxies requests for hosts
that don't send CORS headers (KuGou, Genius, Apple, BotGuard `GenerateIT`). **A native
desktop app has none of these limits**, which is why a Rust port is much simpler than
the web version.

## 4. Features and where they live

| Feature | Implementation in the reference |
|---|---|
| Lyrics (word/line-synced) | Race across providers (BiniLyrics/lrc.red, LyricsPlus, BetterLyrics, KuGou, LRCLIB, Genius, …); a word-timed answer wins, else first timed; cached 12 h. Renderer: am-lyrics. |
| Crossfade / **Automix** | Both tracks analysed (tempo, beat grid, downbeat, key/Camelot, energy, intro/outro; `beat_this` ONNX + vocal mask). Blend starts on a phrase; incoming track time-stretched (Signalsmith) to the outgoing tempo, bass-swap, shelf cross; "loop mix" for pairs with good grids. Port of David Finnegan's AutoMix (AGPL). |
| **Listen Together** | Go server, WebSocket per device, ≤5 devices/party, 6-char codes. Server keeps `{positionMs, anchorMs, isPlaying}`; clients measure clock offset NTP-style (smallest-RTT sample) and compute `playhead = positionMs + (serverNow − anchorMs)`. Monotonic server clock; play/seek scheduled ~350 ms ahead. |
| Presence / "listening now" | `backend/presence`, a badge endpoint. |
| Discord Rich Presence, scrobbling (Last.fm, ListenBrainz), Spotify (playlists, Canvas) | Android modules + web extension bridge. |
| Hi-res / "addons" | User-added HTTP sources (FLAC/ALAC), YouTube as fallback. |
| Bit-perfect USB DAC | Native C++ USB isochronous stream (Android only). |
| Backup | Google Drive backup + replay sync. |
| Theming | Palette extracted from the cover art (the web build tints pages the same way). |

## 5. What this Rust port is (scope, honestly)

Target: **Windows desktop first**, one native `.exe`, no browser/extension/JS runtime.

Workspace (`crates/`):

* **`ytm`** — InnerTube client + strict parsers, tested against captured real responses
  (`crates/ytm/fixtures/`). Search (all/songs/albums/artists/playlists), suggestions,
  home/explore/charts/new releases/moods & genres, album/artist/playlist pages, `next`
  queue/radio, player → direct AAC stream, 1 MB parallel ranged download with one
  re-resolve on refusal, LRCLIB lyrics (exact lookup → fuzzy search).
* **`audio`** — symphonia decodes AAC-in-MP4 on a worker thread into a ring buffer; a
  cpal (WASAPI) stream drains it with a click-free gain ramp; own resampler and channel
  mapping; seek; output-device-lost recovery.
* **`app`** — egui/eframe UI: sidebar, search with suggestions, Home/Browse/Library/
  Queue/Settings, album/artist/playlist pages with cover-tinted headers, track lists,
  card shelves, player bar (seek, volume, shuffle, repeat), synced lyrics panel, queue
  with radio auto-extension, next-track prefetch, Windows media keys / system media overlay (SMTC), likes, your own playlists, saved items and history persisted to
  `%APPDATA%\SpotRust\library.json`. `bccli` is a headless harness used to test the
  pipeline.

### Not implemented (deferred, not forgotten)
Opus/WebM (only AAC is decoded); crossfade/**Automix** (needs the ONNX
models + beat analysis + time-stretch); Listen Together client; Discord RPC; Spotify
import; scrobbling; downloads/offline; word-level lyric providers other than LRCLIB;
equalizer; bit-perfect output; installer.

### Sign-in (implemented, secure by design)
Settings → Account → *Sign in with Google* opens Google's real login page in a WebView2 window
run as a **separate short-lived process** (`spot-rust --login-window`). Spot-Rust never sees the
password; once the browser lands on music.youtube.com with a session, only that site's cookies are
read and encrypted with **Windows DPAPI** (bound to your Windows user, plus an app-specific
entropy) into `%APPDATA%\SpotRust\session.bin`. The login browser profile is wiped before and
after. Requests use `SAPISIDHASH` auth and the cookies are attached **only** to the two YouTube API
hosts. Sign out deletes the file. The browser profile used for sign-in is kept (Edge WebView2 encrypts its own cookies in it) so the web player below can reuse the login; sign-out deletes the profile and `session.bin`. A session counts only if YouTube's `account_menu` confirms it;
a rejected session is deleted automatically.
**Unverified:** whether being signed in clears the bot check on the native-client player
endpoint. If YouTube still refuses, the app says so explicitly.

### Web-player fallback
YouTube's bot check refuses the native identities per network, and the web player endpoint needs a
BotGuard proof-of-humanity token that only YouTube's own scripts can mint (**measured**: signed-in
`WEB_REMIX` answers "The page needs to be reloaded"). So when the direct request is refused, the
track plays through music.youtube.com itself in a hidden WebView2 window (child process
`spot-rust --web-player`, commands on stdin, JSON events on stdout, exits when the app closes).
It is the real YouTube player under the user's own account; nothing is extracted or re-streamed.
**Measured:** a previously blocked track played there (muted test, position advancing). Free
accounts get YouTube's ads there (the app shows no position during an ad and never skips it).

### Legal note
Like the original, this talks to an unofficial API and is not affiliated with YouTube
or Google; use may conflict with YouTube's Terms of Service. The original is GPL-3.0;
this port is a clean Rust re-implementation of the *behaviour* (it contains no Kotlin
or TypeScript code from it) but is licensed GPL-3.0-or-later to stay compatible.
