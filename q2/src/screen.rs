//! A 375x320 canvas: text, boxes and the game's picture.
use crate::lang;
pub const W: usize = 375;
pub const H: usize = 320;
pub const GAME_W: usize = 320;
pub const GAME_H: usize = 240;
static FONT: &[u8] = include_bytes!("font.bin");

pub struct Canvas { pub px: Vec<u32> }

fn word(p: usize) -> u32 { u32::from_le_bytes([FONT[p], FONT[p + 1], FONT[p + 2], FONT[p + 3]]) }
fn half(p: usize) -> i32 { i16::from_le_bytes([FONT[p], FONT[p + 1]]) as i32 }
fn glyph(big: bool, c: char) -> usize {
    let base = if big { 4 + word(0) as usize + 4 } else { 4 };
    let c = if (' '..='~').contains(&c) { c as usize } else { '?' as usize };
    base + (c - 32) * 14
}
pub fn mix(a: u32, b: u32, t: u32) -> u32 { // t: 0..=256
    let f = |s: u32| (((a >> s & 255) * (256 - t) + (b >> s & 255) * t) >> 8) << s;
    f(0) | f(8) | f(16)
}

impl Canvas {
    pub fn new() -> Canvas { Canvas { px: vec![0; W * H] } }
    pub fn clear(&mut self, c: u32) { self.px.fill(c); }
    pub fn dim(&mut self) { for p in &mut self.px { *p = *p >> 2 & 0x3f3f3f; } }
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for yy in y.max(0)..(y + h).min(H as i32) {
            let row = yy as usize * W;
            self.px[row + x.max(0) as usize..row + (x + w).clamp(0, W as i32) as usize].fill(c);
        }
    }
    /// A box with round corners, its edge smooth.
    pub fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
        for yy in y.max(0)..(y + h).min(H as i32) { for xx in x.max(0)..(x + w).min(W as i32) {
            let (dx, dy) = ((x + r - xx).max(xx - (x + w - 1 - r)).max(0), (y + r - yy).max(yy - (y + h - 1 - r)).max(0));
            let p = &mut self.px[yy as usize * W + xx as usize];
            if dx == 0 || dy == 0 { *p = c; continue; }
            let over = ((dx * dx + dy * dy) as f32).sqrt() - r as f32;
            *p = mix(*p, c, ((0.5 - over).clamp(0.0, 1.0) * 256.0) as u32);
        } }
    }
    /// The app's own words, in the player's language where there is one. `y` is
    /// the first baseline; returns the next. `room`: the width to wrap in.
    pub fn say(&mut self, y: i32, room: i32, big: bool, english: &str, color: u32) -> i32 {
        let Some(lines) = lang::lines(english, big, room) else {
            if big { self.centre(y, true, &Self::fit(english, true, room), color); return y + 24; }
            return self.wrapped(y, room, english, color);
        };
        let mut top = y - if big { 16 } else { 12 };
        for l in &lines { self.ink(l, (W as i32 - l.width()) / 2, top, color); top += l.height().max(if big { 24 } else { 19 }); }
        top + if big { 16 } else { 12 }
    }
    /// One line of them with its left end at `x`, or its right end when `right`.
    pub fn word(&mut self, x: i32, y: i32, room: i32, right: bool, english: &str, color: u32) {
        match lang::lines(english, false, room).as_ref().and_then(|l| l.first()) {
            Some(l) => self.ink(l, if right { x - l.width() } else { x }, y - 5 - l.height() / 2, color),
            None => { let t = Self::fit(english, false, room); self.text(if right { x - Self::width(false, &t) } else { x }, y, false, &t, color) }
        }
    }
    fn ink(&mut self, l: &lang::Line, x: i32, y: i32, color: u32) {
        l.draw(x, y, &mut |x, y, a| if (0..W as i32).contains(&x) && (0..H as i32).contains(&y) { let p = &mut self.px[y as usize * W + x as usize]; *p = mix(*p, color, a + (a >> 7)); });
    }
    pub fn width(big: bool, s: &str) -> i32 { s.chars().map(|c| half(glyph(big, c) + 12)).sum() }
    pub fn text(&mut self, x: i32, y: i32, big: bool, s: &str, color: u32) {
        let base = if big { 4 + word(0) as usize + 4 } else { 4 } + 95 * 14;
        let mut pen = x;
        for c in s.chars() {
            let g = glyph(big, c);
            let (at, w, h) = (base + word(g) as usize, half(g + 4), half(g + 6));
            for yy in 0..h { for xx in 0..w {
                let (px, py) = (pen + half(g + 8) + xx, y + half(g + 10) + yy);
                if px < 0 || py < 0 || px >= W as i32 || py >= H as i32 { continue; }
                let a = FONT[at + (yy * w + xx) as usize] as u32;
                let p = &mut self.px[py as usize * W + px as usize];
                *p = mix(*p, color, a + (a >> 7));
            } }
            pen += half(g + 12);
        }
    }
    pub fn centre(&mut self, y: i32, big: bool, s: &str, color: u32) { self.text((W as i32 - Self::width(big, s)) / 2, y, big, s, color); }
    /// Words wrapped to `room` pixels, centred; returns the next baseline.
    pub fn wrapped(&mut self, mut y: i32, room: i32, s: &str, color: u32) -> i32 {
        let mut line = String::new();
        for word in s.split_whitespace() {
            if !line.is_empty() && Self::width(false, &format!("{line} {word}")) > room { self.centre(y, false, &line, color); y += 19; line.clear(); }
            if !line.is_empty() { line.push(' '); }
            line.push_str(word);
        }
        if !line.is_empty() { self.centre(y, false, &line, color); y += 19; }
        y
    }
    /// Shorten to fit, with dots.
    pub fn fit(s: &str, big: bool, room: i32) -> String {
        if Self::width(big, s) <= room { return s.to_string(); }
        let mut t: String = s.to_string();
        while !t.is_empty() && Self::width(big, &t) + Self::width(big, "...") > room { t.pop(); }
        t.trim_end().to_string() + "..."
    }
    /// The game's 320x240 frame: pixel for pixel, or scaled up to the width.
    pub fn picture(&mut self, frame: &[u32], fill: bool) {
        if frame.len() < GAME_W * GAME_H { return; }
        if !fill {
            let (left, top) = ((W - GAME_W) / 2, (H - GAME_H) / 2);
            for y in 0..GAME_H { let at = (top + y) * W + left; self.px[at..at + GAME_W].copy_from_slice(&frame[y * GAME_W..(y + 1) * GAME_W]); }
            return;
        }
        const OUT_H: usize = 281; // 375 * 3 / 4
        let top = (H - OUT_H) / 2;
        for y in 0..OUT_H {
            let sy = y * (GAME_H - 1) * 256 / (OUT_H - 1);
            let (r0, r1) = (sy / 256 * GAME_W, ((sy / 256 + 1).min(GAME_H - 1)) * GAME_W);
            let row = &mut self.px[(top + y) * W..(top + y + 1) * W];
            for (x, out) in row.iter_mut().enumerate() {
                let sx = x * (GAME_W - 1) * 256 / (W - 1);
                let (x0, x1, fx) = (sx / 256, (sx / 256 + 1).min(GAME_W - 1), (sx & 255) as u32);
                *out = mix(mix(frame[r0 + x0], frame[r0 + x1], fx), mix(frame[r1 + x0], frame[r1 + x1], fx), (sy & 255) as u32);
            }
        }
    }
}
