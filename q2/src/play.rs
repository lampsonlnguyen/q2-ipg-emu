//! One running game: the emulator on its own thread, controls from this one.
use litewheel_core::gui::{RenderCallback, ScrollCallback, TakeControls};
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
    sounds: EappAudioEventQueue,
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    dead: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    commits: Arc<AtomicU32>,
    pub frames: Arc<AtomicU32>,
    pub frame: Vec<u32>,
    wheel: i32,
    release: Vec<(EappKey, Instant)>,
    thread: Option<JoinHandle<()>>,
}

pub fn load(bundle: &Path, saves: &Path) -> Result<Eapp, String> {
    let mut e = Eapp::from_bundle_dir(bundle).map_err(|e| e.to_string())?;
    e.set_save_root(saves);
    Ok(e)
}

impl Session {
    pub fn start(bundle: &Path, saves: &Path) -> Result<Session, String> {
        let mut e = load(bundle, saves)?;
        e.set_frame_rate(Some(30.0));
        let controls = e.take_controls().ok_or("no controls")?;
        let (dead, paused) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let mut s = Session {
            keys: controls.keys, scroll: controls.wheel, render: e.render_callback(), sounds: e.audio_event_queue(),
            stop: e.stop_signal(), finished: e.finished_signal(), commits: e.save_commits(), frames: e.frame_seq(),
            dead: dead.clone(), paused: paused.clone(), frame: Vec::new(), wheel: 0, release: Vec::new(), thread: None,
        };
        let stop = s.stop.clone();
        s.thread = Some(std::thread::Builder::new().stack_size(4 << 20).spawn(move || {
            while !stop.load(Relaxed) && !e.is_halted() {
                if paused.load(Relaxed) { std::thread::sleep(Duration::from_millis(10)); continue; }
                if let Err(err) = e.run_cycles(200_000) { eprintln!("game stopped: {err:#010x?}"); break; }
            }
            if let Err(err) = e.flush_saves() { eprintln!("saves could not be written: {err}"); }
            dead.store(true, Relaxed);
        }).map_err(|e| e.to_string())?);
        Ok(s)
    }
    pub fn picture(&mut self) { (self.render)(&mut self.frame); }
    pub fn key(&mut self, key: EappKey, down: bool) { if let Some(k) = self.keys.get_mut(&key) { k(down); } }
    /// A press long enough for the game to see at least one frame of it.
    pub fn tap(&mut self, key: EappKey) { self.key(key, true); self.release.push((key, Instant::now() + Duration::from_millis(110))); }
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
        self.sounds.lock().unwrap().clear(); // no sound output yet
    }
    pub fn pause(&mut self, on: bool) { self.paused.store(on, Relaxed); }
    pub fn over(&self) -> bool { self.dead.load(Relaxed) || self.finished.load(Relaxed) }
    pub fn crashed(&self) -> bool { self.dead.load(Relaxed) && !self.finished.load(Relaxed) }
    /// Leave as an iPod does: press Menu so the game can save, wait for the
    /// files to settle (`limit` at most), then stop.
    pub fn quit(&mut self, limit: Duration) {
        if !self.over() {
            self.pause(false);
            let (start, mut seen, mut settled) = (Instant::now(), self.commits.load(Relaxed), None::<Instant>);
            self.tap(EappKey::Menu);
            while start.elapsed() < limit && !self.over() && !settled.is_some_and(|t| t.elapsed() > Duration::from_millis(300)) {
                std::thread::sleep(Duration::from_millis(20));
                self.tick();
                let n = self.commits.load(Relaxed);
                if n != seen { seen = n; settled = Some(Instant::now()); }
            }
        }
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}
