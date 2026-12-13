#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod discord;
mod images;
mod library;
#[cfg(windows)]
mod login;
mod media;
mod secure;
mod theme;
mod tray;
mod views;
mod web;
#[cfg(windows)]
mod videochild;
#[cfg(windows)]
mod webchild;

use audio::State as PlayState;
use eframe::egui;
use library::{Library, Session};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;
use ytm::{Category, Item, Kind, Lyrics, MoodChip, Page, SearchFilter, Shelf};

#[derive(Clone)]
pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Route {
    Home,
    Browse,
    Category { id: String, params: Option<String>, title: String },
    Search(String, SearchFilter),
    /// An album, artist or playlist by browse id.
    Collection(String),
    Library,
    Liked,
    /// A playlist made inside the app, by its local id.
    UserPlaylist(String),
    Queue,
    Settings,
}

/// Things the UI asks for; collected while drawing, applied afterwards.
pub enum Act {
    PlayList(Vec<Item>, usize),
    PlaySong(Item),
    PlayCollection { id: String, shuffle: bool },
    Open(Route, Option<Item>),
    Back,
    Forward,
    Toggle,
    Next,
    Prev,
    Seek(f64),
    Volume(f32),
    ToggleLike(Item),
    ToggleSaved(Item),
    PlayNext(Item),
    AddQueue(Item),
    JumpQueue(usize),
    RemoveFromQueue(usize),
    ClearQueue,
    ToggleShuffle,
    CycleRepeat,
    ToggleLyrics,
    ToggleNowPlaying,
    RefreshHome,
    ClearHistory,
    SignIn,
    SignOut,
    WebWindow(bool),
    /// Create a playlist (optionally with a first song) and open it.
    NewPlaylist(Option<Item>),
    AddToPlaylist(String, Item),
    RemoveFromPlaylist(String, usize),
    RenamePlaylist(String, String),
    DeletePlaylist(String),
    /// Drag an "up next" row: (from, to) queue indices, `to` being the final position.
    MoveQueue(usize, usize),
    /// Sleep timer: minutes from now.
    SleepIn(u32),
    SleepEndOfTrack,
    SleepOff,
    SetCrossfade(u8),
    SetEq { on: bool, gains: [f32; 10] },
    ImportLibrary,
    /// Pick a mood pill on Home (None = back to the full feed).
    SetMood(Option<String>),
    SetAccent(Option<[u8; 3]>),
    SetOled(bool),
    SetCloseToTray(bool),
    SetDiscord(bool),
    SetDiscordId(String),
    Quit,
    /// Open (or close) the official music video for the current song.
    WatchVideo,
}

#[derive(Clone)]
pub enum AuthState {
    SignedOut,
    /// The sign-in window is open.
    SigningIn,
    /// A session exists; asking YouTube whether it is still valid.
    Verifying,
    SignedIn(ytm::AccountInfo),
    Failed(String),
}

pub enum Msg {
    HomePart(usize, Result<Vec<Shelf>, String>),
    HomeChips(Vec<MoodChip>),
    /// (track id, its music video id if there is one)
    Video(String, Result<Option<String>, String>),
    Mood(String, Result<Vec<Shelf>, String>),
    Categories(Result<Vec<Category>, String>),
    CatShelves(String, Result<Vec<Shelf>, String>),
    Search(String, SearchFilter, Result<Vec<Shelf>, String>),
    Page(String, Result<Page, String>),
    Suggest(String, Vec<String>),
    Radio { gen: u64, result: Result<Vec<Item>, String>, advance: bool },
    Audio(u64, Result<Arc<Vec<u8>>, String>),
    Prefetch(String, Result<Arc<Vec<u8>>, String>),
    Lyrics(String, Result<Option<Lyrics>, String>),
    /// A `--play <query>` startup request resolved to a song.
    StartPlay(Result<Item, String>),
    Account(Result<ytm::AccountInfo, String>),
    /// The sign-in window process exited with this code (0 = session saved).
    LoginDone(i32),
    /// YouTube refused the direct audio for this load; play it through the web player instead.
    Blocked(u64, String),
    /// More rows of a long playlist.
    PageMore(String, Result<(Vec<Item>, Option<String>), String>),
    Import(ImportMsg),
}

pub enum ImportMsg {
    Progress(String),
    Done { liked: Vec<Item>, saved: Vec<Item>, note: String },
    Failed(String),
}

pub const HOME_PARTS: usize = 4;

pub struct App {
    pub yt: Arc<ytm::Client>,
    pub tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub ctx: egui::Context,
    pub player: audio::Player,
    pub imgs: images::ImageCache,
    pub lib: Library,
    pub auth: AuthState,
    web: Option<web::WebPlayer>,
    /// The current track is playing through the web player rather than the native one.
    pub web_on: bool,
    pub web_show: bool,
    blocked_note: String,
    web_retried: bool,

    // navigation
    pub route: Route,
    back: Vec<Route>,
    fwd: Vec<Route>,

    // playback
    pub queue: Vec<Item>,
    pub cur: Option<usize>,
    history: Vec<usize>,
    pub now: Option<Item>,
    pub loading: bool,
    pub error: Option<String>,
    pub load_gen: u64,
    radio_gen: u64,
    radio_pending: bool,
    pub lyrics: Option<(String, Load<Option<Lyrics>>)>,
    prefetch: HashMap<String, Arc<Vec<u8>>>,
    prefetching: HashSet<String>,
    pending_play: Option<(String, bool)>,
    rng: u64,

    // data caches (filled lazily from inside draw, hence RefCell)
    pub home: RefCell<[Option<Load<Arc<Vec<Shelf>>>>; HOME_PARTS]>,
    /// Mood pills offered by the home feed.
    pub home_chips: RefCell<Vec<MoodChip>>,
    /// The mood pill that filters Home, if any.
    pub mood: RefCell<Option<String>>,
    pub mood_feeds: RefCell<HashMap<String, Load<Arc<Vec<Shelf>>>>>,
    pub cats: RefCell<Option<Load<Arc<Vec<Category>>>>>,
    pub cat_shelves: RefCell<HashMap<String, Load<Arc<Vec<Shelf>>>>>,
    pub search: RefCell<HashMap<(String, SearchFilter), Load<Arc<Vec<Shelf>>>>>,
    pub pages: RefCell<HashMap<String, Load<Arc<Page>>>>,
    pub hints: RefCell<HashMap<String, Item>>,

    // ui state
    pub search_text: RefCell<String>,
    pub suggestions: RefCell<Vec<String>>,
    suggest_for: RefCell<String>,
    pub search_edited: Cell<Option<Instant>>,
    pub filter: Cell<SearchFilter>,
    pub show_lyrics: Cell<bool>,
    pub show_now_playing: Cell<bool>,
    pub seek_drag: Cell<Option<f64>>,
    pub acts: RefCell<Vec<Act>>,
    pub expanded: RefCell<HashSet<String>>,
    pub suggest_hover: Cell<bool>,
    pub shelf_scroll: RefCell<HashMap<String, f32>>,
    pub last_lyric: Cell<(i64, u64)>,
    pub focus_search: Cell<bool>,
    last_title: String,
    media: Option<media::Media>,

    /// Playlist pages whose next batch is being fetched.
    pub more_loading: RefCell<HashSet<String>>,
    /// Sleep timer: pause at this moment...
    pub sleep_at: Option<Instant>,
    /// ...or when the current track ends.
    pub sleep_track_end: bool,
    /// Restored from the last session: position to start at when play is pressed.
    pub resume: Option<f64>,
    start_at: Option<f64>,
    last_session_save: Instant,
    /// The next load should crossfade out of the current track.
    xfade: bool,
    pub importing: bool,
    pub import_note: Option<Result<String, String>>,
    /// (hash of the current route, time it was entered) for the page transition.
    pub page_anim: Cell<(u64, f64)>,
    /// (id of the song that is current, time it became current) for the track-change animations.
    track_anim: RefCell<(String, f64)>,
    beat_state: Cell<Beat>,
    tray: Option<tray::Tray>,
    /// The user chose Quit (tray menu): let the close request through.
    quitting: bool,
    discord: Option<discord::Discord>,
    rpc_key: Option<(String, bool)>,
    rpc_start: Option<f64>,
    /// The music-video window process, while it is open.
    video: Option<std::process::Child>,
    /// Looking up the current song's video.
    pub video_busy: bool,
    /// Music was playing when the video opened, so resume it when the video closes.
    video_resume: bool,
    video_ids: HashMap<String, Option<String>>,
}

/// Follows the music's bass so visuals can pulse with it.
#[derive(Clone, Copy, Default)]
pub struct Beat {
    /// slow "loudest bass lately", so quiet and loud songs both fill the range
    reff: f32,
    /// short average of the bass; the bass jumping above it is a hit
    avg: f32,
    /// 0..1, jumps up on a hit and falls away over ~0.3 s
    pub env: f32,
    /// time (seconds, egui clock) of the last strong hit
    pub last_hit: f64,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> anyhow::Result<Self> {
        theme::apply(&cc.egui_ctx);
        theme::install_fonts(&cc.egui_ctx);
        let yt = Arc::new(ytm::Client::new()?);
        let player = audio::Player::new()?;
        let lib = Library::load();
        player.set_volume(lib.volume);
        let (tx, rx) = channel();
        let imgs = images::ImageCache::new(yt.http().clone(), cc.egui_ctx.clone());
        let mut app = Self {
            yt,
            tx,
            rx,
            ctx: cc.egui_ctx.clone(),
            player,
            imgs,
            lib,
            auth: AuthState::SignedOut,
            web: None,
            web_on: false,
            web_show: false,
            blocked_note: String::new(),
            web_retried: false,
            route: Route::Home,
            back: vec![],
            fwd: vec![],
            queue: vec![],
            cur: None,
            history: vec![],
            now: None,
            loading: false,
            error: None,
            load_gen: 0,
            radio_gen: 0,
            radio_pending: false,
            lyrics: None,
            prefetch: HashMap::new(),
            prefetching: HashSet::new(),
            pending_play: None,
            rng: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1,
            home: RefCell::new(Default::default()),
            home_chips: RefCell::new(vec![]),
            mood: RefCell::new(None),
            mood_feeds: RefCell::new(HashMap::new()),
            cats: RefCell::new(None),
            cat_shelves: RefCell::new(HashMap::new()),
            search: RefCell::new(HashMap::new()),
            pages: RefCell::new(HashMap::new()),
            hints: RefCell::new(HashMap::new()),
            search_text: RefCell::new(String::new()),
            suggestions: RefCell::new(vec![]),
            suggest_for: RefCell::new(String::new()),
            search_edited: Cell::new(None),
            filter: Cell::new(SearchFilter::All),
            show_lyrics: Cell::new(false),
            show_now_playing: Cell::new(false),
            seek_drag: Cell::new(None),
            acts: RefCell::new(vec![]),
            expanded: RefCell::new(HashSet::new()),
            suggest_hover: Cell::new(false),
            shelf_scroll: RefCell::new(HashMap::new()),
            last_lyric: Cell::new((-2, 0)),
            focus_search: Cell::new(false),
            last_title: String::new(),
            media: media::Media::new(cc),
            more_loading: RefCell::new(HashSet::new()),
            sleep_at: None,
            sleep_track_end: false,
            resume: None,
            start_at: None,
            last_session_save: Instant::now(),
            xfade: false,
            importing: false,
            import_note: None,
            page_anim: Cell::new((0, 0.0)),
            track_anim: RefCell::new((String::new(), 0.0)),
            beat_state: Cell::new(Beat::default()),
            tray: tray::Tray::new(cc),
            quitting: false,
            discord: None,
            rpc_key: None,
            rpc_start: None,
            video: None,
            video_busy: false,
            video_resume: false,
            video_ids: HashMap::new(),
        };
        theme::set_theme(app.lib.accent, app.lib.oled);
        theme::apply(&cc.egui_ctx);
        app.apply_audio_settings();
        app.restore_playback();
        app.restore_session();
        app.startup_args();
        Ok(app)
    }

    /// Load the encrypted session (if any) and check with YouTube that it still works.
    fn restore_session(&mut self) {
        match secure::load() {
            Ok(Some(auth)) => {
                self.yt.set_auth(Some(auth));
                self.verify_account();
            }
            Ok(None) => {}
            Err(e) => self.auth = AuthState::Failed(format!("Saved sign-in couldn't be read ({e}). Sign in again.")),
        }
    }

    fn verify_account(&mut self) {
        self.auth = AuthState::Verifying;
        let (yt, tx, ctx) = (self.yt.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Account(yt.account().map_err(|e| format!("{e:#}"))));
            ctx.request_repaint();
        });
    }

    /// Cached pages were fetched under the old identity; drop them after sign-in/out.
    fn reset_data(&mut self) {
        *self.home.borrow_mut() = Default::default();
        *self.cats.borrow_mut() = None;
        self.cat_shelves.borrow_mut().clear();
        self.search.borrow_mut().clear();
        self.pages.borrow_mut().clear();
        self.prefetch.clear();
        self.error = None;
    }

    fn start_login(&mut self) {
        if matches!(self.auth, AuthState::SigningIn) {
            return;
        }
        #[cfg(windows)]
        {
            self.web_stop();
            self.web = None; // the sign-in window needs the browser profile to itself
            self.auth = AuthState::SigningIn;
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let code = std::env::current_exe()
                    .ok()
                    .and_then(|exe| std::process::Command::new(exe).arg("--login-window").status().ok())
                    .and_then(|s| s.code())
                    .unwrap_or(2);
                let _ = tx.send(Msg::LoginDone(code));
                ctx.request_repaint();
            });
        }
        #[cfg(not(windows))]
        {
            self.auth = AuthState::Failed("Sign-in is only available on Windows".into());
        }
    }

    /// `--search <q>`, `--play <q>`, `--open <browseId>`, `--lyrics`: handy for shortcuts and tests.
    fn startup_args(&mut self) {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < args.len() {
            let val = args.get(i + 1).cloned();
            match (args[i].as_str(), val) {
                ("--search", Some(q)) => {
                    *self.search_text.borrow_mut() = q.clone();
                    self.route = Route::Search(q, SearchFilter::All);
                    i += 1;
                }
                ("--open", Some(id)) => {
                    self.route = Route::Collection(id);
                    i += 1;
                }
                ("--play", Some(q)) => {
                    self.spawn(move |yt, tx| {
                        let r = yt
                            .search(&q, SearchFilter::Songs)
                            .map_err(|e| format!("{e:#}"))
                            .and_then(|s| s.into_iter().flat_map(|s| s.items).find(|i| i.is_song()).ok_or_else(|| "no results".to_string()));
                        let _ = tx.send(Msg::StartPlay(r));
                    });
                    i += 1;
                }
                ("--play-id", Some(id)) => {
                    self.spawn(move |yt, tx| {
                        // the first entry of `next` is the track itself, with full metadata
                        let r = yt
                            .next(Some(&id), None)
                            .map_err(|e| format!("{e:#}"))
                            .and_then(|q| q.into_iter().next().ok_or_else(|| "empty queue".to_string()));
                        let _ = tx.send(Msg::StartPlay(r));
                    });
                    i += 1;
                }
                ("--page", Some(p)) => {
                    self.route = match p.as_str() {
                        "browse" => Route::Browse,
                        "library" => Route::Library,
                        "liked" => Route::Liked,
                        "queue" => Route::Queue,
                        "settings" => Route::Settings,
                        _ => Route::Home,
                    };
                    i += 1;
                }
                ("--lyrics", _) => self.show_lyrics.set(true),
                _ => {}
            }
            i += 1;
        }
    }

    // ───────────────────────────── background work ─────────────────────────────

    /// Run `f` on a worker thread with a client and a way to report back.
    pub fn spawn<F>(&self, f: F)
    where
        F: FnOnce(&ytm::Client, &Sender<Msg>) + Send + 'static,
    {
        let (yt, tx, ctx) = (self.yt.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            f(&yt, &tx);
            ctx.request_repaint();
        });
    }

    pub fn ensure_home(&self) {
        let mut home = self.home.borrow_mut();
        for part in 0..HOME_PARTS {
            if home[part].is_some() {
                continue;
            }
            home[part] = Some(Load::Loading);
            self.spawn(move |yt, tx| {
                let r = match part {
                    0 => yt.home().map(|h| {
                        let _ = tx.send(Msg::HomeChips(h.chips));
                        h.shelves
                    }),
                    1 => yt.shelves("FEmusic_explore", None),
                    2 => yt.shelves("FEmusic_charts", None),
                    _ => yt.shelves("FEmusic_new_releases_albums", None),
                };
                let _ = tx.send(Msg::HomePart(part, r.map_err(|e| format!("{e:#}"))));
            });
        }
    }

    pub fn ensure_categories(&self) {
        if self.cats.borrow().is_some() {
            return;
        }
        *self.cats.borrow_mut() = Some(Load::Loading);
        self.spawn(|yt, tx| {
            let _ = tx.send(Msg::Categories(yt.categories().map_err(|e| format!("{e:#}"))));
        });
    }

    pub fn ensure_category_shelves(&self, id: &str, params: &Option<String>) -> String {
        let key = format!("{id}|{}", params.clone().unwrap_or_default());
        if !self.cat_shelves.borrow().contains_key(&key) {
            self.cat_shelves.borrow_mut().insert(key.clone(), Load::Loading);
            let (id, params, k) = (id.to_string(), params.clone(), key.clone());
            self.spawn(move |yt, tx| {
                let _ = tx.send(Msg::CatShelves(k, yt.shelves(&id, params.as_deref()).map_err(|e| format!("{e:#}"))));
            });
        }
        key
    }

    pub fn ensure_search(&self, q: &str, filter: SearchFilter) {
        let key = (q.to_string(), filter);
        if self.search.borrow().contains_key(&key) {
            return;
        }
        self.search.borrow_mut().insert(key, Load::Loading);
        let q = q.to_string();
        self.spawn(move |yt, tx| {
            let _ = tx.send(Msg::Search(q.clone(), filter, yt.search(&q, filter).map_err(|e| format!("{e:#}"))));
        });
    }

    pub fn ensure_page(&self, id: &str) {
        if self.pages.borrow().contains_key(id) {
            return;
        }
        self.pages.borrow_mut().insert(id.to_string(), Load::Loading);
        let id = id.to_string();
        self.spawn(move |yt, tx| {
            let _ = tx.send(Msg::Page(id.clone(), yt.browse(&id).map_err(|e| format!("{e:#}"))));
        });
    }

    fn request_suggestions(&self) {
        let text = self.search_text.borrow().trim().to_string();
        if text.len() < 2 {
            self.suggestions.borrow_mut().clear();
            return;
        }
        if *self.suggest_for.borrow() == text {
            return;
        }
        *self.suggest_for.borrow_mut() = text.clone();
        self.spawn(move |yt, tx| {
            let list = yt.suggestions(&text).unwrap_or_default();
            let _ = tx.send(Msg::Suggest(text, list));
        });
    }

    /// 0 → 1 over ~0.45 s after the current song changes (drives the fade/spring-in animations).
    pub fn track_t(&self, ctx: &egui::Context) -> f32 {
        let now = ctx.input(|i| i.time);
        let id = self.now.as_ref().map(|n| n.id.clone()).unwrap_or_default();
        let mut a = self.track_anim.borrow_mut();
        if a.0 != id {
            *a = (id, now);
        }
        let t = theme::ease_out(((now - a.1) / 0.45) as f32);
        if t < 1.0 {
            ctx.request_repaint();
        }
        t
    }

    /// Beat envelope for this frame. Call once per frame. With the native player it follows the
    /// real audio; the web-player fallback gives us no audio, so it just breathes.
    pub fn beat(&self, ctx: &egui::Context) -> Beat {
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.1);
        let now = ctx.input(|i| i.time);
        let mut b = self.beat_state.get();
        let playing = self.p_state() == PlayState::Playing;
        let mut punch = 0.0;
        let target = if !playing {
            0.0
        } else if self.web_on {
            0.25 + 0.2 * (now as f32 * 2.0).sin()
        } else {
            let (bass, _all) = self.player.levels();
            b.reff = (b.reff * (1.0 - dt * 0.15)).max(bass).max(0.03);
            let level = (bass / b.reff).clamp(0.0, 1.0);
            b.avg += (bass - b.avg) * (dt * 6.0).min(1.0);
            punch = ((bass - b.avg) / b.reff * 3.0).clamp(0.0, 1.0);
            (level * level * 0.55 + punch * 0.9).clamp(0.0, 1.0)
        };
        b.env = if target > b.env { target } else { (b.env - dt * 3.2).max(target) };
        if punch > 0.45 && now - b.last_hit > 0.3 {
            b.last_hit = now;
        }
        self.beat_state.set(b);
        b
    }

    pub fn apply_audio_settings(&self) {
        self.player.set_crossfade(self.lib.crossfade as f32);
        self.player.set_eq(self.lib.eq_on, self.lib.eq);
    }

    /// Bring back the queue and position from the last run, paused (nothing is downloaded until play).
    fn restore_playback(&mut self) {
        if let Some(s) = Session::load() {
            self.now = s.queue.get(s.cur).cloned();
            self.queue = s.queue;
            self.cur = Some(s.cur);
            self.resume = Some(s.pos.max(0.0));
        }
    }

    fn save_session(&mut self) {
        self.last_session_save = Instant::now();
        let Some(c) = self.cur else { return };
        if self.queue.is_empty() {
            return;
        }
        // keep the file small: current song plus what's around it
        let from = c.saturating_sub(20);
        let to = (c + 200).min(self.queue.len());
        let pos = self.resume.unwrap_or_else(|| self.p_pos());
        Session { queue: self.queue[from..to].to_vec(), cur: c - from, pos }.save();
    }

    /// Fetch the next batch of a long playlist.
    pub fn ensure_more(&self, id: &str, token: &str) {
        if !self.more_loading.borrow_mut().insert(id.to_string()) {
            return;
        }
        let (id, token) = (id.to_string(), token.to_string());
        self.spawn(move |yt, tx| {
            let _ = tx.send(Msg::PageMore(id, yt.browse_more(&token).map_err(|e| format!("{e:#}"))));
        });
    }

    fn import_library(&mut self) {
        if self.importing || !self.yt.is_signed_in() {
            return;
        }
        self.importing = true;
        self.import_note = None;
        self.spawn(|yt, tx| {
            let say = |m: String| {
                let _ = tx.send(Msg::Import(ImportMsg::Progress(m)));
            };
            let mut notes: Vec<String> = vec![];
            // liked songs: the "LM" playlist, all pages
            say("Reading your liked songs…".into());
            let mut liked: Vec<Item> = vec![];
            match yt.browse("LM") {
                Ok(page) => {
                    liked = page.tracks();
                    let mut tok = page.continuation;
                    let mut guard = 0;
                    while let Some(t) = tok {
                        guard += 1;
                        if guard > 100 || liked.len() > 10_000 {
                            break;
                        }
                        say(format!("Reading your liked songs… {}", liked.len()));
                        match yt.browse_more(&t) {
                            Ok((items, next)) => {
                                liked.extend(items.into_iter().filter(|i| i.is_song()));
                                tok = next;
                            }
                            Err(e) => {
                                notes.push(format!("liked songs stopped early ({e:#})"));
                                break;
                            }
                        }
                    }
                }
                Err(e) => notes.push(format!("liked songs: {e:#}")),
            }
            // saved playlists and albums
            let mut saved: Vec<Item> = vec![];
            for (what, id) in [("playlists", "FEmusic_liked_playlists"), ("albums", "FEmusic_liked_albums")] {
                say(format!("Reading your {what}…"));
                match yt.shelves(id, None) {
                    Ok(shelves) => saved.extend(
                        shelves
                            .into_iter()
                            .flat_map(|s| s.items)
                            .filter(|i| matches!(i.kind, Kind::Playlist | Kind::Album) && i.id != "VLLM" && i.id != "LM"),
                    ),
                    Err(e) => notes.push(format!("{what}: {e:#}")),
                }
            }
            if liked.is_empty() && saved.is_empty() {
                let _ = tx.send(Msg::Import(ImportMsg::Failed(if notes.is_empty() {
                    "Nothing found in your YouTube Music library.".into()
                } else {
                    notes.join("; ")
                })));
            } else {
                let _ = tx.send(Msg::Import(ImportMsg::Done { liked, saved, note: notes.join("; ") }));
            }
        });
    }

    // ───────────────────────────── message handling ─────────────────────────────

    fn drain_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::HomePart(i, r) => {
                    self.home.borrow_mut()[i] = Some(match r {
                        Ok(v) => Load::Ready(Arc::new(v)),
                        Err(e) => Load::Failed(e),
                    })
                }
                Msg::HomeChips(c) => *self.home_chips.borrow_mut() = c,
                Msg::Video(track, r) => {
                    self.video_busy = false;
                    match r {
                        Ok(v) => {
                            self.video_ids.insert(track.clone(), v.clone());
                            if self.now.as_ref().map(|n| n.id == track).unwrap_or(false) {
                                self.open_video(v);
                            }
                        }
                        Err(e) => self.error = Some(format!("Couldn't look up the video: {e}")),
                    }
                }
                Msg::Mood(k, r) => {
                    self.mood_feeds.borrow_mut().insert(k, match r {
                        Ok(v) => Load::Ready(Arc::new(v)),
                        Err(e) => Load::Failed(e),
                    });
                }
                Msg::Categories(r) => {
                    *self.cats.borrow_mut() = Some(match r {
                        Ok(v) => Load::Ready(Arc::new(v)),
                        Err(e) => Load::Failed(e),
                    })
                }
                Msg::CatShelves(k, r) => {
                    self.cat_shelves.borrow_mut().insert(k, match r {
                        Ok(v) => Load::Ready(Arc::new(v)),
                        Err(e) => Load::Failed(e),
                    });
                }
                Msg::Search(q, f, r) => {
                    self.search.borrow_mut().insert((q, f), match r {
                        Ok(v) => Load::Ready(Arc::new(v)),
                        Err(e) => Load::Failed(e),
                    });
                }
                Msg::Page(id, r) => {
                    let ok = r.is_ok();
                    self.pages.borrow_mut().insert(id.clone(), match r {
                        Ok(p) => Load::Ready(Arc::new(p)),
                        Err(e) => Load::Failed(e),
                    });
                    if ok {
                        if let Some((pid, shuffle)) = self.pending_play.clone() {
                            if pid == id {
                                self.pending_play = None;
                                self.play_collection(&id, shuffle);
                            }
                        }
                    }
                }
                Msg::Suggest(q, list) => {
                    if *self.search_text.borrow().trim() == q {
                        *self.suggestions.borrow_mut() = list;
                    }
                }
                Msg::Radio { gen, result, advance } => {
                    if gen != self.radio_gen {
                        continue;
                    }
                    self.radio_pending = false;
                    match result {
                        Ok(items) => {
                            let have: HashSet<String> = self.queue.iter().map(|i| i.id.clone()).collect();
                            let before = self.queue.len();
                            self.queue.extend(items.into_iter().filter(|i| !have.contains(&i.id)));
                            if advance && self.queue.len() > before && !self.loading {
                                self.cur = Some(before);
                                self.start_current();
                            }
                        }
                        Err(e) => self.error = Some(format!("Couldn't load more songs: {e}")),
                    }
                }
                Msg::Audio(g, r) => {
                    if g != self.load_gen {
                        continue;
                    }
                    self.loading = false;
                    match r {
                        Ok(bytes) => {
                            self.web_on = false;
                            let cf = self.lib.crossfade as f32;
                            let start = self.start_at.take();
                            if std::mem::take(&mut self.xfade) && cf > 0.0 && start.is_none() {
                                self.player.load_crossfade(bytes, 0.0, cf);
                            } else {
                                self.player.load(bytes, start.unwrap_or(0.0), true);
                            }
                            self.after_started();
                        }
                        Err(e) => {
                            self.xfade = false;
                            self.error = Some(e);
                            self.player.stop();
                        }
                    }
                }
                Msg::Blocked(g, note) => {
                    if g != self.load_gen {
                        continue;
                    }
                    self.blocked_note = note;
                    self.xfade = false;
                    self.player.stop();
                    self.start_web();
                }
                Msg::PageMore(id, r) => {
                    self.more_loading.borrow_mut().remove(&id);
                    let mut pages = self.pages.borrow_mut();
                    if let Some(Load::Ready(p)) = pages.get(&id).cloned() {
                        let mut page = (*p).clone();
                        match r {
                            Ok((items, next)) => {
                                let have: HashSet<String> = page.tracks().iter().map(|t| t.id.clone()).collect();
                                let items: Vec<Item> = items.into_iter().filter(|i| i.is_song() && !have.contains(&i.id)).collect();
                                if let Some(shelf) = page.shelves.iter_mut().find(|s| !s.items.is_empty() && s.items.iter().all(|i| i.is_song())) {
                                    shelf.items.extend(items);
                                }
                                page.continuation = next;
                            }
                            // stop asking rather than retry forever; what we have stays usable
                            Err(_) => page.continuation = None,
                        }
                        pages.insert(id, Load::Ready(Arc::new(page)));
                    }
                }
                Msg::Import(m) => match m {
                    ImportMsg::Progress(t) => self.import_note = Some(Ok(t)),
                    ImportMsg::Failed(e) => {
                        self.importing = false;
                        self.import_note = Some(Err(e));
                    }
                    ImportMsg::Done { liked, saved, note } => {
                        self.importing = false;
                        let (mut nl, mut ns) = (0, 0);
                        // YouTube lists newest first; append so existing local likes stay on top
                        for it in liked {
                            if !self.lib.is_liked(&it.id) {
                                self.lib.liked.push(it);
                                nl += 1;
                            }
                        }
                        for it in saved {
                            if !self.lib.is_saved(&it.id) {
                                self.lib.saved.push(it);
                                ns += 1;
                            }
                        }
                        self.lib.save();
                        let mut m = format!("Imported {nl} liked songs and {ns} saved playlists/albums.");
                        if !note.is_empty() {
                            m.push_str(&format!(" Some parts failed: {note}"));
                        }
                        self.import_note = Some(Ok(m));
                    }
                },
                Msg::Prefetch(id, r) => {
                    self.prefetching.remove(&id);
                    if let Ok(b) = r {
                        if self.prefetch.len() >= 3 {
                            self.prefetch.clear();
                        }
                        self.prefetch.insert(id, b);
                    }
                }
                Msg::StartPlay(r) => match r {
                    Ok(item) => self.play_song(item),
                    Err(e) => self.error = Some(format!("--play: {e}")),
                },
                Msg::LoginDone(code) => match code {
                    0 => match secure::load() {
                        Ok(Some(a)) => {
                            self.yt.set_auth(Some(a));
                            self.reset_data();
                            self.verify_account();
                        }
                        _ => self.auth = AuthState::Failed("Signed in, but the session couldn't be saved.".into()),
                    },
                    1 => self.auth = if self.yt.is_signed_in() { self.auth.clone() } else { AuthState::SignedOut },
                    _ => self.auth = AuthState::Failed("The sign-in window failed to open (is the WebView2 runtime installed?).".into()),
                },
                Msg::Account(r) => match r {
                    Ok(info) => self.auth = AuthState::SignedIn(info),
                    Err(e) => {
                        // Session rejected: forget it rather than keep sending dead credentials.
                        self.yt.set_auth(None);
                        secure::clear();
                        self.auth = AuthState::Failed(format!("Signed out: {e}"));
                    }
                },
                Msg::Lyrics(id, r) => {
                    if self.lyrics.as_ref().map(|(i, _)| i == &id).unwrap_or(false) {
                        self.lyrics = Some((id, match r {
                            Ok(l) => Load::Ready(l),
                            Err(e) => Load::Failed(e),
                        }));
                    }
                }
            }
        }
    }

    // ───────────────────────────── playback ─────────────────────────────

    fn rand(&mut self, n: usize) -> usize {
        // xorshift64
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % n.max(1) as u64) as usize
    }

    fn play_list(&mut self, items: Vec<Item>, index: usize) {
        let items: Vec<Item> = items.into_iter().filter(|i| i.is_song()).collect();
        if items.is_empty() {
            return;
        }
        self.radio_gen += 1;
        self.radio_pending = false;
        self.queue = items;
        self.cur = Some(index.min(self.queue.len() - 1));
        self.history.clear();
        self.start_current();
    }

    /// Play one song and queue its radio behind it.
    fn play_song(&mut self, item: Item) {
        self.radio_gen += 1;
        let gen = self.radio_gen;
        self.queue = vec![item.clone()];
        self.cur = Some(0);
        self.history.clear();
        self.radio_pending = true;
        self.start_current();
        let (id, pl) = (item.id.clone(), item.playlist_id.clone());
        self.spawn(move |yt, tx| {
            // The track's own playlist when it has one that isn't a plain radio, else its radio.
            let r = yt.next(Some(&id), pl.as_deref().filter(|p| p.starts_with("RD")));
            let _ = tx.send(Msg::Radio { gen, result: r.map_err(|e| format!("{e:#}")), advance: false });
        });
    }

    fn play_collection(&mut self, id: &str, shuffle: bool) {
        let ready = match self.pages.borrow().get(id) {
            Some(Load::Ready(p)) => Some(p.tracks()),
            _ => None,
        };
        let Some(tracks) = ready else {
            self.pending_play = Some((id.to_string(), shuffle));
            self.ensure_page(id);
            return;
        };
        if tracks.is_empty() {
            self.error = Some("Nothing playable on this page.".into());
            return;
        }
        let start = if shuffle { self.rand(tracks.len()) } else { 0 };
        if shuffle && !self.lib.shuffle {
            self.lib.shuffle = true;
            self.lib.save();
        }
        self.play_list(tracks, start);
    }

    fn start_current(&mut self) {
        let Some(i) = self.cur else { return };
        let Some(item) = self.queue.get(i).cloned() else { return };
        self.load_gen += 1;
        let g = self.load_gen;
        self.now = Some(item.clone());
        self.loading = true;
        self.error = None;
        self.resume = None;
        self.start_at = None;
        if !self.xfade {
            self.player.stop();
        }
        self.web_stop();
        self.lib.push_recent(&item);

        // lyrics
        self.lyrics = Some((item.id.clone(), Load::Loading));
        let (id, title, artist, album, dur) = (
            item.id.clone(),
            item.title.clone(),
            item.artists.first().map(|a| a.name.clone()).unwrap_or_else(|| item.subtitle.split(" • ").next().unwrap_or("").to_string()),
            item.album.clone(),
            item.duration,
        );
        self.spawn(move |yt, tx| {
            let r = yt.lyrics(&title, &artist, album.as_deref(), dur).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Lyrics(id, r));
        });

        if let Some(bytes) = self.prefetch.remove(&item.id) {
            let _ = self.tx.send(Msg::Audio(g, Ok(bytes)));
            self.ctx.request_repaint();
        } else {
            let id = item.id.clone();
            self.spawn(move |yt, tx| {
                let _ = match yt.fetch_audio(&id, None) {
                    Ok((_, b)) => tx.send(Msg::Audio(g, Ok(Arc::new(b)))),
                    Err(e) if ytm::is_blocked(&e) => tx.send(Msg::Blocked(g, format!("{e:#}"))),
                    Err(e) => tx.send(Msg::Audio(g, Err(format!("{e:#}")))),
                };
            });
        }
    }

    /// The track started: warm up the one after it.
    fn after_started(&mut self) {
        let Some(i) = self.cur else { return };
        let next = if self.lib.shuffle { None } else { self.queue.get(i + 1).cloned() };
        if let Some(n) = next {
            if !self.prefetch.contains_key(&n.id) && self.prefetching.insert(n.id.clone()) {
                self.spawn(move |yt, tx| {
                    let r = yt.fetch_audio(&n.id, None).map(|(_, b)| Arc::new(b)).map_err(|e| format!("{e:#}"));
                    let _ = tx.send(Msg::Prefetch(n.id.clone(), r));
                });
            }
        }
    }

    fn next(&mut self, auto: bool) {
        let Some(i) = self.cur else { return };
        if auto && self.lib.repeat == 2 {
            self.start_current();
            return;
        }
        let n = self.queue.len();
        let target = if self.lib.shuffle && n > 1 {
            let mut j = self.rand(n);
            if j == i {
                j = (j + 1) % n;
            }
            Some(j)
        } else if i + 1 < n {
            Some(i + 1)
        } else if self.lib.repeat == 1 {
            Some(0)
        } else {
            None
        };
        match target {
            Some(j) => {
                self.history.push(i);
                self.cur = Some(j);
                self.start_current();
            }
            None => {
                // End of the queue: ask for more of the same radio, else stop.
                if !self.radio_pending {
                    if let Some(last) = self.queue.last().cloned() {
                        self.radio_pending = true;
                        let gen = self.radio_gen;
                        self.spawn(move |yt, tx| {
                            let r = yt.next(Some(&last.id), None);
                            let _ = tx.send(Msg::Radio { gen, result: r.map_err(|e| format!("{e:#}")), advance: true });
                        });
                    }
                }
            }
        }
    }

    // ───────────────── playback facade (native player or web player) ─────────────────

    pub fn p_state(&self) -> PlayState {
        match (&self.web, self.web_on) {
            (Some(w), true) => {
                if w.ended {
                    PlayState::Ended
                } else if !w.state.seen {
                    PlayState::Idle
                } else if w.state.paused {
                    PlayState::Paused
                } else {
                    PlayState::Playing
                }
            }
            (None, true) => PlayState::Idle,
            _ => self.player.state(),
        }
    }

    /// What to show instead of the artist line while a track runs through the web player.
    pub fn web_status(&self) -> Option<String> {
        if !self.web_on {
            return None;
        }
        let w = self.web.as_ref()?;
        Some(if !w.state.seen {
            "Starting via YouTube Music…".to_string()
        } else if w.state.ad {
            "Ad playing (muted), song starts after".to_string()
        } else {
            let a = self.now.as_ref().map(|n| n.artist_line()).unwrap_or_default();
            format!("{a} · via YouTube Music")
        })
    }

    pub fn p_pos(&self) -> f64 {
        if let Some(r) = self.resume {
            return r;
        }
        match (&self.web, self.web_on) {
            (Some(w), true) => if w.state.ad { 0.0 } else { w.state.t },
            (None, true) => 0.0,
            _ => self.player.position(),
        }
    }

    pub fn p_dur(&self) -> f64 {
        if self.resume.is_some() {
            return self.now.as_ref().and_then(|n| n.duration).unwrap_or(0) as f64;
        }
        match (&self.web, self.web_on) {
            (Some(w), true) => if w.state.ad { 0.0 } else { w.state.d },
            (None, true) => 0.0,
            _ => self.player.duration(),
        }
    }

    fn p_toggle(&mut self) {
        if self.web_on {
            let paused = self.web.as_ref().map(|w| w.state.paused).unwrap_or(false);
            if let Some(w) = self.web.as_mut() {
                w.send(if paused { "play" } else { "pause" });
                w.state.paused = !paused;
            }
        } else {
            self.player.toggle();
        }
    }

    fn p_seek(&mut self, t: f64) {
        if self.resume.is_some() {
            self.resume = Some(t);
            return;
        }
        if self.web_on {
            if let Some(w) = self.web.as_mut() {
                w.send(&format!("seek {t}"));
                w.state.t = t;
            }
        } else {
            self.player.seek(t);
        }
    }

    fn web_stop(&mut self) {
        if let Some(w) = self.web.as_mut() {
            w.stop_track();
        }
        self.web_on = false;
    }

    /// Play the current track through YouTube Music's own web page (hidden), as a fallback.
    fn start_web(&mut self) {
        let Some(id) = self.now.as_ref().map(|n| n.id.clone()) else { return };
        #[cfg(windows)]
        {
            if self.web.is_none() {
                match web::WebPlayer::spawn(self.ctx.clone(), self.lib.volume) {
                    Ok(mut w) => {
                        if self.web_show {
                            w.send("show");
                        }
                        self.web = Some(w);
                    }
                    Err(e) => {
                        self.loading = false;
                        self.error = Some(format!("{} The web player couldn't start: {e}", self.blocked_note));
                        return;
                    }
                }
            }
            self.web_retried = false;
            if let Some(w) = self.web.as_mut() {
                w.load(&id);
            }
            self.web_on = true; // `loading` stays true until the page reports the track playing
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            self.loading = false;
            self.error = Some(self.blocked_note.clone());
        }
    }

    fn poll_web(&mut self) {
        let Some(w) = self.web.as_mut() else { return };
        let events = w.poll();
        let mut dead: Option<String> = None;
        for ev in events {
            match ev {
                web::WebEvent::Info { signed_in } => {
                    if !signed_in && matches!(self.auth, AuthState::SignedIn(_)) {
                        self.auth = AuthState::Failed("Sign in again so the web player can use your account.".into());
                    }
                }
                web::WebEvent::Error(m) => dead = Some(m),
                _ => {}
            }
        }
        if let Some(m) = dead {
            self.web = None;
            if self.web_on {
                self.web_on = false;
                self.loading = false;
                self.error = Some(format!("{} Web player: {m}", self.blocked_note));
            }
            return;
        }
        if self.web_on && self.loading {
            let (seen, d, waited) = match &self.web {
                Some(w) => (w.state.seen, w.state.d, w.requested_at.elapsed()),
                None => return,
            };
            if seen && d > 1.0 {
                self.loading = false;
                self.error = None;
            } else if waited > std::time::Duration::from_secs(15) && !self.web_retried {
                // The page sometimes stalls on a fast track change; one fresh load usually fixes it.
                self.web_retried = true;
                if let (Some(id), Some(w)) = (self.now.as_ref().map(|n| n.id.clone()), self.web.as_mut()) {
                    let at = w.requested_at;
                    w.load(&id);
                    w.requested_at = at;
                }
            } else if waited > std::time::Duration::from_secs(40) {
                self.loading = false;
                self.error = Some(format!(
                    "{} The web player fallback didn't start this track either. Settings → \"Show web player window\" shows what YouTube Music is displaying.",
                    self.blocked_note
                ));
                self.web_stop();
            }
        }
    }

    fn prev(&mut self) {
        if self.p_pos() > 3.0 {
            self.p_seek(0.0);
            return;
        }
        if let Some(j) = self.history.pop() {
            self.cur = Some(j);
            self.start_current();
        } else if self.cur.is_some() {
            self.p_seek(0.0);
        }
    }

    // ───────────────────────────── actions ─────────────────────────────

    fn navigate(&mut self, route: Route) {
        if self.route == route {
            return;
        }
        let old = std::mem::replace(&mut self.route, route);
        self.back.push(old);
        self.fwd.clear();
    }

    fn apply(&mut self, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::PlayList(items, i) => self.play_list(items, i),
                Act::PlaySong(item) => self.play_song(item),
                Act::PlayCollection { id, shuffle } => self.play_collection(&id, shuffle),
                Act::Open(route, hint) => {
                    if let (Route::Collection(id), Some(h)) = (&route, hint) {
                        self.hints.borrow_mut().insert(id.clone(), h);
                    }
                    self.navigate(route);
                }
                Act::Back => {
                    if let Some(r) = self.back.pop() {
                        let cur = std::mem::replace(&mut self.route, r);
                        self.fwd.push(cur);
                    }
                }
                Act::Forward => {
                    if let Some(r) = self.fwd.pop() {
                        let cur = std::mem::replace(&mut self.route, r);
                        self.back.push(cur);
                    }
                }
                Act::Toggle => {
                    if self.now.is_some() && !self.loading {
                        if self.resume.is_some() {
                            // first play after a restart: now fetch the restored track
                            let at = self.resume.take().filter(|t| *t > 1.0);
                            self.start_current();
                            self.start_at = at;
                        } else {
                            self.p_toggle()
                        }
                    }
                }
                Act::Next => self.next(false),
                Act::Prev => self.prev(),
                Act::Seek(t) => self.p_seek(t),
                Act::Volume(v) => {
                    self.player.set_volume(v);
                    if let Some(w) = self.web.as_mut() {
                        w.volume = v;
                        w.send(&format!("volume {v}"));
                    }
                    self.lib.volume = v;
                }
                Act::ToggleLike(item) => self.lib.toggle_like(&item),
                Act::ToggleSaved(item) => self.lib.toggle_saved(&item),
                Act::PlayNext(item) => {
                    if self.queue.is_empty() {
                        self.play_song(item);
                    } else {
                        let at = self.cur.map(|c| c + 1).unwrap_or(0).min(self.queue.len());
                        self.queue.insert(at, item);
                    }
                }
                Act::AddQueue(item) => {
                    if self.queue.is_empty() {
                        self.play_song(item);
                    } else {
                        self.queue.push(item);
                    }
                }
                Act::JumpQueue(i) => {
                    if i < self.queue.len() {
                        if let Some(c) = self.cur {
                            self.history.push(c);
                        }
                        self.cur = Some(i);
                        self.start_current();
                    }
                }
                Act::RemoveFromQueue(i) => {
                    if i < self.queue.len() && Some(i) != self.cur {
                        self.queue.remove(i);
                        if let Some(c) = self.cur {
                            if i < c {
                                self.cur = Some(c - 1);
                            }
                        }
                        self.history.clear();
                    }
                }
                Act::ClearQueue => {
                    if let Some(c) = self.cur {
                        let now = self.queue[c].clone();
                        self.queue = vec![now];
                        self.cur = Some(0);
                        self.history.clear();
                    }
                }
                Act::ToggleShuffle => {
                    self.lib.shuffle = !self.lib.shuffle;
                    self.lib.save();
                }
                Act::CycleRepeat => {
                    self.lib.repeat = (self.lib.repeat + 1) % 3;
                    self.lib.save();
                }
                Act::ToggleLyrics => self.show_lyrics.set(!self.show_lyrics.get()),
                Act::ToggleNowPlaying => self.show_now_playing.set(!self.show_now_playing.get()),
                Act::NewPlaylist(first) => {
                    let id = self.lib.new_playlist(None);
                    if let Some(it) = first {
                        self.lib.add_to_playlist(&id, &it);
                    }
                    self.navigate(Route::UserPlaylist(id));
                }
                Act::AddToPlaylist(id, it) => self.lib.add_to_playlist(&id, &it),
                Act::RemoveFromPlaylist(id, i) => self.lib.remove_from_playlist(&id, i),
                Act::RenamePlaylist(id, n) => self.lib.rename_playlist(&id, &n),
                Act::DeletePlaylist(id) => {
                    self.lib.delete_playlist(&id);
                    if matches!(&self.route, Route::UserPlaylist(r) if *r == id) {
                        self.navigate(Route::Library);
                    }
                }
                Act::MoveQueue(from, to) => {
                    let n = self.queue.len();
                    let c = self.cur.unwrap_or(0);
                    if from < n && to < n && from > c && to > c && from != to {
                        let it = self.queue.remove(from);
                        self.queue.insert(to, it);
                        self.history.clear();
                    }
                }
                Act::SleepIn(m) => {
                    self.sleep_at = Some(Instant::now() + std::time::Duration::from_secs(m as u64 * 60));
                    self.sleep_track_end = false;
                }
                Act::SleepEndOfTrack => {
                    self.sleep_at = None;
                    self.sleep_track_end = true;
                }
                Act::SleepOff => {
                    self.sleep_at = None;
                    self.sleep_track_end = false;
                }
                Act::SetCrossfade(s) => {
                    self.lib.crossfade = s;
                    self.lib.save();
                    self.apply_audio_settings();
                }
                Act::SetEq { on, gains } => {
                    self.lib.eq_on = on;
                    self.lib.eq = gains;
                    if !self.ctx.input(|i| i.pointer.any_down()) {
                        self.lib.save(); // not on every slider tick
                    }
                    self.apply_audio_settings();
                }
                Act::ImportLibrary => self.import_library(),
                Act::ClearHistory => {
                    self.lib.recent.clear();
                    self.lib.save();
                }
                Act::SignIn => self.start_login(),
                Act::WebWindow(on) => {
                    self.web_show = on;
                    if let Some(w) = self.web.as_mut() {
                        w.send(if on { "show" } else { "hide" });
                    }
                }
                Act::SignOut => {
                    self.web_stop();
                    self.web = None; // release the browser profile before deleting it
                    self.yt.set_auth(None);
                    secure::clear();
                    self.auth = AuthState::SignedOut;
                    self.reset_data();
                }
                Act::RefreshHome => {
                    *self.home.borrow_mut() = Default::default();
                    self.mood_feeds.borrow_mut().clear();
                }
                Act::SetMood(m) => {
                    if let Some(label) = &m {
                        let params = self.home_chips.borrow().iter().find(|c| &c.label == label).map(|c| c.params.clone());
                        let have = self.mood_feeds.borrow().contains_key(label);
                        if let (Some(params), false) = (params, have) {
                            self.mood_feeds.borrow_mut().insert(label.clone(), Load::Loading);
                            let label = label.clone();
                            self.spawn(move |yt, tx| {
                                let r = yt.home_mood(&params).map(|h| h.shelves).map_err(|e| format!("{e:#}"));
                                let _ = tx.send(Msg::Mood(label, r));
                            });
                        }
                    }
                    *self.mood.borrow_mut() = m;
                }
                Act::SetAccent(c) => {
                    self.lib.accent = c;
                    self.restyle();
                }
                Act::SetOled(on) => {
                    self.lib.oled = on;
                    self.restyle();
                }
                Act::SetCloseToTray(on) => {
                    self.lib.close_to_tray = on;
                    self.lib.save();
                }
                Act::SetDiscord(on) => {
                    self.lib.discord_on = on;
                    self.lib.save();
                }
                Act::SetDiscordId(id) => {
                    self.lib.discord_app_id = id;
                    self.lib.save();
                }
                Act::WatchVideo => self.watch_video(),
                Act::Quit => {
                    self.quitting = true;
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    pub fn video_open(&self) -> bool {
        self.video.is_some()
    }

    fn close_video(&mut self) {
        if let Some(mut c) = self.video.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    fn watch_video(&mut self) {
        if self.video.is_some() {
            self.close_video();
            self.after_video();
            return;
        }
        let Some(n) = self.now.clone() else { return };
        if self.video_busy {
            return;
        }
        if let Some(v) = self.video_ids.get(&n.id).cloned() {
            self.open_video(v);
            return;
        }
        self.video_busy = true;
        let (title, artist) = (n.title.clone(), n.artist_line());
        self.spawn(move |yt, tx| {
            let r = yt.music_video(&title, &artist).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Video(n.id, r));
        });
    }

    fn open_video(&mut self, id: Option<String>) {
        let Some(id) = id else {
            self.error = Some("No official music video found for this song.".into());
            return;
        };
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap_or_default());
        cmd.arg("--video-window").arg(&id).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        match cmd.spawn() {
            Ok(child) => {
                // the video has its own sound: park the music until it is closed
                self.video_resume = self.p_state() == PlayState::Playing;
                if self.video_resume {
                    self.p_toggle();
                }
                self.video = Some(child);
            }
            Err(e) => self.error = Some(format!("Couldn't open the video window: {e}")),
        }
    }

    fn after_video(&mut self) {
        if std::mem::take(&mut self.video_resume) && self.p_state() == PlayState::Paused {
            self.p_toggle();
        }
    }

    fn restyle(&self) {
        theme::set_theme(self.lib.accent, self.lib.oled);
        theme::apply(&self.ctx);
        self.lib.save();
    }

    /// Tray menu commands, close-to-tray, and the tooltip/menu state.
    fn drive_tray(&mut self, ctx: &egui::Context) {
        let Some(tray) = &self.tray else { return };
        for cmd in tray.poll() {
            self.acts.borrow_mut().push(match cmd {
                tray::TrayCmd::Toggle => Act::Toggle,
                tray::TrayCmd::Next => Act::Next,
                tray::TrayCmd::Prev => Act::Prev,
                tray::TrayCmd::Quit => Act::Quit,
            });
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.lib.close_to_tray && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            tray.hide_window();
        } else if ctx.input(|i| i.viewport().focused) == Some(true) {
            tray.note_shown();
        }
    }

    /// Publish what's playing to Discord (or take it down).
    fn drive_discord(&mut self, st: PlayState, pos: f64, dur: f64) {
        let id = self.lib.discord_app_id.trim().to_string();
        if !self.lib.discord_on || id.is_empty() {
            self.discord = None;
            self.rpc_key = None;
            return;
        }
        if self.discord.as_ref().map(|d| d.app_id != id).unwrap_or(true) {
            self.discord = Some(discord::Discord::start(&id));
            self.rpc_key = None;
        }
        let presence = match (&self.now, st) {
            (Some(n), PlayState::Playing | PlayState::Paused) => Some(discord::Presence {
                title: n.title.clone(),
                artist: n.artist_line(),
                album: n.album.clone(),
                cover: n.thumb.clone(),
                // the position changes every frame; only the moment it started matters, so round it
                // to the second and let Discord's own clock run the bar
                progress: (st == PlayState::Playing).then(|| (pos.floor(), dur.floor())),
            }),
            _ => None,
        };
        if let Some(d) = &self.discord {
            // Only send on a real change (track, pause/play, or a seek): `pos` is compared coarsely.
            let key = presence.as_ref().map(|p| (p.title.clone(), p.progress.is_some()));
            let seeked = self.rpc_start.map(|s| (s - (now_secs() - pos)).abs() > 2.5).unwrap_or(true);
            if key != self.rpc_key || (presence.as_ref().map(|p| p.progress.is_some()).unwrap_or(false) && seeked) {
                self.rpc_key = key;
                self.rpc_start = Some(now_secs() - pos);
                d.set(presence);
            }
        }
    }

    pub fn back_is_empty(&self) -> bool {
        self.back.is_empty()
    }
    pub fn fwd_is_empty(&self) -> bool {
        self.fwd.is_empty()
    }

    pub fn push(&self, act: Act) {
        self.acts.borrow_mut().push(act);
    }

    /// Whole-queue state used by the player bar.
    pub fn play_state(&self) -> PlayState {
        self.p_state()
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.imgs.pump();
        self.drain_messages();
        self.poll_web();

        // track ended -> next (unless the sleep timer said "stop after this one")
        if !self.loading && self.p_state() == PlayState::Ended {
            if self.sleep_track_end {
                self.sleep_track_end = false;
            } else {
                self.next(true);
            }
        }
        // sleep timer
        if let Some(t) = self.sleep_at {
            if Instant::now() >= t {
                self.sleep_at = None;
                if self.p_state() == PlayState::Playing {
                    self.p_toggle();
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        // crossfade: near the end, with the next song already downloaded, hand over early
        if self.lib.crossfade > 0 && !self.loading && !self.web_on && !self.sleep_track_end && self.lib.repeat != 2 && !self.lib.shuffle {
            let (pos, dur) = (self.p_pos(), self.p_dur());
            let cf = self.lib.crossfade as f64;
            if self.player.state() == PlayState::Playing && dur > cf * 2.0 + 2.0 && dur - pos <= cf + 0.25 && dur - pos > 0.3 {
                if let Some(c) = self.cur {
                    if self.queue.get(c + 1).map(|n| self.prefetch.contains_key(&n.id)).unwrap_or(false) {
                        self.xfade = true;
                        self.next(true);
                    }
                }
            }
        }
        // remember what's playing, so the next start can pick it up
        if self.last_session_save.elapsed().as_secs() >= 10 && self.cur.is_some() {
            self.save_session();
        }
        if !self.web_on && self.player.state() == PlayState::Failed {
            if let Some(e) = self.player.take_error() {
                self.error = Some(format!("Playback failed: {e}"));
            }
            self.loading = false;
        }

        // suggestions, debounced
        if let Some(t) = self.search_edited.get() {
            if t.elapsed().as_millis() > 220 {
                self.search_edited.set(None);
                self.request_suggestions();
            }
        }

        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::K)) {
            self.focus_search.set(true);
        } else if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Slash)) {
            self.focus_search.set(true);
        }

        // keyboard (only while no text field has focus)
        if !ctx.wants_keyboard_input() {
            if self.show_now_playing.get() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.show_now_playing.set(false);
            }
            let (space, left, right, up, down, ctrl) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Space),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                    i.modifiers.command,
                )
            });
            if space {
                self.push(Act::Toggle);
            }
            if left || right {
                if ctrl {
                    self.push(if right { Act::Next } else { Act::Prev });
                } else if self.now.is_some() {
                    let t = self.p_pos() + if right { 5.0 } else { -5.0 };
                    self.push(Act::Seek(t.max(0.0)));
                }
            }
            if up || down {
                let v = (self.player.volume() + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
                self.push(Act::Volume(v));
            }
        }

        // hardware media keys / system overlay
        if let Some(media) = &self.media {
            for cmd in media.poll() {
                use media::MediaCmd::*;
                match cmd {
                    Play if self.p_state() == PlayState::Paused => self.push(Act::Toggle),
                    Pause if self.p_state() == PlayState::Playing => self.push(Act::Toggle),
                    Toggle => self.push(Act::Toggle),
                    Next => self.push(Act::Next),
                    Prev => self.push(Act::Prev),
                    Stop if self.p_state() == PlayState::Playing => self.push(Act::Toggle),
                    SeekTo(t) => self.push(Act::Seek(t)),
                    SeekBy(d) => self.push(Act::Seek((self.p_pos() + d).max(0.0))),
                    _ => {}
                }
            }
        }

        if let Some(c) = &mut self.video {
            if matches!(c.try_wait(), Ok(Some(_))) {
                self.video = None;
                self.after_video();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        self.drive_tray(ctx);
        self.draw(ctx);

        let acts = std::mem::take(&mut *self.acts.borrow_mut());
        self.apply(acts);

        let (st, pos, dur) = (self.p_state(), self.p_pos(), self.p_dur());
        if let Some(media) = &mut self.media {
            media.sync(self.now.as_ref(), st, pos, dur);
        }

        let playing = st == PlayState::Playing;
        self.drive_discord(st, pos, dur);
        if let Some(tray) = &mut self.tray {
            let tip = self.now.as_ref().map(|n| format!("{} — {}", n.title, n.artist_line())).unwrap_or_default();
            tray.sync(playing, &tip);
        }

        // keep the clock moving while audio plays
        if self.p_state() == PlayState::Playing || self.loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // Only when it changes: a viewport command every frame keeps the event loop spinning.
        let title = match &self.now {
            Some(n) => format!("{} — {} · Spot-Rust", n.title, n.artist_line()),
            None => "Spot-Rust".to_string(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_session();
        self.lib.save();
        self.close_video();
        self.web = None;
    }
}

fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--login-window") {
        std::process::exit(login::run());
    }
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--video-window") {
        std::process::exit(videochild::run(&std::env::args().nth(2).unwrap_or_default()));
    }
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--web-player") {
        std::process::exit(webchild::run());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Spot-Rust")
            .with_icon(window_icon())
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Spot-Rust",
        options,
        Box::new(|cc| match App::new(cc) {
            Ok(app) => Ok(Box::new(app)),
            Err(e) => Err(format!("Spot-Rust couldn't start: {e:#}").into()),
        }),
    )
}

#[allow(dead_code)]
fn _kind_is_used(_: Kind) {}

fn window_icon() -> egui::IconData {
    match image::load_from_memory(include_bytes!("../../../assets/logo.png")) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
        }
        Err(_) => egui::IconData::default(),
    }
}
