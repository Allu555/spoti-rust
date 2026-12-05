//! Audio engine: symphonia decodes (AAC/MP4 and friends) on a worker thread into a
//! ring buffer; a cpal output stream drains it. Everything the UI needs is a cheap,
//! non-blocking call on [`Player`].

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Playing,
    Paused,
    /// The track played to its end. Cleared by the next `load`.
    Ended,
    /// Decoding failed; see [`Player::take_error`].
    Failed,
}

impl State {
    fn from_u8(v: u8) -> State {
        match v {
            1 => State::Playing,
            2 => State::Paused,
            3 => State::Ended,
            4 => State::Failed,
            _ => State::Idle,
        }
    }
}

enum Cmd {
    Load { data: Arc<Vec<u8>>, start: f64, autoplay: bool, fade: f32 },
    Play,
    Pause,
    Seek(f64),
    Stop,
    Quit,
}

#[derive(Default)]
struct Ring {
    buf: VecDeque<f32>,
    consumed_frames: u64,
    base_secs: f64,
    /// The decoder has pushed its last sample.
    done: bool,
    /// Tail of the previous track (interleaved) that is fading out underneath the new one.
    fade: VecDeque<f32>,
    fade_total: usize,
    fade_pos: usize,
}

pub const EQ_BANDS: usize = 10;
pub const EQ_FREQS: [f32; EQ_BANDS] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

struct Shared {
    ring: Mutex<Ring>,
    /// Bumped by every load and seek; stale decoder threads notice and quit.
    decode_gen: AtomicU64,
    /// Bumped by every load only.
    track_gen: AtomicU64,
    paused: AtomicBool,
    loaded: AtomicBool,
    volume: AtomicU32,
    duration_ms: AtomicU64,
    state: AtomicU8,
    stream_error: AtomicBool,
    dev_rate: AtomicU32,
    dev_channels: AtomicU32,
    error: Mutex<Option<String>>,
    /// Crossfade length in ms (0 = off). Only used to size the decode-ahead buffer.
    xfade_ms: AtomicU32,
    eq_on: AtomicBool,
    eq_gains: [AtomicU32; EQ_BANDS],
    eq_gen: AtomicU32,
    /// Loudness of what is being played right now (f32 bits): the bass band, and everything.
    lvl_bass: AtomicU32,
    lvl_full: AtomicU32,
}

impl Shared {
    fn new() -> Shared {
        Shared {
            ring: Mutex::new(Ring::default()),
            decode_gen: AtomicU64::new(0),
            track_gen: AtomicU64::new(0),
            paused: AtomicBool::new(true),
            loaded: AtomicBool::new(false),
            volume: AtomicU32::new(1.0f32.to_bits()),
            duration_ms: AtomicU64::new(0),
            state: AtomicU8::new(State::Idle as u8),
            stream_error: AtomicBool::new(false),
            dev_rate: AtomicU32::new(48000),
            dev_channels: AtomicU32::new(2),
            error: Mutex::new(None),
            xfade_ms: AtomicU32::new(0),
            eq_on: AtomicBool::new(false),
            eq_gains: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
            eq_gen: AtomicU32::new(1),
            lvl_bass: AtomicU32::new(0),
            lvl_full: AtomicU32::new(0),
        }
    }
    fn set_state(&self, s: State) {
        self.state.store(s as u8, Ordering::SeqCst);
    }
    fn state(&self) -> State {
        State::from_u8(self.state.load(Ordering::SeqCst))
    }
    fn fail(&self, msg: String) {
        *self.error.lock().unwrap() = Some(msg);
        self.set_state(State::Failed);
    }
}

pub struct Player {
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
}

impl Player {
    pub fn new() -> Result<Player> {
        let shared = Arc::new(Shared::new());
        let (tx, rx) = channel();
        let (ready_tx, ready_rx) = channel::<Result<()>>();
        let s2 = shared.clone();
        std::thread::Builder::new()
            .name("audio-control".into())
            .spawn(move || control_thread(s2, rx, ready_tx))?;
        ready_rx.recv().map_err(|_| anyhow!("audio thread died"))??;
        Ok(Player { tx, shared })
    }

    /// Start playing `data` (a complete audio file) at `start` seconds.
    pub fn load(&self, data: Arc<Vec<u8>>, start: f64, autoplay: bool) {
        let _ = self.tx.send(Cmd::Load { data, start, autoplay, fade: 0.0 });
    }
    /// Like [`load`](Self::load), but the audio still buffered from the current track
    /// (up to `fade_secs`) fades out while the new one fades in.
    pub fn load_crossfade(&self, data: Arc<Vec<u8>>, start: f64, fade_secs: f32) {
        let _ = self.tx.send(Cmd::Load { data, start, autoplay: true, fade: fade_secs });
    }
    /// Crossfade length in seconds (0 = off).
    pub fn set_crossfade(&self, secs: f32) {
        self.shared.xfade_ms.store((secs.max(0.0) * 1000.0) as u32, Ordering::Relaxed);
    }
    /// 10-band equaliser: gains in dB (clamped to ±12) for [`EQ_FREQS`].
    pub fn set_eq(&self, on: bool, gains: [f32; EQ_BANDS]) {
        for (a, g) in self.shared.eq_gains.iter().zip(gains) {
            a.store(g.clamp(-12.0, 12.0).to_bits(), Ordering::Relaxed);
        }
        self.shared.eq_on.store(on, Ordering::Relaxed);
        self.shared.eq_gen.fetch_add(1, Ordering::Relaxed);
    }
    pub fn play(&self) {
        let _ = self.tx.send(Cmd::Play);
    }
    pub fn pause(&self) {
        let _ = self.tx.send(Cmd::Pause);
    }
    pub fn toggle(&self) {
        match self.state() {
            State::Playing => self.pause(),
            _ => self.play(),
        }
    }
    pub fn seek(&self, secs: f64) {
        let _ = self.tx.send(Cmd::Seek(secs.max(0.0)));
    }
    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }
    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
    }
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.shared.volume.load(Ordering::Relaxed))
    }
    pub fn state(&self) -> State {
        self.shared.state()
    }
    /// Increments on every `load`. Lets callers ignore an `Ended` from a previous track.
    pub fn track_generation(&self) -> u64 {
        self.shared.track_gen.load(Ordering::SeqCst)
    }
    /// Playback position in seconds.
    pub fn position(&self) -> f64 {
        let rate = self.shared.dev_rate.load(Ordering::Relaxed).max(1) as f64;
        let r = self.shared.ring.lock().unwrap();
        r.base_secs + r.consumed_frames as f64 / rate
    }
    /// Track length in seconds, 0 if unknown.
    pub fn duration(&self) -> f64 {
        self.shared.duration_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }
    /// Loudness of the audio being output right now, `(bass, overall)`, as RMS 0..1. Decays when
    /// nothing plays. Meant for visuals that follow the beat.
    pub fn levels(&self) -> (f32, f32) {
        (
            f32::from_bits(self.shared.lvl_bass.load(Ordering::Relaxed)),
            f32::from_bits(self.shared.lvl_full.load(Ordering::Relaxed)),
        )
    }
    /// Sample rate of the output device (Hz).
    pub fn device_rate(&self) -> u32 {
        self.shared.dev_rate.load(Ordering::Relaxed)
    }
    pub fn take_error(&self) -> Option<String> {
        self.shared.error.lock().unwrap().take()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
    }
}

// ───────────────────────────── output stream ─────────────────────────────

fn build_stream(shared: &Arc<Shared>) -> Result<cpal::Stream> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or_else(|| anyhow!("no audio output device"))?;
    let cfg = device.default_output_config()?;
    let rate = cfg.sample_rate().0;
    let channels = cfg.channels() as usize;
    shared.dev_rate.store(rate, Ordering::SeqCst);
    shared.dev_channels.store(channels as u32, Ordering::SeqCst);
    shared.stream_error.store(false, Ordering::SeqCst);
    let config: cpal::StreamConfig = cfg.clone().into();
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => make_stream::<f32>(&device, &config, shared.clone())?,
        cpal::SampleFormat::I16 => make_stream::<i16>(&device, &config, shared.clone())?,
        cpal::SampleFormat::U16 => make_stream::<u16>(&device, &config, shared.clone())?,
        other => return Err(anyhow!("unsupported output sample format {other:?}")),
    };
    stream.play()?;
    Ok(stream)
}

fn make_stream<T>(device: &cpal::Device, config: &cpal::StreamConfig, shared: Arc<Shared>) -> Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let channels = config.channels as usize;
    let step = 1.0 / (config.sample_rate.0 as f32 * 0.02); // 20 ms gain ramp
    let mut gain = 0.0f32;
    let mut scratch: Vec<f32> = Vec::new();
    let mut eq = Eq::new(channels, config.sample_rate.0 as f32);
    let err_shared = shared.clone();
    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            scratch.clear();
            scratch.resize(data.len(), 0.0);
            fill(&shared, &mut scratch, channels, &mut gain, step, &mut eq);
            for (o, s) in data.iter_mut().zip(scratch.iter()) {
                *o = T::from_sample(*s);
            }
        },
        move |e| {
            eprintln!("audio stream error: {e}");
            err_shared.stream_error.store(true, Ordering::SeqCst);
        },
        None,
    )?;
    Ok(stream)
}

/// Ten peaking filters in series (RBJ cookbook), per channel.
struct Eq {
    channels: usize,
    rate: f32,
    coef: [[f32; 5]; EQ_BANDS], // b0 b1 b2 a1 a2 (normalised)
    active: [bool; EQ_BANDS],
    z: Vec<[[f32; 2]; EQ_BANDS]>,
    preamp: f32,
    seen_gen: u32,
    on: bool,
    /// one-pole low-pass (~150 Hz) used to measure the bass
    lp: f32,
    lp_a: f32,
}

impl Eq {
    fn new(channels: usize, rate: f32) -> Self {
        Eq {
            channels,
            rate,
            coef: [[0.0; 5]; EQ_BANDS],
            active: [false; EQ_BANDS],
            z: vec![[[0.0; 2]; EQ_BANDS]; channels],
            preamp: 1.0,
            seen_gen: 0,
            on: false,
            lp: 0.0,
            lp_a: 1.0 - (-2.0 * std::f32::consts::PI * 150.0 / rate).exp(),
        }
    }

    fn refresh(&mut self, shared: &Shared) {
        let gen = shared.eq_gen.load(Ordering::Relaxed);
        if gen == self.seen_gen {
            return;
        }
        self.seen_gen = gen;
        self.on = shared.eq_on.load(Ordering::Relaxed);
        let mut max_boost = 0.0f32;
        for b in 0..EQ_BANDS {
            let g = f32::from_bits(shared.eq_gains[b].load(Ordering::Relaxed));
            self.active[b] = self.on && g.abs() > 0.05 && EQ_FREQS[b] < self.rate * 0.45;
            if !self.active[b] {
                continue;
            }
            max_boost = max_boost.max(g);
            let a = 10f32.powf(g / 40.0);
            let w0 = 2.0 * std::f32::consts::PI * EQ_FREQS[b] / self.rate;
            let alpha = w0.sin() / (2.0 * 1.41);
            let cw = w0.cos();
            let a0 = 1.0 + alpha / a;
            self.coef[b] = [
                (1.0 + alpha * a) / a0,
                -2.0 * cw / a0,
                (1.0 - alpha * a) / a0,
                -2.0 * cw / a0,
                (1.0 - alpha / a) / a0,
            ];
        }
        // headroom so boosted bands don't clip
        self.preamp = 10f32.powf(-max_boost / 20.0);
    }

    #[inline]
    fn process(&mut self, frame: &mut [f32]) {
        if !self.on {
            return;
        }
        for (c, s) in frame.iter_mut().enumerate().take(self.channels) {
            let mut x = *s * self.preamp;
            for b in 0..EQ_BANDS {
                if !self.active[b] {
                    continue;
                }
                let k = &self.coef[b];
                let z = &mut self.z[c][b];
                let y = k[0] * x + z[0];
                z[0] = k[1] * x - k[3] * y + z[1];
                z[1] = k[2] * x - k[4] * y;
                x = y;
            }
            *s = x;
        }
    }
}

fn fill(shared: &Shared, out: &mut [f32], channels: usize, gain: &mut f32, step: f32, eq: &mut Eq) {
    let paused = shared.paused.load(Ordering::Relaxed) || !shared.loaded.load(Ordering::Relaxed);
    let target = if paused { 0.0 } else { f32::from_bits(shared.volume.load(Ordering::Relaxed)) };
    eq.refresh(shared);
    let mut guard = shared.ring.lock().unwrap();
    let ring = &mut *guard;
    let (mut sum_b, mut sum_f, mut n_f) = (0.0f32, 0.0f32, 0u32);
    for frame in out.chunks_mut(channels) {
        *gain += (target - *gain).clamp(-step, step);
        if paused && *gain == 0.0 {
            continue; // silent and don't consume: position stays put
        }
        let have_new = ring.buf.len() >= channels;
        if ring.fade_pos < ring.fade_total && ring.fade.len() >= channels {
            // crossfade: old tail out, new track in (equal power)
            let t = ring.fade_pos as f32 / ring.fade_total as f32;
            let (go, gi) = ((t * std::f32::consts::FRAC_PI_2).cos(), (t * std::f32::consts::FRAC_PI_2).sin());
            for s in frame.iter_mut() {
                let o = ring.fade.pop_front().unwrap_or(0.0);
                let n = if have_new { ring.buf.pop_front().unwrap_or(0.0) } else { 0.0 };
                *s = o * go + n * gi;
            }
            if have_new {
                ring.consumed_frames += 1;
            }
            ring.fade_pos += 1;
            if ring.fade_pos >= ring.fade_total {
                ring.fade.clear();
            }
        } else if have_new {
            for s in frame.iter_mut() {
                *s = ring.buf.pop_front().unwrap_or(0.0);
            }
            ring.consumed_frames += 1;
        } else {
            continue;
        }
        // level meter (before volume and EQ, so the visuals don't die when you turn it down)
        let mono = frame.iter().sum::<f32>() / channels as f32;
        eq.lp += eq.lp_a * (mono - eq.lp);
        sum_b += eq.lp * eq.lp;
        sum_f += mono * mono;
        n_f += 1;
        eq.process(frame);
        for s in frame.iter_mut() {
            *s = (*s * *gain).clamp(-1.0, 1.0);
        }
    }
    let (new_b, new_f) = if n_f > 0 { ((sum_b / n_f as f32).sqrt(), (sum_f / n_f as f32).sqrt()) } else { (0.0, 0.0) };
    for (slot, new) in [(&shared.lvl_bass, new_b), (&shared.lvl_full, new_f)] {
        let prev = f32::from_bits(slot.load(Ordering::Relaxed));
        slot.store(new.max(prev * 0.85).to_bits(), Ordering::Relaxed);
    }
    if ring.done && ring.buf.is_empty() && shared.loaded.load(Ordering::Relaxed) && shared.state() == State::Playing {
        shared.set_state(State::Ended);
    }
}

// ───────────────────────────── control thread ─────────────────────────────

fn control_thread(shared: Arc<Shared>, rx: Receiver<Cmd>, ready: Sender<Result<()>>) {
    let mut stream = match build_stream(&shared) {
        Ok(s) => {
            let _ = ready.send(Ok(()));
            Some(s)
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let mut data: Option<Arc<Vec<u8>>> = None;

    let start_decode = |data: &Arc<Vec<u8>>, start: f64, shared: &Arc<Shared>| {
        let gen = shared.decode_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let data = data.clone();
        let shared = shared.clone();
        let _ = std::thread::Builder::new().name("audio-decode".into()).spawn(move || {
            if let Err(e) = decode(&data, start, gen, &shared) {
                if shared.decode_gen.load(Ordering::SeqCst) == gen {
                    shared.fail(format!("{e:#}"));
                }
            }
        });
    };

    loop {
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(Cmd::Load { data: d, start, autoplay, fade }) => {
                shared.track_gen.fetch_add(1, Ordering::SeqCst);
                shared.duration_ms.store(0, Ordering::SeqCst);
                {
                    let ch = shared.dev_channels.load(Ordering::SeqCst).max(1) as usize;
                    let rate = shared.dev_rate.load(Ordering::SeqCst) as f32;
                    let mut r = shared.ring.lock().unwrap();
                    let mut next = Ring { base_secs: start, ..Default::default() };
                    // Keep what is still buffered of the old track as the fade-out tail.
                    if fade > 0.0 && shared.state() == State::Playing && !shared.paused.load(Ordering::SeqCst) {
                        let frames = (r.buf.len() / ch).min((fade * rate) as usize);
                        if frames as f32 > rate * 0.3 {
                            next.fade = r.buf.drain(..frames * ch).collect();
                            next.fade_total = frames;
                        }
                    }
                    *r = next;
                }
                shared.paused.store(!autoplay, Ordering::SeqCst);
                shared.loaded.store(true, Ordering::SeqCst);
                shared.set_state(if autoplay { State::Playing } else { State::Paused });
                start_decode(&d, start, &shared);
                data = Some(d);
            }
            Ok(Cmd::Play) => {
                if shared.loaded.load(Ordering::SeqCst) {
                    if shared.state() == State::Ended {
                        if let Some(d) = &data {
                            reset_ring(&shared, 0.0);
                            start_decode(d, 0.0, &shared);
                        }
                    }
                    shared.paused.store(false, Ordering::SeqCst);
                    shared.set_state(State::Playing);
                }
            }
            Ok(Cmd::Pause) => {
                if shared.loaded.load(Ordering::SeqCst) && shared.state() == State::Playing {
                    shared.paused.store(true, Ordering::SeqCst);
                    shared.set_state(State::Paused);
                }
            }
            Ok(Cmd::Seek(t)) => {
                if let Some(d) = &data {
                    reset_ring(&shared, t);
                    if shared.state() == State::Ended {
                        shared.set_state(State::Playing);
                        shared.paused.store(false, Ordering::SeqCst);
                    }
                    start_decode(d, t, &shared);
                }
            }
            Ok(Cmd::Stop) => {
                shared.decode_gen.fetch_add(1, Ordering::SeqCst);
                shared.loaded.store(false, Ordering::SeqCst);
                shared.paused.store(true, Ordering::SeqCst);
                reset_ring(&shared, 0.0);
                shared.set_state(State::Idle);
                data = None;
            }
            Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }

        // Output device went away (headphones unplugged, default changed): rebuild on the
        // new default device and resume from where we were.
        if shared.stream_error.load(Ordering::SeqCst) {
            let pos = {
                let rate = shared.dev_rate.load(Ordering::Relaxed).max(1) as f64;
                let r = shared.ring.lock().unwrap();
                r.base_secs + r.consumed_frames as f64 / rate
            };
            drop(stream.take());
            match build_stream(&shared) {
                Ok(s) => {
                    stream = Some(s);
                    if let Some(d) = &data {
                        reset_ring(&shared, pos);
                        start_decode(d, pos, &shared);
                    }
                }
                Err(e) => {
                    shared.stream_error.store(false, Ordering::SeqCst);
                    shared.fail(format!("audio device lost: {e:#}"));
                }
            }
        }
    }
}

fn reset_ring(shared: &Shared, base: f64) {
    let mut r = shared.ring.lock().unwrap();
    *r = Ring { base_secs: base, ..Default::default() };
}

// ───────────────────────────── decoding ─────────────────────────────

struct MemSource {
    data: Arc<Vec<u8>>,
    pos: u64,
}
impl Read for MemSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let start = (self.pos as usize).min(self.data.len());
        let n = (self.data.len() - start).min(buf.len());
        buf[..n].copy_from_slice(&self.data[start..start + n]);
        self.pos += n as u64;
        Ok(n)
    }
}
impl Seek for MemSource {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let new = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => self.data.len() as i64 + d,
            SeekFrom::Current(d) => self.pos as i64 + d,
        };
        if new < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "negative seek"));
        }
        self.pos = new as u64;
        Ok(self.pos)
    }
}
impl MediaSource for MemSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.data.len() as u64)
    }
}

/// Linear-interpolation resampler working on interleaved frames.
struct Resampler {
    ratio: f64, // input frames consumed per output frame
    channels: usize,
    pos: f64,
    buf: Vec<f32>, // interleaved input not yet fully consumed
}

impl Resampler {
    fn new(src: u32, dst: u32, channels: usize) -> Self {
        Self { ratio: src as f64 / dst as f64, channels, pos: 0.0, buf: Vec::new() }
    }
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.ratio - 1.0).abs() < 1e-9 {
            out.extend_from_slice(input);
            return;
        }
        let ch = self.channels;
        self.buf.extend_from_slice(input);
        let frames = self.buf.len() / ch;
        while frames >= 2 && self.pos + 1.0 < frames as f64 {
            let i = self.pos as usize;
            let f = (self.pos - i as f64) as f32;
            for c in 0..ch {
                let a = self.buf[i * ch + c];
                let b = self.buf[(i + 1) * ch + c];
                out.push(a + (b - a) * f);
            }
            self.pos += self.ratio;
        }
        let used = (self.pos as usize).min(frames.saturating_sub(1));
        self.buf.drain(..used * ch);
        self.pos -= used as f64;
    }
}

/// Map `src_ch` interleaved channels onto `dst_ch`.
fn remap(input: &[f32], src_ch: usize, dst_ch: usize, out: &mut Vec<f32>) {
    if src_ch == dst_ch {
        out.extend_from_slice(input);
        return;
    }
    for frame in input.chunks_exact(src_ch) {
        match (src_ch, dst_ch) {
            (1, n) => out.extend(std::iter::repeat(frame[0]).take(n)),
            (2, 1) => out.push((frame[0] + frame[1]) * 0.5),
            (_, 1) => out.push(frame.iter().sum::<f32>() / src_ch as f32),
            (s, d) => {
                for c in 0..d {
                    out.push(if c < s && c < 2 { frame[c] } else if c < s { frame[c] } else { 0.0 });
                }
            }
        }
    }
}

fn decode(data: &Arc<Vec<u8>>, start: f64, gen: u64, shared: &Arc<Shared>) -> Result<()> {
    let alive = || shared.decode_gen.load(Ordering::SeqCst) == gen;
    let dst_rate = shared.dev_rate.load(Ordering::SeqCst);
    let dst_ch = shared.dev_channels.load(Ordering::SeqCst) as usize;

    let mss = MediaSourceStream::new(Box::new(MemSource { data: data.clone(), pos: 0 }), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("m4a");
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| anyhow!("unrecognised audio container: {e}"))?;
    let mut format = probed.format;
    let track = format.default_track().ok_or_else(|| anyhow!("no audio track"))?.clone();
    let src_rate = track.codec_params.sample_rate.ok_or_else(|| anyhow!("unknown sample rate"))?;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("no decoder for this codec: {e}"))?;

    if let Some(n) = track.codec_params.n_frames {
        shared.duration_ms.store((n as f64 / src_rate as f64 * 1000.0) as u64, Ordering::SeqCst);
    }

    let mut actual = 0.0;
    if start > 0.05 {
        let to = SeekTo::Time { time: Time::from(start), track_id: Some(track.id) };
        match format.seek(SeekMode::Accurate, to) {
            Ok(s) => {
                actual = s.actual_ts as f64 / src_rate as f64;
                decoder.reset();
            }
            Err(SymError::SeekError(_)) => {} // past the end: start from the top
            Err(e) => return Err(anyhow!("seek failed: {e}")),
        }
    }

    {
        let mut r = shared.ring.lock().unwrap();
        if !alive() {
            return Ok(());
        }
        r.buf.clear();
        r.consumed_frames = 0;
        r.base_secs = actual;
        r.done = false;
    }

    // ~2 s buffered, or more when a crossfade needs the whole tail of this track in memory
    let ahead = (shared.xfade_ms.load(Ordering::Relaxed) as f64 / 1000.0 + 1.5).max(2.0);
    let high_water = (dst_rate as f64 * ahead) as usize * dst_ch;
    let mut resampler: Option<Resampler> = None;
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let (mut mapped, mut resampled) = (Vec::new(), Vec::new());

    loop {
        if !alive() {
            return Ok(());
        }
        if shared.ring.lock().unwrap().buf.len() > high_water {
            std::thread::sleep(Duration::from_millis(8));
            continue;
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(anyhow!("read error: {e}")),
        };
        if packet.track_id() != track.id {
            continue;
        }
        // The first packet after a seek may be a partial frame: tolerate decode errors.
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(anyhow!("decode error: {e}")),
        };
        let spec = *decoded.spec();
        let sb = sample_buf.get_or_insert_with(|| SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        sb.copy_interleaved_ref(decoded);
        let src_ch = spec.channels.count();

        mapped.clear();
        remap(sb.samples(), src_ch, dst_ch, &mut mapped);
        resampled.clear();
        resampler
            .get_or_insert_with(|| Resampler::new(spec.rate, dst_rate, dst_ch))
            .process(&mapped, &mut resampled);

        let mut r = shared.ring.lock().unwrap();
        if !alive() {
            return Ok(());
        }
        r.buf.extend(resampled.iter().copied());
    }

    let mut r = shared.ring.lock().unwrap();
    if alive() {
        r.done = true;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    fn run_eq(shared: &Shared, freq: f32) -> (f32, f32) {
        let rate = 48000.0;
        let mut eq = Eq::new(1, rate);
        eq.refresh(shared);
        let input: Vec<f32> = (0..48000).map(|i| 0.1 * (2.0 * std::f32::consts::PI * freq * i as f32 / rate).sin()).collect();
        let mut out = input.clone();
        for s in out.chunks_mut(1) {
            eq.process(s);
        }
        (rms(&input[24000..]), rms(&out[24000..]))
    }

    #[test]
    fn eq_boosts_its_band_and_leaves_others() {
        let shared = Shared::new();
        let mut g = [0.0f32; EQ_BANDS];
        g[5] = 12.0; // 1 kHz
        for (a, v) in shared.eq_gains.iter().zip(g) {
            a.store(v.to_bits(), Ordering::Relaxed);
        }
        shared.eq_on.store(true, Ordering::Relaxed);
        shared.eq_gen.fetch_add(1, Ordering::Relaxed);
        let (i, o) = run_eq(&shared, 1000.0);
        // +12 dB band with the matching -12 dB preamp: the band itself ends up ~unchanged...
        assert!((o / i - 1.0).abs() < 0.1, "band gain after preamp: {}", o / i);
        // ...while everything far from it drops by the preamp.
        let (i, o) = run_eq(&shared, 100.0);
        assert!(o / i < 0.35, "far band should be attenuated by preamp: {}", o / i);
    }

    #[test]
    fn eq_off_is_transparent() {
        let shared = Shared::new();
        let (i, o) = run_eq(&shared, 1000.0);
        assert!((o - i).abs() < 1e-6);
    }
}
