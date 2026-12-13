//! Colours, global style and hand-drawn icons (the bundled fonts have no icon glyphs
//! we can rely on, so transport and navigation icons are painted).

use eframe::egui::{self, epaint, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke};

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Default accent: the soft white the app has always used.
pub const DEFAULT_ACCENT: [u8; 3] = [236, 236, 240];
static ACCENT_RGB: AtomicU32 = AtomicU32::new(0x00EC_ECF0);
static OLED_ON: AtomicBool = AtomicBool::new(false);
static CUSTOM_ACCENT: AtomicBool = AtomicBool::new(false);

/// Install the user's theme choice. Call [`apply`] afterwards so egui's own widgets follow.
pub fn set_theme(accent: Option<[u8; 3]>, oled: bool) {
    let a = accent.unwrap_or(DEFAULT_ACCENT);
    ACCENT_RGB.store(u32::from_be_bytes([0, a[0], a[1], a[2]]), Ordering::Relaxed);
    CUSTOM_ACCENT.store(accent.is_some(), Ordering::Relaxed);
    OLED_ON.store(oled, Ordering::Relaxed);
}

fn oled() -> bool {
    OLED_ON.load(Ordering::Relaxed)
}

fn surface(normal: (u8, u8, u8), black: (u8, u8, u8)) -> Color32 {
    let (r, g, b) = if oled() { black } else { normal };
    Color32::from_rgb(r, g, b)
}

pub fn bg() -> Color32 {
    surface((31, 31, 31), (0, 0, 0))
}
pub fn sidebar() -> Color32 {
    surface((35, 35, 36), (0, 0, 0))
}
pub fn bar() -> Color32 {
    surface((52, 52, 54), (14, 14, 14))
}
pub fn elev() -> Color32 {
    surface((45, 45, 46), (18, 18, 18))
}
pub fn hover() -> Color32 {
    surface((64, 64, 66), (36, 36, 38))
}
pub const BORDER: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
pub const BORDER_STRONG: Color32 = Color32::from_rgba_premultiplied(30, 30, 30, 30);

/// Highlights: icons, the current track, the primary action.
pub fn accent() -> Color32 {
    let [_, r, g, b] = ACCENT_RGB.load(Ordering::Relaxed).to_be_bytes();
    Color32::from_rgb(r, g, b)
}
/// The accent lifted towards white, for hover states.
pub fn accent_hi() -> Color32 {
    mix(accent(), Color32::WHITE, 0.55)
}
/// Black or white, whichever reads on top of the accent.
pub fn on_accent() -> Color32 {
    let c = accent();
    let lum = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if lum > 150.0 { Color32::BLACK } else { Color32::WHITE }
}
/// Sidebar icon colour: Apple Music's blue until the user picks an accent of their own.
pub fn side_icon() -> Color32 {
    if CUSTOM_ACCENT.load(Ordering::Relaxed) { accent() } else { Color32::from_rgb(90, 200, 245) }
}
pub const TEXT: Color32 = Color32::from_rgb(242, 242, 242);
pub const MUTED: Color32 = Color32::from_rgb(152, 152, 157);

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = bg();
    v.window_fill = bar();
    v.extreme_bg_color = elev();
    v.faint_bg_color = elev();
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = if CUSTOM_ACCENT.load(Ordering::Relaxed) { mix(bg(), accent(), 0.45) } else { Color32::from_rgb(120, 30, 45) };
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.hyperlink_color = accent_hi();
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.noninteractive.bg_fill = elev();
    v.widgets.inactive.bg_fill = elev();
    v.widgets.inactive.weak_bg_fill = elev();
    v.widgets.hovered.bg_fill = hover();
    v.widgets.hovered.weak_bg_fill = hover();
    v.widgets.active.bg_fill = hover();
    v.widgets.active.weak_bg_fill = hover();
    v.widgets.noninteractive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.scroll.bar_width = 7.0;
        s.spacing.scroll.floating = true;
    });
}

/// Vertical gradient behind page headers.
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

/// Horizontal gradient for ambient player bar tinting and accents.
pub fn hgradient(painter: &Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = epaint::Mesh::default();
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    mesh.colored_vertex(Pos2::new(l, t), left);
    mesh.colored_vertex(Pos2::new(r, t), right);
    mesh.colored_vertex(Pos2::new(r, b), right);
    mesh.colored_vertex(Pos2::new(l, b), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(epaint::Shape::mesh(mesh));
}

/// Four-corner gradient for rich immersive backdrops.
pub fn quad_gradient(painter: &Painter, rect: Rect, tl: Color32, tr: Color32, br: Color32, bl: Color32) {
    let mut mesh = epaint::Mesh::default();
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    mesh.colored_vertex(Pos2::new(l, t), tl);
    mesh.colored_vertex(Pos2::new(r, t), tr);
    mesh.colored_vertex(Pos2::new(r, b), br);
    mesh.colored_vertex(Pos2::new(l, b), bl);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(epaint::Shape::mesh(mesh));
}

/// Soft light around a rounded square, built as one mesh whose colour fades smoothly to nothing:
/// no banding, no hard edge, and it adds light instead of washing the background to white.
/// `reach` is how far it spreads (px), `intensity` 0..1.
pub fn paint_aura(painter: &Painter, rect: Rect, color: Color32, reach: f32, intensity: f32) {
    if intensity <= 0.003 || reach < 1.0 {
        return;
    }
    // Rings run from just under the cover's edge out to `reach`, packed closer near the cover
    // where the light changes fastest; brightness falls off smoothly (cubic) to nothing.
    const N: usize = 12;
    let rings: Vec<(f32, f32)> = (0..=N)
        .map(|k| {
            if k == 0 {
                (-10.0, 1.0)
            } else {
                let f = (k as f32 / N as f32).powf(1.6);
                (f, (1.0 - f).powi(3))
            }
        })
        .collect();
    const SEG: usize = 80;
    let mut mesh = epaint::Mesh::default();
    let c = rect.center();
    let (hw, hh) = (rect.width() * 0.5, rect.height() * 0.5);
    for (k, (d, lum)) in rings.iter().enumerate() {
        let dist = if k == 0 { *d } else { d * reach };
        // squarish next to the cover, rounder further out
        let n = 5.0 - 2.4 * (dist.max(0.0) / reach).min(1.0);
        let i = (intensity * lum).clamp(0.0, 1.0);
        let col = Color32::from_rgba_premultiplied(
            (color.r() as f32 * i * 0.6) as u8,
            (color.g() as f32 * i * 0.6) as u8,
            (color.b() as f32 * i * 0.6) as u8,
            (i * 70.0) as u8,
        );
        for j in 0..SEG {
            let a = j as f32 / SEG as f32 * std::f32::consts::TAU;
            let (sn, cs) = a.sin_cos();
            let x = cs.signum() * cs.abs().powf(2.0 / n);
            let y = sn.signum() * sn.abs().powf(2.0 / n);
            mesh.colored_vertex(c + vec2(x * (hw + dist), y * (hh + dist)), col);
        }
    }
    for k in 0..rings.len() - 1 {
        let (a0, b0) = (k * SEG, (k + 1) * SEG);
        for j in 0..SEG {
            let j2 = (j + 1) % SEG;
            let (p, q, r, t) = ((a0 + j) as u32, (a0 + j2) as u32, (b0 + j) as u32, (b0 + j2) as u32);
            mesh.add_triangle(p, q, r);
            mesh.add_triangle(q, t, r);
        }
    }
    painter.add(epaint::Shape::mesh(mesh));
}

/// A cover colour that works as light: saturated, bright, and never the glaring white of a grey cover.
/// Returns the colour and how strongly it may be used (0.55 for near-grey covers).
pub fn aura_color(c: Color32) -> (Color32, f32) {
    let (r, g, b) = (c.r() as f32, c.g() as f32, c.b() as f32);
    let mx = r.max(g).max(b).max(1.0);
    let mn = r.min(g).min(b);
    let sat = (mx - mn) / mx;
    let k = 235.0 / mx;
    if sat < 0.15 {
        (Color32::from_rgb(170, 185, 215), 0.55) // cool neutral for black/white/grey art
    } else {
        (Color32::from_rgb((r * k).min(255.0) as u8, (g * k).min(255.0) as u8, (b * k).min(255.0) as u8), 1.0)
    }
}

/// Soft layered drop shadow / glow around a rounded rectangle.
pub fn paint_shadow(painter: &Painter, rect: Rect, radius: u8, spread: f32, color: Color32) {
    let layers = 4;
    for i in 1..=layers {
        let f = i as f32 / layers as f32;
        let expand = spread * f;
        let alpha = ((color.a() as f32) * (1.0 - f * 0.72) / (layers as f32 * 0.55)).round().clamp(0.0, 255.0) as u8;
        let c = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
        let r = rect.expand(expand).translate(vec2(0.0, expand * 0.28));
        painter.rect_filled(r, CornerRadius::same(radius.saturating_add(expand as u8)), c);
    }
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgba_unmultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Darken a colour so white text stays readable on it.
pub fn tint(c: Color32) -> Color32 {
    mix(c, bg(), 0.52)
}

/// Draw a texture cropped to a centred square with rounded corners.
pub fn paint_art(painter: &Painter, rect: Rect, tex: &egui::TextureHandle, radius: u8) {
    paint_art_cover(painter, rect, tex, radius, Color32::WHITE, 0.0);
}

/// Draw a texture aspect-filled (cropped to fit) into any rectangle, with tint and optional zoom.
pub fn paint_art_cover(painter: &Painter, rect: Rect, tex: &egui::TextureHandle, radius: u8, tint: Color32, zoom: f32) {
    let s = tex.size_vec2();
    let tex_aspect = s.x / s.y.max(1.0);
    let rect_aspect = rect.width() / rect.height().max(1.0);
    let (mut u0, mut v0, mut u1, mut v1) = if tex_aspect > rect_aspect {
        let m = (1.0 - rect_aspect / tex_aspect) * 0.5;
        (m, 0.0, 1.0 - m, 1.0)
    } else {
        let m = (1.0 - tex_aspect / rect_aspect) * 0.5;
        (0.0, m, 1.0, 1.0 - m)
    };
    let z = zoom.clamp(0.0, 0.25);
    let du = (u1 - u0) * z * 0.5;
    let dv = (v1 - v0) * z * 0.5;
    u0 += du;
    u1 -= du;
    v0 += dv;
    v1 -= dv;
    let uv = Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1));
    painter.add(epaint::RectShape::filled(rect, CornerRadius::same(radius), tint).with_texture(tex.id(), uv));
}

pub fn placeholder(painter: &Painter, rect: Rect, radius: u8) {
    painter.rect_filled(rect, CornerRadius::same(radius), elev());
    // a small music note
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.18;
    let col = hover();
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
    let st = Stroke::new(1.8_f32, color);
    let (l, r) = (-s * 1.1, s * 0.9);
    p.add(epaint::PathShape::line(vec![c + vec2(l, s * 0.7), c + vec2(-s * 0.2, s * 0.7), c + vec2(s * 0.3, -s * 0.7), c + vec2(r, -s * 0.7)], st));
    p.add(epaint::PathShape::line(vec![c + vec2(l, -s * 0.7), c + vec2(-s * 0.2, -s * 0.7), c + vec2(s * 0.3, s * 0.7), c + vec2(r, s * 0.7)], st));
    tri(p, c + vec2(r + s * 0.15, -s * 0.7), s * 0.4, color, true);
    tri(p, c + vec2(r + s * 0.15, s * 0.7), s * 0.4, color, true);
}

pub fn icon_repeat(p: &Painter, c: Pos2, s: f32, color: Color32, one: bool) {
    let st = Stroke::new(1.8_f32, color);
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
        p.add(epaint::PathShape::closed_line(pts, Stroke::new(1.6_f32, color)));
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
    let st = Stroke::new(1.6_f32, color);
    let arc = |r: f32| -> Vec<Pos2> {
        (-4..=4)
            .map(|i| {
                let a = i as f32 * 0.2;
                c + vec2(s * 0.3 + r * a.cos(), r * a.sin())
            })
            .collect()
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
        let y = -s * 0.75 + i as f32 * s * 0.75;
        p.line_segment([c + vec2(-s, y), c + vec2(-s + 2.0 * s * w, y)], Stroke::new(1.8_f32, color));
    }
}

pub fn icon_home(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.7_f32, color);
    p.add(epaint::PathShape::line(
        vec![c + vec2(-s, -s * 0.1), c + vec2(0.0, -s * 0.95), c + vec2(s, -s * 0.1)],
        st,
    ));
    p.add(epaint::PathShape::line(
        vec![
            c + vec2(-s * 0.72, -s * 0.25),
            c + vec2(-s * 0.72, s * 0.85),
            c + vec2(s * 0.72, s * 0.85),
            c + vec2(s * 0.72, -s * 0.25),
        ],
        st,
    ));
}

pub fn icon_browse(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.6_f32, color);
    let gap = s * 0.22;
    let cell = s * 0.72;
    for dx in [-1.0_f32, 1.0] {
        for dy in [-1.0_f32, 1.0] {
            let center = c + vec2(dx * (cell * 0.5 + gap * 0.5), dy * (cell * 0.5 + gap * 0.5));
            p.rect_stroke(
                Rect::from_center_size(center, vec2(cell, cell)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
        }
    }
}

pub fn icon_library(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.7_f32, color);
    p.line_segment([c + vec2(-s * 0.75, -s * 0.85), c + vec2(-s * 0.75, s * 0.85)], st);
    p.line_segment([c + vec2(-s * 0.15, -s * 0.85), c + vec2(-s * 0.15, s * 0.85)], st);
    p.line_segment([c + vec2(s * 0.4, -s * 0.8), c + vec2(s * 0.85, s * 0.85)], st);
}

pub fn icon_settings(p: &Painter, c: Pos2, s: f32, color: Color32) {
    icon_settings_rot(p, c, s, color, 0.0);
}

/// The gear, turned by `rot` radians.
pub fn icon_settings_rot(p: &Painter, c: Pos2, s: f32, color: Color32, rot: f32) {
    let st = Stroke::new(1.6_f32, color);
    p.circle_stroke(c, s * 0.48, st);
    for i in 0..6 {
        let a = i as f32 * std::f32::consts::TAU / 6.0 + rot;
        let dir = vec2(a.cos(), a.sin());
        p.line_segment([c + dir * (s * 0.68), c + dir * (s * 0.98)], Stroke::new(2.0_f32, color));
    }
}

pub fn icon_close(p: &Painter, c: Pos2, s: f32, color: Color32) {
    icon_close_rot(p, c, s, color, 0.0);
}

/// The ✕, turned by `rot` radians (a quarter turn on hover feels like a real app).
pub fn icon_close_rot(p: &Painter, c: Pos2, s: f32, color: Color32, rot: f32) {
    let st = Stroke::new(1.7_f32, color);
    let (sn, cs) = rot.sin_cos();
    let r = |v: egui::Vec2| vec2(v.x * cs - v.y * sn, v.x * sn + v.y * cs);
    p.line_segment([c + r(vec2(-s, -s)), c + r(vec2(s, s))], st);
    p.line_segment([c + r(vec2(-s, s)), c + r(vec2(s, -s))], st);
}

pub fn icon_expand(p: &Painter, c: Pos2, s: f32, color: Color32, compress: bool) {
    let st = Stroke::new(1.6_f32, color);
    let len = s * 0.45;
    for (dx, dy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        if compress {
            let corner = c + vec2(dx * s * 0.35, dy * s * 0.35);
            p.line_segment([corner, corner + vec2(0.0, dy * len)], st);
            p.line_segment([corner, corner + vec2(dx * len, 0.0)], st);
        } else {
            let corner = c + vec2(dx * s * 0.85, dy * s * 0.85);
            p.line_segment([corner, corner - vec2(dx * len, 0.0)], st);
            p.line_segment([corner, corner - vec2(0.0, dy * len)], st);
        }
    }
}

pub fn icon_lyrics_bubble(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.5_f32, color);
    let r = Rect::from_center_size(c + vec2(0.0, -s * 0.1), vec2(s * 1.9, s * 1.45));
    p.rect_stroke(r, CornerRadius::same(3), st, egui::StrokeKind::Middle);
    p.line_segment([c + vec2(-s * 0.48, -s * 0.28), c + vec2(s * 0.48, -s * 0.28)], st);
    p.line_segment([c + vec2(-s * 0.48, s * 0.12), c + vec2(s * 0.25, s * 0.12)], st);
}

/// A screen with a play triangle: "watch the video".
pub fn icon_video(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let r = Rect::from_center_size(c, vec2(s * 2.5, s * 1.9));
    p.rect_stroke(r, CornerRadius::same((s * 0.45) as u8), Stroke::new(1.6_f32, color), egui::StrokeKind::Inside);
    tri(p, c + vec2(s * 0.08, 0.0), s * 0.62, color, true);
}

pub fn icon_more(p: &Painter, c: Pos2, s: f32, color: Color32) {
    icon_more_anim(p, c, s, color, 0.0, 0.0);
}

/// The ••• with a little wave running through the dots while hovered (`h` = 0..1, `time` in seconds).
pub fn icon_more_anim(p: &Painter, c: Pos2, s: f32, color: Color32, time: f32, h: f32) {
    for (i, dx) in [-s * 0.65, 0.0, s * 0.65].into_iter().enumerate() {
        let lift = -(time * 9.0 - i as f32 * 0.9).sin().max(0.0) * s * 0.35 * h;
        p.circle_filled(c + vec2(dx, lift), s * (0.18 + 0.05 * h), color);
    }
}

pub fn icon_search(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.8_f32, color);
    p.circle_stroke(c + vec2(-s * 0.2, -s * 0.2), s * 0.7, st);
    p.line_segment([c + vec2(s * 0.3, s * 0.3), c + vec2(s * 0.9, s * 0.9)], st);
}

pub fn icon_back(p: &Painter, c: Pos2, s: f32, color: Color32, right: bool) {
    let d = if right { -1.0 } else { 1.0 };
    p.add(epaint::PathShape::line(
        vec![c + vec2(s * 0.4 * d, -s), c + vec2(-s * 0.4 * d, 0.0), c + vec2(s * 0.4 * d, s)],
        Stroke::new(2.0_f32, color),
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
    // Segoe UI is the closest thing on Windows to Apple's SF Pro; make it the primary UI font.
    if let Ok(bytes) = std::fs::read(dir.join("segoeui.ttf")) {
        fonts.font_data.insert("sys-segoe".to_string(), Arc::new(egui::FontData::from_owned(bytes)));
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            list.insert(0, "sys-segoe".to_string());
        }
    }
    // Bold weight for titles (egui's `strong()` only recolours): its own font family.
    if let Ok(bytes) = std::fs::read(dir.join("segoeuib.ttf")) {
        fonts.font_data.insert("sys-segoe-bold".to_string(), Arc::new(egui::FontData::from_owned(bytes)));
        let mut list = vec!["sys-segoe-bold".to_string()];
        list.extend(fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
        fonts.families.insert(egui::FontFamily::Name("bold".into()), list);
    } else {
        let list = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        fonts.families.insert(egui::FontFamily::Name("bold".into()), list);
    }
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

/// Bold UI font (Segoe UI Bold) for titles.
pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

// ───────────────────────────── animation helpers ─────────────────────────────

/// A 0..1 value that eases toward `on`, plus a "bump" (0 at rest, 1 mid-flight) for a springy
/// scale. egui snaps to the target the first time it sees an id, so nothing animates on page load.
pub fn toggle_anim(ctx: &egui::Context, id: egui::Id, on: bool, secs: f32) -> (f32, f32) {
    let t = ctx.animate_bool_with_time(id, on, secs);
    (t, (t * std::f32::consts::PI).sin())
}

pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Play ⇄ pause: the triangle splits into two bars (and back) instead of swapping.
pub fn icon_play_pause(p: &Painter, c: Pos2, s: f32, color: Color32, t: f32) {
    // Each shape is two quads; play = triangle cut at x = 0.1, pause = two bars.
    let play: [[(f32, f32); 4]; 2] = [
        [(-0.7, -1.0), (0.1, -0.5), (0.1, 0.5), (-0.7, 1.0)],
        // starts a little inside the first quad so no hairline shows between the two halves
        [(-0.1, -0.5625), (0.9, 0.0), (0.9, 0.0), (-0.1, 0.5625)],
    ];
    let pause: [[(f32, f32); 4]; 2] = [
        [(-0.8, -1.0), (-0.2, -1.0), (-0.2, 1.0), (-0.8, 1.0)],
        [(0.2, -1.0), (0.8, -1.0), (0.8, 1.0), (0.2, 1.0)],
    ];
    let t = ease_out(t);
    let nudge = (1.0 - t) * s * 0.1; // the triangle's centre of mass sits a little right
    for q in 0..2 {
        let pts: Vec<Pos2> = (0..4)
            .map(|i| {
                let (ax, ay) = play[q][i];
                let (bx, by) = pause[q][i];
                c + vec2((ax + (bx - ax) * t) * s + nudge, (ay + (by - ay) * t) * s)
            })
            .collect();
        p.add(epaint::PathShape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// A heart that pops when toggled and throws a few sparks when it becomes liked.
pub fn heart_anim(ui: &egui::Ui, id: egui::Id, c: Pos2, s: f32, liked: bool, on: Color32, off: Color32) {
    let (t, bump) = toggle_anim(ui.ctx(), id.with("heart"), liked, 0.3);
    let p = ui.painter();
    icon_heart(p, c, s * (1.0 + 0.45 * bump), mix(off, on, t), t > 0.4);
    if liked && t < 0.97 {
        for k in 0..6 {
            let a = k as f32 / 6.0 * std::f32::consts::TAU + 0.4;
            let r = s * (1.1 + 1.9 * ease_out(t));
            p.circle_filled(c + vec2(a.cos(), a.sin()) * r, 1.8 * (1.0 - t) + 0.5, with_alpha(on, ((1.0 - t) * 230.0) as u8));
        }
    }
}

/// Hover / press state of a button as smooth 0..1 values.
pub struct Fx {
    /// hover
    pub h: f32,
    /// pressed
    pub p: f32,
    /// icon scale: grows on hover, squeezes while pressed
    pub sc: f32,
}

pub fn fx(ui: &egui::Ui, resp: &egui::Response) -> Fx {
    let h = ui.ctx().animate_bool_with_time(resp.id.with("fx-h"), resp.hovered(), 0.14);
    let p = ui.ctx().animate_bool_with_time(resp.id.with("fx-p"), resp.is_pointer_button_down_on(), 0.07);
    Fx { h, p, sc: 1.0 + 0.18 * h - 0.2 * p }
}

/// Round hover disc behind an icon, plus an expanding ring when it is clicked.
pub fn halo(ui: &egui::Ui, resp: &egui::Response, f: &Fx, c: Pos2, r: f32, col: Color32) {
    let p = ui.painter();
    if f.h > 0.01 {
        let rad = r * (0.78 + 0.22 * f.h) * (1.0 - 0.1 * f.p);
        p.circle_filled(c, rad, with_alpha(col, (col.a() as f32 * f.h) as u8));
    }
    ripple(ui, resp, c, r);
}

/// Rounded-rect plate for toggle buttons: faint on hover, solid while `active_t` is up.
pub fn plate(ui: &egui::Ui, resp: &egui::Response, f: &Fx, rect: Rect, radius: u8, hover: Color32, active: Color32, active_t: f32) {
    let p = ui.painter();
    let r = rect.expand(0.8 * f.h - 1.2 * f.p);
    if f.h > 0.01 && active_t < 0.99 {
        p.rect_filled(r, CornerRadius::same(radius), with_alpha(hover, (hover.a() as f32 * f.h * (1.0 - active_t)) as u8));
    }
    if active_t > 0.01 {
        p.rect_filled(r, CornerRadius::same(radius), with_alpha(active, (active.a() as f32 * active_t) as u8));
    }
    ripple(ui, resp, rect.center(), rect.height() * 0.5);
}

/// A thin ring that grows and fades from the centre for ~0.45 s after a click.
pub fn ripple(ui: &egui::Ui, resp: &egui::Response, c: Pos2, r: f32) {
    let now = ui.input(|i| i.time);
    let key = resp.id.with("ripple");
    if resp.clicked() {
        ui.data_mut(|d| d.insert_temp(key, now));
    }
    if let Some(t0) = ui.data(|d| d.get_temp::<f64>(key)) {
        let age = ((now - t0) / 0.45) as f32;
        if (0.0..1.0).contains(&age) {
            let e = ease_out(age);
            ui.painter().circle_stroke(c, r * (0.85 + 0.75 * e), Stroke::new(1.6_f32, with_alpha(Color32::WHITE, ((1.0 - age) * 110.0) as u8)));
            ui.ctx().request_repaint();
        }
    }
}
