//! Colours, global style and hand-drawn icons (the bundled fonts have no icon glyphs
//! we can rely on, so transport buttons are painted).

use eframe::egui::{self, epaint, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke};

pub const BG: Color32 = Color32::from_rgb(20, 20, 22);
pub const SIDEBAR: Color32 = Color32::from_rgb(28, 28, 31);
pub const BAR: Color32 = Color32::from_rgb(34, 34, 38);
pub const ELEV: Color32 = Color32::from_rgb(44, 44, 49);
pub const HOVER: Color32 = Color32::from_rgb(56, 56, 62);
pub const ACCENT: Color32 = Color32::from_rgb(250, 45, 72);
pub const TEXT: Color32 = Color32::from_rgb(245, 245, 247);
pub const MUTED: Color32 = Color32::from_rgb(152, 152, 160);

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BAR;
    v.extreme_bg_color = ELEV;
    v.faint_bg_color = ELEV;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = ACCENT;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_stroke = Stroke::new(1.0, HOVER);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.noninteractive.bg_fill = ELEV;
    v.widgets.inactive.bg_fill = ELEV;
    v.widgets.inactive.weak_bg_fill = ELEV;
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.active.bg_fill = HOVER;
    v.widgets.active.weak_bg_fill = HOVER;
    v.widgets.noninteractive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating = true;
    });
}

/// Vertical gradient behind page headers.
#[allow(dead_code)]
pub fn vgradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    painter.add(vgradient_shape(rect, top, bottom));
}

pub fn vgradient_shape(rect: Rect, top: Color32, bottom: Color32) -> epaint::Shape {
    let mut mesh = epaint::Mesh::default();
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    mesh.colored_vertex(Pos2::new(l, t), top);
    mesh.colored_vertex(Pos2::new(r, t), top);
    mesh.colored_vertex(Pos2::new(r, b), bottom);
    mesh.colored_vertex(Pos2::new(l, b), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    epaint::Shape::mesh(mesh)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Darken a colour so white text stays readable on it.
pub fn tint(c: Color32) -> Color32 {
    mix(c, BG, 0.55)
}

/// Draw a texture cropped to a centred square with rounded corners.
pub fn paint_art(painter: &Painter, rect: Rect, tex: &egui::TextureHandle, radius: u8) {
    let s = tex.size_vec2();
    let uv = if s.x > s.y {
        let m = (1.0 - s.y / s.x) / 2.0;
        Rect::from_min_max(Pos2::new(m, 0.0), Pos2::new(1.0 - m, 1.0))
    } else {
        let m = (1.0 - s.x / s.y) / 2.0;
        Rect::from_min_max(Pos2::new(0.0, m), Pos2::new(1.0, 1.0 - m))
    };
    painter.add(epaint::RectShape::filled(rect, CornerRadius::same(radius), Color32::WHITE).with_texture(tex.id(), uv));
}

pub fn placeholder(painter: &Painter, rect: Rect, radius: u8) {
    painter.rect_filled(rect, CornerRadius::same(radius), ELEV);
    // a small music note
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.18;
    let col = HOVER;
    painter.circle_filled(c + vec2(-s * 0.5, s), s * 0.55, col);
    painter.line_segment([c + vec2(0.0, s), c + vec2(0.0, -s * 1.4)], Stroke::new(s * 0.3, col));
    painter.line_segment([c + vec2(0.0, -s * 1.4), c + vec2(s * 0.9, -s * 0.8)], Stroke::new(s * 0.3, col));
}

// ───────────────────────────── icons ─────────────────────────────

pub fn tri(p: &Painter, c: Pos2, s: f32, color: Color32, right: bool) {
    let d = if right { 1.0 } else { -1.0 };
    p.add(epaint::PathShape::convex_polygon(
        vec![c + vec2(-s * 0.7 * d, -s), c + vec2(s * 0.9 * d, 0.0), c + vec2(-s * 0.7 * d, s)],
        color,
        Stroke::NONE,
    ));
}

pub fn icon_play(p: &Painter, c: Pos2, s: f32, color: Color32) {
    tri(p, c + vec2(s * 0.1, 0.0), s, color, true);
}

pub fn icon_pause(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let w = s * 0.55;
    for dx in [-s * 0.5, s * 0.5] {
        p.rect_filled(Rect::from_center_size(c + vec2(dx, 0.0), vec2(w, s * 2.0)), CornerRadius::same(1), color);
    }
}

pub fn icon_next(p: &Painter, c: Pos2, s: f32, color: Color32) {
    tri(p, c + vec2(-s * 0.5, 0.0), s * 0.8, color, true);
    p.rect_filled(Rect::from_center_size(c + vec2(s * 0.75, 0.0), vec2(s * 0.3, s * 1.6)), CornerRadius::same(1), color);
}

pub fn icon_prev(p: &Painter, c: Pos2, s: f32, color: Color32) {
    tri(p, c + vec2(s * 0.5, 0.0), s * 0.8, color, false);
    p.rect_filled(Rect::from_center_size(c + vec2(-s * 0.75, 0.0), vec2(s * 0.3, s * 1.6)), CornerRadius::same(1), color);
}

pub fn icon_shuffle(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.8, color);
    let (l, r) = (-s * 1.1, s * 0.9);
    p.add(epaint::PathShape::line(vec![c + vec2(l, s * 0.7), c + vec2(-s * 0.2, s * 0.7), c + vec2(s * 0.3, -s * 0.7), c + vec2(r, -s * 0.7)], st));
    p.add(epaint::PathShape::line(vec![c + vec2(l, -s * 0.7), c + vec2(-s * 0.2, -s * 0.7), c + vec2(s * 0.3, s * 0.7), c + vec2(r, s * 0.7)], st));
    tri(p, c + vec2(r + s * 0.15, -s * 0.7), s * 0.4, color, true);
    tri(p, c + vec2(r + s * 0.15, s * 0.7), s * 0.4, color, true);
}

pub fn icon_repeat(p: &Painter, c: Pos2, s: f32, color: Color32, one: bool) {
    let st = Stroke::new(1.8, color);
    let (w, h) = (s * 1.1, s * 0.7);
    p.add(epaint::PathShape::closed_line(
        vec![c + vec2(-w, -h), c + vec2(w, -h), c + vec2(w, h), c + vec2(-w, h)],
        st,
    ));
    tri(p, c + vec2(w * 0.2, -h), s * 0.45, color, true);
    if one {
        p.text(c, egui::Align2::CENTER_CENTER, "1", egui::FontId::proportional(s * 1.0), color);
    }
}

pub fn icon_heart(p: &Painter, c: Pos2, s: f32, color: Color32, filled: bool) {
    // Parametric heart as a closed outline; filled with two discs and a triangle.
    if filled {
        let r = s * 0.55;
        p.circle_filled(c + vec2(-r * 0.95, -s * 0.3), r, color);
        p.circle_filled(c + vec2(r * 0.95, -s * 0.3), r, color);
        p.add(epaint::PathShape::convex_polygon(
            vec![c + vec2(-s * 1.47, -s * 0.12), c + vec2(s * 1.47, -s * 0.12), c + vec2(0.0, s * 1.2)],
            color,
            Stroke::NONE,
        ));
    } else {
        let pts: Vec<Pos2> = (0..48)
            .map(|i| {
                let t = i as f32 / 48.0 * std::f32::consts::TAU;
                let x = 16.0 * t.sin().powi(3);
                let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                c + vec2(x, -y) * (s / 14.0)
            })
            .collect();
        p.add(epaint::PathShape::closed_line(pts, Stroke::new(1.6, color)));
    }
}

pub fn icon_volume(p: &Painter, c: Pos2, s: f32, color: Color32, level: f32) {
    p.add(epaint::PathShape::convex_polygon(
        vec![
            c + vec2(-s, -s * 0.4),
            c + vec2(-s * 0.4, -s * 0.4),
            c + vec2(s * 0.3, -s),
            c + vec2(s * 0.3, s),
            c + vec2(-s * 0.4, s * 0.4),
            c + vec2(-s, s * 0.4),
        ],
        color,
        Stroke::NONE,
    ));
    let st = Stroke::new(1.6, color);
    let arc = |r: f32| -> Vec<Pos2> {
        (-4..=4).map(|i| {
            let a = i as f32 * 0.2;
            c + vec2(s * 0.3 + r * a.cos(), r * a.sin())
        }).collect()
    };
    if level > 0.0 {
        p.add(epaint::PathShape::line(arc(s * 0.55), st));
    }
    if level > 0.5 {
        p.add(epaint::PathShape::line(arc(s * 1.0), st));
    }
}

pub fn icon_queue(p: &Painter, c: Pos2, s: f32, color: Color32) {
    for (i, w) in [1.0f32, 1.0, 0.65].iter().enumerate() {
        let y = -s * 0.8 + i as f32 * s * 0.8;
        p.line_segment([c + vec2(-s, y), c + vec2(-s + 2.0 * s * w, y)], Stroke::new(1.8, color));
    }
}

pub fn icon_search(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.8, color);
    p.circle_stroke(c + vec2(-s * 0.2, -s * 0.2), s * 0.7, st);
    p.line_segment([c + vec2(s * 0.3, s * 0.3), c + vec2(s * 0.9, s * 0.9)], st);
}

pub fn icon_back(p: &Painter, c: Pos2, s: f32, color: Color32, right: bool) {
    let d = if right { -1.0 } else { 1.0 };
    p.add(epaint::PathShape::line(
        vec![c + vec2(s * 0.4 * d, -s), c + vec2(-s * 0.4 * d, 0.0), c + vec2(s * 0.4 * d, s)],
        Stroke::new(2.0, color),
    ));
}

/// egui ships Latin + emoji only. Titles in Hindi, Tamil, Arabic, Chinese, Korean...
/// would render as boxes, so add Windows' own fonts as fallbacks (only the ones present).
pub fn install_fonts(ctx: &egui::Context) {
    use std::sync::Arc;
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts");
    let fallbacks = [
        ("sys-nirmala", "Nirmala.ttc"),   // Devanagari, Tamil, Telugu, Bengali, Gujarati, Kannada, Malayalam...
        ("sys-arial", "arial.ttf"),       // Arabic, Hebrew, Greek, Cyrillic
        ("sys-yahei", "msyh.ttc"),        // Chinese / Japanese ideographs
        ("sys-yugothic", "YuGothM.ttc"),  // Japanese kana
        ("sys-malgun", "malgun.ttf"),     // Korean
        ("sys-symbols", "seguisym.ttf"),
    ];
    for (name, file) in fallbacks {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert(name.to_string(), Arc::new(egui::FontData::from_owned(bytes)));
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                if let Some(list) = fonts.families.get_mut(&family) {
                    list.push(name.to_string());
                }
            }
        }
    }
    ctx.set_fonts(fonts);
}
