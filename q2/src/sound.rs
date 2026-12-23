//! The game's sound: events from the core, a mixer, and the Q2's output.
//!
//! Q2 Pod's `audio=2` rules: the music has the sound until the game asks for
//! it in a file; the answer names the output; "music" gives it back.
use crate::media::{self, Aac, Pcm};
use litewheel_core::sys::eapp::{EappAudioEvent, AUDIO_EVENT_MUSIC, AUDIO_EVENT_MUSIC_PAUSE, AUDIO_EVENT_MUSIC_STOP, AUDIO_EVENT_PRELOAD, AUDIO_EVENT_VOICE, AUDIO_EVENT_VOICE_STOP};
use std::collections::HashMap;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_uint};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

extern "C" {
    fn q2_sound_open(dev: *const c_char, rate: c_uint, frames: c_uint, stop: *const c_int) -> c_int;
    fn q2_sound_write(data: *const i16, frames: c_uint) -> c_int;
    fn q2_sound_close();
}
pub const RATE: u32 = 44100;
const PERIOD: usize = 512;
const VOICES: usize = 24;
/// Decoded effects kept in memory, at most.
const KEEP_BYTES: usize = 10 << 20;
/// Longer than this and an AAC file is played as it decodes.
const SHORT: usize = RATE as usize * 2 * 6;

enum Source { Clip(Arc<Pcm>, /** again and again */ bool), Stream { aac: Aac, buf: Vec<i16>, repeat: bool } }
struct Voice { id: Option<u32>, source: Source, /** 16.16 frames */ at: u64, rate: f32, volume: f32 }

impl Voice {
    fn mix(&mut self, out: &mut [i32]) -> bool {
        let gain = (self.volume.clamp(0.0, 1.0) * 256.0) as i32;
        match &mut self.source {
            Source::Clip(c, repeat) => Self::add(&c.data, c.rate, &mut self.at, self.rate, gain, out, *repeat),
            Source::Stream { aac, buf, repeat } => {
                let need = |hz: u32| ((out.len() / 2) as u64 * hz as u64 / RATE as u64 + 4) as usize * 2;
                let mut ends = 0;
                while buf.len() < need(aac.rate) {
                    if aac.more(buf) { ends = 0; continue; }
                    ends += 1;
                    if !*repeat || ends > 1 || !aac.restart() { *repeat = false; break; }
                }
                let more = Self::add(buf, aac.rate, &mut self.at, 1.0, gain, out, false);
                let used = ((self.at >> 16) as usize * 2).min(buf.len());
                buf.drain(..used);
                self.at &= 0xffff;
                more
            }
        }
    }
    fn add(data: &[i16], hz: u32, at: &mut u64, rate: f32, gain: i32, out: &mut [i32], repeat: bool) -> bool {
        let step = ((hz as f64 * rate.clamp(0.05, 8.0) as f64 / RATE as f64) * 65536.0) as u64;
        for o in out.chunks_exact_mut(2) {
            let mut i = (*at >> 16) as usize * 2;
            if i + 1 >= data.len() {
                if !repeat || data.len() < 2 { return false; }
                *at %= (data.len() as u64 / 2) << 16;
                i = (*at >> 16) as usize * 2;
            }
            let f = (*at & 0xffff) as i32 >> 1;
            for c in 0..2 {
                let a = data[i + c] as i32;
                let b = data.get(i + 2 + c).or(if repeat { data.get(c) } else { None }).map_or(a, |&b| b as i32);
                o[c] += (a + ((b - a) * f >> 15)) * gain >> 8;
            }
            *at += step;
        }
        true
    }
}

#[derive(Default)]
pub struct Mixer { voices: Vec<Voice>, music: Option<Voice>, paused: bool, clips: HashMap<PathBuf, (Arc<Pcm>, u64)>, bytes: usize, used: u64, missing: u32 }

impl Mixer {
    fn clip(&mut self, path: &Path) -> Option<Arc<Pcm>> {
        self.used += 1;
        if let Some((c, last)) = self.clips.get_mut(path) { *last = self.used; return Some(c.clone()); }
        let file = std::fs::read(path).ok()?;
        let pcm = Arc::new(match media::wav(&file) {
            Some(p) => p,
            None => {
                let mut a = Aac::open(Arc::new(file))?;
                let mut data = Vec::new();
                while a.more(&mut data) { if data.len() > SHORT { return None; } }
                Pcm { rate: a.rate, data }
            }
        });
        let size = pcm.data.len() * 2;
        while self.bytes + size > KEEP_BYTES && !self.clips.is_empty() {
            let old = self.clips.iter().min_by_key(|e| e.1 .1).map(|e| e.0.clone()).unwrap();
            if let Some((c, _)) = self.clips.remove(&old) { self.bytes -= c.data.len() * 2; }
        }
        self.bytes += size;
        self.clips.insert(path.to_path_buf(), (pcm.clone(), self.used));
        Some(pcm)
    }
    fn source(&mut self, path: &Path, repeat: bool, effect: bool) -> Option<Source> {
        if !repeat || effect { if let Some(c) = self.clip(path) { return Some(Source::Clip(c, repeat)); } }
        let file = Arc::new(std::fs::read(path).ok()?);
        if let Some(aac) = Aac::open(file.clone()) { return Some(Source::Stream { aac, buf: Vec::new(), repeat }); }
        media::wav(&file).map(|p| Source::Clip(Arc::new(p), repeat))
    }
    pub fn event(&mut self, e: &EappAudioEvent) {
        match e.resource_type {
            AUDIO_EVENT_VOICE_STOP => self.voices.retain(|v| v.id != Some(e.resource_index)),
            AUDIO_EVENT_MUSIC_STOP => self.music = None,
            AUDIO_EVENT_MUSIC_PAUSE => self.paused = e.resource_index != 0,
            AUDIO_EVENT_PRELOAD => { if let Some(p) = &e.host_path { self.clip(p); } }
            kind => {
                let Some(path) = &e.host_path else { return };
                let music = kind == AUDIO_EVENT_MUSIC;
                let Some(source) = self.source(path, if music { e.resource_index != 0 } else { e.repeat }, !music) else {
                    self.missing += 1;
                    if self.missing <= 20 { eprintln!("can't play {}", path.display()); }
                    return;
                };
                let voice = Voice { id: (kind == AUDIO_EVENT_VOICE).then_some(e.resource_index), source, at: 0, rate: e.rate, volume: e.volume };
                if music { self.music = Some(voice); self.paused = false; return; }
                if voice.id.is_some() { self.voices.retain(|v| v.id != voice.id); }
                if self.voices.len() >= VOICES { self.voices.remove(0); }
                self.voices.push(voice);
            }
        }
    }
    pub fn render(&mut self, out: &mut [i16], gain: f32, mono: bool, swap: bool) {
        let mut sum = vec![0i32; out.len()];
        self.voices.retain_mut(|v| v.mix(&mut sum));
        if !self.paused { if let Some(m) = &mut self.music { if !m.mix(&mut sum) { self.music = None; } } }
        let gain = (gain * 256.0) as i32;
        for (o, s) in out.chunks_exact_mut(2).zip(sum.chunks_exact(2)) {
            let (mut l, mut r) = (s[0], s[1]);
            if mono { l = (l + r) / 2; r = l; }
            if swap { std::mem::swap(&mut l, &mut r); }
            for (o, v) in o.iter_mut().zip([l, r]) { *o = (v.saturating_mul(gain) >> 8).clamp(-32768, 32767) as i16; }
        }
    }
}

/// hciplayer's soft volume, for Bluetooth and USB; "hNN" is the DAC's own.
fn soft_gain(v: Option<&str>) -> f32 {
    match v.and_then(|v| v.parse::<i32>().ok()) { None => 1.0, Some(v) if v >= 100 => 1.0, Some(v) if v <= 0 => 0.0, Some(v) if v < 50 => v as f32 * 0.002, Some(v) => (18 * v - 800) as f32 / 1000.0 }
}

pub const REQUEST: &str = "/tmp/q2-ipg-emu.audio";
fn ask(what: &str) -> bool { std::fs::write(concat!("/tmp/q2-ipg-emu.audio", ".new"), what).and_then(|_| std::fs::rename("/tmp/q2-ipg-emu.audio.new", REQUEST)).is_ok() }
pub fn can_take_sound() -> bool { std::fs::read_to_string("/tmp/q2-addon.caps").unwrap_or_default().split_whitespace().any(|w| w == "audio2") }
fn flag(path: &str) -> bool { std::fs::read(path).is_ok_and(|b| b.iter().take(4).any(|&b| b != 0)) }

/// Has the sound while it exists; the player's music comes back after.
pub struct Output { events: mpsc::Sender<(Instant, EappAudioEvent)>, stop: Arc<AtomicI32>, pause: Arc<AtomicBool>, thread: Option<std::thread::JoinHandle<()>> }

impl Output {
    pub fn start() -> Option<Output> {
        if !can_take_sound() { eprintln!("no sound: this Q2 Pod can't hand it to a game (no audio2 in /tmp/q2-addon.caps)"); return None; }
        let (events, inbox) = mpsc::channel();
        let (stop, pause) = (Arc::new(AtomicI32::new(0)), Arc::new(AtomicBool::new(false)));
        let (s, p) = (stop.clone(), pause.clone());
        let thread = std::thread::Builder::new().stack_size(1 << 20).spawn(move || {
            let mut mixer = Mixer::default();
            // The output can go away under a game (Bluetooth lost, a DAC
            // pulled): ask again, and the answer names the one there is now.
            let mut failures = 0;
            while s.load(Relaxed) == 0 && failures < 5 {
                if play(&mut mixer, &inbox, &s, &p) { failures = 0; } else { failures += 1; }
            }
            if s.load(Relaxed) == 0 { eprintln!("sound given up"); }
            ask("music\n");
        }).ok()?;
        Some(Output { events, stop, pause, thread: Some(thread) })
    }
    pub fn send(&self, e: EappAudioEvent) { let _ = self.events.send((Instant::now(), e)); }
    pub fn pause(&self, on: bool) { self.pause.store(on, Relaxed); }
}
impl Drop for Output {
    fn drop(&mut self) { self.stop.store(1, Relaxed); if let Some(t) = self.thread.take() { let _ = t.join(); } }
}

/// An effect asked for while the output was still opening is over by now;
/// music, repeating voices and every stop still count.
pub fn too_late(e: &EappAudioEvent, age: Duration) -> bool {
    age > Duration::from_millis(400) && !e.repeat && !matches!(e.resource_type, AUDIO_EVENT_MUSIC | AUDIO_EVENT_MUSIC_STOP | AUDIO_EVENT_MUSIC_PAUSE | AUDIO_EVENT_VOICE_STOP | AUDIO_EVENT_PRELOAD)
}

/// Take the output and play until told to stop (or it is lost); false if it never opened.
fn play(mixer: &mut Mixer, inbox: &mpsc::Receiver<(Instant, EappAudioEvent)>, stop: &AtomicI32, pause: &AtomicBool) -> bool {
    if !ask("game\n") { eprintln!("can't ask for the sound"); return false; }
    let start = Instant::now();
    let answer = loop {
        let text = std::fs::read_to_string(REQUEST).unwrap_or_default();
        let line = text.lines().next().unwrap_or("").trim().to_string();
        if !line.is_empty() && line != "game" { break line; }
        if stop.load(Relaxed) != 0 { return false; }
        if start.elapsed() > Duration::from_secs(5) { eprintln!("no answer to the request for sound"); return false; }
        std::thread::sleep(Duration::from_millis(40));
    };
    let mut words = answer.split_whitespace();
    let dev = CString::new(words.next().unwrap_or("")).unwrap_or_default();
    let gain = soft_gain(words.next());
    let err = unsafe { q2_sound_open(dev.as_ptr(), RATE, PERIOD as c_uint, stop.as_ptr()) };
    if err != 0 { if stop.load(Relaxed) == 0 { eprintln!("sound output {answer:?}: error {err}"); } return false; }
    eprintln!("sound: playing on {answer:?} after {} ms", start.elapsed().as_millis());
    let mut out = [0i16; PERIOD * 2];
    let (mut mono, mut swap, mut pass) = (false, false, 0u32);
    while stop.load(Relaxed) == 0 {
        if pass % 86 == 0 { mono = flag("/tmp/q2mono"); swap = flag("/tmp/q2swap"); } // about once a second
        pass += 1;
        while let Ok((at, e)) = inbox.try_recv() { if !too_late(&e, at.elapsed()) { mixer.event(&e); } }
        if pause.load(Relaxed) { out.fill(0); } else { mixer.render(&mut out, gain, mono, swap); }
        let err = unsafe { q2_sound_write(out.as_ptr(), PERIOD as c_uint) };
        if err < 0 { eprintln!("sound output lost: error {err}"); break; }
    }
    unsafe { q2_sound_close() };
    true
}
