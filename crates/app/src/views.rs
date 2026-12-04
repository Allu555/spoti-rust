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

const SIDEBAR_W: f32 = 232.0;
const BAR_H: f32 = 88.0;

#[derive(Clone, Copy)]
enum Play<'a> {
    /// Play the clicked row inside this list.
    List(&'a [Item]),
    /// Play the song alone and let its radio follow.
    Radio,
}

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

impl App {
    pub fn draw(&self, ctx: &egui::Context) {
        self.side_panel(ctx);
        self.player_bar(ctx);
        if let Some(e) = &self.error {
            self.error_banner(ctx, e);
        }
        if self.show_lyrics.get() {
            self.lyrics_panel(ctx);
        }
        self.top_bar(ctx);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ctx, |ui| {
            match self.route.clone() {
                Route::Home => self.page_home(ui),
                Route::Browse => self.page_browse(ui),
                Route::Category { id, params, title } => self.page_category(ui, &id, &params, &title),
                Route::Search(q, f) => self.page_search(ui, &q, f),
                Route::Collection(id) => self.page_collection(ui, &id),
                Route::Library => self.page_library(ui),
                Route::Queue => self.page_queue(ui),
                Route::Settings => self.page_settings(ui),
            }
        });
    }

    // ───────────────────────────── chrome ─────────────────────────────

    fn side_panel(&self, ctx: &egui::Context) {
        egui::SidePanel::left("nav")
            .exact_width(SIDEBAR_W)
            .resizable(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::symmetric(14, 16)))
            .show(ctx, |ui| {
                // logo
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::same(8), Color32::from_rgb(184, 60, 181));
                    // five equaliser bars (matches assets/logo.png)
                    for (i, h) in [8.0f32, 14.0, 20.0, 14.0, 8.0].iter().enumerate() {
                        let x = r.left() + 5.0 + i as f32 * 4.2;
                        let cy = r.center().y;
                        ui.painter().rect_filled(
                            Rect::from_min_max(Pos2::new(x, cy - h / 2.0), Pos2::new(x + 2.6, cy + h / 2.0)),
                            CornerRadius::same(1),
                            Color32::WHITE,
                        );
                    }
                    ui.label(RichText::new("Spot-Rust").size(20.0).strong());
                });
                ui.add_space(18.0);

                let items: [(&str, Route); 4] = [
                    ("Home", Route::Home),
                    ("Browse", Route::Browse),
                    ("Library", Route::Library),
                    ("Queue", Route::Queue),
                ];
                for (label, route) in items {
                    if self.nav_item(ui, label, self.route == route) {
                        self.push(Act::Open(route, None));
                    }
                }

                if !self.lib.saved.is_empty() {
                    ui.add_space(18.0);
                    ui.label(RichText::new("SAVED").size(11.0).color(MUTED));
                    for it in self.lib.saved.iter().take(10) {
                        let active = matches!(&self.route, Route::Collection(id) if *id == it.id);
                        if self.nav_item(ui, &it.title, active) {
                            self.push(Act::Open(Route::Collection(it.id.clone()), Some(it.clone())));
                        }
                    }
                }

                ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
                    if self.nav_item(ui, "Settings", self.route == Route::Settings) {
                        self.push(Act::Open(Route::Settings, None));
                    }
                });
            });
    }

    fn nav_item(&self, ui: &mut Ui, label: &str, active: bool) -> bool {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        if active {
            ui.painter().rect_filled(rect, CornerRadius::same(8), ELEV);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(38, 38, 42));
        }
        let color = if active { ACCENT } else { TEXT };
        let text = self.elide(ui, label, FontId::proportional(15.0), rect.width() - 24.0);
        ui.painter().text(rect.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, text, FontId::proportional(15.0), color);
        resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }

    fn top_bar(&self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .exact_height(56.0)
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(20, 10)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let can_back = !self.back_is_empty();
                    let can_fwd = !self.fwd_is_empty();
                    for (right, enabled) in [(false, can_back), (true, can_fwd)] {
                        let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                        if enabled && resp.hovered() {
                            ui.painter().rect_filled(r, CornerRadius::same(16), ELEV);
                        }
                        icon_back(ui.painter(), r.center(), 7.0, if enabled { TEXT } else { HOVER }, right);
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
        let width = 420.0f32.min(ui.available_width());
        let frame = egui::Frame::new().fill(ELEV).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 6));
        let mut submit: Option<String> = None;
        let out = frame.show(ui, |ui| {
            ui.set_width(width - 24.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icon_search(ui.painter(), r.center(), 7.0, MUTED);
                let mut text = self.search_text.borrow_mut();
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut *text)
                        .hint_text("Search songs, albums, artists")
                        .frame(false)
                        .desired_width(f32::INFINITY),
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
                (resp.has_focus(), resp.rect)
            })
            .inner
        });
        let (focused, field_rect) = out.inner;
        let _ = field_rect;

        // suggestions popup
        let sugg = self.suggestions.borrow().clone();
        if (focused || self.suggest_hover.get()) && !sugg.is_empty() && submit.is_none() {
            let pos = out.response.rect.left_bottom() + vec2(0.0, 6.0);
            let area = egui::Area::new(egui::Id::new("suggest")).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).fill(BAR).show(ui, |ui| {
                    ui.set_width(width - 20.0);
                    for s in sugg.iter().take(8) {
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, CornerRadius::same(6), HOVER);
                        }
                        ui.painter().text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, s, FontId::proportional(14.0), TEXT);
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
            .frame(egui::Frame::new().fill(BAR).inner_margin(Margin::symmetric(16, 10)))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                let left_w = 300.0;
                let right_w = 270.0;
                let mid_w = (full.width() - left_w - right_w - 32.0).max(280.0);

                // left: now playing
                let left = Rect::from_min_size(full.min, vec2(left_w, full.height()));
                ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
                    ui.horizontal_centered(|ui| {
                        if let Some(n) = &self.now {
                            self.art(ui, n.thumb.as_deref(), 62.0, 8);
                            ui.vertical(|ui| {
                                ui.add_space(8.0);
                                let w = left_w - 62.0 - 52.0;
                                let t = self.elide(ui, &n.title, FontId::proportional(15.0), w);
                                ui.label(RichText::new(t).size(15.0).strong());
                                let a = self.elide(ui, &n.artist_line(), FontId::proportional(13.0), w);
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
                            let (r, resp) = ui.allocate_exact_size(vec2(90.0, 20.0), Sense::click_and_drag());
                            if let Some(p) = resp.interact_pointer_pos() {
                                vol = ((p.x - r.left()) / r.width()).clamp(0.0, 1.0);
                                self.push(Act::Volume(vol));
                            }
                            self.slider_paint(ui, r, vol as f64, resp.hovered() || resp.dragged());
                            let (ir, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                            icon_volume(ui.painter(), ir.center(), 7.0, MUTED, vol);
                            ui.add_space(8.0);
                            if self.chip(ui, "Queue", self.route == Route::Queue).clicked() {
                                self.push(Act::Open(Route::Queue, None));
                            }
                            if self.chip(ui, "Lyrics", self.show_lyrics.get()).clicked() {
                                self.push(Act::ToggleLyrics);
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
            ui.add_space(2.0);
            // buttons row
            let btn_row = ui.allocate_ui_with_layout(vec2(w, 36.0), egui::Layout::left_to_right(Align::Center), |ui| {
                let gap = 14.0;
                let total = 5.0 * 36.0 + 4.0 * gap;
                ui.add_space(((w - total) / 2.0).max(0.0));
                ui.spacing_mut().item_spacing.x = gap;
                // shuffle
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                icon_shuffle(ui.painter(), r.center(), 8.0, if self.lib.shuffle { ACCENT } else { MUTED });
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::ToggleShuffle);
                }
                // prev
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                icon_prev(ui.painter(), r.center(), 9.0, if resp.hovered() { Color32::WHITE } else { TEXT });
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Prev);
                }
                // play / pause
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                ui.painter().circle_filled(r.center(), 18.0, if resp.hovered() { Color32::WHITE } else { TEXT });
                if self.loading {
                    egui::Spinner::new().color(BG).paint_at(ui, Rect::from_center_size(r.center(), vec2(18.0, 18.0)));
                } else if playing {
                    icon_pause(ui.painter(), r.center(), 7.0, BG);
                } else {
                    icon_play(ui.painter(), r.center(), 8.0, BG);
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Toggle);
                }
                // next
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                icon_next(ui.painter(), r.center(), 9.0, if resp.hovered() { Color32::WHITE } else { TEXT });
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::Next);
                }
                // repeat
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                icon_repeat(ui.painter(), r.center(), 8.0, if self.lib.repeat > 0 { ACCENT } else { MUTED }, self.lib.repeat == 2);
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
                ui.allocate_ui_with_layout(vec2(label_w, 16.0), egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(fmt_time(pos)).size(11.5).color(MUTED));
                });
                let (r, resp) = ui.allocate_exact_size(vec2(w - 2.0 * label_w - 16.0, 16.0), Sense::click_and_drag());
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
                }
                self.slider_paint(ui, r, if dur > 0.0 { pos / dur } else { 0.0 }, resp.hovered() || resp.dragged());
                ui.label(RichText::new(fmt_time(dur)).size(11.5).color(MUTED));
            });
        });
    }

    fn slider_paint(&self, ui: &Ui, r: Rect, frac: f64, hot: bool) {
        let p = ui.painter();
        let y = r.center().y;
        let track = Rect::from_min_max(Pos2::new(r.left(), y - 2.0), Pos2::new(r.right(), y + 2.0));
        p.rect_filled(track, CornerRadius::same(2), HOVER);
        let x = r.left() + r.width() * frac.clamp(0.0, 1.0) as f32;
        let fill = Rect::from_min_max(track.min, Pos2::new(x, track.max.y));
        p.rect_filled(fill, CornerRadius::same(2), if hot { ACCENT } else { TEXT });
        if hot {
            p.circle_filled(Pos2::new(x, y), 6.0, Color32::WHITE);
        }
    }

    fn chip(&self, ui: &mut Ui, label: &str, active: bool) -> egui::Response {
        let font = FontId::proportional(13.0);
        let w = ui.ctx().fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), TEXT).size().x) + 24.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
        let bg = if active { ACCENT } else if resp.hovered() { HOVER } else { ELEV };
        ui.painter().rect_filled(r, CornerRadius::same(14), bg);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, font, if active { Color32::WHITE } else { TEXT });
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }

    fn heart_button(&self, ui: &mut Ui, item: &Item) {
        let liked = self.lib.is_liked(&item.id);
        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
        icon_heart(ui.painter(), r.center(), 6.5, if liked { ACCENT } else if resp.hovered() { TEXT } else { MUTED }, liked);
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

    /// Cover art at a fixed size. Returns the rect and the picture's average colour.
    fn art(&self, ui: &mut Ui, url: Option<&str>, size: f32, radius: u8) -> (Rect, Option<Color32>) {
        let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        let avg = self.paint_art_at(ui, rect, url, radius);
        (rect, avg)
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
        let font = FontId::proportional(15.0);
        let w = ui.ctx().fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), TEXT).size().x) + 40.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
        let bg = match (primary, resp.hovered()) {
            (true, true) => Color32::from_rgb(255, 80, 100),
            (true, false) => ACCENT,
            (false, true) => HOVER,
            (false, false) => ELEV,
        };
        ui.painter().rect_filled(r, CornerRadius::same(19), bg);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, font, Color32::WHITE);
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }

    fn heading(&self, ui: &mut Ui, text: &str) {
        ui.add_space(6.0);
        ui.label(RichText::new(text).size(22.0).strong());
        ui.add_space(4.0);
    }

    fn page_title(&self, ui: &mut Ui, text: &str) {
        ui.add_space(4.0);
        ui.label(RichText::new(text).size(32.0).strong());
        ui.add_space(10.0);
    }

    fn loading_note(&self, ui: &mut Ui, what: &str) {
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(ACCENT));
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
        let text_h = 40.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, w + text_h), Sense::click());
        let art_rect = Rect::from_min_size(rect.min, vec2(w, w));
        if round {
            // artists: circular crop
            let r = (w / 2.0) as u8;
            self.paint_art_at(ui, art_rect, item.thumb.as_deref(), r.min(120));
        } else {
            self.paint_art_at(ui, art_rect, item.thumb.as_deref(), 10);
        }
        let hovered = resp.hovered();
        if hovered && !round {
            ui.painter().rect_filled(art_rect, CornerRadius::same(10), Color32::from_black_alpha(70));
        }
        // play overlay for things that play
        let mut play_hit = false;
        if item.kind != Kind::Artist {
            let c = art_rect.right_bottom() - vec2(26.0, 26.0);
            let hit = Rect::from_center_size(c, vec2(36.0, 36.0));
            let over = ui.input(|i| i.pointer.hover_pos()).map(|p| hit.contains(p)).unwrap_or(false);
            if hovered {
                ui.painter().circle_filled(c, 17.0, if over { Color32::WHITE } else { Color32::from_white_alpha(225) });
                icon_play(ui.painter(), c, 7.0, BG);
                if over && resp.clicked() {
                    play_hit = true;
                }
            }
        }
        let tx = rect.left();
        let title = self.elide(ui, &item.title, FontId::proportional(14.0), w);
        let sub = self.elide(ui, &item.subtitle, FontId::proportional(12.5), w);
        let ty = rect.top() + w + 8.0;
        let align = if round { Align2::CENTER_TOP } else { Align2::LEFT_TOP };
        let x = if round { rect.center().x } else { tx };
        ui.painter().text(Pos2::new(x, ty), align, title, FontId::proportional(14.0), TEXT);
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
            ui.label(RichText::new(&shelf.title).size(22.0).strong());
            if !all_songs {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    for right in [true, false] {
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                        ui.painter().rect_filled(r, CornerRadius::same(14), if resp.hovered() { HOVER } else { ELEV });
                        icon_back(ui.painter(), r.center(), 5.0, TEXT, right);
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
                        ui.spacing_mut().item_spacing.x = 16.0;
                        for it in &shelf.items {
                            self.card(ui, it, 164.0);
                        }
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
            let is_cur = now_id == Some(item.id.as_str());
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(rect, CornerRadius::same(8), ELEV);
            } else if i % 2 == 0 && numbered {
                p.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(25, 25, 28));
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
                        p.rect_filled(Rect::from_min_max(Pos2::new(bx, c.y + 6.0 - h), Pos2::new(bx + 3.0, c.y + 6.0)), CornerRadius::same(1), ACCENT);
                    }
                } else if resp.hovered() {
                    icon_play(p, c, 6.0, TEXT);
                } else {
                    p.text(c, Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(14.0), if is_cur { ACCENT } else { MUTED });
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
            let title_col = if is_cur { ACCENT } else { TEXT };
            let title = self.elide(ui, &item.title, FontId::proportional(15.0), text_w - if item.explicit { 22.0 } else { 0.0 });
            let ty = if numbered && item.subtitle.is_empty() { rect.center().y } else { rect.center().y - 9.0 };
            let tr = ui.painter().text(Pos2::new(x, ty), Align2::LEFT_CENTER, title, FontId::proportional(15.0), title_col);
            if item.explicit {
                let br = Rect::from_center_size(Pos2::new(tr.right() + 12.0, ty), vec2(14.0, 14.0));
                ui.painter().rect_filled(br, CornerRadius::same(3), HOVER);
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
            if liked || resp.hovered() {
                icon_heart(ui.painter(), heart_rect.center(), 6.0, if liked { ACCENT } else if hresp.hovered() { TEXT } else { MUTED }, liked);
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
        }
    }

    // ───────────────────────────── pages ─────────────────────────────

    fn page_home(&self, ui: &mut Ui) {
        self.ensure_home();
        self.scroll(ui, "home", |ui| {
            ui.horizontal(|ui| {
                self.page_title(ui, "Home");
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if self.chip(ui, "Refresh", false).clicked() {
                        self.push(Act::RefreshHome);
                    }
                });
            });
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
        ui.label(RichText::new(&shelf.title).size(22.0).strong());
        ui.add_space(6.0);
        egui::ScrollArea::horizontal()
            .id_salt(format!("cards-{key}"))
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    for it in &shelf.items {
                        self.card(ui, it, 150.0);
                    }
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
                    ui.label(RichText::new("Moods & genres").size(22.0).strong());
                    ui.add_space(8.0);
                    let w = ui.available_width();
                    let cols = ((w + 12.0) / 232.0).floor().max(1.0) as usize;
                    let tile_w = (w - 12.0 * (cols as f32 - 1.0)) / cols as f32;
                    for row in cats.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            for c in row {
                                let (r, resp) = ui.allocate_exact_size(vec2(tile_w, 64.0), Sense::click());
                                let col = c.color.map(|v| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)).unwrap_or(ACCENT);
                                let bg = mix(ELEV, col, if resp.hovered() { 0.28 } else { 0.18 });
                                ui.painter().rect_filled(r, CornerRadius::same(10), bg);
                                ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(5.0, r.height())), CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 }, col);
                                let t = self.elide(ui, &c.title, FontId::proportional(15.0), tile_w - 28.0);
                                ui.painter().text(r.left_center() + vec2(18.0, 0.0), Align2::LEFT_CENTER, t, FontId::proportional(15.0), TEXT);
                                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    self.push(Act::Open(
                                        Route::Category { id: c.browse_id.clone(), params: c.params.clone(), title: c.title.clone() },
                                        None,
                                    ));
                                }
                            }
                        });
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
                            ui.label(RichText::new(&s.title).size(22.0).strong());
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
        ui.label(RichText::new("Top result").size(22.0).strong());
        ui.add_space(6.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(560.0), 132.0), Sense::click());
        ui.painter().rect_filled(rect, CornerRadius::same(12), if resp.hovered() { HOVER } else { ELEV });
        let art = Rect::from_min_size(rect.min + vec2(14.0, 14.0), vec2(104.0, 104.0));
        let r = if top.kind == Kind::Artist { 52 } else { 10 };
        self.paint_art_at(ui, art, top.thumb.as_deref(), r);
        let x = art.right() + 18.0;
        let w = rect.right() - x - 12.0;
        let t = self.elide(ui, &top.title, FontId::proportional(24.0), w);
        ui.painter().text(Pos2::new(x, rect.top() + 36.0), Align2::LEFT_CENTER, t, FontId::proportional(24.0), TEXT);
        let s = self.elide(ui, &top.subtitle, FontId::proportional(13.5), w);
        ui.painter().text(Pos2::new(x, rect.top() + 64.0), Align2::LEFT_CENTER, s, FontId::proportional(13.5), MUTED);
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
            let size = 220.0;
            let radius = if kind == Kind::Artist { 110 } else { 12 };
            avg = self.art(ui, thumb.as_deref(), size, radius).1;
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.add_space(26.0);
                let kind_label = match kind {
                    Kind::Album => "ALBUM",
                    Kind::Artist => "ARTIST",
                    _ => "PLAYLIST",
                };
                ui.label(RichText::new(kind_label).size(12.0).color(MUTED));
                ui.add(egui::Label::new(RichText::new(&title).size(36.0).strong()).wrap());
                if kind == Kind::Album {
                    ui.horizontal(|ui| {
                        for (n, a) in page.artists.iter().enumerate() {
                            if n > 0 {
                                ui.label(RichText::new("·").color(MUTED));
                            }
                            match &a.id {
                                Some(aid) => {
                                    if ui.add(egui::Label::new(RichText::new(&a.name).size(16.0).color(ACCENT)).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).clicked() {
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
        let tint_col = avg.map(tint).unwrap_or(ELEV);
        ui.painter().set(shape_slot, vgradient_shape(rect, tint_col, BG));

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
                    ui.label(RichText::new(format!("{} songs · {} min", tracks.len(), total / 60)).size(12.5).color(MUTED));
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
            ui.horizontal(|ui| {
                ui.label(RichText::new("Liked songs").size(22.0).strong());
                if !self.lib.liked.is_empty() {
                    if self.pill(ui, "Play", true).clicked() {
                        self.push(Act::PlayList(self.lib.liked.clone(), 0));
                    }
                }
            });
            ui.add_space(6.0);
            if self.lib.liked.is_empty() {
                ui.label(RichText::new("Songs you like (♥) show up here. They're stored on this PC.").color(MUTED));
            } else {
                self.track_list(ui, &self.lib.liked, Play::List(&self.lib.liked), false, "liked");
            }
            if !self.lib.saved.is_empty() {
                ui.add_space(18.0);
                ui.label(RichText::new("Saved albums, playlists & artists").size(22.0).strong());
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
                ui.label(RichText::new("Recently played").size(22.0).strong());
                ui.add_space(6.0);
                let recent: Vec<Item> = self.lib.recent.iter().take(25).cloned().collect();
                self.track_list(ui, &recent, Play::List(&recent), false, "recent");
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
            for i in cur + 1..self.queue.len() {
                let it = &self.queue[i];
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(8), ELEV);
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
                if resp.hovered() {
                    let c = xr.center();
                    let col = if xresp.hovered() { TEXT } else { MUTED };
                    ui.painter().line_segment([c + vec2(-4.5, -4.5), c + vec2(4.5, 4.5)], Stroke::new(1.6, col));
                    ui.painter().line_segment([c + vec2(-4.5, 4.5), c + vec2(4.5, -4.5)], Stroke::new(1.6, col));
                }
                if xresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.push(Act::RemoveFromQueue(i));
                } else if resp.clicked() {
                    self.push(Act::JumpQueue(i));
                }
                self.item_menu(&resp, it);
            }
        });
    }

    fn page_settings(&self, ui: &mut Ui) {
        self.scroll(ui, "settings", |ui| {
            self.page_title(ui, "Settings");
            self.heading(ui, "Playback");
            ui.label(RichText::new(format!(
                "Audio: AAC from YouTube Music (≈128–130 kbps), decoded natively and sent to your default output device ({} Hz).",
                self.player.device_rate()
            )).color(MUTED));
            ui.label(RichText::new("The next track is downloaded in the background while the current one plays.").color(MUTED));
            ui.add_space(10.0);
            self.heading(ui, "Account");
            match &self.auth {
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
            }
            ui.add_space(10.0);
            self.heading(ui, "Web player");
            ui.label(RichText::new("When YouTube refuses to give this app a track's audio (its bot check), the track plays through YouTube Music's own page in a hidden window, using your signed-in account. Free accounts may hear ads there.").color(MUTED));
            ui.add_space(6.0);
            let (label, want) = if self.web_show { ("Hide web player window", false) } else { ("Show web player window (troubleshooting)", true) };
            if self.pill(ui, label, false).clicked() {
                self.push(Act::WebWindow(want));
            }
            ui.add_space(10.0);
            self.heading(ui, "Your data");
            ui.label(RichText::new(format!("Likes, saved items, history and settings are stored on this PC in {}", crate::library::data_dir().display())).color(MUTED));
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{} liked · {} saved · {} in history", self.lib.liked.len(), self.lib.saved.len(), self.lib.recent.len())).color(MUTED));
            ui.add_space(6.0);
            if self.pill(ui, "Clear history", false).clicked() {
                self.push(Act::ClearHistory);
            }
            ui.add_space(14.0);
            self.heading(ui, "About");
            ui.label(RichText::new("Spot-Rust for Windows · a Rust port inspired by BitChord by kushagrasinghx (GPL-3.0). Not affiliated with YouTube or Google.").color(MUTED));
            ui.add_space(14.0);
            self.heading(ui, "Keyboard");
            ui.label(RichText::new("Space — play/pause   ·   ←/→ — seek 5 s   ·   Ctrl+←/→ — previous/next   ·   ↑/↓ — volume   ·   Ctrl+K or / — search").color(MUTED));
        });
    }

    // ───────────────────────────── lyrics ─────────────────────────────

    fn lyrics_panel(&self, ctx: &egui::Context) {
        egui::SidePanel::right("lyrics")
            .exact_width(380.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(Color32::from_rgb(24, 24, 27)).inner_margin(Margin::symmetric(20, 14)))
            .show(ctx, |ui| {
                let Some(now) = &self.now else {
                    ui.label(RichText::new("Play something to see lyrics.").color(MUTED));
                    return;
                };
                ui.horizontal(|ui| {
                    self.art(ui, now.thumb.as_deref(), 52.0, 8);
                    ui.vertical(|ui| {
                        let t = self.elide(ui, &now.title, FontId::proportional(16.0), 270.0);
                        ui.label(RichText::new(t).size(16.0).strong());
                        let a = self.elide(ui, &now.artist_line(), FontId::proportional(13.0), 270.0);
                        ui.label(RichText::new(a).size(13.0).color(MUTED));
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
                    (26.0, Color32::WHITE)
                } else if cur.map(|c| i < c).unwrap_or(false) {
                    (22.0, Color32::from_rgb(110, 110, 118))
                } else {
                    (22.0, Color32::from_rgb(140, 140, 148))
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
                ui.add_space(8.0);
            }
            ui.add_space(200.0);
        });
        self.last_lyric.set(key);
    }
}

#[allow(dead_code)]
fn _unused(_: Margin, _: Align) {}
