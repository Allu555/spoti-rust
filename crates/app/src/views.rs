//! All drawing. Everything takes `&self`: caches live in `RefCell`s and user intent is
//! pushed as `Act`s, applied after the frame (see `App::update`).

use crate::theme::*;
use crate::{Act, App, Load, Route, HOME_PARTS};
use audio::State as PlayState;
use eframe::egui::{
    self, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Margin, Pos2, Rect, RichText, Sense,
    Stroke, Ui, UiBuilder,
};
use ytm::{Item, Kind, Lyrics, Page, SearchFilter, Shelf};

const SIDEBAR_W: f32 = 236.0;
const BAR_H: f32 = 94.0;

#[derive(Clone, Copy)]
enum NavIcon {
    Search,
    Home,
    Browse,
    Library,
    Queue,
    Settings,
    Collection,
    Add,
}

#[derive(Clone, Copy)]
enum Play<'a> {
    /// Play the clicked row inside this list.
    List(&'a [Item]),
    /// Play the song alone and let its radio follow.
    Radio,
}

const EQ_PRESETS: &[(&str, [f32; 10])] = &[
    ("Flat", [0.0; 10]),
    ("Bass boost", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0]),
    ("Vocal", [-2.0, -2.0, -1.0, 1.0, 3.0, 4.0, 3.0, 1.0, 0.0, -1.0]),
    ("Rock", [4.0, 3.0, 1.0, -1.0, -2.0, -1.0, 1.0, 3.0, 4.0, 4.0]),
    ("Electronic", [5.0, 4.0, 1.0, 0.0, -2.0, 2.0, 1.0, 2.0, 4.0, 5.0]),
    ("Acoustic", [3.0, 3.0, 2.0, 1.0, 1.0, 1.0, 2.0, 2.0, 3.0, 2.0]),
];

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

impl App {
    pub fn draw(&self, ctx: &egui::Context) {
        if self.show_now_playing.get() && self.now.is_some() {
            self.now_playing_view(ctx);
            return;
        }
        // rests at 0 while Now Playing is closed, so opening it eases from 0 to 1
        ctx.animate_bool_with_time(egui::Id::new("np-open"), false, 0.01);
        self.side_panel(ctx);
        self.player_bar(ctx);
        if let Some(e) = &self.error {
            self.error_banner(ctx, e);
        }
        if self.show_lyrics.get() {
            self.lyrics_panel(ctx);
        }
        self.top_bar(ctx);
        // page transition: fade in and rise a few pixels whenever the route changes
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}", self.route).hash(&mut h);
            h.finish()
        };
        let now_t = ctx.input(|i| i.time);
        let (last_key, started) = self.page_anim.get();
        let started = if last_key != key {
            self.page_anim.set((key, now_t));
            now_t
        } else {
            started
        };
        let p_t = ease_out(((now_t - started) / 0.30) as f32);
        if p_t < 1.0 {
            ctx.request_repaint();
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg())).show(ctx, |ui| {
            ui.set_opacity(0.0_f32.max(p_t));
            ui.add_space((1.0 - p_t) * 18.0);
            match self.route.clone() {
                Route::Home => self.page_home(ui),
                Route::Browse => self.page_browse(ui),
                Route::Category { id, params, title } => self.page_category(ui, &id, &params, &title),
                Route::Search(q, f) => self.page_search(ui, &q, f),
                Route::Collection(id) => self.page_collection(ui, &id),
                Route::Library => self.page_library(ui),
                Route::Liked => self.page_liked(ui),
                Route::UserPlaylist(id) => self.page_user_playlist(ui, &id),
                Route::Queue => self.page_queue(ui),
                Route::Settings => self.page_settings(ui),
            }
        });
    }

    // ───────────────────────────── chrome ─────────────────────────────

    /// The current cover's vivid colour, for the Now Playing screen only.
    fn now_vivid(&self) -> Option<Color32> {
        let url = self.now.as_ref()?.thumb.as_deref()?;
        self.imgs.vivid(&ytm::parse::resize_thumb(url, 160)).or_else(|| self.imgs.vivid(&ytm::parse::resize_thumb(url, 544)))
    }

    fn now_accent(&self) -> Option<Color32> {
        let now = self.now.as_ref()?;
        let url = now.thumb.as_deref()?;
        let sized = ytm::parse::resize_thumb(url, 160);
        self.imgs.get(&sized).map(|(_, c)| c).or_else(|| {
            let big = ytm::parse::resize_thumb(url, 544);
            self.imgs.get(&big).map(|(_, c)| c)
        })
    }

    fn side_panel(&self, ctx: &egui::Context) {
        let playing = self.play_state() == PlayState::Playing;
        egui::SidePanel::left("nav")
            .exact_width(SIDEBAR_W)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(sidebar())
                    .inner_margin(Margin::symmetric(14, 16)),
            )
            .show(ctx, |ui| {
                // logo with soft glow & animated equaliser bars when playing
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    let logo_col = Color32::from_rgb(72, 72, 74);
                    paint_shadow(ui.painter(), r, 9, 5.0, with_alpha(logo_col, 90));
                    ui.painter().rect_filled(r, CornerRadius::same(9), logo_col);
                    ui.painter().rect_filled(
                        Rect::from_min_size(r.min, vec2(r.width(), r.height() * 0.45)),
                        CornerRadius { nw: 9, ne: 9, sw: 0, se: 0 },
                        Color32::from_white_alpha(28),
                    );
                    let t = if playing { ui.input(|i| i.time) as f32 } else { 0.0 };
                    for (i, base_h) in [8.0f32, 14.0, 20.0, 14.0, 8.0].iter().enumerate() {
                        let h = if playing {
                            (base_h * (0.65 + 0.45 * ((t * 5.2 + i as f32 * 1.1).sin() * 0.5 + 0.5))).clamp(5.0, 22.0)
                        } else {
                            *base_h
                        };
                        let x = r.left() + 5.5 + i as f32 * 4.3;
                        let cy = r.center().y;
                        ui.painter().rect_filled(
                            Rect::from_min_max(Pos2::new(x, cy - h / 2.0), Pos2::new(x + 2.7, cy + h / 2.0)),
                            CornerRadius::same(1),
                            Color32::WHITE,
                        );
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("Spot-Rust").font(bold(20.0)));
                });
                ui.add_space(18.0);

                if self.nav_item(ui, "Search", NavIcon::Search, false) {
                    self.focus_search.set(true);
                }
                let items: [(&str, NavIcon, Route); 4] = [
                    ("Home", NavIcon::Home, Route::Home),
                    ("Browse", NavIcon::Browse, Route::Browse),
                    ("Library", NavIcon::Library, Route::Library),
                    ("Queue", NavIcon::Queue, Route::Queue),
                ];
                for (label, icon, route) in items {
                    if label == "Library" {
                        ui.add_space(14.0);
                        ui.label(RichText::new("Music").size(12.0).color(MUTED).strong());
                        ui.add_space(2.0);
                    }
                    if self.nav_item(ui, label, icon, self.route == route) {
                        self.push(Act::Open(route, None));
                    }
                }

                ui.add_space(14.0);
                ui.label(RichText::new("Playlists").size(12.0).color(MUTED).strong());
                ui.add_space(2.0);
                let liked_n = self.lib.liked.len();
                if self.nav_item(ui, &format!("Liked Songs  ·  {liked_n}"), NavIcon::Collection, self.route == Route::Liked) {
                    self.push(Act::Open(Route::Liked, None));
                }
                for pl in self.lib.playlists.iter().take(12) {
                    let active = matches!(&self.route, Route::UserPlaylist(id) if *id == pl.id);
                    if self.nav_item(ui, &pl.name, NavIcon::Collection, active) {
                        self.push(Act::Open(Route::UserPlaylist(pl.id.clone()), None));
                    }
                }
                if self.nav_item(ui, "New playlist", NavIcon::Add, false) {
                    self.push(Act::NewPlaylist(None));
                }

                if !self.lib.saved.is_empty() {
                    ui.add_space(14.0);
                    let (div, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().line_segment([div.left_center(), div.right_center()], Stroke::new(1.0_f32, BORDER));
                    ui.add_space(10.0);
                    ui.label(RichText::new("SAVED").size(11.0).color(MUTED).strong());
                    ui.add_space(2.0);
                    for it in self.lib.saved.iter().take(10) {
                        let active = matches!(&self.route, Route::Collection(id) if *id == it.id);
                        if self.nav_item(ui, &it.title, NavIcon::Collection, active) {
                            self.push(Act::Open(Route::Collection(it.id.clone()), Some(it.clone())));
                        }
                    }
                }

                ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
                    ui.add_space(4.0);
                    // Apple-style white pill: "Sign in", or the account name once signed in.
                    let (label, signed_in) = match &self.auth {
                        crate::AuthState::SignedIn(a) => (a.name.clone(), true),
                        crate::AuthState::SigningIn | crate::AuthState::Verifying => ("Signing in…".to_string(), false),
                        _ => ("Sign in".to_string(), false),
                    };
                    let (pr, presp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                    let pht = ui.ctx().animate_bool_responsive(presp.id, presp.hovered());
                    ui.painter().rect_filled(pr, CornerRadius::same(18), mix(Color32::WHITE, Color32::from_rgb(225, 225, 228), pht));
                    let shown = self.elide(ui, &label, bold(14.0), pr.width() - 24.0);
                    ui.painter().text(pr.center(), Align2::CENTER_CENTER, shown, bold(14.0), Color32::BLACK);
                    if presp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.push(if signed_in { Act::Open(Route::Settings, None) } else { Act::SignIn });
                    }
                    ui.add_space(10.0);
                    if self.nav_item(ui, "Settings", NavIcon::Settings, self.route == Route::Settings) {
                        self.push(Act::Open(Route::Settings, None));
                    }
                    ui.add_space(6.0);
                    let (div, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().line_segment([div.left_center(), div.right_center()], Stroke::new(1.0_f32, BORDER));
                });
            });
    }

    fn nav_item(&self, ui: &mut Ui, label: &str, icon: NavIcon, active: bool) -> bool {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        let hover_t = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
        let act_t = ui.ctx().animate_bool_with_time(resp.id.with("act"), active, 0.22);
        let press = ui.ctx().animate_bool_with_time(resp.id.with("press"), resp.is_pointer_button_down_on(), 0.08);
        if act_t > 0.01 {
            ui.painter().rect_filled(rect, CornerRadius::same(8), with_alpha(elev(), (act_t * 255.0) as u8));
            // a little marker that grows in beside the active page
            let bar = Rect::from_center_size(Pos2::new(rect.left() + 5.0, rect.center().y), vec2(3.0, 16.0 * act_t));
            ui.painter().rect_filled(bar, CornerRadius::same(2), with_alpha(Color32::WHITE, (act_t * 220.0) as u8));
        }
        if hover_t > 0.01 && act_t < 0.99 {
            ui.painter().rect_filled(rect, CornerRadius::same(9), with_alpha(elev(), (hover_t * (1.0 - act_t) * 210.0) as u8));
        }
        // icons grow a touch on hover and squeeze while pressed
        let sc = 1.0 + 0.16 * hover_t - 0.14 * press;

        let base_col = if matches!(icon, NavIcon::Collection) { MUTED } else { side_icon() };
        let icon_col = mix(base_col, Color32::WHITE, act_t * 0.35 + hover_t * 0.2);
        let ic = Pos2::new(rect.left() + 22.0, rect.center().y - hover_t * 0.8);
        match icon {
            NavIcon::Search => icon_search(ui.painter(), ic, 7.0 * sc, icon_col),
            NavIcon::Home => icon_home(ui.painter(), ic, 7.5 * sc, icon_col),
            NavIcon::Browse => icon_browse(ui.painter(), ic, 7.5 * sc, icon_col),
            NavIcon::Library => icon_library(ui.painter(), ic, 7.5 * sc, icon_col),
            NavIcon::Queue => icon_queue(ui.painter(), ic, 7.5 * sc, icon_col),
            NavIcon::Settings => icon_settings_rot(ui.painter(), ic, 7.5 * sc, icon_col, ease_out(hover_t) * std::f32::consts::FRAC_PI_3),
            NavIcon::Collection => {
                ui.painter().circle_filled(ic, 3.2 * sc, icon_col);
            }
            NavIcon::Add => {
                let st = Stroke::new(1.8_f32, icon_col);
                let h = 6.0 * sc;
                // the plus turns a quarter as you hover it
                let a = hover_t * std::f32::consts::FRAC_PI_2;
                let (dx, dy) = (vec2(a.cos(), a.sin()) * h, vec2(-a.sin(), a.cos()) * h);
                ui.painter().line_segment([ic - dx, ic + dx], st);
                ui.painter().line_segment([ic - dy, ic + dy], st);
            }
        }

        let text_col = mix(Color32::from_rgb(225, 225, 228), Color32::WHITE, hover_t.max(act_t));
        let font = if active { bold(14.5) } else { FontId::proportional(14.5) };
        let text = self.elide(ui, label, font.clone(), rect.width() - 48.0);
        ui.painter().text(rect.left_center() + vec2(38.0, 0.0), Align2::LEFT_CENTER, text, font, text_col);
        resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }

    fn top_bar(&self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .exact_height(58.0)
            .frame(egui::Frame::new().fill(bg()).inner_margin(Margin::symmetric(22, 10)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let can_back = !self.back_is_empty();
                    let can_fwd = !self.fwd_is_empty();
                    for (right, enabled) in [(false, can_back), (true, can_fwd)] {
                        let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                        let f = if enabled { fx(ui, &resp) } else { Fx { h: 0.0, p: 0.0, sc: 1.0 } };
                        if enabled {
                            halo(ui, &resp, &f, r.center(), 16.0, with_alpha(hover(), 200));
                        }
                        // the arrow leans the way it points
                        let lean = vec2(if right { 2.5 } else { -2.5 } * f.h, 0.0);
                        icon_back(ui.painter(), r.center() + lean, 6.5 * f.sc, if enabled { mix(MUTED, Color32::WHITE, f.h) } else { Color32::from_rgb(70, 70, 72) }, right);
                        if enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            self.push(if right { Act::Forward } else { Act::Back });
                        }
                    }
                    ui.add_space(12.0);
                    self.search_box(ui);
                });
            });
    }

    fn search_box(&self, ui: &mut Ui) {
        let width = 440.0f32.min(ui.available_width());
        let search_id = ui.id().with("search_frame");
        let was_focused = ui.data(|d| d.get_temp::<bool>(search_id).unwrap_or(false));
        let focus_t = ui.ctx().animate_bool_responsive(search_id, was_focused);
        let stroke_col = mix(Color32::TRANSPARENT, Color32::from_white_alpha(70), focus_t);
        let bg_col = mix(elev(), hover(), focus_t * 0.5);

        let frame = egui::Frame::new()
            .fill(bg_col)
            .stroke(Stroke::new(1.0_f32, stroke_col))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(12, 6));
        let mut submit: Option<String> = None;
        let out = frame.show(ui, |ui| {
            ui.set_width(width - 28.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icon_search(ui.painter(), r.center(), 7.0 * (1.0 + 0.15 * focus_t), mix(MUTED, Color32::WHITE, focus_t));
                let mut text = self.search_text.borrow_mut();
                let is_empty = text.is_empty();
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut *text)
                        .hint_text("Search")
                        .frame(false)
                        .desired_width((width - 108.0).max(100.0)),
                );
                if self.focus_search.take() {
                    resp.request_focus();
                    if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                        st.store(ui.ctx(), resp.id);
                    }
                }
                if resp.changed() {
                    self.search_edited.set(Some(std::time::Instant::now()));
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !text.trim().is_empty() {
                    submit = Some(text.trim().to_string());
                }
                if !is_empty {
                    if self.close_button(ui, 18.0, 4.2, hover(), MUTED, TEXT) {
                        text.clear();
                        self.suggestions.borrow_mut().clear();
                    }
                }
                (resp.has_focus(), resp.rect)
            })
            .inner
        });
        let (focused, _field_rect) = out.inner;
        ui.data_mut(|d| d.insert_temp(search_id, focused));

        // suggestions popup
        let sugg = self.suggestions.borrow().clone();
        if (focused || self.suggest_hover.get()) && !sugg.is_empty() && submit.is_none() {
            let pos = out.response.rect.left_bottom() + vec2(0.0, 6.0);
            let area = egui::Area::new(egui::Id::new("suggest")).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(bar())
                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(8, 8))
                    .show(ui, |ui| {
                        ui.set_width(width - 16.0);
                        for s in sugg.iter().take(8) {
                            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, CornerRadius::same(7), elev());
                            }
                            icon_search(ui.painter(), r.left_center() + vec2(14.0, 0.0), 5.5, MUTED);
                            let label = self.elide(ui, s, FontId::proportional(14.0), r.width() - 36.0);
                            ui.painter().text(r.left_center() + vec2(30.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(14.0), TEXT);
                            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                submit = Some(s.clone());
                            }
                        }
                    });
            });
            let hover = ui.ctx().pointer_hover_pos().map(|p| area.response.rect.contains(p)).unwrap_or(false);
            self.suggest_hover.set(hover);
        } else {
            self.suggest_hover.set(false);
        }

        if let Some(q) = submit {
            *self.search_text.borrow_mut() = q.clone();
            self.suggestions.borrow_mut().clear();
            self.suggest_hover.set(false);
            self.push(Act::Open(Route::Search(q, self.filter.get()), None));
        }
    }

    fn error_banner(&self, ctx: &egui::Context, e: &str) {
        egui::TopBottomPanel::bottom("error")
            .frame(egui::Frame::new().fill(Color32::from_rgb(70, 24, 30)).inner_margin(Margin::symmetric(16, 8)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(e).color(Color32::from_rgb(255, 190, 196))).wrap());
                });
            });
    }

    fn player_bar(&self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("player")
            .exact_height(BAR_H)
            .frame(egui::Frame::new().fill(bg()).inner_margin(Margin::symmetric(26, 13)))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                // Apple Music's floating, rounded player.
                let pill = full.expand2(vec2(14.0, 7.0));
                paint_shadow(ui.painter(), pill, 22, 10.0, Color32::from_black_alpha(110));
                ui.painter().rect_filled(pill, CornerRadius::same(22), bar());
                ui.painter().rect_stroke(pill, CornerRadius::same(22), Stroke::new(1.0_f32, BORDER), egui::StrokeKind::Inside);
                let left_w = 300.0;
                let right_w = 336.0;
                let mid_w = (full.width() - left_w - right_w - 32.0).max(280.0);

                // left: now playing
                let left = Rect::from_min_size(full.min, vec2(left_w, full.height()));
                ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
                    ui.set_opacity(0.15 + 0.85 * self.track_t(ui.ctx()));
                    ui.horizontal_centered(|ui| {
                        if let Some(n) = &self.now {
                            let (art_r, _) = ui.allocate_exact_size(vec2(62.0, 62.0), Sense::click());
                            paint_shadow(ui.painter(), art_r, 8, 5.0, Color32::from_black_alpha(120));
                            self.paint_art_at(ui, art_r, n.thumb.as_deref(), 8);
                            let art_resp = ui.interact(art_r, ui.id().with("now_art"), Sense::click());
                            let af = fx(ui, &art_resp);
                            if af.h > 0.01 {
                                ui.painter().rect_filled(art_r, CornerRadius::same(8), Color32::from_black_alpha((120.0 * af.h) as u8));
                                icon_expand(ui.painter(), art_r.center(), 8.0 * (0.75 + 0.25 * af.h), with_alpha(Color32::WHITE, (255.0 * af.h) as u8), false);
                            }
                            if art_resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                self.push(Act::ToggleNowPlaying);
                            }
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.add_space(10.0);
                                let w = left_w - 62.0 - 58.0;
                                let t = self.elide(ui, &n.title, FontId::proportional(15.0), w);
                                let tresp = ui.add(egui::Label::new(RichText::new(t).size(15.0).strong()).sense(Sense::click()));
                                if tresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    self.push(Act::ToggleNowPlaying);
                                }
                                let line = self.web_status().unwrap_or_else(|| n.artist_line());
                                let a = self.elide(ui, &line, FontId::proportional(13.0), w);
                                ui.label(RichText::new(a).size(13.0).color(MUTED));
                            });
                            self.heart_button(ui, n);
                        } else {
                            ui.label(RichText::new("Not playing").color(MUTED));
                        }
                    });
                });

                // centre: transport + seek
                let mid = Rect::from_min_size(Pos2::new(full.center().x - mid_w / 2.0, full.top()), vec2(mid_w, full.height()));
                ui.scope_builder(UiBuilder::new().max_rect(mid), |ui| self.transport(ui, mid_w));

                // right: lyrics / queue / volume
                let right = Rect::from_min_size(Pos2::new(full.right() - right_w, full.top()), vec2(right_w, full.height()));
                ui.scope_builder(UiBuilder::new().max_rect(right), |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            // volume
                            let mut vol = self.player.volume().min(1.0);
                            let (r, resp) = ui.allocate_exact_size(vec2(92.0, 22.0), Sense::click_and_drag());
                            if let Some(p) = resp.interact_pointer_pos() {
                                vol = ((p.x - r.left()) / r.width()).clamp(0.0, 1.0);
                                self.push(Act::Volume(vol));
                            }
                            self.slider_paint(ui, r, vol as f64, resp.hovered() || resp.dragged(), resp.id);
                            let (ir, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                            let vf = fx(ui, &resp);
                            icon_volume(ui.painter(), ir.center(), 7.0 * (1.0 + 0.14 * vf.h), mix(MUTED, TEXT, vf.h), vol);
                            ui.add_space(6.0);
                            if self.now.is_some() {
                                let eresp = self.icon_button(ui, vec2(28.0, 28.0), 14.0, with_alpha(elev(), 255), |p, c, f| {
                                    icon_expand(p, c, 6.0 * f.sc, mix(MUTED, TEXT, f.h), false);
                                });
                                if eresp.clicked() {
                                    self.push(Act::ToggleNowPlaying);
                                }
                            }
                            for (kind, active) in [(1, self.route == Route::Queue), (0, self.show_lyrics.get()), (2, self.video_open() || self.video_busy)] {
                                let (br, bresp) = ui.allocate_exact_size(vec2(32.0, 30.0), Sense::click());
                                let f = fx(ui, &bresp);
                                let (at, bump) = toggle_anim(ui.ctx(), bresp.id.with("on"), active, 0.2);
                                plate(ui, &bresp, &f, br, 8, with_alpha(elev(), 255), with_alpha(hover(), 255), at);
                                let col = mix(mix(MUTED, Color32::WHITE, f.h), Color32::WHITE, at);
                                let ic = br.center() - vec2(0.0, f.h);
                                let sz = 7.5 * f.sc * (1.0 + 0.2 * bump);
                                match kind {
                                    1 => icon_queue(ui.painter(), ic, sz, col),
                                    2 => icon_video(ui.painter(), ic, sz, col),
                                    _ => icon_lyrics_bubble(ui.painter(), ic, sz, col),
                                }
                                if kind == 2 && self.now.is_none() {
                                    continue;
                                }
                                let bresp = if kind == 2 { bresp.on_hover_text(if self.video_open() { "Close the music video" } else { "Watch the music video" }) } else { bresp };
                                if bresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    self.push(match kind {
                                        1 => Act::Open(Route::Queue, None),
                                        2 => Act::WatchVideo,
                                        _ => Act::ToggleLyrics,
                                    });
                                }
                            }
                        });
                    });
                });
            });
    }

    fn transport(&self, ui: &mut Ui, w: f32) {
        let state = self.play_state();
        let playing = state == PlayState::Playing;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            // buttons row
            let btn_row = ui.allocate_ui_with_layout(vec2(w, 40.0), egui::Layout::left_to_right(Align::Center), |ui| {
                let gap = 14.0;
                let total = 5.0 * 38.0 + 4.0 * gap;
                ui.add_space(((w - total) / 2.0).max(0.0));
                ui.spacing_mut().item_spacing.x = gap;

                // shuffle
                let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                let f = fx(ui, &resp);
                halo(ui, &resp, &f, r.center(), 16.0, with_alpha(hover(), 160));
                let ht = f.h;
                let (on_t, bump) = toggle_anim(ui.ctx(), resp.id.with("on"), self.lib.shuffle, 0.25);
                icon_shuffle(ui.painter(), r.center(), 8.0 * f.sc * (1.0 + 0.3 * bump), mix(mix(MUTED, TEXT, ht), accent(), on_t));
                if on_t > 0.02 {
                    ui.painter().circle_filled(r.center() + vec2(0.0, 14.0), 2.0 * on_t, accent());
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::ToggleShuffle);
                }

                // prev
                let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                let f = fx(ui, &resp);
                halo(ui, &resp, &f, r.center(), 16.0, with_alpha(hover(), 160));
                let ht = f.h;
                icon_prev(ui.painter(), r.center() + vec2(-3.0 * ht, 0.0), 9.0 * f.sc, mix(TEXT, Color32::WHITE, ht));
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Prev);
                }

                // play / pause with glow & press scale
                let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
                let pressed = resp.is_pointer_button_down_on();
                let rad = if pressed { 17.0 } else { 18.5 + ht * 1.0 };
                if ht > 0.01 {
                    ui.painter().circle_filled(r.center(), rad, with_alpha(hover(), (ht * 200.0) as u8));
                }
                if self.loading {
                    egui::Spinner::new().color(Color32::WHITE).paint_at(ui, Rect::from_center_size(r.center(), vec2(18.0, 18.0)));
                } else {
                    let (pt, _) = toggle_anim(ui.ctx(), resp.id.with("pp"), playing, 0.22);
                    icon_play_pause(ui.painter(), r.center(), 9.5 * (1.0 + 0.12 * ht) * (if pressed { 0.88 } else { 1.0 }), Color32::WHITE, pt);
                }
                ripple(ui, &resp, r.center(), 19.0);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Toggle);
                }

                // next
                let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                let f = fx(ui, &resp);
                halo(ui, &resp, &f, r.center(), 16.0, with_alpha(hover(), 160));
                let ht = f.h;
                icon_next(ui.painter(), r.center() + vec2(3.0 * ht, 0.0), 9.0 * f.sc, mix(TEXT, Color32::WHITE, ht));
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Next);
                }

                // repeat
                let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                let f = fx(ui, &resp);
                halo(ui, &resp, &f, r.center(), 16.0, with_alpha(hover(), 160));
                let ht = f.h;
                let (on_t, bump) = toggle_anim(ui.ctx(), resp.id.with("on"), self.lib.repeat > 0, 0.25);
                icon_repeat(ui.painter(), r.center(), 8.0 * f.sc * (1.0 + 0.3 * bump), mix(mix(MUTED, TEXT, ht), accent(), on_t), self.lib.repeat == 2);
                if on_t > 0.02 {
                    ui.painter().circle_filled(r.center() + vec2(0.0, 14.0), 2.0 * on_t, accent());
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::CycleRepeat);
                }
            });
            let _ = btn_row;

            // seek row
            let dur = self.p_dur().max(self.now.as_ref().and_then(|n| n.duration).unwrap_or(0) as f64);
            let pos = self.seek_drag.get().unwrap_or_else(|| self.p_pos()).min(dur.max(0.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let label_w = 40.0;
                ui.allocate_ui_with_layout(vec2(label_w, 20.0), egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(fmt_time(pos)).size(11.5).color(MUTED));
                });
                let (r, resp) = ui.allocate_exact_size(vec2(w - 2.0 * label_w - 16.0, 20.0), Sense::click_and_drag());
                let hot = resp.hovered() || resp.dragged();
                if dur > 0.0 {
                    if let Some(p) = resp.interact_pointer_pos() {
                        let f = ((p.x - r.left()) / r.width()).clamp(0.0, 1.0) as f64;
                        if resp.dragged() || resp.drag_started() {
                            self.seek_drag.set(Some(f * dur));
                        }
                        if resp.clicked() {
                            self.push(Act::Seek(f * dur));
                        }
                    }
                    if resp.drag_stopped() {
                        if let Some(t) = self.seek_drag.take() {
                            self.push(Act::Seek(t));
                        }
                    }
                    if hot {
                        if let Some(hp) = resp.hover_pos() {
                            let hf = ((hp.x - r.left()) / r.width()).clamp(0.0, 1.0) as f64;
                            let preview = fmt_time(hf * dur);
                            let tip_pos = Pos2::new(hp.x.clamp(r.left() + 18.0, r.right() - 18.0), r.top() - 12.0);
                            let tip_r = Rect::from_center_size(tip_pos, vec2(42.0, 18.0));
                            ui.painter().rect_filled(tip_r, CornerRadius::same(5), elev());
                            ui.painter().rect_stroke(tip_r, CornerRadius::same(5), Stroke::new(1.0_f32, BORDER_STRONG), egui::StrokeKind::Inside);
                            ui.painter().text(tip_r.center(), Align2::CENTER_CENTER, preview, FontId::proportional(10.5), TEXT);
                        }
                    }
                }
                self.wave_paint(ui, r, if dur > 0.0 { pos / dur } else { 0.0 }, hot, resp.id, hover());
                ui.label(RichText::new(fmt_time(dur)).size(11.5).color(MUTED));
            });
        });
    }

    /// Seek bar: the played part is a gentle travelling wave while music plays, flat when paused.
    fn wave_paint(&self, ui: &Ui, r: Rect, frac: f64, hot: bool, id: egui::Id, rest: Color32) {
        let playing = self.play_state() == PlayState::Playing;
        let amp = ui.ctx().animate_value_with_time(id.with("wave_amp"), if playing { 3.2 } else { 0.0 }, 0.35);
        let hot_t = ui.ctx().animate_bool_responsive(id, hot);
        let p = ui.painter();
        let y = r.center().y;
        let x_end = r.left() + r.width() * frac.clamp(0.0, 1.0) as f32;
        p.line_segment([Pos2::new(x_end, y), Pos2::new(r.right(), y)], Stroke::new(2.0_f32 + hot_t, rest));
        let t = ui.input(|i| i.time) as f32;
        let mut pts = Vec::new();
        let mut x = r.left();
        while x < x_end {
            let ramp = ((x - r.left()) / 18.0).min(1.0) * ((x_end - x) / 18.0).clamp(0.0, 1.0).max(0.35);
            pts.push(Pos2::new(x, y + amp * ramp * (x * 0.42 - t * 5.5).sin()));
            x += 2.0;
        }
        pts.push(Pos2::new(x_end, y));
        if pts.len() >= 2 {
            p.add(egui::epaint::PathShape::line(pts, Stroke::new(2.4_f32 + hot_t, Color32::WHITE)));
        }
        p.circle_filled(Pos2::new(x_end, y), 3.5 + 2.5 * hot_t, Color32::WHITE);
        if amp > 0.05 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
        }
    }

    fn slider_paint(&self, ui: &Ui, r: Rect, frac: f64, hot: bool, id: egui::Id) {
        let ht = ui.ctx().animate_bool_responsive(id, hot);
        let p = ui.painter();
        let y = r.center().y;
        let half_h = 2.0 + ht * 1.0;
        let track = Rect::from_min_max(Pos2::new(r.left(), y - half_h), Pos2::new(r.right(), y + half_h));
        p.rect_filled(track, CornerRadius::same(3), hover());
        let x = r.left() + r.width() * frac.clamp(0.0, 1.0) as f32;
        let fill = Rect::from_min_max(track.min, Pos2::new(x, track.max.y));
        let fill_col = mix(TEXT, accent(), ht);
        p.rect_filled(fill, CornerRadius::same(3), fill_col);
        if ht > 0.02 {
            p.circle_filled(Pos2::new(x, y), 9.0 * ht, with_alpha(Color32::WHITE, (ht * 40.0) as u8));
            p.circle_filled(Pos2::new(x, y), 6.0 * ht, Color32::WHITE);
        }
    }

    fn chip(&self, ui: &mut Ui, label: &str, active: bool) -> egui::Response {
        let font = FontId::proportional(13.0);
        let w = ui.ctx().fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), TEXT).size().x) + 26.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
        let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
        let pr = ui.ctx().animate_bool_with_time(resp.id.with("press"), resp.is_pointer_button_down_on(), 0.07);
        let r = r.expand(ht * 1.0 - pr * 1.5);
        let bg = if active { mix(accent(), accent_hi(), ht * 0.5) } else { mix(elev(), hover(), ht) };
        if active {
            paint_shadow(ui.painter(), r, 14, 4.0, with_alpha(Color32::BLACK, 70));
        }
        ui.painter().rect_filled(r, CornerRadius::same(14), bg);
        ui.painter().rect_stroke(
            r,
            CornerRadius::same(14),
            Stroke::new(1.0_f32, if active { with_alpha(Color32::WHITE, 45) } else { BORDER }),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, font, if active { on_accent() } else { TEXT });
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }

    /// A round icon button: hover halo, press squeeze, click ripple. `draw` paints the icon.
    fn icon_button(&self, ui: &mut Ui, size: egui::Vec2, halo_r: f32, halo_col: Color32, draw: impl FnOnce(&egui::Painter, Pos2, &Fx)) -> egui::Response {
        let (r, resp) = ui.allocate_exact_size(size, Sense::click());
        let f = fx(ui, &resp);
        halo(ui, &resp, &f, r.center(), halo_r, halo_col);
        draw(ui.painter(), r.center(), &f);
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }

    /// ✕ that turns a quarter as you hover it. True when clicked.
    fn close_button(&self, ui: &mut Ui, box_px: f32, s: f32, halo_col: Color32, base: Color32, hot: Color32) -> bool {
        self.icon_button(ui, vec2(box_px, box_px), box_px / 2.0, halo_col, |p, c, f| {
            icon_close_rot(p, c, s * f.sc, mix(base, hot, f.h), f.h * std::f32::consts::FRAC_PI_2);
        })
        .clicked()
    }

    fn heart_button(&self, ui: &mut Ui, item: &Item) {
        let liked = self.lib.is_liked(&item.id);
        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
        let f = fx(ui, &resp);
        halo(ui, &resp, &f, r.center(), 14.0, with_alpha(hover(), 150));
        heart_anim(ui, resp.id, r.center(), 6.5, liked, accent(), if resp.hovered() { TEXT } else { MUTED });
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.push(Act::ToggleLike(item.clone()));
        }
    }

    // ───────────────────────────── small helpers ─────────────────────────────

    pub fn elide(&self, ui: &Ui, text: &str, font: FontId, max_w: f32) -> String {
        let width = |s: &str| ui.ctx().fonts(|f| f.layout_no_wrap(s.to_string(), font.clone(), TEXT).size().x);
        if max_w <= 8.0 || width(text) <= max_w {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let (mut lo, mut hi) = (0usize, chars.len());
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let s: String = chars[..mid].iter().collect::<String>() + "…";
            if width(&s) <= max_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        chars[..lo].iter().collect::<String>().trim_end().to_string() + "…"
    }

    fn paint_art_at(&self, ui: &Ui, rect: Rect, url: Option<&str>, radius: u8) -> Option<Color32> {
        if !ui.is_rect_visible(rect) {
            return None;
        }
        // small thumbnails for small slots
        let wanted = if rect.width() <= 80.0 { 160 } else { 544 };
        match url.map(|u| ytm::parse::resize_thumb(u, wanted)).and_then(|u| self.imgs.get(&u)) {
            Some((tex, avg)) => {
                paint_art(ui.painter(), rect, &tex, radius);
                Some(avg)
            }
            None => {
                placeholder(ui.painter(), rect, radius);
                None
            }
        }
    }

    fn pill(&self, ui: &mut Ui, label: &str, primary: bool) -> egui::Response {
        let font = FontId::proportional(14.5);
        let w = ui.ctx().fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), TEXT).size().x) + 42.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
        let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
        let pr = ui.ctx().animate_bool_with_time(resp.id.with("press"), resp.is_pointer_button_down_on(), 0.07);
        let r = r.expand(ht * 1.2 - pr * 2.0);
        let bg = if primary { mix(accent(), accent_hi(), ht) } else { mix(elev(), hover(), ht) };
        if primary {
            paint_shadow(ui.painter(), r, 9, 6.0 + ht * 2.0, with_alpha(Color32::BLACK, (70.0 + ht * 30.0) as u8));
        }
        ui.painter().rect_filled(r, CornerRadius::same(9), bg);
        ui.painter().rect_stroke(
            r,
            CornerRadius::same(9),
            Stroke::new(1.0_f32, if primary { with_alpha(Color32::WHITE, 45) } else { BORDER }),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, font, if primary { on_accent() } else { Color32::WHITE });
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }

    fn page_title(&self, ui: &mut Ui, text: &str) {
        ui.add_space(4.0);
        ui.label(RichText::new(text).font(bold(30.0)));
        ui.add_space(10.0);
    }

    fn loading_note(&self, ui: &mut Ui, what: &str) {
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(accent()));
            ui.label(RichText::new(what).color(MUTED));
        });
    }

    fn failed_note(&self, ui: &mut Ui, err: &str) -> bool {
        ui.add_space(16.0);
        ui.label(RichText::new("Something went wrong").size(18.0).strong());
        ui.add(egui::Label::new(RichText::new(err).color(MUTED)).wrap());
        ui.add_space(6.0);
        self.pill(ui, "Try again", false).clicked()
    }

    fn scroll<R>(&self, ui: &mut Ui, id: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new().inner_margin(Margin::symmetric(24, 0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let r = f(ui);
                    ui.add_space(24.0);
                    r
                })
                .inner
            })
            .inner
    }

    // ───────────────────────────── cards & shelves ─────────────────────────────

    fn open_item(&self, item: &Item) {
        match item.kind {
            Kind::Song => self.push(Act::PlaySong(item.clone())),
            _ => self.push(Act::Open(Route::Collection(item.id.clone()), Some(item.clone()))),
        }
    }

    fn card(&self, ui: &mut Ui, item: &Item, w: f32) {
        let round = item.kind == Kind::Artist;
        let text_h = 42.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, w + text_h), Sense::click());
        let hovered = resp.hovered();
        let ht = ui.ctx().animate_bool_responsive(resp.id, hovered);

        if ht > 0.01 {
            let bg_rect = rect.expand(6.0);
            ui.painter().rect_filled(bg_rect, CornerRadius::same(14), with_alpha(elev(), (ht * 200.0) as u8));
            ui.painter().rect_stroke(
                bg_rect,
                CornerRadius::same(14),
                Stroke::new(1.0_f32, with_alpha(Color32::WHITE, (ht * 24.0) as u8)),
                egui::StrokeKind::Inside,
            );
        }

        // hover: the cover lifts and grows a little
        let art_rect = Rect::from_min_size(rect.min, vec2(w, w)).translate(vec2(0.0, -3.0 * ht)).expand(2.5 * ht);
        let art_radius = if round { (w / 2.0).min(120.0) as u8 } else { 10 };
        paint_shadow(ui.painter(), art_rect, art_radius, 4.0 + ht * 4.0, Color32::from_black_alpha((80.0 + ht * 55.0) as u8));
        let avg = self.paint_art_at(ui, art_rect, item.thumb.as_deref(), art_radius);
        if round && ht > 0.01 {
            ui.painter().circle_stroke(
                art_rect.center(),
                art_rect.width() / 2.0,
                Stroke::new(2.0_f32, with_alpha(avg.unwrap_or(accent()), (ht * 180.0) as u8)),
            );
        } else if ht > 0.01 && !round {
            ui.painter().rect_filled(art_rect, CornerRadius::same(10), Color32::from_black_alpha((ht * 65.0) as u8));
        }

        // play overlay for things that play
        let mut play_hit = false;
        if item.kind != Kind::Artist && ht > 0.02 {
            let slide = (1.0 - ht) * 8.0;
            let c = art_rect.right_bottom() - vec2(26.0, 26.0 - slide);
            let hit = Rect::from_center_size(c, vec2(38.0, 38.0));
            let over = ui.input(|i| i.pointer.hover_pos()).map(|p| hit.contains(p)).unwrap_or(false);
            let btn_col = if over { accent_hi() } else { accent() };
            // the button pops in with the hover, and swells again when the pointer is right on it
            let over_t = ui.ctx().animate_bool_with_time(resp.id.with("play-over"), over, 0.12);
            let k = (0.55 + 0.45 * ht) * (1.0 + 0.12 * over_t);
            ui.painter().circle_filled(c, 20.0 * k, with_alpha(Color32::BLACK, (ht * 90.0) as u8));
            ui.painter().circle_filled(c, 17.5 * k, with_alpha(btn_col, (ht * 255.0) as u8));
            icon_play(ui.painter(), c, 7.0 * k, with_alpha(on_accent(), (ht * 255.0) as u8));
            if over && resp.clicked() {
                play_hit = true;
            }
        }
        let tx = rect.left();
        let title = self.elide(ui, &item.title, FontId::proportional(14.0), w);
        let sub = self.elide(ui, &item.subtitle, FontId::proportional(12.5), w);
        let ty = rect.top() + w + 8.0;
        let align = if round { Align2::CENTER_TOP } else { Align2::LEFT_TOP };
        let x = if round { rect.center().x } else { tx };
        ui.painter().text(Pos2::new(x, ty), align, title, FontId::proportional(14.0), mix(TEXT, Color32::WHITE, ht));
        ui.painter().text(Pos2::new(x, ty + 18.0), align, sub, FontId::proportional(12.5), MUTED);

        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            if play_hit {
                match item.kind {
                    Kind::Song => self.push(Act::PlaySong(item.clone())),
                    _ => self.push(Act::PlayCollection { id: item.id.clone(), shuffle: false }),
                }
            } else {
                self.open_item(item);
            }
        }
        self.item_menu(&resp, item);
    }

    fn item_menu(&self, resp: &egui::Response, item: &Item) {
        resp.context_menu(|ui| match item.kind {
            Kind::Song => {
                if ui.button("Play").clicked() {
                    self.push(Act::PlaySong(item.clone()));
                    ui.close_menu();
                }
                if ui.button("Play next").clicked() {
                    self.push(Act::PlayNext(item.clone()));
                    ui.close_menu();
                }
                if ui.button("Add to queue").clicked() {
                    self.push(Act::AddQueue(item.clone()));
                    ui.close_menu();
                }
                let liked = self.lib.is_liked(&item.id);
                if ui.button(if liked { "Remove from Liked Songs" } else { "Add to Liked Songs" }).clicked() {
                    self.push(Act::ToggleLike(item.clone()));
                    ui.close_menu();
                }
                ui.menu_button("Add to playlist", |ui| {
                    if ui.button("New playlist…").clicked() {
                        self.push(Act::NewPlaylist(Some(item.clone())));
                        ui.close_menu();
                    }
                    for pl in &self.lib.playlists {
                        if ui.button(&pl.name).clicked() {
                            self.push(Act::AddToPlaylist(pl.id.clone(), item.clone()));
                            ui.close_menu();
                        }
                    }
                });
                if let Route::UserPlaylist(pid) = &self.route {
                    if let Some(i) = self.lib.playlist(pid).and_then(|p| p.tracks.iter().position(|t| t.id == item.id)) {
                        if ui.button("Remove from this playlist").clicked() {
                            self.push(Act::RemoveFromPlaylist(pid.clone(), i));
                            ui.close_menu();
                        }
                    }
                }
                ui.separator();
                if let Some(a) = item.artists.first().and_then(|a| a.id.clone().map(|id| (a.name.clone(), id))) {
                    if ui.button(format!("Go to {}", a.0)).clicked() {
                        self.push(Act::Open(Route::Collection(a.1), None));
                        ui.close_menu();
                    }
                }
                if let Some(id) = &item.album_id {
                    if ui.button("Go to album").clicked() {
                        self.push(Act::Open(Route::Collection(id.clone()), None));
                        ui.close_menu();
                    }
                }
            }
            _ => {
                if ui.button("Open").clicked() {
                    self.open_item(item);
                    ui.close_menu();
                }
                if item.kind != Kind::Artist && ui.button("Play").clicked() {
                    self.push(Act::PlayCollection { id: item.id.clone(), shuffle: false });
                    ui.close_menu();
                }
                let saved = self.lib.is_saved(&item.id);
                if ui.button(if saved { "Remove from Library" } else { "Save to Library" }).clicked() {
                    self.push(Act::ToggleSaved(item.clone()));
                    ui.close_menu();
                }
            }
        });
    }

    fn shelf(&self, ui: &mut Ui, shelf: &Shelf, key: &str) {
        if shelf.items.is_empty() {
            return;
        }
        let all_songs = shelf.items.iter().all(|i| i.is_song());
        ui.add_space(14.0);
        let scroll_id = format!("shelf-{key}");
        ui.horizontal(|ui| {
            ui.label(RichText::new(&shelf.title).font(bold(21.0)));
            if !all_songs {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    for right in [true, false] {
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                        let f = fx(ui, &resp);
                        ui.painter().rect_filled(r.expand(f.h - 1.5 * f.p), CornerRadius::same(14), mix(elev(), hover(), f.h));
                        ripple(ui, &resp, r.center(), 14.0);
                        icon_back(ui.painter(), r.center() + vec2(if right { 2.0 } else { -2.0 } * f.h, 0.0), 5.0 * f.sc, TEXT, right);
                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            self.shelf_scroll.borrow_mut().insert(scroll_id.clone(), if right { 640.0 } else { -640.0 });
                        }
                    }
                });
            }
        });
        if !shelf.subtitle.is_empty() {
            ui.label(RichText::new(&shelf.subtitle).size(12.0).color(MUTED));
        }
        ui.add_space(6.0);
        if all_songs {
            let expanded = self.expanded.borrow().contains(&scroll_id);
            let n = if expanded { shelf.items.len() } else { shelf.items.len().min(5) };
            self.track_list(ui, &shelf.items[..n], Play::List(&shelf.items), false, &scroll_id);
            if shelf.items.len() > 5 {
                let label = if expanded { "Show less" } else { "Show all" };
                if self.pill(ui, label, false).clicked() {
                    let mut ex = self.expanded.borrow_mut();
                    if !ex.remove(&scroll_id) {
                        ex.insert(scroll_id.clone());
                    }
                }
            }
        } else {
            let delta = self.shelf_scroll.borrow_mut().remove(&scroll_id);
            egui::ScrollArea::horizontal()
                .id_salt(&scroll_id)
                .auto_shrink([false, true])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    if let Some(d) = delta {
                        ui.scroll_with_delta(vec2(-d, 0.0));
                    }
                    ui.horizontal_top(|ui| {
                        ui.add_space(4.0);
                        ui.spacing_mut().item_spacing.x = 18.0;
                        for it in &shelf.items {
                            self.card(ui, it, 164.0);
                        }
                        ui.add_space(4.0);
                    });
                });
        }
    }

    fn shelves_view(&self, ui: &mut Ui, shelves: &[Shelf], prefix: &str) {
        let mut seen = std::collections::HashSet::new();
        for (i, s) in shelves.iter().enumerate() {
            if !seen.insert((s.title.clone(), s.items.first().map(|x| x.id.clone()))) {
                continue;
            }
            self.shelf(ui, s, &format!("{prefix}-{i}"));
        }
    }

    // ───────────────────────────── track lists ─────────────────────────────

    fn track_list(&self, ui: &mut Ui, items: &[Item], play: Play, numbered: bool, key: &str) {
        let now_id = self.now.as_ref().map(|n| n.id.as_str());
        let playing = self.play_state() == PlayState::Playing;
        let row_h = if numbered { 48.0 } else { 56.0 };
        let wide = ui.available_width() > 760.0;
        for (i, item) in items.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            // rows fade in one after another when a page opens
            let enter = {
                let age = ui.input(|i| i.time) - self.page_anim.get().1;
                ease_out(((age - i.min(14) as f64 * 0.035) / 0.28) as f32)
            };
            let row_op = ui.opacity();
            if enter < 1.0 {
                ui.set_opacity(row_op * enter);
                ui.ctx().request_repaint();
            }
            let is_cur = now_id == Some(item.id.as_str());
            let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
            let p = ui.painter();
            if is_cur {
                let bg = mix(elev(), hover(), ht * 0.5);
                p.rect_filled(rect, CornerRadius::same(9), bg);
                                let pill = Rect::from_center_size(Pos2::new(rect.left() + 2.5, rect.center().y), vec2(3.0, 20.0));
                p.rect_filled(pill, CornerRadius::same(2), accent());
            } else if ht > 0.01 {
                p.rect_filled(rect, CornerRadius::same(9), with_alpha(elev(), (ht * 230.0) as u8));
            } else if i % 2 == 0 && numbered {
                p.rect_filled(rect, CornerRadius::same(9), Color32::from_rgb(19, 19, 23));
            }
            let mut x = rect.left() + 8.0;
            if numbered {
                let c = Pos2::new(x + 14.0, rect.center().y);
                if is_cur && playing {
                    // animated-ish equaliser
                    let t = ui.input(|i| i.time) as f32;
                    for (k, ph) in [0.0f32, 1.7, 3.1].iter().enumerate() {
                        let h = 4.0 + 8.0 * ((t * 6.0 + ph).sin() * 0.5 + 0.5);
                        let bx = c.x - 6.0 + k as f32 * 5.0;
                        p.rect_filled(Rect::from_min_max(Pos2::new(bx, c.y + 6.0 - h), Pos2::new(bx + 3.0, c.y + 6.0)), CornerRadius::same(1), accent());
                    }
                } else if resp.hovered() {
                    icon_play(p, c, 6.0, TEXT);
                } else {
                    p.text(c, Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(14.0), if is_cur { accent() } else { MUTED });
                }
                x += 40.0;
            } else {
                let art = Rect::from_min_size(Pos2::new(x, rect.center().y - 20.0), vec2(40.0, 40.0));
                self.paint_art_at(ui, art, item.thumb.as_deref(), 6);
                if is_cur && playing {
                    ui.painter().rect_filled(art, CornerRadius::same(6), Color32::from_black_alpha(130));
                    icon_pause(ui.painter(), art.center(), 6.0, Color32::WHITE);
                } else if resp.hovered() {
                    ui.painter().rect_filled(art, CornerRadius::same(6), Color32::from_black_alpha(130));
                    icon_play(ui.painter(), art.center(), 7.0, Color32::WHITE);
                }
                x += 54.0;
            }

            let right_pad = 8.0;
            let dur_w = 54.0;
            let heart_w = 34.0;
            let album_w = if wide { (rect.width() * 0.26).min(300.0) } else { 0.0 };
            let text_right = rect.right() - right_pad - dur_w - heart_w - album_w - 8.0;
            let text_w = (text_right - x).max(60.0);
            let title_col = if is_cur { accent() } else { TEXT };
            let title = self.elide(ui, &item.title, FontId::proportional(15.0), text_w - if item.explicit { 22.0 } else { 0.0 });
            let ty = if numbered && item.subtitle.is_empty() { rect.center().y } else { rect.center().y - 9.0 };
            let tr = ui.painter().text(Pos2::new(x, ty), Align2::LEFT_CENTER, title, FontId::proportional(15.0), title_col);
            if item.explicit {
                let br = Rect::from_center_size(Pos2::new(tr.right() + 12.0, ty), vec2(14.0, 14.0));
                ui.painter().rect_filled(br, CornerRadius::same(3), hover());
                ui.painter().text(br.center(), Align2::CENTER_CENTER, "E", FontId::proportional(10.0), MUTED);
            }
            if !(numbered && item.subtitle.is_empty()) {
                // the album has its own column when there's room; don't say it twice
                let sub_src = if numbered || (album_w > 0.0 && item.album.is_some() && !item.artists.is_empty()) {
                    item.artist_line()
                } else {
                    item.subtitle.clone()
                };
                let sub = self.elide(ui, &sub_src, FontId::proportional(13.0), text_w);
                ui.painter().text(Pos2::new(x, rect.center().y + 10.0), Align2::LEFT_CENTER, sub, FontId::proportional(13.0), MUTED);
            }
            if album_w > 0.0 {
                if let Some(al) = &item.album {
                    let ax = text_right + 8.0;
                    let a = self.elide(ui, al, FontId::proportional(13.5), album_w - 12.0);
                    ui.painter().text(Pos2::new(ax, rect.center().y), Align2::LEFT_CENTER, a, FontId::proportional(13.5), MUTED);
                }
            }
            if let Some(d) = item.duration {
                ui.painter().text(
                    Pos2::new(rect.right() - right_pad, rect.center().y),
                    Align2::RIGHT_CENTER,
                    fmt_time(d as f64),
                    FontId::proportional(13.5),
                    MUTED,
                );
            }
            // heart
            let heart_rect = Rect::from_center_size(Pos2::new(rect.right() - right_pad - dur_w - 8.0, rect.center().y), vec2(28.0, 28.0));
            let liked = self.lib.is_liked(&item.id);
            let hresp = ui.interact(heart_rect, ui.id().with(("heart", key, i)), Sense::click());
            if liked || resp.hovered() || ui.ctx().is_being_dragged(hresp.id) || ui.ctx().animate_bool_with_time(hresp.id.with("seen"), liked, 0.3) > 0.01 {
                let f = fx(ui, &hresp);
                halo(ui, &hresp, &f, heart_rect.center(), 14.0, with_alpha(hover(), 150));
                heart_anim(ui, hresp.id, heart_rect.center(), 6.0, liked, accent(), if hresp.hovered() { TEXT } else { MUTED });
            }
            if hresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.push(Act::ToggleLike(item.clone()));
            } else if resp.clicked() {
                match play {
                    Play::List(list) => {
                        let idx = list.iter().position(|x| x.id == item.id).unwrap_or(i);
                        self.push(Act::PlayList(list.to_vec(), idx));
                    }
                    Play::Radio => self.push(Act::PlaySong(item.clone())),
                }
            }
            self.item_menu(&resp, item);
            ui.set_opacity(row_op);
        }
    }

    // ───────────────────────────── pages ─────────────────────────────

    fn page_home(&self, ui: &mut Ui) {
        self.ensure_home();
        let ambient = self.now_accent().unwrap_or(Color32::from_rgb(60, 60, 60));
        self.scroll(ui, "home", |ui| {
            let slot = ui.painter().add(egui::Shape::Noop);
            let top_y = ui.cursor().top();
            ui.horizontal(|ui| {
                self.page_title(ui, greeting());
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if self.chip(ui, "Refresh", false).clicked() {
                        self.push(Act::RefreshHome);
                    }
                });
            });
            let hdr_rect = Rect::from_min_max(
                Pos2::new(ui.max_rect().left() - 24.0, top_y - 60.0),
                Pos2::new(ui.max_rect().right() + 24.0, top_y + 150.0),
            );
            let _ = (slot, hdr_rect, ambient); // flat like Apple Music: a tinted header made the top bar look like a different colour
            // Mood pills: pick one and the whole feed is swapped for YouTube's take on that mood.
            let chips: Vec<String> = ["Relax", "Energize", "Workout", "Focus", "Commute"]
                .into_iter()
                .filter(|m| self.home_chips.borrow().iter().any(|c| c.label == *m))
                .map(String::from)
                .collect();
            let mood = self.mood.borrow().clone().filter(|m| chips.contains(m));
            if !chips.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    if self.chip(ui, "All", mood.is_none()).clicked() {
                        self.push(Act::SetMood(None));
                    }
                    for m in &chips {
                        if self.chip(ui, m, mood.as_deref() == Some(m.as_str())).clicked() {
                            self.push(Act::SetMood(if mood.as_deref() == Some(m.as_str()) { None } else { Some(m.clone()) }));
                        }
                    }
                });
                ui.add_space(6.0);
            }
            if let Some(m) = mood {
                let feed = self.mood_feeds.borrow().get(&m).cloned();
                match feed {
                    Some(Load::Ready(shelves)) if !shelves.is_empty() => self.shelves_view(ui, &shelves, &format!("mood-{m}")),
                    Some(Load::Ready(_)) => {
                        ui.label(RichText::new(format!("Nothing for {m} right now.")).color(MUTED));
                    }
                    Some(Load::Failed(e)) => {
                        if self.failed_note(ui, &e) {
                            self.mood_feeds.borrow_mut().remove(&m);
                            self.push(Act::SetMood(Some(m.clone())));
                        }
                    }
                    _ => self.loading_note(ui, &format!("Loading {m}…")),
                }
                return;
            }
            if !self.lib.recent.is_empty() {
                let recent = Shelf { title: "Recently played".into(), subtitle: String::new(), items: self.lib.recent.iter().take(12).cloned().collect() };
                self.shelf_cards_for_songs(ui, &recent, "recent");
            }
            let parts = self.home.borrow().clone();
            let mut any_ready = false;
            let mut errors = Vec::new();
            let mut loading = 0;
            for (n, p) in parts.iter().enumerate().take(HOME_PARTS) {
                match p {
                    Some(Load::Ready(s)) => {
                        any_ready = true;
                        self.shelves_view(ui, s, &format!("home{n}"));
                    }
                    Some(Load::Failed(e)) => errors.push(e.clone()),
                    _ => loading += 1,
                }
            }
            if loading > 0 {
                self.loading_note(ui, "Loading music…");
            }
            if !any_ready && loading == 0 {
                if let Some(e) = errors.first() {
                    if self.failed_note(ui, e) {
                        self.push(Act::RefreshHome);
                    }
                }
            }
        });
    }

    /// Songs shown as cards (used for "Recently played").
    fn shelf_cards_for_songs(&self, ui: &mut Ui, shelf: &Shelf, key: &str) {
        ui.add_space(8.0);
        ui.label(RichText::new(&shelf.title).font(bold(21.0)));
        ui.add_space(6.0);
        egui::ScrollArea::horizontal()
            .id_salt(format!("cards-{key}"))
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.add_space(4.0);
                    ui.spacing_mut().item_spacing.x = 18.0;
                    for it in &shelf.items {
                        self.card(ui, it, 150.0);
                    }
                    ui.add_space(4.0);
                });
            });
    }

    fn page_browse(&self, ui: &mut Ui) {
        self.ensure_categories();
        self.scroll(ui, "browse", |ui| {
            self.page_title(ui, "Browse");
            let state = self.cats.borrow().clone();
            match state {
                Some(Load::Ready(cats)) => {
                    // Group categories by section while preserving API order.
                    let mut sections: Vec<(String, Vec<&ytm::Category>)> = Vec::new();
                    for c in cats.iter() {
                        if let Some((_, list)) = sections.iter_mut().find(|(s, _)| s == &c.section) {
                            list.push(c);
                        } else {
                            sections.push((c.section.clone(), vec![c]));
                        }
                    }

                    let w = ui.available_width();
                    let gap = 16.0;
                    let cols = ((w + gap) / 250.0).floor().clamp(1.0, 4.0) as usize;
                    let tile_w = (w - gap * (cols as f32 - 1.0)) / cols as f32;
                    let tile_h = 124.0;

                    for (sec_idx, (sec_name, list)) in sections.iter().enumerate() {
                        if sec_idx > 0 {
                            ui.add_space(22.0);
                        }
                        ui.label(RichText::new(sec_name).font(bold(21.0)));
                        ui.add_space(10.0);

                        for row in list.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for c in row {
                                    let (r, resp) = ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::click());
                                    if !ui.is_rect_visible(r) {
                                        continue;
                                    }

                                    let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
                                    let col = c.color.map(|v| { let l = ((((v >> 16) & 255) * 30 + ((v >> 8) & 255) * 59 + (v & 255) * 11) / 100) as u8; Color32::from_rgb(l, l, l) }).unwrap_or(Color32::from_rgb(120, 120, 120));

                                    // Sync real category shelves & artwork in the background.
                                    let key = self.ensure_category_shelves(&c.browse_id, &c.params);
                                    let thumb_url = self
                                        .cat_shelves
                                        .borrow()
                                        .get(&key)
                                        .and_then(|st| match st {
                                            Load::Ready(shelves) => shelves
                                                .iter()
                                                .flat_map(|s| &s.items)
                                                .find_map(|it| it.thumb.as_deref())
                                                .map(|u| ytm::parse::resize_thumb(u, 544)),
                                            _ => None,
                                        });
                                    let tex = thumb_url.as_deref().and_then(|u| self.imgs.get(u)).map(|(t, _)| t);

                                    if ht > 0.01 {
                                        paint_shadow(ui.painter(), r, 12, 6.0 * ht, with_alpha(col, (ht * 85.0) as u8));
                                    } else {
                                        paint_shadow(ui.painter(), r, 12, 3.0, Color32::from_black_alpha(70));
                                    }

                                    let cp = ui.painter().with_clip_rect(r);
                                    let bg_left = mix(elev(), col, 0.34 + ht * 0.14);
                                    let bg_right = mix(sidebar(), col, 0.14 + ht * 0.08);
                                    hgradient(&cp, r, bg_left, bg_right);

                                    if let Some(tex) = tex {
                                        let duotone = mix(Color32::WHITE, col, 0.35);
                                        paint_art_cover(&cp, r, &tex, 12, duotone, ht * 0.06);
                                        // Color wash + bottom scrim for crisp title legibility
                                        hgradient(&cp, r, with_alpha(col, 115), with_alpha(col, 35));
                                        let scrim = Rect::from_min_max(Pos2::new(r.left(), r.top() + r.height() * 0.22), r.max);
                                        vgradient(&cp, scrim, Color32::TRANSPARENT, Color32::from_black_alpha(225));
                                    } else {
                                        cp.circle_filled(r.right_center() + vec2(-18.0, 12.0), 48.0, with_alpha(col, (28.0 + ht * 24.0) as u8));
                                    }

                                    // Left accent stripe
                                    cp.rect_filled(
                                        Rect::from_min_size(r.min, vec2(5.5, r.height())),
                                        CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 },
                                        col,
                                    );

                                    // Outer border
                                    ui.painter().rect_stroke(
                                        r,
                                        CornerRadius::same(12),
                                        Stroke::new(1.0_f32, mix(BORDER, with_alpha(col, 165), ht)),
                                        egui::StrokeKind::Inside,
                                    );

                                    // Bottom-left title with subtle shadow
                                    let t = self.elide(ui, &c.title, FontId::proportional(16.0), tile_w - 30.0);
                                    let tpos = r.left_bottom() + vec2(16.0, -13.0);
                                    ui.painter().text(tpos + vec2(0.0, 1.0), Align2::LEFT_BOTTOM, &t, FontId::proportional(16.0), Color32::from_black_alpha(160));
                                    ui.painter().text(tpos, Align2::LEFT_BOTTOM, t, FontId::proportional(16.0), Color32::WHITE);

                                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        self.push(Act::Open(
                                            Route::Category { id: c.browse_id.clone(), params: c.params.clone(), title: c.title.clone() },
                                            None,
                                        ));
                                    }
                                }
                            });
                            ui.add_space(gap - 8.0);
                        }
                    }
                }
                Some(Load::Failed(e)) => {
                    if self.failed_note(ui, &e) {
                        *self.cats.borrow_mut() = None;
                    }
                }
                _ => self.loading_note(ui, "Loading…"),
            }
        });
    }

    fn page_category(&self, ui: &mut Ui, id: &str, params: &Option<String>, title: &str) {
        let key = self.ensure_category_shelves(id, params);
        self.scroll(ui, &format!("cat-{key}"), |ui| {
            self.page_title(ui, title);
            let state = self.cat_shelves.borrow().get(&key).cloned();
            match state {
                Some(Load::Ready(s)) => {
                    if s.is_empty() {
                        ui.label(RichText::new("Nothing here.").color(MUTED));
                    }
                    self.shelves_view(ui, &s, &key)
                }
                Some(Load::Failed(e)) => {
                    if self.failed_note(ui, &e) {
                        self.cat_shelves.borrow_mut().remove(&key);
                    }
                }
                _ => self.loading_note(ui, "Loading…"),
            }
        });
    }

    fn page_search(&self, ui: &mut Ui, q: &str, filter: SearchFilter) {
        self.ensure_search(q, filter);
        self.scroll(ui, &format!("search-{q}-{filter:?}"), |ui| {
            self.page_title(ui, &format!("Results for “{q}”"));
            ui.horizontal(|ui| {
                for (label, f) in [
                    ("All", SearchFilter::All),
                    ("Songs", SearchFilter::Songs),
                    ("Albums", SearchFilter::Albums),
                    ("Artists", SearchFilter::Artists),
                    ("Playlists", SearchFilter::Playlists),
                ] {
                    if self.chip(ui, label, filter == f).clicked() && f != filter {
                        self.filter.set(f);
                        self.push(Act::Open(Route::Search(q.to_string(), f), None));
                    }
                }
            });
            ui.add_space(8.0);
            let state = self.search.borrow().get(&(q.to_string(), filter)).cloned();
            match state {
                Some(Load::Ready(shelves)) => {
                    if shelves.is_empty() {
                        ui.add_space(20.0);
                        ui.label(RichText::new("No results.").color(MUTED));
                    }
                    for (i, s) in shelves.iter().enumerate() {
                        if s.title == "Top result" {
                            self.top_result(ui, s);
                        } else if s.title == "Songs" || s.items.iter().all(|x| x.is_song()) {
                            ui.add_space(14.0);
                            ui.label(RichText::new(&s.title).font(bold(21.0)));
                            ui.add_space(4.0);
                            self.track_list(ui, &s.items, Play::Radio, false, &format!("s{i}"));
                        } else {
                            self.shelf(ui, s, &format!("search-{i}"));
                        }
                    }
                }
                Some(Load::Failed(e)) => {
                    if self.failed_note(ui, &e) {
                        self.search.borrow_mut().remove(&(q.to_string(), filter));
                    }
                }
                _ => self.loading_note(ui, "Searching…"),
            }
        });
    }

    fn top_result(&self, ui: &mut Ui, shelf: &Shelf) {
        let Some(top) = shelf.items.first() else { return };
        ui.add_space(10.0);
        ui.label(RichText::new("Top result").font(bold(21.0)));
        ui.add_space(6.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(560.0), 134.0), Sense::click());
        let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
        paint_shadow(ui.painter(), rect, 14, 5.0 + ht * 3.0, Color32::from_black_alpha(110));
        ui.painter().rect_filled(rect, CornerRadius::same(14), mix(elev(), hover(), ht * 0.75));
        ui.painter().rect_stroke(rect, CornerRadius::same(14), Stroke::new(1.0_f32, mix(BORDER, BORDER_STRONG, ht)), egui::StrokeKind::Inside);
        let art = Rect::from_min_size(rect.min + vec2(15.0, 15.0), vec2(104.0, 104.0));
        let r = if top.kind == Kind::Artist { 52 } else { 10 };
        paint_shadow(ui.painter(), art, r, 4.0, Color32::from_black_alpha(95));
        self.paint_art_at(ui, art, top.thumb.as_deref(), r);
        let x = art.right() + 18.0;
        let w = rect.right() - x - 64.0;
        let t = self.elide(ui, &top.title, FontId::proportional(24.0), w);
        ui.painter().text(Pos2::new(x, rect.top() + 42.0), Align2::LEFT_CENTER, t, FontId::proportional(24.0), TEXT);
        let s = self.elide(ui, &top.subtitle, FontId::proportional(13.5), w);
        ui.painter().text(Pos2::new(x, rect.top() + 72.0), Align2::LEFT_CENTER, s, FontId::proportional(13.5), MUTED);
        if top.kind != Kind::Artist && ht > 0.02 {
            let c = rect.right_bottom() - vec2(32.0, 32.0 - (1.0 - ht) * 6.0);
            let k = 0.55 + 0.45 * ht;
            ui.painter().circle_filled(c, 21.0 * k, with_alpha(Color32::BLACK, (ht * 90.0) as u8));
            ui.painter().circle_filled(c, 18.0 * k, with_alpha(accent(), (ht * 255.0) as u8));
            icon_play(ui.painter(), c, 7.5 * k, Color32::from_black_alpha((ht * 255.0) as u8));
        }
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.open_item(top);
        }
        let songs: Vec<Item> = shelf.items.iter().skip(1).filter(|i| i.is_song()).cloned().collect();
        if !songs.is_empty() {
            ui.add_space(10.0);
            self.track_list(ui, &songs, Play::Radio, false, "top");
        }
    }

    fn page_collection(&self, ui: &mut Ui, id: &str) {
        self.ensure_page(id);
        let hint = self.hints.borrow().get(id).cloned();
        let page_state = self.pages.borrow().get(id).cloned();
        self.scroll(ui, &format!("coll-{id}"), |ui| match page_state {
            Some(Load::Ready(page)) => self.collection_body(ui, &page, hint.as_ref()),
            Some(Load::Failed(e)) => {
                if let Some(h) = &hint {
                    self.page_title(ui, &h.title);
                }
                if self.failed_note(ui, &e) {
                    self.pages.borrow_mut().remove(id);
                }
            }
            _ => {
                if let Some(h) = &hint {
                    self.page_title(ui, &h.title);
                }
                self.loading_note(ui, "Loading…")
            }
        });
    }

    fn collection_body(&self, ui: &mut Ui, page: &Page, hint: Option<&Item>) {
        let kind = page.kind.unwrap_or(Kind::Playlist);
        let title = if page.title.is_empty() { hint.map(|h| h.title.clone()).unwrap_or_default() } else { page.title.clone() };
        let thumb = page.thumb.clone().or_else(|| hint.and_then(|h| h.thumb.clone()));
        let subtitle = if page.subtitle.is_empty() { hint.map(|h| h.subtitle.clone()).unwrap_or_default() } else { page.subtitle.clone() };
        let tracks = page.tracks();

        // header with a tint taken from the cover
        let shape_slot = ui.painter().add(egui::Shape::Noop);
        let top_y = ui.cursor().top();
        ui.add_space(14.0);
        let mut avg = None;
        ui.horizontal_top(|ui| {
            let size = 240.0;
            let radius = if kind == Kind::Artist { 120 } else { 8 };
            let (art_r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
            paint_shadow(ui.painter(), art_r, radius, 10.0, Color32::from_black_alpha(150));
            avg = self.paint_art_at(ui, art_r, thumb.as_deref(), radius);
            ui.add_space(18.0);
            ui.vertical(|ui| {
                ui.add_space(22.0);
                let kind_label = match kind {
                    Kind::Album => "ALBUM",
                    Kind::Artist => "ARTIST",
                    _ => "PLAYLIST",
                };
                ui.label(RichText::new(kind_label).size(11.5).color(MUTED).strong());
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(&title).font(bold(32.0))).wrap());
                if kind == Kind::Album {
                    ui.horizontal(|ui| {
                        for (n, a) in page.artists.iter().enumerate() {
                            if n > 0 {
                                ui.label(RichText::new("·").color(MUTED));
                            }
                            match &a.id {
                                Some(aid) => {
                                    if ui.add(egui::Label::new(RichText::new(&a.name).font(bold(19.0)).color(accent())).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        self.push(Act::Open(Route::Collection(aid.clone()), None));
                                    }
                                }
                                None => {
                                    ui.label(RichText::new(&a.name).size(16.0));
                                }
                            }
                        }
                    });
                }
                if !subtitle.is_empty() {
                    ui.label(RichText::new(&subtitle).size(13.5).color(MUTED));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let can_play = !tracks.is_empty();
                    if can_play && self.pill(ui, "Play", true).clicked() {
                        self.push(Act::PlayList(tracks.clone(), 0));
                    }
                    if can_play && self.pill(ui, "Shuffle", false).clicked() {
                        self.push(Act::PlayCollection { id: page.id.clone(), shuffle: true });
                    }
                    let item = hint.cloned().unwrap_or_else(|| Item {
                        kind,
                        id: page.id.clone(),
                        title: title.clone(),
                        subtitle: subtitle.clone(),
                        thumb: thumb.clone(),
                        ..Default::default()
                    });
                    let saved = self.lib.is_saved(&page.id);
                    if self.pill(ui, if saved { "Saved ✓" } else { "Save" }, false).clicked() {
                        self.push(Act::ToggleSaved(item));
                    }
                });
            });
        });
        let end_y = ui.cursor().top();
        let width = ui.available_width() + 48.0;
        let left = ui.max_rect().left() - 24.0;
        let rect = Rect::from_min_max(Pos2::new(left, top_y - 80.0), Pos2::new(left + width, end_y + 10.0));
        let _ = (shape_slot, rect, avg); // flat like Apple Music: no tinted header

        ui.add_space(18.0);
        if !page.description.is_empty() && kind != Kind::Album {
            let expanded = self.expanded.borrow().contains("desc");
            let text = if expanded || page.description.chars().count() < 260 {
                page.description.clone()
            } else {
                page.description.chars().take(260).collect::<String>() + "…"
            };
            ui.add(egui::Label::new(RichText::new(text).size(13.5).color(MUTED)).wrap());
            if page.description.chars().count() >= 260 && ui.link(if expanded { "less" } else { "more" }).clicked() {
                let mut ex = self.expanded.borrow_mut();
                if !ex.remove("desc") {
                    ex.insert("desc".into());
                }
            }
            ui.add_space(8.0);
        }

        match kind {
            Kind::Album | Kind::Playlist => {
                if !tracks.is_empty() {
                    self.track_list(ui, &tracks, Play::List(&tracks), kind == Kind::Album, &page.id);
                    let total: u32 = tracks.iter().filter_map(|t| t.duration).sum();
                    ui.add_space(6.0);
                    if let Some(tok) = &page.continuation {
                        // long playlist: keep pulling the next batch while this page is open
                        self.ensure_more(&page.id, tok);
                        ui.label(RichText::new(format!("{} songs so far · loading more…", tracks.len())).size(12.5).color(MUTED));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                    } else {
                        ui.label(RichText::new(format!("{} songs · {} min", tracks.len(), total / 60)).size(12.5).color(MUTED));
                    }
                } else {
                    ui.label(RichText::new("No tracks found on this page.").color(MUTED));
                }
                let rest: Vec<Shelf> = page.shelves.iter().filter(|s| !s.items.iter().all(|i| i.is_song())).cloned().collect();
                self.shelves_view(ui, &rest, &format!("c-{}", page.id));
            }
            _ => {
                self.shelves_view(ui, &page.shelves, &format!("c-{}", page.id));
            }
        }
    }

    fn page_library(&self, ui: &mut Ui) {
        self.scroll(ui, "library", |ui| {
            self.page_title(ui, "Library");
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Your playlists").font(bold(21.0)));
                if self.pill(ui, "New playlist", false).clicked() {
                    self.push(Act::NewPlaylist(None));
                }
            });
            ui.add_space(6.0);
            if self.lib.playlists.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new("Make a playlist, then right-click any song → Add to playlist.").color(MUTED));
            }
            {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
                let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
                if ht > 0.01 {
                    ui.painter().rect_filled(r, CornerRadius::same(8), with_alpha(elev(), (ht * 230.0) as u8));
                }
                let cover = egui::Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(40.0, 40.0));
                self.paint_tracks_cover(ui, cover, &self.lib.liked, 6, true);
                let n = self.lib.liked.len();
                ui.painter().text(r.min + vec2(58.0, 17.0), Align2::LEFT_CENTER, "Liked Songs", bold(15.0), TEXT);
                ui.painter().text(r.min + vec2(58.0, 35.0), Align2::LEFT_CENTER, format!("{n} {}", if n == 1 { "song" } else { "songs" }), FontId::proportional(12.5), MUTED);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Open(Route::Liked, None));
                }
            }
            for pl in &self.lib.playlists {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
                let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
                if ht > 0.01 {
                    ui.painter().rect_filled(r, CornerRadius::same(8), with_alpha(elev(), (ht * 230.0) as u8));
                }
                let cover = egui::Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(40.0, 40.0));
                self.paint_user_cover(ui, cover, pl, 6);
                ui.painter().text(r.min + vec2(58.0, 17.0), Align2::LEFT_CENTER, &pl.name, bold(15.0), TEXT);
                ui.painter().text(r.min + vec2(58.0, 35.0), Align2::LEFT_CENTER, format!("{} {}", pl.tracks.len(), if pl.tracks.len() == 1 { "song" } else { "songs" }), FontId::proportional(12.5), MUTED);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Open(Route::UserPlaylist(pl.id.clone()), None));
                }
            }
            if !self.lib.saved.is_empty() {
                ui.add_space(18.0);
                ui.label(RichText::new("Saved albums, playlists & artists").font(bold(21.0)));
                ui.add_space(8.0);
                let w = ui.available_width();
                let cols = ((w + 16.0) / 180.0).floor().max(1.0) as usize;
                let cw = (w - 16.0 * (cols as f32 - 1.0)) / cols as f32;
                for row in self.lib.saved.chunks(cols) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        for it in row {
                            self.card(ui, it, cw.min(200.0));
                        }
                    });
                    ui.add_space(6.0);
                }
            }
            if !self.lib.recent.is_empty() {
                ui.add_space(18.0);
                ui.label(RichText::new("Recently played").font(bold(21.0)));
                ui.add_space(6.0);
                let recent: Vec<Item> = self.lib.recent.iter().take(25).cloned().collect();
                self.track_list(ui, &recent, Play::List(&recent), false, "recent");
            }
        });
    }

    /// Cover for a local playlist: first art, or a 2x2 collage once there are four different covers.
    fn paint_user_cover(&self, ui: &Ui, rect: egui::Rect, pl: &crate::library::UserPlaylist, radius: u8) {
        self.paint_tracks_cover(ui, rect, &pl.tracks, radius, false);
    }

    fn paint_tracks_cover(&self, ui: &Ui, rect: egui::Rect, tracks: &[Item], radius: u8, heart: bool) {
        let mut urls: Vec<String> = vec![];
        for t in tracks {
            if let Some(u) = &t.thumb {
                if !urls.contains(u) {
                    urls.push(u.clone());
                }
            }
            if urls.len() == 4 {
                break;
            }
        }
        let art = |r: egui::Rect, u: &str, rad: u8| {
            if let Some((t, _)) = self.imgs.get(&ytm::parse::resize_thumb(u, 300)) {
                paint_art(ui.painter(), r, &t, rad);
            } else {
                ui.painter().rect_filled(r, CornerRadius::same(rad), elev());
            }
        };
        if urls.len() >= 4 {
            let h = rect.size() / 2.0;
            for (i, u) in urls.iter().enumerate() {
                let o = vec2((i % 2) as f32 * h.x, (i / 2) as f32 * h.y);
                art(egui::Rect::from_min_size(rect.min + o, h), u, radius / 2);
            }
        } else if let Some(u) = urls.first() {
            art(rect, u, radius);
        } else {
            ui.painter().rect_filled(rect, CornerRadius::same(radius), elev());
            if heart {
                icon_heart(ui.painter(), rect.center(), rect.height() * 0.2, Color32::WHITE, true);
            } else {
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, "♪", bold(rect.height() * 0.45), MUTED);
            }
        }
        if heart && !urls.is_empty() {
            // small heart badge so it reads as "Liked"
            let c = rect.right_bottom() - vec2(rect.height() * 0.11, rect.height() * 0.11);
            let rr = rect.height() * 0.055;
            ui.painter().circle_filled(c, rr * 1.7, Color32::from_black_alpha(170));
            icon_heart(ui.painter(), c, rr, Color32::WHITE, true);
        }
    }

    fn page_liked(&self, ui: &mut Ui) {
        self.scroll(ui, "liked", |ui| {
            ui.add_space(14.0);
            ui.horizontal_top(|ui| {
                let (cover, _) = ui.allocate_exact_size(vec2(200.0, 200.0), Sense::hover());
                self.paint_tracks_cover(ui, cover, &self.lib.liked, 8, true);
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.add_space(30.0);
                    ui.label(RichText::new("PLAYLIST").size(12.0).color(MUTED).strong());
                    ui.label(RichText::new("Liked Songs").font(bold(32.0)));
                    let n = self.lib.liked.len();
                    ui.label(RichText::new(format!("{n} {}  ·  stored on this PC", if n == 1 { "song" } else { "songs" })).color(MUTED));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if n > 0 {
                            if self.pill(ui, "Play", true).clicked() {
                                self.push(Act::PlayList(self.lib.liked.clone(), 0));
                            }
                            if self.pill(ui, "Shuffle", false).clicked() {
                                let mut v = self.lib.liked.clone();
                                shuffle_vec(&mut v);
                                self.push(Act::PlayList(v, 0));
                            }
                        }
                    });
                });
            });
            ui.add_space(16.0);
            if self.lib.liked.is_empty() {
                ui.label(RichText::new("Tap the ♥ on any song and it lands here.").color(MUTED));
            } else {
                self.track_list(ui, &self.lib.liked, Play::List(&self.lib.liked), true, "liked-page");
            }
        });
    }

    fn page_user_playlist(&self, ui: &mut Ui, id: &str) {
        let Some(pl) = self.lib.playlist(id) else {
            self.scroll(ui, "up-missing", |ui| {
                self.page_title(ui, "Playlist");
                ui.label(RichText::new("This playlist no longer exists.").color(MUTED));
            });
            return;
        };
        self.scroll(ui, &format!("up-{id}"), |ui| {
            ui.add_space(14.0);
            ui.horizontal_top(|ui| {
                let (cover, _) = ui.allocate_exact_size(vec2(200.0, 200.0), Sense::hover());
                self.paint_user_cover(ui, cover, pl, 8);
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.add_space(30.0);
                    ui.label(RichText::new("PLAYLIST").size(12.0).color(MUTED).strong());
                    let mut name = pl.name.clone();
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .font(bold(30.0))
                            .frame(false)
                            .desired_width(ui.available_width().min(520.0)),
                    );
                    if te.changed() {
                        self.push(Act::RenamePlaylist(id.to_string(), name));
                    }
                    ui.label(RichText::new(format!("{} {}  ·  stored on this PC", pl.tracks.len(), if pl.tracks.len() == 1 { "song" } else { "songs" })).color(MUTED));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if !pl.tracks.is_empty() {
                            if self.pill(ui, "Play", true).clicked() {
                                self.push(Act::PlayList(pl.tracks.clone(), 0));
                            }
                            if self.pill(ui, "Shuffle", false).clicked() {
                                let mut v = pl.tracks.clone();
                                shuffle_vec(&mut v);
                                self.push(Act::PlayList(v, 0));
                            }
                        }
                        if self.pill(ui, "Delete", false).clicked() {
                            self.push(Act::DeletePlaylist(id.to_string()));
                        }
                    });
                });
            });
            ui.add_space(16.0);
            if pl.tracks.is_empty() {
                ui.label(RichText::new("Empty. Right-click any song → Add to playlist.").color(MUTED));
            } else {
                self.track_list(ui, &pl.tracks, Play::List(&pl.tracks), true, &format!("upl-{id}"));
            }
        });
    }

    fn page_queue(&self, ui: &mut Ui) {
        self.scroll(ui, "queue", |ui| {
            ui.horizontal(|ui| {
                self.page_title(ui, "Queue");
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if self.cur.is_some() && self.queue.len() > 1 && self.chip(ui, "Clear up next", false).clicked() {
                        self.push(Act::ClearQueue);
                    }
                });
            });
            let Some(cur) = self.cur else {
                ui.label(RichText::new("Nothing queued yet. Play something and it will appear here.").color(MUTED));
                return;
            };
            ui.label(RichText::new("Now playing").size(18.0).strong());
            ui.add_space(4.0);
            self.track_list(ui, &self.queue[cur..cur + 1], Play::List(&self.queue), false, "q-now");
            ui.add_space(14.0);
            ui.label(RichText::new("Up next").size(18.0).strong());
            ui.add_space(4.0);
            if cur + 1 >= self.queue.len() {
                ui.label(RichText::new("Nothing after this — more songs will be added automatically.").color(MUTED));
            }
            const ROW: f32 = 52.0;
            let drag_id = egui::Id::new("queue-drag");
            let dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
            if self.queue.len() > cur + 2 {
                ui.label(RichText::new("Drag a row to reorder").size(12.0).color(MUTED));
                ui.add_space(2.0);
            }
            let top0 = ui.cursor().top();
            let last = self.queue.len().saturating_sub(1);
            let slot_at = |y: f32| -> usize { (cur + 1 + ((y - top0) / ROW).floor().max(0.0) as usize).min(last) };
            for i in cur + 1..self.queue.len() {
                let it = &self.queue[i];
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
                if resp.drag_started() {
                    ui.data_mut(|d| d.insert_temp(drag_id, i));
                }
                if dragging == Some(i) {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    ui.painter().rect_filled(rect, CornerRadius::same(8), with_alpha(elev(), 150));
                } else if resp.hovered() && dragging.is_none() {
                    ui.painter().rect_filled(rect, CornerRadius::same(8), elev());
                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                }
                if resp.drag_stopped() {
                    ui.data_mut(|d| d.remove::<usize>(drag_id));
                    if let Some(p) = resp.interact_pointer_pos() {
                        let to = slot_at(p.y);
                        if to != i {
                            self.push(Act::MoveQueue(i, to));
                        }
                    }
                }
                if dragging.is_some() && dragging != Some(i) {
                    // insertion line: below the target row when moving down, above it when moving up
                    if let (Some(from), Some(p)) = (dragging, ui.ctx().pointer_latest_pos()) {
                        let to = slot_at(p.y);
                        if to == i && to != from {
                            let y = if to > from { rect.bottom() } else { rect.top() };
                            ui.painter().line_segment([Pos2::new(rect.left() + 6.0, y), Pos2::new(rect.right() - 6.0, y)], Stroke::new(2.0_f32, accent()));
                        }
                    }
                }
                let art = Rect::from_min_size(Pos2::new(rect.left() + 8.0, rect.center().y - 20.0), vec2(40.0, 40.0));
                self.paint_art_at(ui, art, it.thumb.as_deref(), 6);
                let x = art.right() + 14.0;
                let w = rect.width() - 150.0;
                let t = self.elide(ui, &it.title, FontId::proportional(15.0), w);
                ui.painter().text(Pos2::new(x, rect.center().y - 9.0), Align2::LEFT_CENTER, t, FontId::proportional(15.0), TEXT);
                let s = self.elide(ui, &it.artist_line(), FontId::proportional(13.0), w);
                ui.painter().text(Pos2::new(x, rect.center().y + 10.0), Align2::LEFT_CENTER, s, FontId::proportional(13.0), MUTED);
                if let Some(d) = it.duration {
                    ui.painter().text(Pos2::new(rect.right() - 44.0, rect.center().y), Align2::RIGHT_CENTER, fmt_time(d as f64), FontId::proportional(13.5), MUTED);
                }
                let xr = Rect::from_center_size(Pos2::new(rect.right() - 20.0, rect.center().y), vec2(24.0, 24.0));
                let xresp = ui.interact(xr, ui.id().with(("rm", i)), Sense::click());
                let xf = fx(ui, &xresp);
                if resp.hovered() || xf.h > 0.01 {
                    halo(ui, &xresp, &xf, xr.center(), 12.0, with_alpha(hover(), 220));
                    icon_close_rot(ui.painter(), xr.center(), 4.5 * xf.sc, mix(MUTED, TEXT, xf.h), xf.h * std::f32::consts::FRAC_PI_2);
                }
                if xresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::RemoveFromQueue(i));
                } else if resp.clicked() {
                    self.push(Act::JumpQueue(i));
                }
                self.item_menu(&resp, it);
            }
            if dragging.is_some() {
                ui.ctx().request_repaint();
            }
        });
    }

    fn settings_card(&self, ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
        egui::Frame::new()
            .fill(sidebar())
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(title).size(18.0).strong());
                ui.add_space(6.0);
                body(ui);
            });
        ui.add_space(10.0);
    }

    fn keycap(&self, ui: &mut Ui, keys: &str, desc: &str) {
        ui.horizontal(|ui| {
            let font = FontId::monospace(12.0);
            let w = ui.ctx().fonts(|f| f.layout_no_wrap(keys.to_string(), font.clone(), TEXT).size().x) + 16.0;
            let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(6), elev());
            ui.painter().rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0_f32, BORDER_STRONG), egui::StrokeKind::Inside);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, keys, font, TEXT);
            ui.add_space(4.0);
            ui.label(RichText::new(desc).color(MUTED));
        });
    }

    fn page_settings(&self, ui: &mut Ui) {
        self.scroll(ui, "settings", |ui| {
            self.page_title(ui, "Settings");
            self.settings_card(ui, "Playback", |ui| {
                ui.label(RichText::new(format!(
                    "Audio: AAC from YouTube Music (≈128–130 kbps), decoded natively and sent to your default output device ({} Hz).",
                    self.player.device_rate()
                )).color(MUTED));
                ui.label(RichText::new("The next track is downloaded in the background while the current one plays.").color(MUTED));
            });

            self.settings_card(ui, "Appearance", |ui| {
                ui.label(RichText::new("Accent colour: highlights, the current track and primary buttons.").color(MUTED));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    const PRESETS: [(&str, [u8; 3]); 8] = [
                        ("Red", [250, 66, 81]),
                        ("Orange", [255, 149, 0]),
                        ("Yellow", [255, 214, 10]),
                        ("Green", [48, 209, 88]),
                        ("Teal", [64, 200, 224]),
                        ("Blue", [10, 132, 255]),
                        ("Purple", [191, 90, 242]),
                        ("Pink", [255, 100, 160]),
                    ];
                    if self.chip(ui, "Default", self.lib.accent.is_none()).clicked() {
                        self.push(Act::SetAccent(None));
                    }
                    for (name, rgb) in PRESETS {
                        let on = self.lib.accent == Some(rgb);
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                        let ht = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
                        let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        ui.painter().circle_filled(r.center(), 11.0 + ht * 1.5, col);
                        if on {
                            ui.painter().circle_stroke(r.center(), 13.5, Stroke::new(2.0_f32, TEXT));
                        }
                        if resp.on_hover_text(name).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            self.push(Act::SetAccent(Some(rgb)));
                        }
                    }
                    let mut custom = self.lib.accent.unwrap_or(DEFAULT_ACCENT);
                    if ui.color_edit_button_srgb(&mut custom).on_hover_text("Custom colour").changed() {
                        self.push(Act::SetAccent(Some(custom)));
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Pure black (OLED)");
                    let mut oled = self.lib.oled;
                    if ui.checkbox(&mut oled, "").changed() {
                        self.push(Act::SetOled(oled));
                    }
                });
                ui.label(RichText::new("True black backgrounds so OLED pixels switch off.").color(MUTED));
            });

            self.settings_card(ui, "System tray", |ui| {
                ui.label(RichText::new("Closing the window keeps the music playing from the tray icon (Play/Pause, Next, Previous, Quit). Click the icon to bring the window back.").color(MUTED));
                ui.add_space(4.0);
                let mut on = self.lib.close_to_tray;
                if ui.checkbox(&mut on, "Closing the window hides it to the tray").changed() {
                    self.push(Act::SetCloseToTray(on));
                }
            });

            self.settings_card(ui, "Discord", |ui| {
                ui.label(RichText::new("Show what you're listening to on your Discord profile: song, artist, album, cover and a progress bar.").color(MUTED));
                ui.add_space(4.0);
                let mut on = self.lib.discord_on;
                if ui.checkbox(&mut on, "Show Rich Presence").changed() {
                    self.push(Act::SetDiscord(on));
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Needs a Discord application ID: create a free application at discord.com/developers/applications (its name is what Discord shows after \"Listening to\"), then paste its Application ID here.").color(MUTED));
                let mut id = self.lib.discord_app_id.clone();
                if ui.add(egui::TextEdit::singleline(&mut id).hint_text("Application ID").desired_width(260.0)).changed() {
                    self.push(Act::SetDiscordId(id));
                }
                if self.lib.discord_on && self.lib.discord_app_id.trim().is_empty() {
                    ui.label(RichText::new("Enter an application ID to turn it on.").color(MUTED));
                }
            });

            self.settings_card(ui, "Sleep timer", |ui| {
                let left = self.sleep_at.map(|t| t.saturating_duration_since(std::time::Instant::now()).as_secs());
                let status = match (left, self.sleep_track_end) {
                    (Some(s), _) => format!("Playback pauses in {} min {:02} s.", s / 60, s % 60),
                    (None, true) => "Playback pauses when the current song ends.".to_string(),
                    _ => "Off. Pause playback automatically after a while.".to_string(),
                };
                ui.label(RichText::new(status).color(MUTED));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for m in [15u32, 30, 45, 60, 90] {
                        if self.chip(ui, &format!("{m} min"), false).clicked() {
                            self.push(Act::SleepIn(m));
                        }
                    }
                    if self.chip(ui, "End of song", self.sleep_track_end).clicked() {
                        self.push(Act::SleepEndOfTrack);
                    }
                    if (left.is_some() || self.sleep_track_end) && self.chip(ui, "Turn off", false).clicked() {
                        self.push(Act::SleepOff);
                    }
                });
            });

            self.settings_card(ui, "Crossfade", |ui| {
                ui.label(RichText::new("Blend the end of a song into the next one. Works when the next song has already downloaded (not in shuffle, not for songs played through the web player).").color(MUTED));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for s in [0u8, 2, 4, 6, 8, 12] {
                        let label = if s == 0 { "Off".to_string() } else { format!("{s} s") };
                        if self.chip(ui, &label, self.lib.crossfade == s).clicked() {
                            self.push(Act::SetCrossfade(s));
                        }
                    }
                });
            });

            self.settings_card(ui, "Equalizer", |ui| {
                let mut on = self.lib.eq_on;
                let mut gains = self.lib.eq;
                let mut changed = false;
                if ui.checkbox(&mut on, "Enable equalizer").changed() {
                    changed = true;
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (name, g) in EQ_PRESETS {
                        if self.chip(ui, name, on && gains == *g).clicked() {
                            gains = *g;
                            on = *name != "Flat";
                            changed = true;
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    for (b, f) in audio::EQ_FREQS.iter().enumerate() {
                        ui.vertical(|ui| {
                            ui.set_width(52.0);
                            if ui.add(egui::Slider::new(&mut gains[b], -12.0..=12.0).vertical().show_value(false)).changed() {
                                changed = true;
                                on = true;
                            }
                            let lbl = if *f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") };
                            ui.label(RichText::new(lbl).size(11.5).color(MUTED));
                            ui.label(RichText::new(format!("{:+.0}", gains[b])).size(11.5).color(if on { TEXT } else { MUTED }));
                        });
                    }
                });
                ui.label(RichText::new("Applies to songs played natively. Bands are reduced overall when boosted, to avoid clipping.").size(12.0).color(MUTED));
                if changed {
                    self.push(Act::SetEq { on, gains });
                }
            });

            self.settings_card(ui, "Account", |ui| match &self.auth {
                crate::AuthState::SignedIn(a) => {
                    ui.label(RichText::new(format!("Signed in as {}", a.name)).strong());
                    ui.label(RichText::new("Your session is stored encrypted (Windows DPAPI) on this PC and is sent only to youtube.com.").color(MUTED));
                    ui.add_space(6.0);
                    if self.pill(ui, "Sign out", false).clicked() {
                        self.push(Act::SignOut);
                    }
                }
                crate::AuthState::SigningIn => {
                    ui.label(RichText::new("Finish signing in in the sign-in window…").color(MUTED));
                }
                crate::AuthState::Verifying => {
                    ui.label(RichText::new("Checking your session…").color(MUTED));
                }
                other => {
                    if let crate::AuthState::Failed(e) = other {
                        ui.label(RichText::new(e.clone()).color(Color32::from_rgb(255, 130, 130)));
                        ui.add_space(4.0);
                    }
                    ui.label(RichText::new("Not signed in. Signing in links your own Google account (name shown here, and your account is used for YouTube Music pages). It does not currently unlock audio that YouTube blocks with its bot check. You type your password into Google's own page; Spot-Rust never sees it.").color(MUTED));
                    ui.add_space(6.0);
                    if self.pill(ui, "Sign in with Google", true).clicked() {
                        self.push(Act::SignIn);
                    }
                }
            });

            self.settings_card(ui, "Import from YouTube Music", |ui| {
                if matches!(self.auth, crate::AuthState::SignedIn(_)) {
                    ui.label(RichText::new("Copies your YouTube Music liked songs into Liked Songs, and your saved playlists and albums into Library. Nothing is removed, and nothing is sent back to YouTube.").color(MUTED));
                    ui.add_space(6.0);
                    if self.importing {
                        ui.label(RichText::new(match &self.import_note { Some(Ok(t)) => t.clone(), _ => "Importing…".into() }).color(MUTED));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                    } else {
                        if self.pill(ui, "Import my library", true).clicked() {
                            self.push(Act::ImportLibrary);
                        }
                        match &self.import_note {
                            Some(Ok(t)) => {
                                ui.add_space(4.0);
                                ui.label(RichText::new(t.clone()).color(MUTED));
                            }
                            Some(Err(e)) => {
                                ui.add_space(4.0);
                                ui.label(RichText::new(format!("Import failed: {e}")).color(Color32::from_rgb(255, 130, 130)));
                            }
                            None => {}
                        }
                    }
                } else {
                    ui.label(RichText::new("Sign in with Google (above) to import your liked songs, playlists and albums.").color(MUTED));
                }
            });

            self.settings_card(ui, "Web player", |ui| {
                ui.label(RichText::new("When YouTube refuses to give this app a track's audio (its bot check), the track plays through YouTube Music's own page in a hidden window, using your signed-in account. Free accounts may hear ads there.").color(MUTED));
                ui.add_space(6.0);
                let (label, want) = if self.web_show { ("Hide web player window", false) } else { ("Show web player window (troubleshooting)", true) };
                if self.pill(ui, label, false).clicked() {
                    self.push(Act::WebWindow(want));
                }
            });

            self.settings_card(ui, "Your data", |ui| {
                ui.label(RichText::new(format!("Likes, saved items, history and settings are stored on this PC in {}", crate::library::data_dir().display())).color(MUTED));
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{} liked · {} saved · {} in history", self.lib.liked.len(), self.lib.saved.len(), self.lib.recent.len())).color(MUTED));
                ui.add_space(6.0);
                if self.pill(ui, "Clear history", false).clicked() {
                    self.push(Act::ClearHistory);
                }
            });

            self.settings_card(ui, "Keyboard shortcuts", |ui| {
                self.keycap(ui, "Space", "Play / pause");
                self.keycap(ui, "← / →", "Seek 5 seconds");
                self.keycap(ui, "Ctrl + ← / →", "Previous / next track");
                self.keycap(ui, "↑ / ↓", "Volume up / down");
                self.keycap(ui, "Ctrl + K  or  /", "Focus search");
            });

            self.settings_card(ui, "About", |ui| {
                ui.label(RichText::new("Spot-Rust for Windows · a Rust port inspired by BitChord by kushagrasinghx (GPL-3.0). Not affiliated with YouTube or Google.").color(MUTED));
            });
        });
    }

    // ───────────────────────────── lyrics ─────────────────────────────

    fn lyrics_panel(&self, ctx: &egui::Context) {
        let now_col = self.now_accent();
        egui::SidePanel::right("lyrics")
            .exact_width(386.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(sidebar())
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .inner_margin(Margin::symmetric(20, 14)),
            )
            .show(ctx, |ui| {
                let outer = ui.clip_rect();
                if let Some(c) = now_col {
                    let top_r = Rect::from_min_size(outer.min, vec2(outer.width(), 160.0));
                    vgradient(ui.painter(), top_r, mix(sidebar(), c, 0.22), sidebar());
                }
                let Some(now) = &self.now else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Lyrics").size(18.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if self.close_button(ui, 26.0, 4.5, with_alpha(elev(), 255), MUTED, TEXT) {
                                self.push(Act::ToggleLyrics);
                            }
                        });
                    });
                    ui.add_space(12.0);
                    ui.label(RichText::new("Play something to see lyrics.").color(MUTED));
                    return;
                };
                ui.horizontal(|ui| {
                    let (art_r, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                    paint_shadow(ui.painter(), art_r, 8, 4.0, Color32::from_black_alpha(110));
                    self.paint_art_at(ui, art_r, now.thumb.as_deref(), 8);
                    ui.vertical(|ui| {
                        let t = self.elide(ui, &now.title, FontId::proportional(16.0), 235.0);
                        ui.label(RichText::new(t).size(16.0).strong());
                        let a = self.elide(ui, &now.artist_line(), FontId::proportional(13.0), 235.0);
                        ui.label(RichText::new(a).size(13.0).color(MUTED));
                    });
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if self.close_button(ui, 26.0, 4.5, with_alpha(elev(), 255), MUTED, TEXT) {
                            self.push(Act::ToggleLyrics);
                        }
                    });
                });
                ui.add_space(8.0);
                ui.separator();
                match &self.lyrics {
                    Some((id, Load::Ready(Some(l)))) if *id == now.id => self.lyric_lines(ui, l),
                    Some((id, Load::Ready(None))) if *id == now.id => {
                        ui.add_space(20.0);
                        ui.label(RichText::new("No lyrics found for this song.").color(MUTED));
                    }
                    Some((id, Load::Failed(e))) if *id == now.id => {
                        ui.add_space(20.0);
                        ui.label(RichText::new(format!("Couldn't load lyrics: {e}")).color(MUTED));
                    }
                    _ => self.loading_note(ui, "Finding lyrics…"),
                }
            });
    }

    fn lyric_lines(&self, ui: &mut Ui, l: &Lyrics) {
        let pos = self.p_pos();
        if l.synced.is_empty() {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&l.plain).size(17.0)).wrap());
                ui.add_space(10.0);
                ui.label(RichText::new(format!("Lyrics: {} (not time-synced)", l.source)).size(11.0).color(MUTED));
            });
            return;
        }
        let cur = l.line_at(pos);
        let key = (cur.map(|c| c as i64).unwrap_or(-1), self.load_gen);
        let changed = self.last_lyric.get() != key;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(ui.available_height() * 0.3);
            for (i, (t, text)) in l.synced.iter().enumerate() {
                let is_cur = Some(i) == cur;
                let (size, color) = if is_cur {
                    (25.0, Color32::WHITE)
                } else if cur.map(|c| i < c).unwrap_or(false) {
                    (21.0, Color32::from_rgb(108, 108, 118))
                } else {
                    (21.0, Color32::from_rgb(142, 142, 152))
                };
                let shown = if text.is_empty() { "♪" } else { text.as_str() };
                let resp = if is_cur {
                    egui::Frame::new()
                        .fill(with_alpha(Color32::WHITE, 18))
                        .stroke(Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 40)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(shown).size(size).color(color).strong()).wrap().sense(Sense::click()))
                        })
                        .inner
                } else {
                    ui.add(egui::Label::new(RichText::new(shown).size(size).color(color).strong()).wrap().sense(Sense::click()))
                };
                let rect = resp.rect;
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Seek(*t));
                }
                if is_cur && changed {
                    ui.scroll_to_rect(rect, Some(Align::Center));
                }
                ui.add_space(8.0);
            }
            ui.add_space(200.0);
        });
        self.last_lyric.set(key);
    }

    // ───────────────────────────── full-screen now playing ─────────────────────────────

    fn now_playing_view(&self, ctx: &egui::Context) {
        let Some(now) = self.now.clone() else { return };
        // Now Playing is the one screen that takes the cover's real colour.
        let base_col = self.now_vivid().unwrap_or(Color32::from_rgb(70, 70, 74));
        let tl = mix(Color32::from_rgb(14, 14, 16), base_col, 0.46);
        let tr = mix(Color32::from_rgb(12, 12, 14), base_col, 0.24);
        let br = mix(Color32::from_rgb(12, 12, 14), base_col, 0.34);
        let bl = mix(Color32::from_rgb(10, 10, 12), base_col, 0.18);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(bg()).inner_margin(Margin::same(0)))
            .show(ctx, |ui| {
                let open = ease_out(ctx.animate_bool_with_time(egui::Id::new("np-open"), true, 0.38));
                ui.set_opacity(open);
                let full = ui.max_rect();
                quad_gradient(ui.painter(), full, tl, tr, br, bl);

                // Top bar: close (left) & fullscreen (right)
                let top_h = 48.0;
                let top_rect = Rect::from_min_size(full.min, vec2(full.width(), top_h));
                ui.scope_builder(UiBuilder::new().max_rect(top_rect), |ui| {
                    egui::Frame::new().inner_margin(Margin::symmetric(20, 12)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if self.close_button(ui, 28.0, 5.0, Color32::from_white_alpha(26), Color32::from_white_alpha(200), Color32::WHITE) {
                                self.push(Act::ToggleNowPlaying);
                            }

                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                let is_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                                let fresp = self.icon_button(ui, vec2(28.0, 28.0), 14.0, Color32::from_white_alpha(26), |p, c, f| {
                                    icon_expand(p, c, 6.0 * f.sc, mix(Color32::from_white_alpha(200), Color32::WHITE, f.h), is_fs);
                                });
                                if fresp.clicked() {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!is_fs));
                                }
                            });
                        });
                    });
                });

                // Bottom bar: lyrics toggle (left), queue + volume (right)
                let bot_h = 52.0;
                let bot_rect = Rect::from_min_size(Pos2::new(full.left(), full.bottom() - bot_h), vec2(full.width(), bot_h));
                ui.scope_builder(UiBuilder::new().max_rect(bot_rect), |ui| {
                    egui::Frame::new().inner_margin(Margin::symmetric(22, 10)).show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            let lyr_on = self.show_lyrics.get();
                            let (lr, lresp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                            let lf = fx(ui, &lresp);
                            let (lt, lbump) = toggle_anim(ui.ctx(), lresp.id.with("on"), lyr_on, 0.2);
                            plate(ui, &lresp, &lf, lr, 8, Color32::from_white_alpha(20), Color32::from_white_alpha(38), lt);
                            icon_lyrics_bubble(ui.painter(), lr.center() - vec2(0.0, lf.h), 7.0 * lf.sc * (1.0 + 0.2 * lbump), mix(mix(Color32::from_white_alpha(180), Color32::WHITE, lf.h), Color32::WHITE, lt));
                            if lresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                self.push(Act::ToggleLyrics);
                            }

                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                let mut vol = self.player.volume().min(1.0);
                                let (vr, vresp) = ui.allocate_exact_size(vec2(86.0, 20.0), Sense::click_and_drag());
                                if let Some(p) = vresp.interact_pointer_pos() {
                                    vol = ((p.x - vr.left()) / vr.width()).clamp(0.0, 1.0);
                                    self.push(Act::Volume(vol));
                                }
                                self.slider_paint(ui, vr, vol as f64, vresp.hovered() || vresp.dragged(), vresp.id);
                                let (ir, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                                let vf = fx(ui, &vresp);
                                icon_volume(ui.painter(), ir.center(), 6.8 * (1.0 + 0.14 * vf.h), mix(Color32::from_white_alpha(185), Color32::WHITE, vf.h), vol);
                                ui.add_space(10.0);

                                let qresp = self.icon_button(ui, vec2(30.0, 30.0), 15.0, Color32::from_white_alpha(20), |p, c, f| {
                                    icon_queue(p, c - vec2(0.0, f.h), 6.5 * f.sc, mix(Color32::from_white_alpha(185), Color32::WHITE, f.h));
                                });
                                if qresp.clicked() {
                                    self.push(Act::ToggleNowPlaying);
                                    self.push(Act::Open(Route::Queue, None));
                                }
                            });
                        });
                    });
                });

                // Main content area
                let body = Rect::from_min_max(Pos2::new(full.left(), full.top() + top_h), Pos2::new(full.right(), full.bottom() - bot_h));
                let show_lyr = self.show_lyrics.get();
                if show_lyr && body.width() >= 760.0 {
                    let pad_x = (body.width() * 0.06).clamp(28.0, 80.0);
                    let left_w = ((body.width() - pad_x * 2.0) * 0.42).clamp(300.0, 440.0);
                    let art_size = (body.height() - 180.0).min(left_w).clamp(220.0, 380.0);

                    let left_rect = Rect::from_min_size(Pos2::new(body.left() + pad_x, body.top()), vec2(left_w, body.height()));
                    ui.scope_builder(UiBuilder::new().max_rect(left_rect), |ui| {
                        let block_h = art_size + 165.0;
                        let top_pad = ((body.height() - block_h) * 0.48).max(8.0);
                        ui.add_space(top_pad);
                        self.now_playing_player(ui, &now, art_size, art_size);
                    });

                    let right_left = body.left() + pad_x + left_w + 48.0;
                    let right_rect = Rect::from_min_max(Pos2::new(right_left, body.top()), Pos2::new(body.right() - pad_x, body.bottom()));
                    ui.scope_builder(UiBuilder::new().max_rect(right_rect), |ui| {
                        self.now_playing_lyrics(ui, &now);
                    });
                } else {
                    let art_size = (body.height() - 185.0).min(body.width() - 64.0).clamp(220.0, 400.0);
                    let col_w = art_size.max(320.0);
                    let center_rect = Rect::from_min_size(Pos2::new(body.center().x - col_w / 2.0, body.top()), vec2(col_w, body.height()));
                    ui.scope_builder(UiBuilder::new().max_rect(center_rect), |ui| {
                        let block_h = art_size + 165.0;
                        let top_pad = ((body.height() - block_h) * 0.46).max(8.0);
                        ui.add_space(top_pad);
                        self.now_playing_player(ui, &now, art_size, col_w);
                    });
                }
            });
    }

    fn now_playing_player(&self, ui: &mut Ui, now: &Item, art_size: f32, col_w: f32) {
        ui.vertical(|ui| {
            // Cover art centered in col_w
            ui.horizontal(|ui| {
                let side = ((col_w - art_size) / 2.0).max(0.0);
                if side > 0.0 {
                    ui.add_space(side);
                }
                let (slot, _) = ui.allocate_exact_size(vec2(art_size, art_size), Sense::hover());
                // The cover swells while playing and settles back when paused; a new track springs in.
                let play_t = ui.ctx().animate_bool_with_time(egui::Id::new("np-art-play"), self.play_state() == PlayState::Playing, 0.45);
                let tt = self.track_t(ui.ctx());
                let spring = 0.88 + 0.12 * tt + 0.03 * (tt * std::f32::consts::PI).sin();
                let beat = self.beat(ui.ctx());
                let art_r = Rect::from_center_size(slot.center(), slot.size() * (0.93 + 0.07 * ease_out(play_t)) * spring * (1.0 + 0.02 * beat.env));
                let mut art_ui = ui.new_child(UiBuilder::new().max_rect(slot));
                art_ui.set_opacity(0.1 + 0.9 * tt);
                // Light that pulses with the bass: a wide, faint wash behind everything, a tighter
                // aura hugging the cover, and a ring that ripples out on each strong hit.
                let (glow, strength) = aura_color(self.now_vivid().unwrap_or(Color32::from_rgb(120, 120, 130)));
                let live = (0.35 + 0.65 * play_t) * strength;
                let p = art_ui.painter();
                paint_aura(p, art_r.expand(30.0), glow, art_size * 1.25, live * (0.10 + 0.20 * beat.env));
                paint_aura(p, art_r, glow, art_size * (0.16 + 0.20 * beat.env), live * (0.50 + 0.50 * beat.env));
                let age = (ui.input(|i| i.time) - beat.last_hit) as f32 / 0.8;
                if (0.0..1.0).contains(&age) && play_t > 0.5 {
                    let d = art_size * 0.22 * ease_out(age);
                    p.rect_stroke(art_r.expand(d), CornerRadius::same(14 + d as u8), Stroke::new(2.0_f32 * (1.0 - age), with_alpha(glow, ((1.0 - age) * 110.0 * strength) as u8)), egui::StrokeKind::Outside);
                }
                paint_shadow(art_ui.painter(), art_r, 14, 14.0, Color32::from_black_alpha(120));
                self.paint_art_at(&art_ui, art_r, now.thumb.as_deref(), 14);
                if self.play_state() == PlayState::Playing || beat.env > 0.01 {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
                }
            });
            ui.add_space(18.0);

            // Title / Artist + Heart / More
            ui.allocate_ui_with_layout(vec2(col_w, 48.0), egui::Layout::left_to_right(Align::Center), |ui| {
                ui.set_opacity(0.1 + 0.9 * self.track_t(ui.ctx()));
                let btns_w = 76.0;
                let text_w = (col_w - btns_w - 8.0).max(120.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let t = self.elide(ui, &now.title, FontId::proportional(19.0), text_w);
                    ui.label(RichText::new(t).size(19.0).strong().color(Color32::WHITE));
                    let sub_raw = match &now.album {
                        Some(al) if !al.is_empty() => format!("{} — {}", now.artist_line(), al),
                        _ => now.artist_line(),
                    };
                    let s = self.elide(ui, &sub_raw, FontId::proportional(14.0), text_w);
                    ui.label(RichText::new(s).size(14.0).color(Color32::from_white_alpha(175)));
                });

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    // More menu (...)
                    let (mr, mresp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                    let mresp = mresp.on_hover_cursor(CursorIcon::PointingHand);
                    let mf = fx(ui, &mresp);
                    ui.painter().circle_filled(mr.center(), 16.0 * (1.0 + 0.07 * mf.h - 0.1 * mf.p), Color32::from_white_alpha((24.0 + 21.0 * mf.h) as u8));
                    ripple(ui, &mresp, mr.center(), 16.0);
                    icon_more_anim(ui.painter(), mr.center(), 7.0 * mf.sc, Color32::WHITE, ui.input(|i| i.time) as f32, mf.h);
                    if mf.h > 0.01 {
                        ui.ctx().request_repaint();
                    }
                    self.item_menu(&mresp, now);

                    ui.add_space(6.0);

                    // Heart / Like
                    let liked = self.lib.is_liked(&now.id);
                    let (hr, hresp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                    let hf = fx(ui, &hresp);
                    ui.painter().circle_filled(hr.center(), 16.0 * (1.0 + 0.07 * hf.h - 0.1 * hf.p), Color32::from_white_alpha((24.0 + 21.0 * hf.h) as u8));
                    ripple(ui, &hresp, hr.center(), 16.0);
                    heart_anim(ui, hresp.id, hr.center(), 6.2, liked, accent_hi(), Color32::WHITE);
                    if hresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.push(Act::ToggleLike(now.clone()));
                    }
                });
            });

            ui.add_space(10.0);

            // Seek bar
            let dur = self.p_dur().max(now.duration.unwrap_or(0) as f64);
            let pos = self.seek_drag.get().unwrap_or_else(|| self.p_pos()).min(dur.max(0.0));
            let (sr, sresp) = ui.allocate_exact_size(vec2(col_w, 18.0), Sense::click_and_drag());
            let hot = sresp.hovered() || sresp.dragged();
            if dur > 0.0 {
                if let Some(p) = sresp.interact_pointer_pos() {
                    let f = ((p.x - sr.left()) / sr.width()).clamp(0.0, 1.0) as f64;
                    if sresp.dragged() || sresp.drag_started() {
                        self.seek_drag.set(Some(f * dur));
                    }
                    if sresp.clicked() {
                        self.push(Act::Seek(f * dur));
                    }
                }
                if sresp.drag_stopped() {
                    if let Some(t) = self.seek_drag.take() {
                        self.push(Act::Seek(t));
                    }
                }
                if hot {
                    if let Some(hp) = sresp.hover_pos() {
                        let hf = ((hp.x - sr.left()) / sr.width()).clamp(0.0, 1.0) as f64;
                        let preview = fmt_time(hf * dur);
                        let tip_pos = Pos2::new(hp.x.clamp(sr.left() + 18.0, sr.right() - 18.0), sr.top() - 12.0);
                        let tip_r = Rect::from_center_size(tip_pos, vec2(42.0, 18.0));
                        ui.painter().rect_filled(tip_r, CornerRadius::same(5), Color32::from_black_alpha(180));
                        ui.painter().text(tip_r.center(), Align2::CENTER_CENTER, preview, FontId::proportional(10.5), Color32::WHITE);
                    }
                }
            }
            let frac = if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) } else { 0.0 };
            self.wave_paint(ui, sr, frac, hot, sresp.id, Color32::from_white_alpha(60));

            // Elapsed / -Remaining timestamps
            ui.allocate_ui_with_layout(vec2(col_w, 16.0), egui::Layout::left_to_right(Align::Center), |ui| {
                ui.label(RichText::new(fmt_time(pos)).size(11.5).color(Color32::from_white_alpha(165)));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let rem = (dur - pos).max(0.0);
                    ui.label(RichText::new(format!("-{}", fmt_time(rem))).size(11.5).color(Color32::from_white_alpha(165)));
                });
            });

            ui.add_space(12.0);

            // Transport controls
            let playing = self.play_state() == PlayState::Playing;
            ui.allocate_ui_with_layout(vec2(col_w, 44.0), egui::Layout::left_to_right(Align::Center), |ui| {
                let gap = 18.0;
                let total = 5.0 * 40.0 + 4.0 * gap;
                ui.add_space(((col_w - total) / 2.0).max(0.0));
                ui.spacing_mut().item_spacing.x = gap;

                // Shuffle
                let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                let f = fx(ui, &resp);
                halo(ui, &resp, &f, r.center(), 18.0, Color32::from_white_alpha(24));
                let ht = f.h;
                let (on_t, bump) = toggle_anim(ui.ctx(), resp.id.with("on"), self.lib.shuffle, 0.25);
                icon_shuffle(ui.painter(), r.center(), 8.5 * f.sc * (1.0 + 0.3 * bump), mix(mix(Color32::from_white_alpha(165), Color32::WHITE, ht), Color32::WHITE, on_t));
                if on_t > 0.02 {
                    ui.painter().circle_filled(r.center() + vec2(0.0, 15.0), 2.0 * on_t, Color32::WHITE);
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::ToggleShuffle);
                }

                // Prev
                let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                let f = fx(ui, &resp);
                halo(ui, &resp, &f, r.center(), 18.0, Color32::from_white_alpha(24));
                let ht = f.h;
                icon_prev(ui.painter(), r.center() + vec2(-3.5 * ht, 0.0), 10.5 * f.sc, Color32::WHITE);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Prev);
                }

                // Play / Pause
                let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                let pf = fx(ui, &resp);
                halo(ui, &resp, &pf, r.center(), 20.0, Color32::from_white_alpha(30));
                if self.loading {
                    egui::Spinner::new().color(Color32::WHITE).paint_at(ui, Rect::from_center_size(r.center(), vec2(22.0, 22.0)));
                } else {
                    let (pt, _) = toggle_anim(ui.ctx(), resp.id.with("pp"), playing, 0.22);
                    icon_play_pause(ui.painter(), r.center(), 11.0 * pf.sc, Color32::WHITE, pt);
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Toggle);
                }

                // Next
                let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                let f = fx(ui, &resp);
                halo(ui, &resp, &f, r.center(), 18.0, Color32::from_white_alpha(24));
                let ht = f.h;
                icon_next(ui.painter(), r.center() + vec2(3.5 * ht, 0.0), 10.5 * f.sc, Color32::WHITE);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Next);
                }

                // Repeat
                let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                let f = fx(ui, &resp);
                halo(ui, &resp, &f, r.center(), 18.0, Color32::from_white_alpha(24));
                let ht = f.h;
                let (on_t, bump) = toggle_anim(ui.ctx(), resp.id.with("on"), self.lib.repeat > 0, 0.25);
                icon_repeat(ui.painter(), r.center(), 8.5 * f.sc * (1.0 + 0.3 * bump), mix(mix(Color32::from_white_alpha(165), Color32::WHITE, ht), Color32::WHITE, on_t), self.lib.repeat == 2);
                if on_t > 0.02 {
                    ui.painter().circle_filled(r.center() + vec2(0.0, 15.0), 2.0 * on_t, Color32::WHITE);
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::CycleRepeat);
                }
            });
        });
    }

    fn now_playing_lyrics(&self, ui: &mut Ui, now: &Item) {
        match &self.lyrics {
            Some((id, Load::Ready(Some(l)))) if *id == now.id => {
                let pos = self.p_pos();
                if l.synced.is_empty() {
                    egui::ScrollArea::vertical().id_salt("np-lyr-plain").auto_shrink([false, false]).show(ui, |ui| {
                        ui.add_space(36.0);
                        ui.add(egui::Label::new(RichText::new(&l.plain).size(24.0).strong().color(Color32::from_white_alpha(230))).wrap());
                        ui.add_space(16.0);
                        ui.label(RichText::new(format!("Lyrics: {} (not time-synced)", l.source)).size(12.0).color(Color32::from_white_alpha(130)));
                        ui.add_space(80.0);
                    });
                    return;
                }
                let cur = l.line_at(pos);
                let key = (cur.map(|c| c as i64).unwrap_or(-1), self.load_gen);
                let changed = self.last_lyric.get() != key;
                egui::ScrollArea::vertical().id_salt("np-lyr-sync").auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(ui.available_height() * 0.28);
                    for (i, (t, text)) in l.synced.iter().enumerate() {
                        let is_cur = Some(i) == cur;
                        let (size, color) = if is_cur {
                            (30.0, Color32::WHITE)
                        } else if cur.map(|c| i < c).unwrap_or(false) {
                            (26.0, Color32::from_white_alpha(75))
                        } else {
                            (26.0, Color32::from_white_alpha(105))
                        };
                        let shown = if text.is_empty() { "♪" } else { text.as_str() };
                        let resp = ui.add(egui::Label::new(RichText::new(shown).size(size).color(color).strong()).wrap().sense(Sense::click()));
                        let rect = resp.rect;
                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            self.push(Act::Seek(*t));
                        }
                        if is_cur && changed {
                            ui.scroll_to_rect(rect, Some(Align::Center));
                        }
                        ui.add_space(14.0);
                    }
                    ui.add_space(240.0);
                });
                self.last_lyric.set(key);
            }
            Some((id, Load::Ready(None))) if *id == now.id => {
                ui.add_space(80.0);
                ui.label(RichText::new("No lyrics found for this song.").size(18.0).color(Color32::from_white_alpha(150)));
            }
            Some((id, Load::Failed(e))) if *id == now.id => {
                ui.add_space(80.0);
                ui.label(RichText::new(format!("Couldn't load lyrics: {e}")).size(16.0).color(Color32::from_white_alpha(150)));
            }
            _ => {
                ui.add_space(80.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(Color32::WHITE));
                    ui.label(RichText::new("Finding lyrics…").size(16.0).color(Color32::from_white_alpha(165)));
                });
            }
        }
    }
}

#[allow(dead_code)]
fn _unused(_: Margin, _: Align) {}

/// "Good morning / afternoon / evening" from the local clock.
fn greeting() -> &'static str {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut t) };
        return match t.wHour {
            5..=11 => "Good morning",
            12..=16 => "Good afternoon",
            17..=21 => "Good evening",
            _ => "Late night listening",
        };
    }
    #[cfg(not(windows))]
    "Welcome back"
}

/// Cheap shuffle without pulling in a RNG crate.
fn shuffle_vec<T>(v: &mut Vec<T>) {
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}
