//! Thumbnail cache: downloads and decodes on worker threads, uploads textures from them.

use eframe::egui::{self, Color32, TextureHandle, TextureOptions};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

enum Slot {
    Loading,
    Ready(TextureHandle, Color32, Color32),
    Failed,
}

type Done = (String, Option<(TextureHandle, Color32, Color32)>);

pub struct ImageCache {
    slots: RefCell<HashMap<String, Slot>>,
    req: Sender<String>,
    done: Receiver<Done>,
}

impl ImageCache {
    pub fn new(http: reqwest::blocking::Client, ctx: egui::Context) -> Self {
        let (req, req_rx) = channel::<String>();
        let (done_tx, done) = channel::<Done>();
        let req_rx = Arc::new(Mutex::new(req_rx));
        for i in 0..4 {
            let (http, ctx, rx, tx) = (http.clone(), ctx.clone(), req_rx.clone(), done_tx.clone());
            std::thread::Builder::new()
                .name(format!("img-{i}"))
                .spawn(move || loop {
                    let url = match rx.lock().unwrap().recv() {
                        Ok(u) => u,
                        Err(_) => return,
                    };
                    let result = fetch(&http, &ctx, &url);
                    let _ = tx.send((url, result));
                    ctx.request_repaint();
                })
                .ok();
        }
        Self { slots: RefCell::new(HashMap::new()), req, done }
    }

    /// Pull finished downloads into the slot table. Call once per frame.
    pub fn pump(&self) {
        let mut slots = self.slots.borrow_mut();
        while let Ok((url, res)) = self.done.try_recv() {
            slots.insert(url, match res {
                Some((t, c, v)) => Slot::Ready(t, c, v),
                None => Slot::Failed,
            });
        }
    }

    /// The artwork's vivid colour (for the Now Playing glow), if the image is already loaded.
    pub fn vivid(&self, url: &str) -> Option<Color32> {
        match self.slots.borrow().get(url) {
            Some(Slot::Ready(_, _, v)) => Some(*v),
            _ => None,
        }
    }

    /// The texture and its (greyscale) average colour if loaded; starts the download otherwise.
    pub fn get(&self, url: &str) -> Option<(TextureHandle, Color32)> {
        let mut slots = self.slots.borrow_mut();
        match slots.get(url) {
            Some(Slot::Ready(t, c, _)) => Some((t.clone(), *c)),
            Some(_) => None,
            None => {
                slots.insert(url.to_string(), Slot::Loading);
                let _ = self.req.send(url.to_string());
                None
            }
        }
    }
}

fn fetch(http: &reqwest::blocking::Client, ctx: &egui::Context, url: &str) -> Option<(TextureHandle, Color32, Color32)> {
    let bytes = http
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .bytes()
        .ok()?;
    let mut img = image::load_from_memory(&bytes).ok()?;
    if img.width() > 640 || img.height() > 640 {
        img = img.resize(640, 640, image::imageops::FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);

    // Average colour of the centre square, for page tinting.
    let small = image::imageops::resize(&rgba, 8, 8, image::imageops::FilterType::Triangle);
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for px in small.pixels() {
        r += px[0] as u32;
        g += px[1] as u32;
        b += px[2] as u32;
    }
    // Monochrome theme: keep only the brightness of the artwork, never its colour.
    let lum = ((r * 30 + g * 59 + b * 11) / 100 / 64) as u8;
    let avg = Color32::from_rgb(lum, lum, lum);

    // A vivid version of the average (more saturated, brightness normalised) for the Now Playing glow.
    let (ar, ag, ab) = ((r / 64) as f32, (g / 64) as f32, (b / 64) as f32);
    let m = (ar + ag + ab) / 3.0;
    let boost = |c: f32| m + (c - m) * 1.7;
    let (vr, vg, vb) = (boost(ar).max(0.0), boost(ag).max(0.0), boost(ab).max(0.0));
    let top = vr.max(vg).max(vb).max(1.0);
    let k = 215.0 / top;
    let vivid = Color32::from_rgb((vr * k).min(255.0) as u8, (vg * k).min(255.0) as u8, (vb * k).min(255.0) as u8);

    let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
    Some((ctx.load_texture(url, ci, TextureOptions::LINEAR), avg, vivid))
}
