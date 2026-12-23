//! Cover Flow: the games' pictures, turning past as the wheel moves.
use crate::library::{self, Game};
use crate::screen::{mix, Canvas, H, W};
use std::collections::HashMap;
use std::os::raw::{c_int, c_void};
use std::path::{Path, PathBuf};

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

pub struct Covers { have: HashMap<PathBuf, Vec<u32>>, cache: PathBuf }
impl Covers {
    pub fn new(cache: PathBuf) -> Covers { let _ = std::fs::create_dir_all(&cache); Covers { have: HashMap::new(), cache } }
    fn load(&self, g: &Game) -> Vec<u32> {
        let stamp = |p: &Path| std::fs::metadata(p).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let beside: u64 = ["png", "jpg", "jpeg"].iter().map(|e| stamp(&PathBuf::from(format!("{}.{e}", if g.path.is_dir() { g.path.clone() } else { g.path.with_extension("") }.display())))).max().unwrap_or(0);
        let file = self.cache.join(format!("{}-{}-{beside}.rgb", g.name, stamp(&g.path)));
        if let Ok(d) = std::fs::read(&file) { if d.len() == SIDE * SIDE * 3 { return d.chunks_exact(3).map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect(); } }
        let px = library::artwork(&g.path).and_then(|d| square(&d)).unwrap_or_else(|| tile(&g.name));
        let _ = std::fs::write(&file, px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect::<Vec<_>>());
        px
    }
    /// Load one picture near `at` that isn't there yet; true if it did.
    pub fn step(&mut self, games: &[Game], at: usize) -> bool {
        for d in 0..=5i64 { for i in [at as i64 + d, at as i64 - d] {
            let Some(g) = usize::try_from(i).ok().and_then(|i| games.get(i)) else { continue };
            if !self.have.contains_key(&g.path) {
                if self.have.len() > 24 { let keep: Vec<_> = games.iter().enumerate().filter(|(k, _)| k.abs_diff(at) <= 6).map(|(_, g)| g.path.clone()).collect(); self.have.retain(|p, _| keep.contains(p)); }
                let px = self.load(g);
                self.have.insert(g.path.clone(), px);
                return true;
            }
        } }
        false
    }

    /// `at`: which game is in the middle; between whole numbers while turning.
    pub fn draw(&self, c: &mut Canvas, games: &[Game], at: f32, note: &str) {
        c.clear(PAGE);
        let mid = at.round() as i64;
        for d in (0..=5i64).rev() {
            for i in if d == 0 { vec![mid] } else { vec![mid - d, mid + d] } {
                let Some(g) = usize::try_from(i).ok().and_then(|i| games.get(i)) else { continue };
                self.cover(c, self.have.get(&g.path), i as f32 - at);
            }
        }
        if let Some(g) = games.get(mid.max(0) as usize) { c.centre(262, true, &Canvas::fit(&g.name, true, 290), INK); }
        c.centre(284, false, note, SOFT);
    }
    fn cover(&self, c: &mut Canvas, px: Option<&Vec<u32>>, off: f32) {
        let turn = off.clamp(-1.0, 1.0);
        let side = turn.abs();
        let wide = SIDE as f32 * (1.0 - 0.58 * side);
        let size = 1.0 - 0.10 * side;
        let x = W as f32 / 2.0 + turn * 96.0 + (off - turn) * 40.0 - wide / 2.0;
        let dim = (side * 90.0) as u32;
        for col in 0..wide as i32 {
            let sx = x as i32 + col;
            if sx < 0 || sx >= W as i32 { continue; }
            let t = (col as f32 + 0.5) / wide;
            // the edge nearer the middle is further away
            let near = if turn < 0.0 { 1.0 - t } else { t };
            let tall = SIDE as f32 * size * (1.0 - 0.22 * side * (1.0 - near));
            let u = ((t * SIDE as f32) as usize).min(SIDE - 1);
            let top = FLOOR as f32 - 8.0 * side - tall;
            let step = SIDE as f32 / tall;
            for row in 0..tall as i32 {
                let y = top as i32 + row;
                if y < 0 || y >= H as i32 { continue; }
                let v = ((row as f32 + 0.5) * step) as usize;
                let p = px.map_or(0x1b1f28, |px| px[v.min(SIDE - 1) * SIDE + u]);
                c.px[y as usize * W + sx as usize] = mix(p, PAGE, dim);
                // the floor's reflection
                let r = top as i32 + 2 * tall as i32 - row + 1;
                let deep = tall as i32 - row;
                if deep < 44 && r < H as i32 { c.px[r as usize * W + sx as usize] = mix(p, PAGE, 190 + deep as u32 * 66 / 44); }
            }
        }
    }
}
