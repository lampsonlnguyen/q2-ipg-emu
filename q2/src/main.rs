//! iPod Games for Q2 Pod: picks a game, runs it in the litewheel core.
//!
//!   q2-ipg-emu                                   the app
//!   q2-ipg-emu --bench GAME SECONDS [SHOT.ppm]   speed test, unthrottled
//!   q2-ipg-emu --trace GAME FRAMES [SOUND.wav|-] [SCRIPT [SHOTS]]
//!                                                a checksum of each picture, and the sound
//!
//! SCRIPT plays the game by itself, the same way each time: steps with a space
//! between, each FRAME:WHAT. WHAT is centre, menu, play, prev or next (held for
//! 3 frames, or `*N`), wN (N wheel detents, + clockwise), tN (a finger at N of
//! 256 on the wheel; `t-` lifts it) or shot (SHOTS/FRAME.ppm).
#![cfg_attr(target_arch = "mips", no_main)]
mod covers;
mod lang;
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
#[derive(Clone, Copy, PartialEq, Debug)]
struct Options { fill: bool, sound: bool, touch: bool, safe: bool }
impl Options {
    /// `touch`: what the wheel does in a game nothing is kept for yet.
    fn read(data: &Path, name: &str, touch: bool) -> Options {
        let text = |f: PathBuf| std::fs::read_to_string(f).unwrap_or_default();
        let (all, one) = (text(data.join("settings")), text(data.join("Games").join(name)));
        let get = |t: &str, key: &str| t.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=').map(str::to_string));
        Options { fill: get(&all, "picture").is_some_and(|v| v == "fill"), sound: get(&all, "sound").is_none_or(|v| v != "music"), touch: get(&one, "wheel").map_or(touch, |v| v == "touch"), safe: get(&one, "speed").is_some_and(|v| v == "safe") }
    }
    /// Only that: what the wheel does may not have been chosen yet.
    fn make_safe(data: &Path, name: &str) {
        let file = data.join("Games").join(name);
        let kept: String = std::fs::read_to_string(&file).unwrap_or_default().lines().filter(|l| !l.starts_with("speed=")).map(|l| format!("{l}\n")).collect();
        let _ = std::fs::create_dir_all(data.join("Games")).and_then(|_| std::fs::write(&file, kept + "speed=safe\n"));
    }
    fn write(&self, data: &Path, name: &str) {
        let _ = std::fs::create_dir_all(data.join("Games"));
        for (file, text) in [
            (data.join("settings"), format!("picture={}\nsound={}\n", if self.fill { "fill" } else { "original" }, if self.sound { "game" } else { "music" })),
            (data.join("Games").join(name), format!("wheel={}\nspeed={}\n", if self.touch { "touch" } else { "turn" }, if self.safe { "safe" } else { "fast" })),
        ] {
            if std::fs::read_to_string(&file).is_ok_and(|t| t == text) { continue; }
            // whole or not at all, should the power go
            let mut new = file.clone().into_os_string(); new.push(".new");
            if let Err(e) = std::fs::write(&new, text).and_then(|_| std::fs::rename(&new, &file)) { eprintln!("{} could not be written: {e}", file.display()); }
        }
    }
}

/// Wheel travel to steps through a list, as Q2 Pod's own menus count them: 28
/// units (of 200 a turn) at its Wheel Sensitivity of 50%, its default.
struct Dial { per: i32, turned: i32, last: Instant }
impl Dial {
    fn new(config: &str) -> Dial { Dial { per: (1400 / sensitivity(config)).max(3), turned: 0, last: Instant::now() } }
    /// `n` positive is anticlockwise; steps are positive clockwise.
    fn turn(&mut self, n: i32) -> i32 {
        if self.last.elapsed() > Duration::from_millis(500) { self.turned = 0; } // a part step is forgotten
        self.last = Instant::now();
        self.turned -= n;
        let steps = self.turned / self.per;
        self.turned -= steps * self.per;
        steps
    }
}
fn sensitivity(config: &str) -> i32 {
    let mut ours = false;
    for l in config.lines().map(str::trim) {
        if l.starts_with('[') { ours = l == "[Q2POD]"; }
        else if let (true, Some(("WHEELSENSITIVITY", v))) = (ours, l.split_once('=').map(|(k, v)| (k.trim(), v.trim()))) { return v.parse().ok().filter(|v| (10..=200).contains(v)).unwrap_or(50); }
    }
    50
}

struct App { panel: q2::Panel, input: q2::Input, canvas: Canvas, dial: Dial, games: PathBuf, data: PathBuf }

impl App {
    fn show(&mut self) { self.panel.show(&self.canvas); }
    /// `name`, as it is, over a title and text in the player's language.
    fn message(&mut self, name: &str, title: &str, text: &str) {
        self.canvas.clear(PAGE);
        self.canvas.centre(86, false, &Canvas::fit(name, false, 290), SOFT);
        let y = self.canvas.say(128, 310, true, title, INK);
        if !text.is_empty() { self.canvas.say(y + 10, 290, false, text, SOFT); }
        self.show();
    }
    /// Until a press. `detail`: more about it, for whoever knows English.
    fn hold_message(&mut self, name: &str, title: &str, text: &str, detail: &str) {
        self.message(name, title, text);
        if !detail.is_empty() { self.canvas.wrapped(240, 280, detail, 0x6a7382); self.show(); }
        while !q2::QUIT.load(Relaxed) {
            if self.input.wait(200).iter().any(|e| matches!(e, Event::Key(CENTRE, false) | Event::Key(RETURN, false) | Event::Up(..))) { return; }
        }
    }
    /// A list driven by wheel, Centre, Return and taps; each row is a text and
    /// what it is set to. None: Return.
    fn choose(&mut self, name: &str, title: &str, rows: &[(&str, &str)], mut at: usize) -> Option<usize> {
        const ROW: i32 = 34;
        const LEFT: i32 = 30;
        let high = 56 + if title.is_empty() { 0 } else { 26 } + rows.len() as i32 * ROW;
        let top = (screen::H as i32 - high) / 2;
        let first = top + high - 10 - rows.len() as i32 * ROW;
        let mut dirty = true;
        self.canvas.dim();
        self.canvas.panel(LEFT - 10, top, W as i32 - 2 * LEFT + 20, high, 16, 0x1b1f28);
        self.canvas.centre(top + 30, true, &Canvas::fit(name, true, 280), INK);
        if !title.is_empty() { self.canvas.say(top + 54, 290, false, title, SOFT); }
        while !q2::QUIT.load(Relaxed) {
            if dirty {
                for (i, (text, value)) in rows.iter().enumerate() {
                    let y = first + i as i32 * ROW;
                    self.canvas.rect(LEFT, y, W as i32 - 2 * LEFT, ROW, 0x1b1f28);
                    if i == at { self.canvas.panel(LEFT, y + 1, W as i32 - 2 * LEFT, ROW - 2, 9, LIT); }
                    let (a, b) = if i == at { (INK, 0xd5e2fb) } else { (0xc9cfda, SOFT) };
                    self.canvas.word(LEFT + 14, y + 22, if value.is_empty() { 280 } else { 118 }, false, text, a);
                    if !value.is_empty() { self.canvas.word(W as i32 - LEFT - 14, y + 22, 164, true, value, b); }
                }
                self.show();
                dirty = false;
            }
            for e in self.input.wait(200) {
                match e {
                    Event::Wheel(n) => {
                        let to = (at as i32 + self.dial.turn(n)).clamp(0, rows.len() as i32 - 1) as usize;
                        dirty |= to != at;
                        at = to;
                    }
                    Event::Key(CENTRE, false) => return Some(at),
                    Event::Key(RETURN, false) => return None,
                    Event::Up(_, y) if y >= first && y < first + rows.len() as i32 * ROW => return Some(((y - first) / ROW) as usize),
                    _ => {}
                }
            }
        }
        None
    }

    /// Cover Flow. None: leave the app.
    fn browse(&mut self, games: &[library::Game], covers: &mut covers::Covers, start: usize) -> Option<usize> {
        let (mut to, mut at) = (start, start as f32);
        let (mut touch, mut dirty) = (None::<(i32, i32, bool)>, true);
        while !q2::QUIT.load(Relaxed) {
            let moving = (to as f32 - at).abs() > 0.004;
            if moving { at += (to as f32 - at) * 0.28; dirty = true; } else if at != to as f32 { at = to as f32; dirty = true; }
            dirty |= covers.step(games, to);
            if dirty {
                covers.draw(&mut self.canvas, games, at, &format!("{} / {}", to + 1, games.len()));
                self.show();
                dirty = false;
            }
            for e in self.input.wait(if moving { 12 } else { 50 }) {
                let step = |to: usize, n: i32| (to as i32 + n).clamp(0, games.len() as i32 - 1) as usize;
                match e {
                    Event::Wheel(n) => to = step(to, self.dial.turn(n)),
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

    /// The game's folder, unpacked first if need be; None: the player gave up,
    /// or has been told why not.
    fn open(&mut self, name: &str, path: &Path) -> Option<PathBuf> {
        self.message(name, "Loading...", "Tap the screen while playing for options.");
        let cache = self.data.join("Unpacked");
        let (panel, input, canvas) = (&mut self.panel, &self.input, &mut self.canvas);
        let (mut shown, mut drawn) = (0, Instant::now());
        let result = library::prepare(path, &cache, &mut |done, all| {
            if drawn.elapsed() < Duration::from_millis(100) { return !q2::QUIT.load(Relaxed); }
            drawn = Instant::now();
            if input.wait(0).iter().any(|e| matches!(e, Event::Key(RETURN, false))) || q2::QUIT.load(Relaxed) { return false; }
            let to = (done as f64 / all.max(1) as f64 * 220.0) as i32;
            if to != shown {
                shown = to;
                canvas.panel(76, 206, 223, 8, 4, 0x2a303c);
                if to >= 8 { canvas.panel(76, 206, to + 3, 8, 4, LIT); }
                panel.show(canvas);
            }
            true
        });
        match result {
            Ok(b) => Some(b),
            Err(e) if library::cancelled(&e) => None,
            Err(e) if library::no_room(&e) => { self.hold_message(name, "Not enough room on the card", "", ""); None }
            Err(e) => { eprintln!("can't open {}: {e}", path.display()); self.hold_message(name, "Can't open this game", "", &e.to_string()); None }
        }
    }

    fn play(&mut self, name: &str, path: &Path) {
        let running = self.data.join("running");
        // Still there from last time: that game took the app down with it.
        if std::fs::read_to_string(&running).is_ok_and(|n| n == name) {
            eprintln!("{name} did not end as it should last time");
            self.canvas.clear(PAGE);
            let picked = self.choose(name, "It closed unexpectedly last time.", &[("Try again", ""), ("Safe mode (slower)", ""), ("Cancel", "")], 0);
            if !matches!(picked, Some(0 | 1)) { return; }
            if picked == Some(1) { Options::make_safe(&self.data, name); }
        }
        let Some(bundle) = self.open(name, path) else { return };
        let _ = std::fs::write(&running, name);
        self.play_in(name, &bundle);
        let _ = std::fs::remove_file(&running);
    }
    fn play_in(&mut self, name: &str, bundle: &Path) {
        let saves = self.data.join("Saves").join(name);
        let before = Options::read(&self.data, name, false);
        let mut s = match Session::start(bundle, &saves, before.sound, before.safe) { Ok(s) => s, Err(e) => { eprintln!("can't start: {e}"); return self.hold_message(name, "Can't open this game", "", &e) } };
        let mut opt = Options::read(&self.data, name, s.by_touch);
        eprintln!("playing {name} from {}", bundle.display());
        let (mut seen, mut touch, mut force) = (0, None::<(i32, i32, bool)>, true);
        let (mut clock, mut frames, mut last, mut slowest) = (Instant::now(), 0, Instant::now(), Duration::ZERO);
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
            if now != seen || force {
                if now != seen { slowest = slowest.max(last.elapsed()); last = Instant::now(); }
                frames += now.wrapping_sub(seen);
                seen = now;
                if s.picture() || force { // a still picture stays where it is
                    self.canvas.clear(0);
                    self.canvas.picture(&s.frame, opt.fill);
                    self.show();
                }
                force = false;
            }
            if clock.elapsed() >= Duration::from_secs(10) {
                let rss = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().find_map(|l| l.strip_prefix("VmRSS:")?.trim().strip_suffix("kB")?.trim().parse::<u32>().ok()).unwrap_or(0);
                eprintln!("{:.1} frames a second, longest wait {} ms, {} MB", frames as f32 / clock.elapsed().as_secs_f32(), slowest.as_millis(), rss >> 10);
                clock = Instant::now(); frames = 0; slowest = Duration::ZERO;
            }
            if menu {
                s.pause(true);
                s.release_all();
                held.clear();
                let mut row = 0;
                loop {
                    self.canvas.clear(0);
                    self.canvas.picture(&s.frame, opt.fill);
                    let rows = [("Resume", ""),
                        ("Sound", if !sound::can_take_sound() { "Update Q2 Pod" } else if opt.sound { "Game" } else { "My music" }),
                        ("Picture", if opt.fill { "Full width" } else { "Original size" }),
                        ("Wheel", if opt.touch { "Touch" } else { "Turn" }),
                        ("Speed", if opt.safe { "Safe mode (slower)" } else { "Fast" }),
                        ("Save and leave", "")];
                    match self.choose(name, "", &rows, row) {
                        Some(1) => { row = 1; opt.sound = !opt.sound; s.sound(opt.sound); s.pause(true); }
                        Some(2) => { row = 2; opt.fill = !opt.fill; }
                        Some(3) => { row = 3; opt.touch = !opt.touch; }
                        Some(4) => { row = 4; opt.safe = !opt.safe; s.set_safe(opt.safe); }
                        Some(5) => { self.message(name, "Saving...", ""); s.quit(Duration::from_secs(2)); return; }
                        _ => break,
                    }
                    opt.write(&self.data, name);
                }
                (force, clock, frames, last, slowest) = (true, Instant::now(), 0, Instant::now(), Duration::ZERO);
                seen = s.frames.load(Relaxed);
                s.pause(false);
            }
        }
        let crashed = s.crashed();
        s.quit(Duration::ZERO);
        if crashed { self.hold_message(name, "The game stopped", "", "q2-ipg-emu.log"); }
    }

    fn run(&mut self) {
        let last = self.data.join("last");
        let mut covers = covers::Covers::new(self.data.join("Covers"));
        let mut tidied = false;
        while !q2::QUIT.load(Relaxed) {
            let games = library::scan(&self.games);
            if games.is_empty() { return self.hold_message("", "No games yet", "Copy your unlocked iPod games (.ipg) to this folder on the card:", ".emuhub/ROMs/ipod"); }
            if !tidied { library::tidy(&self.data.join("Unpacked"), &games); tidied = true; }
            let was = std::fs::read_to_string(&last).unwrap_or_default();
            let at = games.iter().position(|g| g.name == was.trim()).unwrap_or(0);
            let Some(i) = self.browse(&games, &mut covers, at) else { return };
            covers.rest();
            let _ = std::fs::write(&last, &games[i].name);
            let name = &games[i].name;
            match covers.state(&games[i]) {
                library::State::Ready => self.play(name, &games[i].path),
                library::State::Locked => self.hold_message(name, "Locked by FairPlay", "Only unlocked games can be played.", ""),
                library::State::Damaged => self.hold_message(name, "Can't be read", "", ""),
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
    let bundle = library::prepare(game, &tmp, &mut |_, _| true).map_err(|e| e.to_string())?;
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
    if let Some(path) = shot { ppm(&picture(&e), Path::new(path))?; }
    Ok(())
}
fn ppm((w, h, px): &(usize, usize, Vec<u32>), path: &Path) -> Result<(), String> {
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in px { out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]); }
    std::fs::write(path, out).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step { Key(EappKey, bool), Wheel(i32), Finger(Option<u8>), Shot }
/// `--trace`'s script, as (frame, what), in order.
fn steps(script: &str) -> Result<Vec<(u64, Step)>, String> {
    let mut out = Vec::new();
    for word in script.split_whitespace() {
        let bad = || format!("can't read the step {word:?}");
        let (at, what) = word.split_once(':').ok_or_else(bad)?;
        let at: u64 = at.parse().map_err(|_| bad())?;
        let (name, held) = match what.split_once('*') { Some((n, h)) => (n, h.parse().map_err(|_| bad())?), None => (what, 3) };
        let key = match name { "centre" => Some(EappKey::Action), "menu" => Some(EappKey::Menu), "play" => Some(EappKey::Down), "prev" => Some(EappKey::Left), "next" => Some(EappKey::Right), _ => None };
        match (key, name) {
            (Some(k), _) => { out.push((at, Step::Key(k, true))); out.push((at + held, Step::Key(k, false))); }
            (_, "shot") => out.push((at, Step::Shot)),
            (_, "t-") => out.push((at, Step::Finger(None))),
            _ if name.starts_with('w') => out.push((at, Step::Wheel(name[1..].parse().map_err(|_| bad())?))),
            _ if name.starts_with('t') => out.push((at, Step::Finger(Some(name[1..].parse().map_err(|_| bad())?)))),
            _ => return Err(bad()),
        }
    }
    out.sort_by_key(|s| s.0);
    Ok(out)
}

/// Print a checksum of the picture after each of `frames` game frames: the
/// same with and without the recompiler (LITEWHEEL_JIT=0) means they agree.
fn trace(game: &Path, frames: u64, wav: Option<&String>, script: &str, shots: &Path) -> Result<(), String> {
    let script = steps(script)?;
    std::env::set_var("LITEWHEEL_EAPP_FIXED_CLOCK", "1");
    let tmp = std::env::temp_dir().join("q2-ipg-emu-trace");
    let bundle = library::prepare(game, &tmp, &mut |_, _| true).map_err(|e| e.to_string())?;
    let mut e = play::load(&bundle, &tmp.join(format!("saves-{}", std::process::id())))?;
    let sounds = e.audio_event_queue();
    let mut controls = e.take_controls().ok_or("no controls")?;
    let mut finger = e.wheel_touch_callback();
    let (mut mixer, mut sound) = (sound::Mixer::default(), Vec::<i16>::new());
    let (mut seen, mut steps) = (0, 0u64);
    while e.frame_count() < frames && !e.is_halted() && steps < 4_000_000_000 {
        e.run_cycles(1).map_err(|e| format!("game stopped: {e:#010x?}"))?;
        while e.frame_count() == seen && !e.is_halted() && steps < 4_000_000_000 { e.run_cycles(997).map_err(|e| format!("game stopped: {e:#010x?}"))?; steps += 997; }
        steps += 1;
        seen = e.frame_count();
        let sum = picture(&e).2.iter().fold(0x811c_9dc5u32, |h, &p| (h ^ (p & 0xffffff)).wrapping_mul(0x0100_0193));
        println!("{seen} {sum:08x}");
        for (_, what) in script.iter().filter(|s| s.0 == seen as u64) {
            match *what {
                Step::Key(k, down) => if let Some(f) = controls.keys.get_mut(&k) { f(down) },
                Step::Wheel(n) => if let Some(f) = controls.wheel.as_mut() { f((0.0, n as f32 / 2.0)) },
                Step::Finger(at) => finger(at),
                Step::Shot => { let _ = std::fs::create_dir_all(shots); ppm(&picture(&e), &shots.join(format!("{seen:06}.ppm")))?; }
            }
        }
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

extern "C" { fn q2_catch_crashes(); }

fn start(args: Vec<String>) -> i32 {
    if args.get(1).is_some_and(|a| a == "--bench") {
        let (Some(game), Some(Ok(secs))) = (args.get(2), args.get(3).map(|s| s.parse())) else { eprintln!("usage: q2-ipg-emu --bench GAME SECONDS [SHOT.ppm]"); return 2 };
        return match bench(Path::new(game), secs, args.get(4)) { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } };
    }
    if args.get(1).is_some_and(|a| a == "--trace") {
        let (Some(game), Some(Ok(n))) = (args.get(2), args.get(3).map(|s| s.parse())) else { eprintln!("usage: q2-ipg-emu --trace GAME FRAMES [SOUND.wav|-] [SCRIPT [SHOTS]]"); return 2 };
        let text = |i: usize| args.get(i).map_or("", |s| s.as_str());
        return match trace(Path::new(game), n, args.get(4).filter(|w| *w != "-"), text(5), Path::new(args.get(6).map_or(".", |s| s.as_str()))) { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } };
    }
    let card = PathBuf::from(std::env::var_os("Q2_CARD_ROOT").unwrap_or_else(|| "/mnt/mmc".into()));
    let (games, data) = (card.join(".emuhub/ROMs/ipod"), card.join(".emuhub/q2-ipg-emu"));
    q2::log_to(&data);
    q2::catch_term();
    unsafe { q2_catch_crashes(); }
    let _ = std::fs::create_dir_all(&games);
    let home = args.first().map(PathBuf::from).and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let config = PathBuf::from(std::env::var_os("Q2_DATA_ROOT").unwrap_or_else(|| "/mnt/data".into()));
    let translated = lang::start(&config, &home.join("lang"));
    eprintln!("q2-ipg-emu {}{}", env!("CARGO_PKG_VERSION"), if translated { ", translated" } else { "" });
    let dial = Dial::new(&String::from_utf8_lossy(&std::fs::read(config.join("config.ini")).unwrap_or_default()));
    let (panel, input) = match (q2::Panel::open(), q2::Input::open()) { (Ok(p), Ok(i)) => (p, i), (p, i) => { eprintln!("display {:?}, input {:?}", p.err(), i.err()); return 1 } };
    App { panel, input, canvas: Canvas::new(), dial, games, data }.run();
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
