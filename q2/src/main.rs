//! iPod Games for Q2 Pod: picks a game, runs it in the litewheel core.
//!
//!   q2-ipg-emu                                   the app
//!   q2-ipg-emu --bench GAME SECONDS [SHOT.ppm]   speed test, unthrottled
//!   q2-ipg-emu --trace GAME FRAMES [SOUND.wav]   a checksum of each picture, and the sound
#![cfg_attr(target_arch = "mips", no_main)]
mod covers;
mod library;
mod media;
mod play;
mod q2;
mod screen;
mod sound;
mod zip;
use litewheel_core::gui::TakeControls;
use litewheel_core::sys::eapp::EappKey;
use play::Session;
use q2::Event;
use screen::{Canvas, W};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

const RETURN: u32 = 170;
const PLAY: u32 = 171;
const CENTRE: u32 = 218;
const PREV: u32 = 222;
const NEXT: u32 = 223;
const INK: u32 = 0xf2f4f8;
const SOFT: u32 = 0x9aa3b2;
const PAGE: u32 = 0x14171d;
const LIT: u32 = 0x2f6fde;

/// Kept for all games (`settings`) and for one (`Games/<game>`; a card can't hold both `settings` and `Settings`), as "key=value" lines.
#[derive(Clone, Copy, PartialEq)]
struct Options { fill: bool, sound: bool, touch: bool }
impl Options {
    fn read(data: &Path, name: &str) -> Options {
        let has = |f: PathBuf, line: &str| std::fs::read_to_string(f).unwrap_or_default().lines().any(|l| l.trim() == line);
        Options { fill: has(data.join("settings"), "picture=fill"), sound: !has(data.join("settings"), "sound=music"), touch: has(data.join("Games").join(name), "wheel=touch") }
    }
    fn write(&self, data: &Path, name: &str) {
        let _ = std::fs::write(data.join("settings"), format!("picture={}\nsound={}\n", if self.fill { "fill" } else { "original" }, if self.sound { "game" } else { "music" }));
        let _ = std::fs::create_dir_all(data.join("Games"));
        let _ = std::fs::write(data.join("Games").join(name), format!("wheel={}\n", if self.touch { "touch" } else { "turn" }));
    }
}

struct App { panel: q2::Panel, input: q2::Input, canvas: Canvas, games: PathBuf, own: PathBuf, data: PathBuf }

impl App {
    fn show(&mut self) { self.panel.show(&self.canvas); }
    fn message(&mut self, title: &str, text: &str) {
        self.canvas.clear(PAGE);
        self.canvas.centre(120, true, title, INK);
        self.canvas.wrapped(152, 290, text, SOFT);
        self.show();
    }
    fn hold_message(&mut self, title: &str, text: &str) {
        self.message(title, text);
        while !q2::QUIT.load(Relaxed) {
            if self.input.wait(200).iter().any(|e| matches!(e, Event::Key(CENTRE, false) | Event::Key(RETURN, false) | Event::Up(..))) { return; }
        }
    }
    /// A list driven by wheel, Centre, Return and taps. None: Return.
    fn choose(&mut self, title: &str, rows: &[String], mut at: usize, over_game: bool) -> Option<usize> {
        const TOP: i32 = 74;
        const ROW: i32 = 30;
        const SHOWN: usize = 7;
        let (mut turned, mut dirty) = (0, true);
        let under = over_game.then(|| self.canvas.px.clone());
        while !q2::QUIT.load(Relaxed) {
            let first = at.saturating_sub(SHOWN / 2).min(rows.len().saturating_sub(SHOWN));
            if dirty {
                match &under { Some(px) => { self.canvas.px.copy_from_slice(px); self.canvas.dim(); } None => self.canvas.clear(PAGE) }
                self.canvas.centre(46, true, title, INK);
                for (i, name) in rows.iter().enumerate().skip(first).take(SHOWN) {
                    let y = TOP + (i - first) as i32 * ROW;
                    if i == at { self.canvas.rect(34, y - 5, W as i32 - 68, ROW - 3, LIT); }
                    self.canvas.text(46, y + 14, false, &Canvas::fit(name, false, W as i32 - 92), if i == at { INK } else { SOFT });
                }
                self.show();
                dirty = false;
            }
            for e in self.input.wait(100) {
                match e {
                    Event::Wheel(n) => {
                        turned -= n;
                        let steps = turned / 20;
                        turned -= steps * 20;
                        let to = (at as i32 + steps).clamp(0, rows.len() as i32 - 1) as usize;
                        dirty |= to != at;
                        at = to;
                    }
                    Event::Key(CENTRE, false) => return Some(at),
                    Event::Key(RETURN, false) => return None,
                    Event::Up(_, y) if y >= TOP - 5 => { let i = first + ((y - TOP + 5) / ROW) as usize; if i < rows.len() && i < first + SHOWN { return Some(i); } }
                    _ => {}
                }
            }
        }
        None
    }

    /// Cover Flow. None: leave the app.
    fn browse(&mut self, games: &[library::Game], covers: &mut covers::Covers, start: usize) -> Option<usize> {
        let (mut to, mut at) = (start, start as f32);
        let (mut turned, mut touch, mut dirty) = (0, None::<(i32, i32, bool)>, true);
        while !q2::QUIT.load(Relaxed) {
            let moving = (to as f32 - at).abs() > 0.004;
            if moving { at += (to as f32 - at) * 0.28; dirty = true; } else if at != to as f32 { at = to as f32; dirty = true; }
            if !moving { dirty |= covers.step(games, to); }
            if dirty {
                let note = format!("{} of {}", to + 1, games.len());
                covers.draw(&mut self.canvas, games, at, &note);
                self.show();
                dirty = false;
            }
            for e in self.input.wait(if moving { 8 } else { 40 }) {
                let step = |to: usize, n: i32| (to as i32 + n).clamp(0, games.len() as i32 - 1) as usize;
                match e {
                    Event::Wheel(n) => { turned -= n; let n = turned / 16; turned -= n * 16; to = step(to, n); }
                    Event::Key(PREV, true) => to = step(to, -1),
                    Event::Key(NEXT, true) => to = step(to, 1),
                    Event::Key(CENTRE, false) => return Some(to),
                    Event::Key(RETURN, false) => return None,
                    Event::Down(x, y) => touch = Some((x, y, false)),
                    Event::Move(x, y) => if let Some((x0, _, _)) = touch { let n = (x0 - x) / 46; if n != 0 { to = step(to, n); touch = Some((x, y, true)); } },
                    Event::Up(x, _) => { if let Some((_, _, false)) = touch { let n = (x - W as i32 / 2) / 74; if n == 0 { return Some(to); } to = step(to, n.signum()); } touch = None; }
                    _ => {}
                }
            }
        }
        None
    }

    fn play(&mut self, name: &str, path: &Path) {
        self.message(&Canvas::fit(name, true, 300), "Loading... Tap the screen while playing for options.");
        let cache = self.data.join("Unpacked");
        let bundle = match library::prepare(path, &cache) { Ok(b) => b, Err(e) => return self.hold_message("Can't open this game", &e.to_string()) };
        let saves = self.data.join("Saves").join(name);
        let mut opt = Options::read(&self.data, name);
        let mut s = match Session::start(&bundle, &saves, opt.sound) { Ok(s) => s, Err(e) => return self.hold_message("Can't start this game", &e) };
        if !self.data.join("Games").join(name).exists() { opt.touch = s.by_touch; }
        eprintln!("playing {name} from {}", bundle.display());
        let (mut seen, mut touch, mut clock, mut frames) = (0, None::<(i32, i32, bool)>, Instant::now(), 0);
        let mut held: Vec<u32> = Vec::new();
        loop {
            if q2::QUIT.load(Relaxed) { s.quit(Duration::from_millis(1500)); return; }
            if s.over() { break; }
            let mut menu = false;
            for e in self.input.wait(8) {
                match e {
                    Event::Wheel(n) => s.turn(n),
                    Event::Key(CENTRE, d) => s.key(EappKey::Action, d),
                    // always Menu, also where the wheel is only touched: games pause with it
                    Event::Key(RETURN, d) => s.key(EappKey::Menu, d),
                    Event::Key(k @ (PLAY | PREV | NEXT), d) => {
                        held.retain(|&h| h != k);
                        if d { held.push(k); }
                        if opt.touch { // the button's side of the wheel, touched but not clicked
                            s.finger(held.last().map(|&k| match k { NEXT => 0, PREV => 128, _ => 192 }));
                        } else { s.key(match k { PLAY => EappKey::Down, PREV => EappKey::Left, _ => EappKey::Right }, d); }
                    }
                    Event::Down(x, y) => { touch = Some((x, y, false)); if opt.touch { if let Some(a) = angle(x, y) { s.finger(Some(a)); touch = Some((x, y, true)); } } }
                    Event::Move(x, y) => if let Some((x0, y0, _)) = touch {
                        let (dx, dy) = (x - x0, y - y0);
                        if opt.touch { if let Some(a) = angle(x, y) { s.finger(Some(a)); touch = Some((x, y, true)); } }
                        else if dx.abs().max(dy.abs()) >= 28 {
                            s.tap(if dx.abs() > dy.abs() { if dx > 0 { EappKey::Right } else { EappKey::Left } } else if dy > 0 { EappKey::Down } else { EappKey::Up });
                            touch = Some((x, y, true));
                        }
                    },
                    Event::Up(..) => { menu |= matches!(touch, Some((_, _, false))); if opt.touch { s.finger(None); } touch = None; }
                    _ => {}
                }
            }
            s.tick();
            let now = s.frames.load(Relaxed);
            if now != seen {
                frames += now.wrapping_sub(seen);
                seen = now;
                s.picture();
                self.canvas.clear(0);
                self.canvas.picture(&s.frame, opt.fill);
                self.show();
            }
            if clock.elapsed() >= Duration::from_secs(10) {
                eprintln!("{:.1} frames a second", frames as f32 / clock.elapsed().as_secs_f32());
                clock = Instant::now(); frames = 0;
            }
            if menu {
                s.pause(true);
                s.release_all();
                held.clear();
                let mut row = 0;
                loop {
                    self.canvas.clear(0);
                    self.canvas.picture(&s.frame, opt.fill);
                    let rows = ["Resume".into(),
                        format!("Sound: {}", if !sound::can_take_sound() { "needs a newer Q2 Pod" } else if opt.sound { "the game's" } else { "my music" }),
                        format!("Picture: {}", if opt.fill { "fills the width" } else { "original size" }),
                        format!("Wheel: {}", if opt.touch { "touch" } else { "turn and click" }),
                        "Save and leave".into()];
                    match self.choose(&Canvas::fit(name, true, 300), &rows, row, true) {
                        Some(1) => { row = 1; opt.sound = !opt.sound; s.sound(opt.sound); s.pause(true); }
                        Some(2) => { row = 2; opt.fill = !opt.fill; }
                        Some(3) => { row = 3; opt.touch = !opt.touch; }
                        Some(4) => { self.message("Saving...", ""); s.quit(Duration::from_secs(2)); return; }
                        _ => break,
                    }
                    opt.write(&self.data, name);
                }
                seen = seen.wrapping_sub(1); // draw the game again
                s.pause(false);
            }
        }
        let crashed = s.crashed();
        s.quit(Duration::ZERO);
        if crashed { self.hold_message("The game stopped", "The details are in q2-ipg-emu.log on the card."); }
    }

    fn run(&mut self) {
        let last = self.data.join("last");
        let mut covers = covers::Covers::new(self.data.join("Covers"));
        while !q2::QUIT.load(Relaxed) {
            let games = library::all(&self.games, &self.own);
            if games.is_empty() { return self.hold_message("No games yet", "Copy your decrypted iPod games (.ipg files or game folders) into .emuhub/ROMs/ipod on the card."); }
            let was = std::fs::read_to_string(&last).unwrap_or_default();
            let at = games.iter().position(|g| g.name == was.trim()).unwrap_or(0);
            let Some(i) = self.browse(&games, &mut covers, at) else { return };
            let _ = std::fs::write(&last, &games[i].name);
            match covers.state(&games[i]) {
                library::State::Ready => self.play(&games[i].name, &games[i].path),
                library::State::Locked => self.hold_message("Locked by FairPlay", "This copy, as iTunes sold it, only opens on an iPod authorized for the account that bought it. iPod Games plays unlocked games only."),
                library::State::Damaged => self.hold_message("Can't read this game", "No whole game was found in it. Try copying it to the card again."),
            }
        }
    }
}

/// Where a finger on the screen is on the wheel's ring; None in the middle.
fn angle(x: i32, y: i32) -> Option<u8> {
    let (dx, dy) = ((x - W as i32 / 2) as f32, (screen::H as i32 / 2 - y) as f32);
    (dx.hypot(dy) > 48.0).then(|| (dy.atan2(dx) / std::f32::consts::TAU * 256.0).round() as i32 as u8)
}

fn picture(e: &litewheel_core::sys::eapp::Eapp) -> (usize, usize, Vec<u32>) {
    let mut px = Vec::new();
    let (w, h) = (e.render_callback())(&mut px);
    (w, h, px)
}

fn bench(game: &Path, seconds: f64, shot: Option<&String>) -> Result<(), String> {
    let tmp = std::env::temp_dir().join("q2-ipg-emu-bench");
    let bundle = library::prepare(game, &tmp).map_err(|e| e.to_string())?;
    let mut e = play::load(&bundle, &tmp.join(format!("saves-{}", std::process::id())))?;
    let mut controls = e.take_controls().ok_or("no controls")?;
    let start = Instant::now();
    let (mut cycles, mut pressed) = (0u64, false);
    while start.elapsed().as_secs_f64() < seconds && !e.is_halted() {
        // press Centre now and then, so the test gets past title screens
        let want = start.elapsed().as_millis() % 1500 < 150;
        if want != pressed { pressed = want; if let Some(k) = controls.keys.get_mut(&EappKey::Action) { k(want); } }
        e.run_cycles(100_000).map_err(|e| format!("game stopped: {e:#010x?}"))?;
        cycles += 100_000;
    }
    let (took, n) = (start.elapsed().as_secs_f64(), e.frame_count());
    let peak = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").replace("VmHWM:", "").trim().to_string();
    let how = match e.recompiler_stats() { Some(s) => format!("recompiled: {} blocks, {} KB, {} restarts, {} left to the interpreter", s.blocks, s.bytes / 1024, s.flushes, s.interp), None => "interpreted".into() };
    println!("{n} game frames in {took:.1} s = {:.1} a second (30 is full speed); {:.1} million ARM instructions a second; peak memory {peak}; {how}", n as f64 / took, cycles as f64 / took / 1e6);
    if let Some(path) = shot {
        let (w, h, px) = picture(&e);
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in px { out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]); }
        std::fs::write(path, out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Print a checksum of the picture after each of `frames` game frames: the
/// same with and without the recompiler (LITEWHEEL_JIT=0) means they agree.
fn trace(game: &Path, frames: u64, wav: Option<&String>) -> Result<(), String> {
    std::env::set_var("LITEWHEEL_EAPP_FIXED_CLOCK", "1");
    let tmp = std::env::temp_dir().join("q2-ipg-emu-trace");
    let bundle = library::prepare(game, &tmp).map_err(|e| e.to_string())?;
    let mut e = play::load(&bundle, &tmp.join(format!("saves-{}", std::process::id())))?;
    let sounds = e.audio_event_queue();
    let (mut mixer, mut sound) = (sound::Mixer::default(), Vec::<i16>::new());
    let (mut seen, mut steps) = (0, 0u64);
    while e.frame_count() < frames && !e.is_halted() && steps < 4_000_000_000 {
        e.run_cycles(1).map_err(|e| format!("game stopped: {e:#010x?}"))?;
        while e.frame_count() == seen && !e.is_halted() && steps < 4_000_000_000 { e.run_cycles(997).map_err(|e| format!("game stopped: {e:#010x?}"))?; steps += 997; }
        steps += 1;
        seen = e.frame_count();
        let sum = picture(&e).2.iter().fold(0x811c_9dc5u32, |h, &p| (h ^ (p & 0xffffff)).wrapping_mul(0x0100_0193));
        println!("{seen} {sum:08x}");
        if wav.is_some() {
            for s in sounds.lock().unwrap().drain(..) {
                eprintln!("sound at {seen}: kind {} id {} volume {:.2} rate {:.2} {}", s.resource_type, s.resource_index, s.volume, s.rate, s.host_path.as_deref().and_then(Path::file_name).unwrap_or_default().to_string_lossy());
                mixer.event(&s);
            }
            let at = sound.len();
            sound.resize(at + sound::RATE as usize / 30 * 2, 0);
            mixer.render(&mut sound[at..], 1.0, false, false);
        }
    }
    if let Some(path) = wav {
        let (n, mut out) = (sound.len() as u32 * 2, Vec::new());
        for (tag, v) in [(b"RIFF", n + 36), (b"WAVE", u32::from_le_bytes(*b"fmt ")), (&[16, 0, 0, 0], 0x0002_0001), (&sound::RATE.to_le_bytes(), sound::RATE * 4), (&[4, 0, 16, 0], u32::from_le_bytes(*b"data"))] { out.extend_from_slice(tag); out.extend_from_slice(&v.to_le_bytes()); }
        out.extend_from_slice(&n.to_le_bytes());
        out.extend(sound.iter().flat_map(|s| s.to_le_bytes()));
        std::fs::write(path, out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn start(args: Vec<String>) -> i32 {
    if args.get(1).is_some_and(|a| a == "--bench") {
        let (Some(game), Some(Ok(secs))) = (args.get(2), args.get(3).map(|s| s.parse())) else { eprintln!("usage: q2-ipg-emu --bench GAME SECONDS [SHOT.ppm]"); return 2 };
        return match bench(Path::new(game), secs, args.get(4)) { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } };
    }
    if args.get(1).is_some_and(|a| a == "--trace") {
        let (Some(game), Some(Ok(n))) = (args.get(2), args.get(3).map(|s| s.parse())) else { eprintln!("usage: q2-ipg-emu --trace GAME FRAMES [SOUND.wav]"); return 2 };
        return match trace(Path::new(game), n, args.get(4)) { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } };
    }
    let card = PathBuf::from(std::env::var_os("Q2_CARD_ROOT").unwrap_or_else(|| "/mnt/mmc".into()));
    let (games, data) = (card.join(".emuhub/ROMs/ipod"), card.join(".emuhub/q2-ipg-emu"));
    q2::log_to(&data);
    q2::catch_term();
    let _ = std::fs::create_dir_all(&games);
    eprintln!("q2-ipg-emu {}", env!("CARGO_PKG_VERSION"));
    // the games that come with the app are beside its program
    let own = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("Games"))).unwrap_or_default();
    let (panel, input) = match (q2::Panel::open(), q2::Input::open()) { (Ok(p), Ok(i)) => (p, i), (p, i) => { eprintln!("display {:?}, input {:?}", p.err(), i.err()); return 1 } };
    App { panel, input, canvas: Canvas::new(), games, own, data }.run();
    0
}

#[cfg(not(target_arch = "mips"))]
fn main() { std::process::exit(start(std::env::args().collect())); }

/// The Q2 build has its own start code (q2/c/crt.c), which runs no .init_array,
/// so std::env::args() is empty there: read argv here.
#[cfg(target_arch = "mips")]
#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const std::os::raw::c_char) -> i32 {
    start((0..argc as usize).map(|i| unsafe { std::ffi::CStr::from_ptr(*argv.add(i)) }.to_string_lossy().into_owned()).collect())
}

#[cfg(test)]
mod tests;
