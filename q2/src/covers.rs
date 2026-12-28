//! Cover Flow: the games' pictures, turning past as the wheel moves.
use crate::library::{self, Game, State};
use crate::screen::{mix, Canvas, H, W};
use std::collections::HashMap;
use std::os::raw::{c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex};

extern "C" {
    fn q2_image(data: *const u8, len: c_int, w: *mut c_int, h: *mut c_int) -> *mut u8;
    fn q2_free(p: *mut c_void);
}
pub const SIDE: usize = 148;
const PAGE: u32 = 0x0b0d12;
const INK: u32 = 0xf2f4f8;
const SOFT: u32 = 0x8b94a5;
const FLOOR: i32 = 214;

/// Any picture, fitted into a SIDE x SIDE square by averaging.
fn square(data: &[u8]) -> Option<Vec<u32>> {
    let (mut w, mut h) = (0, 0);
    let p = unsafe { q2_image(data.as_ptr(), data.len() as c_int, &mut w, &mut h) };
    if p.is_null() { return None; }
    let (w, h) = (w as usize, h as usize);
    let src = unsafe { std::slice::from_raw_parts(p, w * h * 3) };
    let big = w.max(h);
    let (ow, oh) = ((w * SIDE / big).max(1), (h * SIDE / big).max(1));
    let (left, top) = ((SIDE - ow) / 2, (SIDE - oh) / 2);
    let mut out = vec![0x101218; SIDE * SIDE];
    for y in 0..oh { for x in 0..ow {
        let (y0, x0) = (y * h / oh, x * w / ow);
        let (y1, x1) = (((y + 1) * h / oh).max(y0 + 1), ((x + 1) * w / ow).max(x0 + 1));
        let mut sum = [0u32; 3];
        for yy in y0..y1 { for xx in x0..x1 { for c in 0..3 { sum[c] += src[(yy * w + xx) * 3 + c] as u32; } } }
        let n = ((y1 - y0) * (x1 - x0)) as u32;
        out[(top + y) * SIDE + left + x] = sum[0] / n << 16 | sum[1] / n << 8 | sum[2] / n;
    } }
    unsafe { q2_free(p as *mut c_void) };
    Some(out)
}
/// A plain tile with the name, for a game without a picture.
fn tile(name: &str) -> Vec<u32> {
    let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let shades = [(0x2f6fde, 0x173a7c), (0xc2553d, 0x6b2618), (0x2f9e6e, 0x14513a), (0x8a56c9, 0x43246b), (0xb8892b, 0x5e430f), (0x3a94a8, 0x174b57)];
    let (a, b) = shades[(hue >> 5) as usize % shades.len()];
    let mut c = Canvas::new();
    for y in 0..SIDE { for x in 0..SIDE { c.px[y * W + x] = mix(a, b, (y * 256 / SIDE) as u32); } }
    let mut line = String::new();
    let mut lines = Vec::new();
    for word in name.split_whitespace() {
        if !line.is_empty() && Canvas::width(false, &format!("{line} {word}")) > SIDE as i32 - 20 { lines.push(std::mem::take(&mut line)); }
        if !line.is_empty() { line.push(' '); }
        line.push_str(word);
    }
    lines.push(line);
    lines.truncate(5);
    let mut y = SIDE as i32 / 2 + 5 - (lines.len() as i32 - 1) * 9;
    for l in &lines { let l = Canvas::fit(l, false, SIDE as i32 - 12); c.text((SIDE as i32 - Canvas::width(false, &l)) / 2, y, false, &l, INK); y += 18; }
    (0..SIDE).flat_map(|y| c.px[y * W..y * W + SIDE].to_vec()).collect()
}

/// A padlock on a dark disc, (cx, cy) its middle: smooth edges from distances.
fn padlock(c: &mut Canvas, cx: i32, cy: i32) {
    let on = |d: f32| (d.clamp(-0.5, 0.5) * -256.0 + 128.0) as u32; // inside is negative
    for dy in -19..=19i32 { for dx in -19..=19i32 {
        let (x, y) = (dx as f32, dy as f32);
        let p = &mut c.px[(cy + dy) as usize * W + (cx + dx) as usize];
        *p = mix(*p, 0x0b0d12, on(x.hypot(y) - 17.0) * 7 / 8);
        let body = (x.abs() - 7.0).max((y - 4.0).abs() - 5.5);
        let bow = if y < -4.0 { (x.hypot(y + 4.0) - 4.7).abs() - 1.3 } else { ((x.abs() - 4.7).abs() - 1.3).max(y) };
        *p = mix(*p, 0xf6d04c, on(body.min(bow)));
        *p = mix(*p, 0x0b0d12, on((x.hypot(y - 3.0) - 1.9).min((x.abs() - 0.8).max((y - 5.0).abs() - 2.5))));
    } }
}

type Made = (PathBuf, Vec<u32>, State);
/// What the list wants next, nearest first; None: time to stop.
type Wishes = Arc<(Mutex<Option<Vec<(String, PathBuf)>>>, Condvar)>;

/// Pictures are made on a thread of their own, so the list never waits for one.
pub struct Covers { have: HashMap<PathBuf, Vec<u32>>, states: HashMap<PathBuf, State>, wishes: Wishes, made: mpsc::Receiver<Made>, at: usize, thread: Option<std::thread::JoinHandle<()>> }
impl Drop for Covers {
    fn drop(&mut self) { *self.wishes.0.lock().unwrap() = None; self.wishes.1.notify_one(); if let Some(t) = self.thread.take() { let _ = t.join(); } }
}
impl Covers {
    pub fn new(cache: PathBuf) -> Covers {
        let _ = std::fs::create_dir_all(&cache);
        let wishes: Wishes = Arc::new((Mutex::new(Some(Vec::new())), Condvar::new()));
        let (send, made) = mpsc::channel();
        let theirs = wishes.clone();
        let thread = std::thread::Builder::new().stack_size(1 << 20).spawn(move || loop {
            let (name, path) = {
                let mut w = theirs.0.lock().unwrap();
                loop {
                    match w.as_mut() { None => return, Some(list) if !list.is_empty() => break list.remove(0), _ => {} }
                    w = theirs.1.wait(w).unwrap();
                }
            };
            let state = library::state(&path);
            let px = load(&cache, &name, &path);
            if send.send((path, px, state)).is_err() { return; }
        }).ok();
        Covers { have: HashMap::new(), states: HashMap::new(), wishes, made, at: usize::MAX, thread }
    }
    /// Whether a game can run; looked at once.
    pub fn state(&mut self, g: &Game) -> State { *self.states.entry(g.path.clone()).or_insert_with(|| library::state(&g.path)) }
    /// Nothing more for now: a game is about to need the processor.
    pub fn rest(&mut self) { if let Some(w) = self.wishes.0.lock().unwrap().as_mut() { w.clear(); } self.at = usize::MAX; }
    /// Take in finished pictures and ask for those near `at`; true if one came.
    pub fn step(&mut self, games: &[Game], at: usize) -> bool {
        let mut came = false;
        while let Ok((path, px, state)) = self.made.try_recv() { self.states.insert(path.clone(), state); self.have.insert(path, px); came = true; }
        if at != self.at {
            self.at = at;
            if self.have.len() > 24 { let near: Vec<_> = games.iter().enumerate().filter(|(i, _)| i.abs_diff(at) <= 8).map(|(_, g)| &g.path).collect(); self.have.retain(|p, _| near.contains(&p)); }
            let mut near: Vec<_> = games.iter().enumerate().filter(|(i, g)| i.abs_diff(at) <= 6 && !self.have.contains_key(&g.path)).collect();
            near.sort_by_key(|(i, _)| i.abs_diff(at));
            if let Some(w) = self.wishes.0.lock().unwrap().as_mut() { *w = near.into_iter().map(|(_, g)| (g.name.clone(), g.path.clone())).collect(); }
            self.wishes.1.notify_one();
        }
        came
    }

    /// `at`: which game is in the middle; between whole numbers while turning.
    pub fn draw(&self, c: &mut Canvas, games: &[Game], at: f32, note: &str) {
        c.clear(PAGE);
        let mid = at.round() as i64;
        for d in (0..=5i64).rev() {
            for i in if d == 0 { vec![mid] } else { vec![mid - d, mid + d] } {
                let Some(g) = usize::try_from(i).ok().and_then(|i| games.get(i)) else { continue };
                let off = i as f32 - at;
                self.cover(c, self.have.get(&g.path), off);
                if off.abs() < 0.5 && self.states.get(&g.path) == Some(&State::Locked) { padlock(c, W as i32 / 2 + (off * 96.0) as i32 + 50, FLOOR - 26); }
            }
        }
        if let Some(g) = games.get(mid.max(0) as usize) { c.centre(262, true, &Canvas::fit(&g.name, true, 290), INK); }
        let state = games.get(mid.max(0) as usize).and_then(|g| self.states.get(&g.path));
        match state {
            Some(State::Locked) => { c.say(284, 300, false, "Locked by FairPlay", 0xf6d04c); }
            Some(State::Damaged) => { c.say(284, 300, false, "Can't be read", 0xf6d04c); }
            _ => c.centre(284, false, note, SOFT),
        }
    }
    fn cover(&self, c: &mut Canvas, px: Option<&Vec<u32>>, off: f32) {
        let turn = off.clamp(-1.0, 1.0);
        let side = turn.abs();
        let wide = SIDE as f32 * (1.0 - 0.58 * side);
        let size = 1.0 - 0.10 * side;
        let x = W as f32 / 2.0 + turn * 96.0 + (off - turn) * 40.0 - wide / 2.0;
        let dim = (side * 90.0) as u32;
        // a column of the screen covers `across` columns of the picture
        let across = SIDE as f32 / wide;
        let samples = across.ceil().clamp(1.0, 3.0) as usize;
        for col in 0..wide as i32 {
            let sx = x as i32 + col;
            if sx < 0 || sx >= W as i32 { continue; }
            let t = (col as f32 + 0.5) / wide;
            // the edge nearer the middle is further away
            let near = if turn < 0.0 { 1.0 - t } else { t };
            let tall = SIDE as f32 * size * (1.0 - 0.22 * side * (1.0 - near));
            let us: [usize; 3] = std::array::from_fn(|k| (((col as f32 + (k as f32 + 0.5) / samples as f32) * across) as usize).min(SIDE - 1));
            let top = FLOOR as f32 - 8.0 * side - tall;
            let step = SIDE as f32 / tall;
            let (from, to) = (top.floor() as i32, (top + tall).ceil() as i32);
            for y in from.max(0)..to.min(H as i32) {
                // how much of this pixel the cover's slanted edge takes
                let part = ((y + 1) as f32).min(top + tall) - (y as f32).max(top);
                let v = ((y as f32 + 0.5 - top) * step - 0.5).clamp(0.0, SIDE as f32 - 1.0);
                let (v0, fv) = (v as usize, (v.fract() * 256.0) as u32);
                let v1 = (v0 + 1).min(SIDE - 1);
                let p = match px {
                    None => 0x1b1f28,
                    Some(px) => {
                        let at = |k: usize| { let u = us[k]; if fv < 8 { px[v0 * SIDE + u] } else { mix(px[v0 * SIDE + u], px[v1 * SIDE + u], fv) } };
                        match samples { 1 => at(0), 2 => mix(at(0), at(1), 128), _ => mix(mix(at(0), at(2), 128), at(1), 85) }
                    }
                };
                let p = mix(p, PAGE, dim);
                let out = &mut c.px[y as usize * W + sx as usize];
                *out = if part >= 0.996 { p } else { mix(*out, p, (part.max(0.0) * 256.0) as u32) };
                // the floor's reflection
                let deep = to - 1 - y;
                let r = to + deep + 1;
                if deep < 44 && r < H as i32 { c.px[r as usize * W + sx as usize] = mix(p, PAGE, 190 + deep as u32 * 66 / 44); }
            }
        }
    }
}

fn load(cache: &Path, name: &str, path: &Path) -> Vec<u32> {
    let stamp = |p: &Path| std::fs::metadata(p).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let base = if path.is_dir() { path.to_path_buf() } else { path.with_extension("") };
    let beside: u64 = ["png", "jpg", "jpeg"].iter().map(|e| stamp(&PathBuf::from(format!("{}.{e}", base.display())))).max().unwrap_or(0);
    let file = cache.join(format!("{name}-{}-{beside}.rgb", stamp(path)));
    if let Ok(d) = std::fs::read(&file) { if d.len() == SIDE * SIDE * 3 { return d.chunks_exact(3).map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect(); } }
    let px = library::artwork(path).and_then(|d| square(&d)).unwrap_or_else(|| tile(name));
    let _ = std::fs::write(&file, px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect::<Vec<_>>());
    px
}
