use crate::model::*;
use crate::parse;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MUSIC_BASE: &str = "https://music.youtube.com/youtubei/v1";
const PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const WEB_REMIX_VERSION: &str = "1.20260707.12.00";
const WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// googlevideo serves at most ~1 MB per range reliably; the Android app uses the same size.
const CHUNK: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchFilter {
    All,
    Songs,
    Albums,
    Artists,
    Playlists,
}

impl SearchFilter {
    fn params(self) -> Option<&'static str> {
        match self {
            SearchFilter::All => None,
            SearchFilter::Songs => Some("EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D"),
            SearchFilter::Albums => Some("EgWKAQIYAWoKEAkQBRAKEAMQBA%3D%3D"),
            SearchFilter::Artists => Some("EgWKAQIgAWoKEAkQBRAKEAMQBA%3D%3D"),
            SearchFilter::Playlists => Some("EgWKAQIoAWoKEAkQBRAKEAMQBA%3D%3D"),
        }
    }
}

/// One "app identity" the player endpoint is asked as. Direct (unciphered) URLs
/// come back for these native clients; the web clients need a PO token.
struct PlayerIdentity {
    name: &'static str,
    ua: &'static str,
    client: fn() -> Value,
}

fn visionos() -> Value {
    json!({"clientName":"VISIONOS","clientVersion":"0.1","deviceMake":"Apple","deviceModel":"RealityDevice14,1",
           "osName":"visionOS","osVersion":"1.3.21O771","platform":"MOBILE","hl":"en","gl":"US"})
}
fn android_vr() -> Value {
    json!({"clientName":"ANDROID_VR","clientVersion":"1.65.10","deviceMake":"Oculus","deviceModel":"Quest 3",
           "osName":"Android","osVersion":"12L","androidSdkVersion":32,"hl":"en","gl":"US"})
}
fn ios() -> Value {
    json!({"clientName":"IOS","clientVersion":"21.26.4","deviceMake":"Apple","deviceModel":"iPhone16,2",
           "osName":"iPhone","osVersion":"18.3.2.22D82","hl":"en","gl":"US"})
}

const IDENTITIES: &[PlayerIdentity] = &[
    PlayerIdentity {
        name: "VISIONOS",
        ua: "com.google.ios.youtube/0.1 (RealityDevice14,1; U; CPU iOS 17_0 like Mac OS X)",
        client: visionos,
    },
    PlayerIdentity {
        name: "ANDROID_VR",
        ua: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        client: android_vr,
    },
    PlayerIdentity {
        name: "IOS",
        ua: "com.google.ios.youtube/21.26.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
        client: ios,
    },
];

/// YouTube's own verdict that a track can't be played in this session.
#[derive(Debug)]
pub struct Unplayable {
    pub status: String,
    pub reason: String,
}

impl Unplayable {
    pub fn explain(&self) -> String {
        let r = self.reason.to_lowercase();
        if r.contains("not a bot") {
            "YouTube is asking this network/session to prove it's not a bot, so it won't serve audio right now. The direct audio request was refused.".into()
        } else if r.contains("age") {
            "This track is age-restricted. It needs a signed-in account (Settings → Account).".into()
        } else {
            format!("YouTube won't play this track ({}: {})", self.status, self.reason)
        }
    }
}

/// YouTube refused to hand out the audio for this track to a native client (bot check, age, ...).
/// The app reacts by playing the track through YouTube Music's own web page instead.
#[derive(Debug)]
pub struct Blocked(pub String);

impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Blocked {}

pub fn is_blocked(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Blocked>().is_some()
}

impl std::fmt::Display for Unplayable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.status, self.reason)
    }
}
impl std::error::Error for Unplayable {}

pub struct Client {
    http: reqwest::blocking::Client,
    /// The signed-in session, if any. Only attached to youtube.com API requests below.
    auth: RwLock<Option<crate::Auth>>,
    streams: Mutex<HashMap<String, StreamInfo>>,
    /// Clients that refused with something other than "this track is unavailable";
    /// skipped for a while so a dead client doesn't slow every track.
    benched: Mutex<HashMap<&'static str, u64>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Client {
    pub fn new() -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self { http, auth: RwLock::new(None), streams: Default::default(), benched: Default::default() })
    }

    pub fn set_auth(&self, auth: Option<crate::Auth>) {
        *self.auth.write().unwrap() = auth;
        // URLs minted for another identity must not be reused.
        self.streams.lock().unwrap().clear();
        self.benched.lock().unwrap().clear();
    }

    pub fn is_signed_in(&self) -> bool {
        self.auth.read().unwrap().is_some()
    }

    /// Add credentials to `req`, but only for the two hosts that belong to YouTube's API.
    fn with_auth(&self, req: reqwest::blocking::RequestBuilder, origin: &str) -> reqwest::blocking::RequestBuilder {
        debug_assert!(origin == "https://music.youtube.com" || origin == "https://www.youtube.com");
        let guard = self.auth.read().unwrap();
        match guard.as_ref() {
            Some(a) => a.headers(origin).into_iter().fold(req, |r, (k, v)| r.header(k, v)),
            None => req,
        }
    }

    /// Diagnostic: ask the *web* player endpoint as the signed-in user and summarise the answer
    /// (status, and how many audio formats carry a plain URL vs a signature cipher).
    pub fn probe_web_player(&self, video_id: &str) -> Result<String> {
        let body = json!({
            "context": {"client": {"clientName":"WEB_REMIX","clientVersion":WEB_REMIX_VERSION,"hl":"en","gl":"US"}},
            "videoId": video_id, "contentCheckOk": true, "racyCheckOk": true,
        });
        let req = self.http.post(PLAYER_URL).header("Content-Type", "application/json");
        let v: Value = self.with_auth(req, "https://www.youtube.com").body(body.to_string()).send()?.json()?;
        let st = &v["playabilityStatus"];
        let fmts = v["streamingData"]["adaptiveFormats"].as_array().cloned().unwrap_or_default();
        let audio: Vec<&Value> = fmts.iter().filter(|f| f["mimeType"].as_str().map(|m| m.starts_with("audio")).unwrap_or(false)).collect();
        Ok(format!(
            "status={} reason={} audio_formats={} with_url={} with_cipher={}",
            st["status"].as_str().unwrap_or("?"),
            st["reason"].as_str().unwrap_or(""),
            audio.len(),
            audio.iter().filter(|f| f["url"].is_string()).count(),
            audio.iter().filter(|f| f["signatureCipher"].is_string() || f["cipher"].is_string()).count()
        ))
    }

    /// Who the session belongs to. An error means the session is not (or no longer) valid:
    /// a login counts only when `account_menu` returns an account header.
    pub fn account(&self) -> Result<crate::AccountInfo> {
        if !self.is_signed_in() {
            bail!("not signed in");
        }
        let v = self.music_post("account/account_menu", json!({}))?;
        let mut headers = Vec::new();
        parse::find_all_key(&v, "activeAccountHeaderRenderer", &mut headers);
        let h = headers.first().ok_or_else(|| anyhow!("YouTube did not recognise this session (signed out or expired)"))?;
        let name = parse::runs_text(&h["accountName"]);
        if name.is_empty() {
            bail!("account header had no name");
        }
        Ok(crate::AccountInfo {
            name,
            photo: h["accountPhoto"]["thumbnails"]
                .as_array()
                .and_then(|a| a.last())
                .and_then(|t| t["url"].as_str())
                .map(String::from),
        })
    }

    pub fn http(&self) -> &reqwest::blocking::Client {
        &self.http
    }

    fn music_post(&self, endpoint: &str, mut body: Value) -> Result<Value> {
        body["context"] = json!({"client": {
            "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VERSION, "hl": "en", "gl": "US"
        }});
        let resp = self
            .with_auth(
                self.http
                    .post(format!("{MUSIC_BASE}/{endpoint}?prettyPrint=false"))
                    .header("Origin", "https://music.youtube.com")
                    .header("User-Agent", WEB_UA)
                    .header("Content-Type", "application/json"),
                "https://music.youtube.com",
            )
            .body(body.to_string())
            .send()
            .with_context(|| format!("{endpoint}: request failed"))?;
        let status = resp.status();
        let text = resp.text()?;
        if !status.is_success() {
            bail!("{endpoint}: HTTP {status}: {}", text.chars().take(200).collect::<String>());
        }
        serde_json::from_str(&text).with_context(|| format!("{endpoint}: invalid JSON"))
    }

    pub fn home(&self) -> Result<Home> {
        parse::parse_home(&self.music_post("browse", json!({"browseId": "FEmusic_home"}))?)
    }

    /// The home feed re-ranked for a mood pill (`params` from [`Home::chips`]).
    pub fn home_mood(&self, params: &str) -> Result<Home> {
        parse::parse_home(&self.music_post("browse", json!({"browseId": "FEmusic_home", "params": params}))?)
    }

    pub fn home_more(&self, token: &str) -> Result<Home> {
        let enc = token.replace('%', "%25").replace('+', "%2B").replace('=', "%3D");
        let v = self
            .with_auth(
                self.http
                    .post(format!(
                        "{MUSIC_BASE}/browse?ctoken={enc}&continuation={enc}&type=next&prettyPrint=false"
                    ))
                    .header("Origin", "https://music.youtube.com")
                    .header("User-Agent", WEB_UA)
                    .header("Content-Type", "application/json"),
                "https://music.youtube.com",
            )
            .body(
                json!({"context": {"client": {"clientName":"WEB_REMIX","clientVersion":WEB_REMIX_VERSION,"hl":"en","gl":"US"}}})
                    .to_string(),
            )
            .send()?
            .error_for_status()?
            .json::<Value>()?;
        parse::parse_home(&v)
    }

    /// A browse page that is just shelves: `FEmusic_explore`, `FEmusic_charts`,
    /// `FEmusic_new_releases_albums`, or a mood/genre (with its `params`).
    pub fn shelves(&self, browse_id: &str, params: Option<&str>) -> Result<Vec<Shelf>> {
        let mut body = json!({"browseId": browse_id});
        if let Some(p) = params {
            body["params"] = json!(p);
        }
        parse::parse_shelves(&self.music_post("browse", body)?, browse_id)
    }

    pub fn categories(&self) -> Result<Vec<Category>> {
        parse::parse_categories(&self.music_post("browse", json!({"browseId": "FEmusic_moods_and_genres"}))?)
    }

    pub fn search(&self, query: &str, filter: SearchFilter) -> Result<Vec<Shelf>> {
        let mut body = json!({"query": query});
        if let Some(p) = filter.params() {
            body["params"] = json!(p);
        }
        let mut shelves = parse::parse_search(&self.music_post("search", body)?)?;
        // Filtered searches come back as one untitled shelf.
        if filter != SearchFilter::All {
            for s in &mut shelves {
                if s.title.is_empty() || s.title == "Top result" {
                    s.title = match filter {
                        SearchFilter::Songs => "Songs",
                        SearchFilter::Albums => "Albums",
                        SearchFilter::Artists => "Artists",
                        SearchFilter::Playlists => "Playlists",
                        SearchFilter::All => "",
                    }
                    .into();
                }
            }
        }
        Ok(shelves)
    }

    pub fn suggestions(&self, query: &str) -> Result<Vec<String>> {
        Ok(parse::parse_suggestions(&self.music_post("music/get_search_suggestions", json!({"input": query}))?))
    }

    /// Album, artist or playlist page. Playlist ids need the `VL` prefix.
    pub fn browse(&self, id: &str) -> Result<Page> {
        let id = if id.starts_with("PL") || id.starts_with("RD") || id.starts_with("OLAK") || id.starts_with("LM") {
            format!("VL{id}")
        } else {
            id.to_string()
        };
        parse::parse_browse(&self.music_post("browse", json!({"browseId": id}))?, &id)
    }

    /// Next batch of rows for a long playlist, from `Page::continuation`.
    pub fn browse_more(&self, token: &str) -> Result<(Vec<Item>, Option<String>)> {
        let enc = token.replace('%', "%25").replace('+', "%2B").replace('=', "%3D");
        let v = self
            .with_auth(
                self.http
                    .post(format!("{MUSIC_BASE}/browse?ctoken={enc}&continuation={enc}&type=next&prettyPrint=false"))
                    .header("Origin", "https://music.youtube.com")
                    .header("User-Agent", WEB_UA)
                    .header("Content-Type", "application/json"),
                "https://music.youtube.com",
            )
            .body(json!({"context": {"client": {"clientName":"WEB_REMIX","clientVersion":WEB_REMIX_VERSION,"hl":"en","gl":"US"}}}).to_string())
            .send()?
            .error_for_status()?
            .json::<Value>()?;
        parse::parse_continuation(&v)
    }

    /// The queue that follows a track (its radio), or the contents of a playlist.
    /// The first entry is the track itself.
    pub fn next(&self, video_id: Option<&str>, playlist_id: Option<&str>) -> Result<Vec<Item>> {
        let mut body = json!({"isAudioOnly": true});
        match (video_id, playlist_id) {
            (Some(v), Some(p)) => {
                body["videoId"] = json!(v);
                body["playlistId"] = json!(p);
            }
            (Some(v), None) => {
                body["videoId"] = json!(v);
                body["playlistId"] = json!(format!("RDAMVM{v}"));
            }
            (None, Some(p)) => body["playlistId"] = json!(p),
            (None, None) => bail!("next: need a videoId or a playlistId"),
        }
        parse::parse_next(&self.music_post("next", body)?)
    }

    /// The id of this song's official music video, if YouTube Music has one. Found by searching
    /// for the song and accepting only a video whose title and artist match, so a cover or a
    /// different song's video is never offered.
    pub fn music_video(&self, title: &str, artist: &str) -> Result<Option<String>> {
        let v = self.music_post("search", json!({"query": format!("{title} {artist}")}))?;
        let ids = parse::music_video_ids(&v);
        let norm = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>();
        let (t, a) = (norm(title), norm(artist.split(',').next().unwrap_or("")));
        let items: Vec<Item> = parse::parse_search(&v)?.into_iter().flat_map(|s| s.items).collect();
        Ok(ids.into_iter().find(|id| {
            items.iter().any(|i| &i.id == id && norm(&i.title).contains(t.trim()) && norm(&i.subtitle).contains(a.trim()))
        }))
    }

    // ───────────────────────────── streaming ─────────────────────────────

    /// Ask the player endpoint for a direct audio URL. Cached until it nearly expires.
    pub fn stream(&self, video_id: &str) -> Result<StreamInfo> {
        if let Some(info) = self.streams.lock().unwrap().get(video_id) {
            if info.expires.map(|e| e > now() + 120).unwrap_or(true) {
                return Ok(info.clone());
            }
        }
        let info = self.resolve(video_id)?;
        self.streams.lock().unwrap().insert(video_id.to_string(), info.clone());
        Ok(info)
    }

    /// Forget a cached URL (it was refused) so the next `stream` asks again.
    pub fn forget_stream(&self, video_id: &str) {
        self.streams.lock().unwrap().remove(video_id);
    }

    fn resolve(&self, video_id: &str) -> Result<StreamInfo> {
        let mut errors = Vec::new();
        for id in IDENTITIES {
            if self.benched.lock().unwrap().get(id.name).map(|t| *t > now()).unwrap_or(false) {
                continue;
            }
            match self.player(video_id, id) {
                Ok(info) => return Ok(info),
                Err(e) => {
                    let msg = format!("{e:#}");
                    // A playability verdict (bot check, login, age, region, removed) is YouTube's
                    // answer about this track and this session, not a quirk of one client.
                    // Asking again as a different client would be working around it, so stop.
                    if let Some(v) = e.downcast_ref::<Unplayable>() {
                        return Err(anyhow::Error::new(Blocked(v.explain())));
                    }
                    self.benched.lock().unwrap().insert(id.name, now() + 600);
                    errors.push(format!("{}: {msg}", id.name));
                }
            }
        }
        Err(anyhow!("no client could play {video_id}: {}", errors.join(" | ")))
    }

    fn player(&self, video_id: &str, id: &PlayerIdentity) -> Result<StreamInfo> {
        let body = json!({
            "context": {"client": (id.client)()},
            "videoId": video_id,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        // No `adPlaybackContext`: it caps the stream at ~70 s.
        // Deliberately NOT authenticated: the native app identities (ANDROID_VR / IOS / VISIONOS) reject web
        // session cookies and SAPISIDHASH with HTTP 400, so sending them breaks playback outright.
        let resp = self
            .http
            .post(PLAYER_URL)
            .header("User-Agent", id.ua)
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()?;
        let status = resp.status();
        if !status.is_success() {
            bail!("player HTTP {status}");
        }
        let v: Value = resp.json()?;
        parse::parse_player(&v, video_id, id.name, id.ua)
    }

    /// Download the whole audio file. Chunks of 1 MB, a few at a time; media
    /// requests carry the minting client's UA and no Origin/Referer.
    pub fn download(&self, info: &StreamInfo, progress: Option<&AtomicU64>) -> Result<Vec<u8>> {
        let total = info.content_length.ok_or_else(|| anyhow!("stream has no content length"))?;
        let n_chunks = total.div_ceil(CHUNK) as usize;
        let next = AtomicUsize::new(0);
        let results: Mutex<Vec<Option<Vec<u8>>>> = Mutex::new(vec![None; n_chunks]);
        let failure: Mutex<Option<anyhow::Error>> = Mutex::new(None);
        let workers = n_chunks.clamp(1, 4);

        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= n_chunks || failure.lock().unwrap().is_some() {
                        return;
                    }
                    let start = i as u64 * CHUNK;
                    let end = (start + CHUNK - 1).min(total - 1);
                    match self.fetch_range(info, start, end) {
                        Ok(bytes) => {
                            if let Some(p) = progress {
                                p.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                            }
                            results.lock().unwrap()[i] = Some(bytes);
                        }
                        Err(e) => {
                            *failure.lock().unwrap() = Some(e);
                            return;
                        }
                    }
                });
            }
        });
        if let Some(e) = failure.into_inner().unwrap() {
            return Err(e);
        }
        let mut out = Vec::with_capacity(total as usize);
        for chunk in results.into_inner().unwrap() {
            out.extend(chunk.ok_or_else(|| anyhow!("missing chunk"))?);
        }
        Ok(out)
    }

    fn fetch_range(&self, info: &StreamInfo, start: u64, end: u64) -> Result<Vec<u8>> {
        let url = format!("{}&range={start}-{end}", info.url);
        let mut last = anyhow!("unreachable");
        for attempt in 0..3 {
            let r = self.http.get(&url).header("User-Agent", &info.user_agent).send();
            match r {
                Ok(resp) if resp.status().is_success() => match resp.bytes() {
                    Ok(b) if b.len() as u64 == end - start + 1 => return Ok(b.to_vec()),
                    Ok(b) => last = anyhow!("short read: got {} of {}", b.len(), end - start + 1),
                    Err(e) => last = e.into(),
                },
                Ok(resp) => {
                    let code = resp.status();
                    // 403 = URL expired or refused: retrying the same URL won't help.
                    if code.as_u16() == 403 || code.as_u16() == 410 {
                        bail!("stream refused (HTTP {code})");
                    }
                    last = anyhow!("HTTP {code}");
                }
                Err(e) => last = e.into(),
            }
            std::thread::sleep(Duration::from_millis(250 * (attempt + 1)));
        }
        Err(last)
    }

    /// Resolve and download in one go, re-resolving once if the URL is refused.
    pub fn fetch_audio(&self, video_id: &str, progress: Option<&AtomicU64>) -> Result<(StreamInfo, Vec<u8>)> {
        for attempt in 0..2 {
            let info = self.stream(video_id)?;
            if let Some(p) = progress {
                p.store(0, Ordering::Relaxed);
            }
            match self.download(&info, progress) {
                Ok(bytes) => return Ok((info, bytes)),
                Err(e) if attempt == 0 => {
                    eprintln!("download failed ({e:#}); re-resolving");
                    self.forget_stream(video_id);
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the network, and YouTube must be willing to serve the track from this
    /// machine (it can answer with a bot check). Run with `cargo test -p ytm -- --ignored`.
    #[test]
    #[ignore]
    fn refused_url_is_re_resolved() {
        let yt = Client::new().unwrap();
        let mut info = yt.stream("dQw4w9WgXcQ").expect("resolve");
        // Break the URL the way expiry/IP-binding does: googlevideo answers 403.
        info.url = info.url.replace("expire=", "expire=1&x=");
        info.url.push_str("&sig=AAAA");
        let broken = info.url.clone();
        yt.streams.lock().unwrap().insert("dQw4w9WgXcQ".into(), info);
        let (good, bytes) = yt.fetch_audio("dQw4w9WgXcQ", None).expect("should recover by re-resolving");
        assert_ne!(good.url, broken, "must have asked the player endpoint again");
        assert!(bytes.len() > 1_000_000);
    }
}

#[cfg(test)]
mod live_paging {
    use super::*;

    /// Network: a playlist with more than ~100 tracks must page. `cargo test -p ytm -- --ignored`.
    #[test]
    #[ignore]
    fn long_playlist_pages() {
        let yt = Client::new().unwrap();
        let page = yt.browse("PLFgquLnL59alCl_2TQvOiD5Vgm1hCaGSI").expect("browse");
        let first = page.tracks().len();
        let mut tok = page.continuation.clone();
        let mut total = first;
        let mut rounds = 0;
        while let Some(t) = tok {
            let (items, next) = yt.browse_more(&t).expect("more");
            total += items.len();
            tok = next;
            rounds += 1;
            if rounds > 20 { break; }
        }
        eprintln!("first={first} total={total} rounds={rounds}");
        assert!(rounds > 0 && total > first, "expected continuation pages");
    }
}
