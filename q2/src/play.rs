//! One running game: the emulator on its own thread, controls from this one.
use litewheel_core::gui::{RenderCallback, ScrollCallback, TakeControls};
use crate::sound::Output;
use litewheel_core::sys::eapp::{Eapp, EappAudioEventQueue, EappKey};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub struct Session {
    keys: std::collections::HashMap<EappKey, litewheel_core::gui::ButtonCallback>,
    scroll: Option<ScrollCallback>,
    render: RenderCallback,
    touch: Box<dyn FnMut(Option<u8>) + Send>,
    sounds: EappAudioEventQueue,
    output: Option<Output>,
    /// What the wheel should do until the player chooses: see `Eapp::steers_by_touch`.
    pub by_touch: bool,
    leave: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    dead: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    /// Leave the recompiler out: slower, and one thing less to go wrong.
    safe: Arc<AtomicBool>,
    commits: Arc<AtomicU32>,
    pub frames: Arc<AtomicU32>,
    pub frame: Vec<u32>,
    before: Vec<u32>,
    wheel: i32,
    release: Vec<(EappKey, Instant)>,
    thread: Option<JoinHandle<()>>,
}

extern "C" { fn q2_code_at(from: usize, to: usize); }
/// Tell a crash report where the recompiled code is.
fn crash_range(e: &Eapp) { let c = e.recompiled_code(); unsafe { q2_code_at(c.start, c.end); } }

pub fn load(bundle: &Path, saves: &Path) -> Result<Eapp, String> {
    let mut e = Eapp::from_bundle_dir(bundle).map_err(|e| e.to_string())?;
    e.set_save_root(saves);
    Ok(e)
}

impl Session {
    pub fn start(bundle: &Path, saves: &Path, sound: bool, safe: bool) -> Result<Session, String> {
        let mut e = load(bundle, saves)?;
        if safe { e.set_recompile(false); }
        e.set_frame_rate(Some(30.0));
        match e.recompiler_room() { Some(n) => eprintln!("recompiler: {} MB for code", n >> 20), None => eprintln!("no recompiler{}: the game runs interpreted, much slower", if safe { " (safe mode)" } else { "" }) }
        crash_range(&e);
        let safe = Arc::new(AtomicBool::new(e.recompiler_room().is_none()));
        let controls = e.take_controls().ok_or("no controls")?;
        let (dead, paused) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let mut s = Session {
            by_touch: e.steers_by_touch(),
            keys: controls.keys, scroll: controls.wheel, render: e.render_callback(), sounds: e.audio_event_queue(), touch: e.wheel_touch_callback(), output: None,
            stop: e.stop_signal(), finished: e.finished_signal(), leave: e.leave_signal(), commits: e.save_commits(), frames: e.frame_seq(),
            dead: dead.clone(), paused: paused.clone(), safe: safe.clone(), frame: Vec::new(), before: Vec::new(), wheel: 0, release: Vec::new(), thread: None,
        };
        s.sound(sound);
        let stop = s.stop.clone();
        s.thread = Some(std::thread::Builder::new().stack_size(4 << 20).spawn(move || {
            while !stop.load(Relaxed) && !e.is_halted() {
                if paused.load(Relaxed) { std::thread::sleep(Duration::from_millis(10)); continue; }
                if safe.load(Relaxed) == e.recompiler_room().is_some() {
                    e.set_recompile(!safe.load(Relaxed));
                    if e.recompiler_room().is_none() { safe.store(true, Relaxed); }
                    crash_range(&e);
                }
                if let Err(err) = e.run_cycles(200_000) { eprintln!("game stopped: {err:#010x?}"); break; }
            }
            if let Err(err) = e.flush_saves() { eprintln!("saves could not be written: {err}"); }
            if let Some(r) = e.recompiler_stats() { eprintln!("recompiled {} blocks, {} KB, started over {} times", r.blocks, r.bytes / 1024, r.flushes); }
            dead.store(true, Relaxed);
            unsafe { q2_code_at(0, 0); } // it goes with `e`
        }).map_err(|e| e.to_string())?);
        Ok(s)
    }
    /// Fetch the picture; false if it is the one there already.
    pub fn picture(&mut self) -> bool {
        std::mem::swap(&mut self.frame, &mut self.before);
        (self.render)(&mut self.frame);
        self.frame != self.before
    }
    pub fn set_safe(&self, on: bool) { self.safe.store(on, Relaxed); }
    pub fn key(&mut self, key: EappKey, down: bool) { if let Some(k) = self.keys.get_mut(&key) { k(down); } }
    /// A press long enough for the game to see at least one frame of it.
    pub fn tap(&mut self, key: EappKey) { self.key(key, true); self.release.push((key, Instant::now() + Duration::from_millis(110))); }
    pub fn release_all(&mut self) { self.release.clear(); for k in self.keys.values_mut() { k(false); } self.finger(None); }
    /// `n`: Q2 wheel travel, 200 a turn, positive anticlockwise. The iPod has
    /// 96 detents a turn; what doesn't fill one is kept for next time.
    pub fn turn(&mut self, n: i32) {
        self.wheel += n * 96;
        let detents = self.wheel / 200;
        self.wheel -= detents * 200;
        if detents != 0 { if let Some(s) = self.scroll.as_mut() { s((0.0, -detents as f32 / 2.0)); } }
    }
    pub fn tick(&mut self) {
        let now = Instant::now();
        let due: Vec<_> = self.release.iter().filter(|r| r.1 <= now).map(|r| r.0).collect();
        self.release.retain(|r| r.1 > now);
        for k in due { self.key(k, false); }
        let events: Vec<_> = self.sounds.lock().unwrap().drain(..).collect();
        if let Some(o) = &self.output { for e in events { o.send(e); } }
    }
    pub fn pause(&mut self, on: bool) { self.paused.store(on, Relaxed); if let Some(o) = &self.output { o.pause(on); } }
    /// Take the Q2's sound for the game, or give it back to the music.
    pub fn sound(&mut self, on: bool) { if on != self.output.is_some() { self.output = None; if on { self.output = Output::start(); } } }
    /// A finger on the wheel: 0 right, 64 top, anticlockwise; None when it lifts.
    pub fn finger(&mut self, at: Option<u8>) { (self.touch)(at); }
    pub fn over(&self) -> bool { self.dead.load(Relaxed) || self.finished.load(Relaxed) }
    pub fn crashed(&self) -> bool { self.dead.load(Relaxed) && !self.finished.load(Relaxed) }
    /// Leave as an iPod does: tell the game it is being closed, so it can save,
    /// and wait for it to finish or its files to settle (`limit` at most). A
    /// game that does nothing about it by half time gets a press of Menu.
    pub fn quit(&mut self, limit: Duration) {
        if !self.over() {
            self.pause(false);
            let (start, mut seen, mut settled) = (Instant::now(), self.commits.load(Relaxed), None::<Instant>);
            self.leave.store(true, Relaxed);
            let mut menu = false;
            while start.elapsed() < limit && !self.over() && !settled.is_some_and(|t| t.elapsed() > Duration::from_millis(300)) {
                std::thread::sleep(Duration::from_millis(20));
                self.tick();
                let n = self.commits.load(Relaxed);
                if n != seen { seen = n; settled = Some(Instant::now()); }
                if !menu && settled.is_none() && start.elapsed() > limit / 2 { menu = true; self.tap(EappKey::Menu); }
            }
            eprintln!("left after {} ms: {}", start.elapsed().as_millis(), if self.finished.load(Relaxed) { "the game finished" } else if settled.is_some() { "its files settled" } else { "no answer" });
        }
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
        self.output = None;
    }
}
