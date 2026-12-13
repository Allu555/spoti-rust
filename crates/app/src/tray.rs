//! System tray icon: lets the app keep playing with its window closed, with
//! Show / Play-Pause / Next / Previous / Quit in the tray menu.
//!
//! Showing the window again goes straight through Win32, not through egui: a hidden
//! window may get no frames, so nothing egui-side would ever run to un-hide it.

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW};

pub enum TrayCmd {
    Toggle,
    Next,
    Prev,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    rx: Receiver<TrayCmd>,
    play: MenuItem,
    hwnd: isize,
    hidden: Arc<AtomicBool>,
    shown_playing: Option<bool>,
    shown_tip: String,
}

fn show_window(hwnd: isize) {
    unsafe {
        ShowWindow(hwnd as _, SW_SHOW);
        ShowWindow(hwnd as _, SW_RESTORE);
        SetForegroundWindow(hwnd as _);
    }
}

impl Tray {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let hwnd = match cc.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => h.hwnd.get(),
            _ => return None,
        };
        let ctx = cc.egui_ctx.clone();

        let menu = Menu::new();
        let open = MenuItem::new("Open Spot-Rust", true, None);
        let play = MenuItem::new("Play", true, None);
        let next = MenuItem::new("Next", true, None);
        let prev = MenuItem::new("Previous", true, None);
        let quit = MenuItem::new("Quit", true, None);
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &play, &next, &prev, &PredefinedMenuItem::separator(), &quit]).ok()?;

        let (tx, rx) = channel::<TrayCmd>();
        let ids: [(MenuId, u8); 5] = [(open.id().clone(), 0), (play.id().clone(), 1), (next.id().clone(), 2), (prev.id().clone(), 3), (quit.id().clone(), 4)];
        let (mtx, mctx) = (tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let Some((_, which)) = ids.iter().find(|(id, _)| *id == e.id) else { return };
            send(&mtx, &mctx, hwnd, *which);
        }));
        let (ttx, tctx) = (tx, ctx.clone());
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            // a plain left click brings the window back
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                send(&ttx, &tctx, hwnd, 0);
            }
        }));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Spot-Rust")
            .with_icon(load_icon()?)
            .build()
            .ok()?;

        // A hidden window may stop getting frames; nudge it so the "song ended -> next" logic still runs.
        let hidden = Arc::new(AtomicBool::new(false));
        let (h2, c2) = (hidden.clone(), ctx);
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if h2.load(Ordering::Relaxed) {
                c2.request_repaint();
            }
        });
        Some(Self { icon, rx, play, hwnd, hidden, shown_playing: None, shown_tip: String::new() })
    }

    pub fn poll(&self) -> Vec<TrayCmd> {
        self.rx.try_iter().collect()
    }

    pub fn hide_window(&self) {
        self.hidden.store(true, Ordering::Relaxed);
        unsafe {
            ShowWindow(self.hwnd as _, SW_HIDE);
        }
    }

    pub fn note_shown(&self) {
        self.hidden.store(false, Ordering::Relaxed);
    }

    /// Keep the menu's Play/Pause label and the hover tooltip current.
    pub fn sync(&mut self, playing: bool, tip: &str) {
        if self.shown_playing != Some(playing) {
            self.shown_playing = Some(playing);
            self.play.set_text(if playing { "Pause" } else { "Play" });
        }
        if self.shown_tip != tip {
            self.shown_tip = tip.to_string();
            let _ = self.icon.set_tooltip(Some(if tip.is_empty() { "Spot-Rust" } else { tip }));
        }
    }
}

fn send(tx: &Sender<TrayCmd>, ctx: &egui::Context, hwnd: isize, which: u8) {
    match which {
        0 => show_window(hwnd),
        1 => {
            let _ = tx.send(TrayCmd::Toggle);
        }
        2 => {
            let _ = tx.send(TrayCmd::Next);
        }
        3 => {
            let _ = tx.send(TrayCmd::Prev);
        }
        _ => {
            // bring the window back first so it can run its normal shutdown
            show_window(hwnd);
            let _ = tx.send(TrayCmd::Quit);
        }
    }
    ctx.request_repaint();
}

fn load_icon() -> Option<Icon> {
    let img = image::load_from_memory(include_bytes!("../../../assets/logo.png")).ok()?;
    let rgba = img.resize(32, 32, image::imageops::FilterType::Lanczos3).to_rgba8();
    Icon::from_rgba(rgba.to_vec(), rgba.width(), rgba.height()).ok()
}
