//! The span renderer against the plain per-pixel method it replaces.
use super::*;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn below(&mut self, n: u32) -> u32 { (self.next() >> 4) % n }
    fn unit(&mut self) -> f32 { self.below(10_001) as f32 / 10_000.0 }
    fn one_in(&mut self, n: u32) -> bool { self.below(n) == 0 }
}

fn rgba(p: u32) -> [u8; 4] { [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8] }

/// Barycentrics for every pixel, floats throughout.
/// `before`: a triangle whose pixels are done already. `edge`: how far past an
/// edge still counts, so that rounding doesn't break up a row that lies on it.
fn reference(gl: &mut RetailGl, [a, b, c]: [&Vertex; 3], before: Option<[&Vertex; 3]>, edge: f32, textured: bool, draw_1_to_1: bool) {
    let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
    if area.abs() < 1e-6 { return; }
    let tex = if textured { gl.textures.get(&gl.bound_texture_u0) } else { None };
    let span = |f: fn(&Vertex) -> f32| { let v = [f(a), f(b), f(c)]; (v.iter().copied().fold(f32::MAX, f32::min), v.iter().copied().fold(f32::MIN, f32::max)) };
    let size = |f: fn(&Vertex) -> f32| span(f).1 - span(f).0;
    let near = |t: f32, p: f32| p > 0.5 && (t / p - 1.0).abs() < 0.02;
    let nearest = draw_1_to_1 || (near(size(|p| p.u), size(|p| p.x)) && near(size(|p| p.w), size(|p| p.y)));
    let rect = |(lo, hi): (f32, f32), n: usize| { let lo = (lo.floor().max(0.0) as usize).min(n - 1); (lo, ((hi.ceil() as isize - 1).max(lo as isize) as usize).min(n - 1)) };
    let additive = gl.additive_pipes.contains(&gl.pipeline);
    let modulate = gl.modulate != [1.0; 4] && (matches!(gl.pipeline, 1 | 8 | 10 | 16 | 17) || tex.map_or(false, |t| t.alpha_only) && !(gl.attr_enabled[2] && gl.arrays[2].is_some()));
    for y in 0..FB_HEIGHT {
        for x in 0..FB_WIDTH {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((b.x - fx) * (c.y - fy) - (c.x - fx) * (b.y - fy)) / area;
            let w1 = ((c.x - fx) * (a.y - fy) - (a.x - fx) * (c.y - fy)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -edge || w1 < -edge || w2 < -edge { continue; }
            if let Some([a, b, c]) = before {
                let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
                let w0 = ((b.x - fx) * (c.y - fy) - (c.x - fx) * (b.y - fy)) / area;
                let w1 = ((c.x - fx) * (a.y - fy) - (a.x - fx) * (c.y - fy)) / area;
                if w0 >= -edge && w1 >= -edge && 1.0 - w0 - w1 >= -edge { continue; }
            }
            let mix = |f: &dyn Fn(&Vertex) -> f32| w0 * f(a) + w1 * f(b) + w2 * f(c);
            let mut rgb = [0, 1, 2].map(|i| (mix(&|p| p.rgb[i]) + 1e-5).clamp(0.0, 1.0) * 255.0);
            let vertex_alpha = mix(&|p| p.a).clamp(0.0, 1.0);
            let mut alpha = vertex_alpha * 255.0;
            if let Some(t) = tex {
                let (ur, vr) = (rect(span(|p| p.u), t.w), rect(span(|p| p.w), t.h));
                let u = (mix(&|p| p.u) - 0.5).clamp(ur.0 as f32, ur.1 as f32);
                let v = (mix(&|p| p.w) - 0.5).clamp(vr.0 as f32, vr.1 as f32);
                let (x0, y0) = (u as usize, v as usize);
                let (mut du, mut dv) = (u - x0 as f32, v - y0 as f32);
                if nearest { du = (du > TIE_U) as u8 as f32; dv = (dv > TIE_V) as u8 as f32; }
                let mut sum = [0f32; 4];
                for (px, py, w) in [(x0, y0, (1.0 - du) * (1.0 - dv)), (x0 + 1, y0, du * (1.0 - dv)), (x0, y0 + 1, (1.0 - du) * dv), (x0 + 1, y0 + 1, du * dv)] {
                    let p = rgba(t.px[py.min(vr.1) * t.w + px.min(ur.1)]);
                    let a = p[3] as f32 * w;
                    for i in 0..3 { sum[i] += p[i] as f32 * a; }
                    sum[3] += a;
                }
                if sum[3].round() < 8.0 { continue; }
                if !t.alpha_only { for i in 0..3 { rgb[i] = rgb[i].floor() * sum[i] / sum[3] / 255.0; } }
                alpha = sum[3] * vertex_alpha;
            }
            if modulate {
                for i in 0..3 { rgb[i] *= gl.modulate[i]; }
                alpha *= gl.modulate[3];
                if alpha.round() < 8.0 { continue; }
            }
            let row = FB_HEIGHT - 1 - y;
            let d = &mut gl.framebuffer[row * FB_WIDTH + x];
            let (k, under) = (alpha / 255.0, rgba(*d));
            let [r, g, b] = [0, 1, 2].map(|i| if additive { under[i] as f32 + rgb[i] * k } else { rgb[i] * k + under[i] as f32 * (1.0 - k) }.round().clamp(0.0, 255.0) as u8);
            *d = argb([r, g, b, 255]);
        }
    }
}

fn scene(r: &mut Rng) -> (RetailGl, Vec<Vertex>, bool, bool) {
    let mut gl = RetailGl::new();
    let shade = r.next();
    for (i, p) in gl.framebuffer.iter_mut().enumerate() { let c = |k: u32| ((i as u32 * 3 + k) / 7 * 13 ^ shade) as u8; *p = argb([c(0), c(1), c(2), 255]); }
    let (w, h) = ([16, 64, 100, 256][r.below(4) as usize], [16, 64, 77, 256][r.below(4) as usize]);
    let kind = r.below(4); // opaque, cut-out, soft edges, coverage only
    let px = (0..w * h).map(|i| {
        let (x, y) = (i % w, i / w);
        let a = match kind { 0 => 255, 1 => if (x / 5 + y / 3) % 2 == 0 { 255 } else { 0 }, _ => (x * 9 + y * 5) as u8 };
        argb([(x * 7 + y) as u8, (y * 5) as u8, (x * 3 ^ y) as u8, a])
    }).collect();
    gl.textures.insert(1, Texture { w, h, px, alpha_only: kind == 3 });
    gl.bound_texture_u0 = 1;
    gl.pipeline = [0, 0, 0, 1, 8, 16, 17][r.below(7) as usize];
    if r.one_in(3) { gl.modulate = [r.unit(), r.unit(), r.unit(), if r.one_in(2) { 1.0 } else { r.unit() }]; }
    let textured = !r.one_in(4) && gl.pipeline != 1;
    // a quad: placed on whole, half or any pixels, 1:1 or scaled, flipped, turned
    let grid = |r: &mut Rng, n: u32| { let v = r.below(n) as f32; match r.below(3) { 0 => v, 1 => v + 0.5, _ => v + r.unit() } };
    let (tw, th) = (1.0 + r.below(w as u32) as f32, 1.0 + r.below(h as u32) as f32);
    let (u, v) = (r.below((w as f32 - tw) as u32 + 1) as f32, r.below((h as f32 - th) as u32 + 1) as f32);
    let one_to_one = r.one_in(2);
    let (sw, sh) = if one_to_one { (tw, th) } else { (1.0 + r.below(300) as f32 + r.unit(), 1.0 + r.below(220) as f32 + r.unit()) };
    let (x, y) = (grid(r, 340) - 30.0, grid(r, 260) - 30.0);
    let turn = if !one_to_one && r.one_in(2) { r.unit() * 6.283 } else { 0.0 };
    let (fu, fv) = (r.one_in(3), r.one_in(3));
    let flat = r.one_in(2);
    let base = ([r.unit(), r.unit(), r.unit()], if r.one_in(2) { 1.0 } else { r.unit() });
    let white = r.one_in(2);
    let v = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].iter().map(|&(cx, cy): &(f32, f32)| {
        let (px, py) = (cx * sw, cy * sh);
        let (sin, cos) = turn.sin_cos();
        let (rgb, a) = if white { ([1.0; 3], 1.0) } else if flat { base } else { ([r.unit(), r.unit(), r.unit()], r.unit()) };
        Vertex { x: x + px * cos - py * sin, y: y + px * sin + py * cos, u: u + if fu { 1.0 - cx } else { cx } * tw, w: v + if fv { 1.0 - cy } else { cy } * th, rgb, a }
    }).collect();
    (gl, v, textured, one_to_one && turn == 0.0)
}

#[test]
fn spans_match_the_per_pixel_method() {
    let n: u32 = std::env::var("GL_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
    let (mut worst, mut drawn, mut far) = (0u32, 0u64, 0u64);
    let (mut total, mut rectangles) = (0u64, 0);
    for seed in 1..=n {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9) | 1);
        let (mut gl, v, textured, one) = scene(&mut r);
        let before = gl.framebuffer.clone();
        let (first, second) = ([0, 1, 2].map(|i: usize| &v[i]), [0, 2, 3].map(|i: usize| &v[i]));
        let whole = rectangle(first, second);
        rectangles += whole.is_some() as u32;
        let edge = if whole.is_some() { 4e-7 } else { 0.0 };
        reference(&mut gl, first, None, edge, textured, one);
        reference(&mut gl, second, whole.is_some().then_some(first), edge, textured, one);
        let want = std::mem::replace(&mut gl.framebuffer, before.clone());
        if whole.is_some() { gl.fill(first, whole, textured, one); } else { gl.fill(first, None, textured, one); gl.fill(second, None, textured, one); }
        let mut bad = 0;
        assert!(gl.framebuffer.iter().all(|p| p >> 24 == 255));
        for ((w, g), b) in want.iter().zip(&gl.framebuffer).zip(&before).flat_map(|((w, g), b)| { let (w, g, b) = (rgba(*w), rgba(*g), rgba(*b)); [0, 1, 2].map(|i| ((w[i], g[i]), b[i])) }) {
            let d = w.abs_diff(g) as u32;
            worst = worst.max(d);
            drawn += (w != b) as u64;
            bad += (d > 10) as u64; // up to 8 is a faint edge on either side of the alpha limit
            total += d as u64;
        }
        far += bad;
        // a few edge pixels may fall the other way; an area never may
        assert!(bad <= 60, "seed {seed}: {bad} channels off, textured {textured} 1:1 {one} pipe {} {:?} vs", gl.pipeline, v.iter().map(|p| (p.x, p.y, p.u, p.w, p.rgb, p.a)).collect::<Vec<_>>());
    }
    assert!(rectangles > n / 4 && rectangles < n, "{} rectangles", rectangles);
    println!("{n} scenes, {rectangles} rectangles, {drawn} channels drawn, {far} more than 10 apart, average {:.3}, worst {worst}", total as f64 / drawn as f64);
    assert!(far * 5000 < drawn && total * 2 < drawn, "too far apart: {} of {}, {} in all", far, drawn, total);
}

/// Guest memory at 0x1000, readable in one piece or only a value at a time.
struct Ram { bytes: Vec<u8>, whole: bool }
impl Memory for Ram {
    fn r8(&mut self, a: u32) -> crate::error::MemResult<u8> { self.bytes.get(a.wrapping_sub(0x1000) as usize).copied().ok_or(crate::error::MemException::Unexpected) }
    fn r16(&mut self, a: u32) -> crate::error::MemResult<u16> { Ok(self.r8(a)? as u16 | (self.r8(a + 1)? as u16) << 8) }
    fn r32(&mut self, a: u32) -> crate::error::MemResult<u32> { Ok(self.r16(a)? as u32 | (self.r16(a + 2)? as u32) << 16) }
    fn w32(&mut self, a: u32, v: u32) -> crate::error::MemResult<()> { let i = (a - 0x1000) as usize; self.bytes[i..i + 4].copy_from_slice(&v.to_le_bytes()); Ok(()) }
    fn slice(&self, a: u32, n: usize) -> Option<&[u8]> { if self.whole { self.bytes.get(a.wrapping_sub(0x1000) as usize..)?.get(..n) } else { None } }
}

#[test]
fn uploads_read_every_format() {
    let bytes: Vec<u8> = (0..4096u32).map(|i| (i * 37 >> 2) as u8).collect();
    let (w, h) = (5usize, 3usize);
    let scale = |v: u32, max: u32| ((v * 255 + max / 2) / max) as u8;
    for whole in [true, false] {
        let mut ram = Ram { bytes: bytes.clone(), whole };
        let mut mem = GuestMem(&mut ram);
        for (format, ty) in [(0x1907, 0x1401), (0x1908, 0x1401), (0x190a, 0x1401), (0x1909, 0x1401), (0x1906, 0x1401), (0x1907, 0x8363), (0x1908, 0x8034), (0x1908, 0x8033)] {
            let mut gl = RetailGl::new();
            gl.bound_texture = 3;
            gl.upload_plain(&mut mem, w, h, format, ty, 0x1000);
            let t = &gl.textures[&3];
            assert_eq!((t.w, t.h, t.alpha_only), (w, h, format == 0x1906));
            for i in 0..w * h {
                let b = |n: usize, k: usize| bytes[i * n + k];
                let p = b(2, 0) as u32 | (b(2, 1) as u32) << 8;
                let want = match (format, ty) {
                    (0x1907, 0x1401) => [b(3, 0), b(3, 1), b(3, 2), 255],
                    (0x1908, 0x1401) => [b(4, 0), b(4, 1), b(4, 2), b(4, 3)],
                    (0x190a, _) => [b(2, 0), b(2, 0), b(2, 0), b(2, 1)],
                    (0x1909, _) => [b(1, 0), b(1, 0), b(1, 0), 255],
                    (0x1906, _) => [0, 0, 0, b(1, 0)],
                    (_, 0x8363) => [scale(p >> 11, 31), scale(p >> 5 & 63, 63), scale(p & 31, 31), 255],
                    (_, 0x8034) => [scale(p >> 11, 31), scale(p >> 6 & 31, 31), scale(p >> 1 & 31, 31), if p & 1 == 1 { 255 } else { 0 }],
                    _ => [p >> 12, p >> 8 & 15, p >> 4 & 15, p & 15].map(|v| (v * 17) as u8),
                };
                assert_eq!(rgba(t.px[i]), want, "format {:#x} type {:#x} whole {} at {}", format, ty, whole, i);
            }
        }
        // four-bit paletted (RGBA8 colours), odd size, then a new palette alone
        let mut gl = RetailGl::new();
        gl.bound_texture = 4;
        gl.upload_paletted(&mut mem, w, h, 0x1000, 0x8b91, 64 + 8);
        for i in 0..w * h {
            let pair = bytes[64 + i / 2];
            let c = if i % 2 == 0 { pair >> 4 } else { pair & 15 } as usize;
            assert_eq!(rgba(gl.textures[&4].px[i]), bytes[c * 4..c * 4 + 4]);
        }
        let first = gl.paletted_indices[&4].2.clone();
        gl.upload_paletted(&mut mem, w, h, 0x1100, 0x8b91, 64);
        assert_eq!(gl.paletted_indices[&4].2, first);
        assert_eq!(rgba(gl.textures[&4].px[0]), bytes[0x100 + first[0] as usize * 4..][..4]);
    }
}

#[test]
fn deletes_free_only_names_given_out() {
    let mut ram = Ram { bytes: vec![0; 256], whole: true };
    let mut gl = RetailGl::new();
    let call = |gl: &mut RetailGl, ram: &mut Ram, n: u32, r: [u32; 4]| gl.call(&mut GuestMem(ram), n, r, 0x1080);
    call(&mut gl, &mut ram, 45, [3, 0x1000, 0, 0]);
    for name in 1..=3 { gl.bound_texture = name; gl.upload_plain(&mut GuestMem(&mut ram), 2, 2, 0x1908, 0x1401, 0x1000); }
    // names 2 and one never given out: not this call, whatever it is
    ram.w32(0x1040, 2).unwrap(); ram.w32(0x1044, 900).unwrap();
    assert_eq!(call(&mut gl, &mut ram, 29, [2, 0x1040, 0, 0]), None);
    assert_eq!(gl.textures.len(), 3);
    ram.w32(0x1044, 0).unwrap();
    call(&mut gl, &mut ram, 29, [2, 0x1040, 0, 0]);
    assert!(gl.textures.len() == 2 && !gl.textures.contains_key(&2));
}

#[test]
fn blending_is_exact() {
    for alpha in 0..=255u32 { for s in (0..256u32).step_by(5) { for under in (0..256u32).step_by(3) {
        let mut d = argb([under as u8, 255 - under as u8, under as u8, 255]);
        blend(&mut d, pack([s, s, 255 - s]), alpha);
        let want = |s: u32, d: u32| div255(s * alpha + d * (255 - alpha)) as u8;
        assert_eq!(rgba(d), [want(s, under), want(s, 255 - under), want(255 - s, under), 255], "{s} over {under} by {alpha}");
    } } }
}
#[test]
fn only_upright_even_rectangles_are_filled_as_one() {
    let v = |x: f32, y: f32| Vertex { x, y, u: x * 2.0, w: 9.0 - y, rgb: [1.0; 3], a: 1.0 };
    let (tl, tr, bl, br) = (v(1.0, 2.0), v(5.0, 2.0), v(1.0, 9.0), v(5.0, 9.0));
    for (s, t, want) in [
        ([&tl, &tr, &br], [&tl, &br, &bl], true), ([&tl, &tr, &bl], [&tr, &bl, &br], true), ([&bl, &tl, &tr], [&br, &bl, &tr], true),
        ([&tl, &tr, &br], [&tl, &tr, &br], false), ([&tl, &tr, &br], [&tl, &tr, &bl], false),
    ] { assert_eq!(rectangle(s, t).is_some(), want); }
    for other in [Vertex { u: 3.0, ..v(1.0, 9.0) }, Vertex { a: 0.5, ..v(1.0, 9.0) }, Vertex { rgb: [0.0; 3], ..v(1.0, 9.0) }, v(1.5, 9.0), v(1.0, f32::NAN)] {
        assert!(rectangle([&tl, &tr, &br], [&tl, &br, &other]).is_none());
    }
}
