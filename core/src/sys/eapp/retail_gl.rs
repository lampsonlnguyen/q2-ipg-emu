//! Retail OpenGLES model: a GL state machine and software rasteriser.
//!
//! Ported from siggifly/ipod-emulator `tools/ipod-machine/src/lib.rs`
//! (`upload_*`, `attr`, `project`, `draw_*`, `fill_triangle` and the
//! `Stub::Gl*` handlers), GPL-3.0-or-later. That implementation was built up
//! draw call by draw call against the real titles; the comments that explain
//! each measured rule are kept with the code they justify.
//!
//! fliwheel's older live-GL path infers which upload a draw uses; this model
//! follows the API instead: textures by name through `glBindTexture`, vertex
//! arrays through `glVertexAttribPointer`, and a projection from the game's own
//! matrix uniform. Select it with `FLIWHEEL_EAPP_GL_MODEL=retail|live`.

use std::collections::{HashMap, HashSet};

use crate::memory::Memory;

pub(super) const FB_WIDTH: usize = 320;
pub(super) const FB_HEIGHT: usize = 240;

/// Guest memory as the renderer sees it: unmapped reads are zero.
pub(super) struct GuestMem<'a, M: Memory>(pub &'a mut M);

impl<'a, M: Memory> GuestMem<'a, M> {
    fn read8(&mut self, a: u32) -> u8 {
        self.0.r8(a).unwrap_or(0)
    }
    fn read16(&mut self, a: u32) -> u16 {
        self.0.r16(a).unwrap_or(0)
    }
    fn read32(&mut self, a: u32) -> u32 {
        self.0.r32(a).unwrap_or(0)
    }
    /// `n` bytes from `a` on; unmapped ones are zero.
    fn fetch(&mut self, a: u32, n: usize) -> std::borrow::Cow<'_, [u8]> {
        // asked twice: a borrow returned early would hold on to the memory
        if self.0.slice(a, n).is_some() {
            return self.0.slice(a, n).unwrap().into();
        }
        (0..n).map(|i| self.read8(a.wrapping_add(i as u32))).collect::<Vec<_>>().into()
    }
    fn write32(&mut self, a: u32, v: u32) {
        let _ = self.0.w32(a, v);
    }
}

struct Vertex {
    x: f32,
    y: f32,
    u: f32,
    w: f32,
    rgb: [f32; 3],
    a: f32,
}

struct Texture {
    w: usize,
    h: usize,
    /// 0xAARRGGBB, as the screen takes it.
    px: Vec<u32>,
    /// A `GL_ALPHA` upload supplies coverage only: GL's texture environment
    /// leaves `Cv = Cp` for a one-component alpha texture.
    alpha_only: bool,
}

/// `FLIWHEEL_RETAIL_GL_DUMP=DIR`: write each uploaded texture to
/// `DIR/tex<name>_<w>x<h>.rgba` (raw RGBA) for inspection.
fn dump_texture(name: u32, w: usize, h: usize, px: &[u32]) {
    if let Some(dir) = std::env::var_os("LITEWHEEL_RETAIL_GL_DUMP").or_else(|| std::env::var_os("FLIWHEEL_RETAIL_GL_DUMP")) {
        let path = std::path::Path::new(&dir).join(format!("tex{}_{}x{}.rgba", name, w, h));
        let _ = std::fs::write(path, px.iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]).collect::<Vec<u8>>());
    }
}

#[inline(always)]
fn argb([r, g, b, a]: [u8; 4]) -> u32 {
    (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}
#[inline(always)]
fn pack([r, g, b]: [u32; 3]) -> u32 {
    r << 16 | g << 8 | b
}
#[inline(always)]
fn unpack(p: u32) -> [u32; 3] {
    [p >> 16 & 255, p >> 8 & 255, p & 255]
}
const OPAQUE: u32 = 0xff00_0000;

#[derive(Debug, Clone, Copy)]
struct VertexArray {
    ty: u32,
    size: usize,
    stride: usize,
    /// A guest address, or an offset into `buffer` when that is non-zero.
    ptr: u32,
    /// The array buffer bound when the pointer was set (0 = client memory).
    buffer: u32,
}

const GL_ARRAY_BUFFER: u32 = 0x8892;
const GL_ELEMENT_ARRAY_BUFFER: u32 = 0x8893;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatrixOp {
    Translate,
    Scale,
    Rotate,
    Mult,
}

pub(super) struct RetailGl {
    /// 0xFFRRGGBB, top row first.
    pub framebuffer: Vec<u32>,
    textures: HashMap<u32, Texture>,
    bound_texture: u32,
    bound_texture_u0: u32,
    bound_texture_u1: u32,
    active_texture_unit: u32,
    next_texture_name: u32,
    arrays: [Option<VertexArray>; 8],
    attr_enabled: [bool; 8],
    /// Buffer objects by name (Spore keeps its sprite quads in them).
    buffers: HashMap<u32, Vec<u8>>,
    next_buffer_name: u32,
    bound_array_buffer: u32,
    bound_element_buffer: u32,
    mvp: Option<[f32; 16]>,
    /// The game already works in top-left screen coordinates.
    pub proj_flips_y: bool,
    modulate: [f32; 4],
    clear_color: [f32; 4],
    pipeline: u32,
    /// The constant colour register at uniform location 4 is ignored by
    /// default; see `RetailGl::new`.
    pub no_modulate: bool,
    pub ignore_colour_key: bool,
    pub additive_pipes: HashSet<u32>,
    /// Each paletted texture's indices, for palette-only re-uploads.
    paletted_indices: HashMap<u32, (usize, usize, Vec<u8>)>,
    pub draws_this_frame: usize,
    pub frames_presented: u64,
    /// `FLIWHEEL_RETAIL_GL_TRACE`: log every draw to stderr.
    trace: bool,
}

impl RetailGl {
    pub fn new() -> RetailGl {
        RetailGl {
            framebuffer: vec![OPAQUE; FB_WIDTH * FB_HEIGHT],
            textures: HashMap::new(),
            bound_texture: 0,
            bound_texture_u0: 0,
            bound_texture_u1: 0,
            active_texture_unit: 0,
            next_texture_name: 0,
            arrays: [None; 8],
            attr_enabled: [false; 8],
            buffers: HashMap::new(),
            next_buffer_name: 0,
            bound_array_buffer: 0,
            bound_element_buffer: 0,
            mvp: None,
            proj_flips_y: false,
            modulate: [1.0; 4],
            clear_color: [0.0; 4],
            pipeline: 0,
            // Measured default (ipg-player): LOST sets the register to pure
            // green before almost every draw and Sims Bowling to a 3% grey in
            // its bowling scene; with it ignored both render in full, while
            // Tetris and Zuma are unchanged. What location 4 means is open.
            no_modulate: true,
            ignore_colour_key: false,
            // Built-in pipeline 17 adds its texture (times the colour
            // register) onto the frame: Peggle's peg glows and score sparks
            // are black-backed sprites that only brighten what is under them.
            additive_pipes: [17u32].iter().copied().collect(),
            paletted_indices: HashMap::new(),
            draws_this_frame: 0,
            frames_presented: 0,
            trace: std::env::var_os("LITEWHEEL_RETAIL_GL_TRACE").is_some()
                || std::env::var_os("FLIWHEEL_RETAIL_GL_TRACE").is_some(),
        }
    }

    /// Handle one OpenGLES import. `regs` are r0..r3 and `sp` the guest stack
    /// pointer at the call. Returns `None` for ordinals this model does not
    /// own, so the caller can answer them.
    pub fn call<M: Memory>(
        &mut self,
        mem: &mut GuestMem<M>,
        ordinal: u32,
        regs: [u32; 4],
        sp: u32,
    ) -> Option<u32> {
        if self.trace && !matches!(ordinal, 37 | 38) {
            eprintln!(
                "GLCALL {} {:#x} {:#x} {:#x} {:#x} sp0={:#x} sp1={:#x}",
                ordinal,
                regs[0],
                regs[1],
                regs[2],
                regs[3],
                mem.read32(sp),
                mem.read32(sp.wrapping_add(4))
            );
        }
        let ret = match ordinal {
            0 => {
                let unit = regs[0].wrapping_sub(0x84C0);
                if unit > 2 {
                    0x0500
                } else {
                    self.active_texture_unit = unit;
                    0
                }
            }
            // glBindBuffer(target, buffer).
            3 => {
                match regs[0] {
                    GL_ARRAY_BUFFER => self.bound_array_buffer = regs[1],
                    GL_ELEMENT_ARRAY_BUFFER => self.bound_element_buffer = regs[1],
                    _ => {}
                }
                0
            }
            // glBufferData(target, size, data, usage) and
            // glBufferSubData(target, offset, size, data).
            10 | 11 => {
                let name = match regs[0] {
                    GL_ARRAY_BUFFER => self.bound_array_buffer,
                    GL_ELEMENT_ARRAY_BUFFER => self.bound_element_buffer,
                    _ => 0,
                };
                let (offset, size, data) = if ordinal == 10 {
                    (0, regs[1] as usize, regs[2])
                } else {
                    (regs[1] as usize, regs[2] as usize, regs[3])
                };
                if name != 0 && size <= 16 << 20 {
                    let buf = self.buffers.entry(name).or_default();
                    if ordinal == 10 {
                        buf.clear();
                    }
                    if buf.len() < offset + size {
                        buf.resize(offset + size, 0);
                    }
                    if data != 0 {
                        buf[offset..offset + size].copy_from_slice(&mem.fetch(data, size));
                    }
                }
                0
            }
            4 => {
                let tex = regs[1];
                self.bound_texture = tex;
                match self.active_texture_unit {
                    0 => self.bound_texture_u0 = tex,
                    1 => self.bound_texture_u1 = tex,
                    _ => {}
                }
                0
            }
            12 => {
                const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
                if regs[0] & GL_COLOR_BUFFER_BIT != 0 {
                    let [r, g, b, _] = self.clear_color.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8);
                    self.framebuffer.fill(argb([r, g, b, 255]));
                }
                0
            }
            13 => {
                for i in 0..4 {
                    self.clear_color[i] = f32::from_bits(regs[i]);
                }
                0
            }
            19 => {
                let w = regs[3] as usize;
                let h = mem.read32(sp) as usize;
                let data = mem.read32(sp.wrapping_add(12));
                if self.trace {
                    eprintln!(
                        "GLTRACE compressed level={} {}x{} border={} size={} data={:#x}",
                        regs[1] as i32,
                        w,
                        h,
                        mem.read32(sp.wrapping_add(4)),
                        mem.read32(sp.wrapping_add(8)),
                        data
                    );
                }
                let image_size = mem.read32(sp.wrapping_add(8));
                self.upload_paletted(mem, w, h, data, regs[2], image_size);
                0
            }
            21 => {
                let x = regs[3] as i64;
                let y = mem.read32(sp) as i64;
                let w = mem.read32(sp.wrapping_add(4)) as usize;
                let h = mem.read32(sp.wrapping_add(8)) as usize;
                self.copy_framebuffer_to_texture(x, y, w, h);
                0
            }
            35 | 101 | 153 | 160 | 164 | 168 => {
                if matches!(ordinal, 35 | 101) {
                    0
                } else {
                    1
                }
            }
            36 => {
                if let Some(e) = self.attr_enabled.get_mut(regs[0] as usize) {
                    *e = false;
                }
                0
            }
            37 => {
                self.draw_arrays(mem, regs[0], regs[1], regs[2]);
                0
            }
            38 => {
                self.draw_elements(mem, regs[0], regs[1], regs[2], regs[3]);
                0
            }
            40 => {
                if let Some(e) = self.attr_enabled.get_mut(regs[0] as usize) {
                    *e = true;
                }
                0
            }
            45 => {
                let (n, out) = (regs[0], regs[1]);
                for i in 0..n.min(256) {
                    self.next_texture_name += 1;
                    if out != 0 {
                        mem.write32(out + i * 4, self.next_texture_name);
                    }
                }
                0
            }
            // glDeleteBuffers and glDeleteTextures(n, names), by their places in
            // the library's alphabetical list (19 CompressedTexImage2D ...
            // 36 DisableVertexAttribArray, 45 GenTextures). Only when every
            // name is one given out here; the caller still answers.
            26 | 29 => {
                let last = if ordinal == 26 { self.next_buffer_name } else { self.next_texture_name };
                let (n, at) = (regs[0], regs[1]);
                if (1..=256).contains(&n) && at != 0 {
                    let names: Vec<u32> = (0..n).map(|i| mem.read32(at.wrapping_add(i * 4))).collect();
                    if names.iter().all(|&name| name <= last) {
                        for name in names.iter().filter(|&&name| name != 0) {
                            if ordinal == 26 { self.buffers.remove(name); continue; }
                            self.textures.remove(name);
                            self.paletted_indices.remove(name);
                        }
                    }
                }
                return None;
            }
            // glGenBuffers(n, out).
            44 => {
                let (n, out) = (regs[0], regs[1]);
                for i in 0..n.min(256) {
                    self.next_buffer_name += 1;
                    if out != 0 {
                        mem.write32(out + i * 4, self.next_buffer_name);
                    }
                }
                0
            }
            53 => 0,
            84 => {
                if matches!(regs[1], 1 | 2 | 4 | 8) {
                    0
                } else {
                    0x0501
                }
            }
            99 => {
                let w = regs[3] as usize;
                let h = mem.read32(sp) as usize;
                let format = mem.read32(sp.wrapping_add(8));
                let ty = mem.read32(sp.wrapping_add(12));
                let data = mem.read32(sp.wrapping_add(16));
                self.upload_plain(mem, w, h, format, ty, data);
                0
            }
            105 => {
                let (x, y) = (regs[2] as usize, regs[3] as usize);
                let w = mem.read32(sp) as usize;
                let h = mem.read32(sp.wrapping_add(4)) as usize;
                let format = mem.read32(sp.wrapping_add(8));
                let ty = mem.read32(sp.wrapping_add(12));
                let data = mem.read32(sp.wrapping_add(16));
                self.upload_sub(mem, x, y, w, h, format, ty, data);
                0
            }
            120 | 148 => {
                let fixed = ordinal == 148;
                let (loc, count, ptr) = (regs[0] as i32, regs[1], regs[2]);
                if loc == 4 && ptr != 0 && count > 0 {
                    let mut v = [0f32; 4];
                    for (i, o) in v.iter_mut().enumerate() {
                        let w = mem.read32(ptr + i as u32 * 4);
                        *o = if fixed {
                            w as i32 as f32 / 65536.0
                        } else {
                            f32::from_bits(w)
                        };
                    }
                    self.modulate = v;
                }
                0
            }
            125 => {
                // glUniformMatrix4fv(location, count, transpose, value).
                let p = regs[3];
                if p != 0 {
                    let m5 = f32::from_bits(mem.read32(p + 5 * 4));
                    if m5 < 0.0 {
                        self.proj_flips_y = true;
                    }
                    // Location 0 is the MVP: every built-in vertex program
                    // computes `position = MVP * attribute0`.
                    if regs[0] == 0 {
                        let mut m = [0f32; 16];
                        for (i, o) in m.iter_mut().enumerate() {
                            *o = f32::from_bits(mem.read32(p + (i as u32) * 4));
                        }
                        self.mvp = Some(m);
                    }
                }
                0
            }
            137 => {
                let idx = regs[0] as usize;
                if idx < 8 {
                    self.arrays[idx] = Some(VertexArray {
                        size: regs[1] as usize,
                        ty: regs[2],
                        stride: mem.read32(sp) as usize,
                        ptr: mem.read32(sp.wrapping_add(4)),
                        buffer: self.bound_array_buffer,
                    });
                }
                0
            }
            147 => {
                if regs[0] as i32 == 4 {
                    let fx = |w: u32| w as i32 as f32 / 65536.0;
                    self.modulate = [fx(regs[1]), fx(regs[2]), fx(regs[3]), fx(mem.read32(sp))];
                }
                0
            }
            149 => {
                let (loc, p) = (regs[0], regs[3]);
                if p != 0 && loc == 0 {
                    let mut m = [0f32; 16];
                    for (i, o) in m.iter_mut().enumerate() {
                        *o = mem.read32(p + (i as u32) * 4) as i32 as f32 / 65536.0;
                    }
                    if m[5] < 0.0 {
                        self.proj_flips_y = true;
                    }
                    self.mvp = Some(m);
                }
                0
            }
            152 => {
                // Start the render server; the out-parameters are 1 and 2 and
                // 0 would mean "the renderer failed to start".
                for (r, p) in [(1u32, regs[1]), (2u32, regs[2])] {
                    if p != 0 {
                        mem.write32(p, r);
                    }
                }
                1
            }
            157 => {
                self.frames_presented += 1;
                0
            }
            158 => 0x3000,
            159 => {
                self.pipeline = regs[0];
                1
            }
            165 | 166 => {
                let m = regs[0];
                if m != 0 {
                    let one = if ordinal == 166 {
                        0x1_0000
                    } else {
                        1.0f32.to_bits()
                    };
                    for i in 0..16u32 {
                        mem.write32(m + i * 4, if i % 5 == 0 { one } else { 0 });
                    }
                }
                0
            }
            167 => {
                let m = regs[0];
                let f = f32::from_bits;
                let (l, r, b) = (f(regs[1]), f(regs[2]), f(regs[3]));
                let t = f(mem.read32(sp));
                let zn = f(mem.read32(sp + 4));
                let zf = f(mem.read32(sp + 8));
                if m != 0 && r != l && t != b && zf != zn {
                    let mut o = [0f32; 16];
                    o[0] = 2.0 / (r - l);
                    o[5] = 2.0 / (t - b);
                    o[10] = -2.0 / (zf - zn);
                    o[12] = -(r + l) / (r - l);
                    o[13] = -(t + b) / (t - b);
                    o[14] = -(zf + zn) / (zf - zn);
                    o[15] = 1.0;
                    for (i, v) in o.iter().enumerate() {
                        mem.write32(m + (i as u32) * 4, v.to_bits());
                    }
                    if o[5] < 0.0 {
                        self.proj_flips_y = true;
                    }
                }
                0
            }
            169 | 171 | 173 | 175 => {
                let op = match ordinal {
                    169 => MatrixOp::Translate,
                    171 => MatrixOp::Scale,
                    173 => MatrixOp::Rotate,
                    _ => MatrixOp::Mult,
                };
                self.matrix_op(mem, op, regs, sp);
                0
            }
            _ => {
                if self.trace {
                    eprintln!("GLUNH {} {:#x} {:#x} {:#x} {:#x}", ordinal, regs[0], regs[1], regs[2], regs[3]);
                }
                return None;
            }
        };
        Some(ret)
    }

    fn matrix_op<M: Memory>(
        &mut self,
        mem: &mut GuestMem<M>,
        op: MatrixOp,
        regs: [u32; 4],
        sp: u32,
    ) {
        let rd = |m: &mut GuestMem<M>, base: u32| -> [f32; 16] {
            let mut v = [0f32; 16];
            for (i, o) in v.iter_mut().enumerate() {
                *o = f32::from_bits(m.read32(base + (i as u32) * 4));
            }
            v
        };
        // Column-major: element (row r, col c) is v[c * 4 + r].
        let mul = |a: &[f32; 16], b: &[f32; 16]| {
            let mut o = [0f32; 16];
            for c in 0..4 {
                for r in 0..4 {
                    o[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
                }
            }
            o
        };
        let dst = regs[0];
        if dst == 0 {
            return;
        }
        let out = if op == MatrixOp::Mult {
            let (pa, pb) = (regs[1], regs[2]);
            if pa == 0 || pb == 0 {
                None
            } else {
                let (a, b) = (rd(mem, pa), rd(mem, pb));
                Some(mul(&a, &b))
            }
        } else {
            let m = rd(mem, dst);
            let f = |r: usize| f32::from_bits(regs[r]);
            let mut t = [0f32; 16];
            t[0] = 1.0;
            t[5] = 1.0;
            t[10] = 1.0;
            t[15] = 1.0;
            match op {
                MatrixOp::Translate => {
                    t[12] = f(1);
                    t[13] = f(2);
                    t[14] = f(3);
                }
                MatrixOp::Scale => {
                    t[0] = f(1);
                    t[5] = f(2);
                    t[10] = f(3);
                }
                MatrixOp::Rotate => {
                    let a = f(1).to_radians();
                    let (mut x, mut y) = (f(2), f(3));
                    let mut z = f32::from_bits(mem.read32(sp));
                    let len = (x * x + y * y + z * z).sqrt();
                    if len > 0.0 {
                        x /= len;
                        y /= len;
                        z /= len;
                    }
                    let (s, c) = (a.sin(), a.cos());
                    let ic = 1.0 - c;
                    t[0] = x * x * ic + c;
                    t[1] = y * x * ic + z * s;
                    t[2] = x * z * ic - y * s;
                    t[4] = x * y * ic - z * s;
                    t[5] = y * y * ic + c;
                    t[6] = y * z * ic + x * s;
                    t[8] = x * z * ic + y * s;
                    t[9] = y * z * ic - x * s;
                    t[10] = z * z * ic + c;
                }
                MatrixOp::Mult => unreachable!(),
            }
            Some(mul(&m, &t))
        };
        if let Some(o) = out {
            for (i, x) in o.iter().enumerate() {
                mem.write32(dst + (i as u32) * 4, x.to_bits());
            }
        }
    }

    /// Decode a `GL_PALETTE8_*_OES` image for the bound texture. The palette
    /// entry size sets both the colour decode and where the indices start.
    fn upload_paletted<M: Memory>(
        &mut self,
        mem: &mut GuestMem<M>,
        w: usize,
        h: usize,
        data: u32,
        ifmt: u32,
        image_size: u32,
    ) {
        if w == 0 || h == 0 || w > 2048 || h > 2048 {
            return;
        }
        let entry = match ifmt {
            0x8b95 | 0x8b90 => 3,
            0x8b97 | 0x8b98 | 0x8b99 | 0x8b92 | 0x8b93 | 0x8b94 => 2,
            _ => 4,
        };
        // PALETTE4 formats carry 16 entries and pack two 4-bit indices per
        // byte, the first texel in the high nibble (OES_compressed_paletted_texture).
        let four_bit = (0x8b90..=0x8b94).contains(&ifmt);
        let entries = if four_bit { 16 } else { 256 };
        if super::fliwheel_var_os("RETAIL_GL_TRACE").is_some() {
            eprintln!("GLTRACE paletted tex={} {}x{} ifmt={:#06x}", self.bound_texture, w, h, ifmt);
        }
        let palette: Vec<u32> = (0..entries)
            .map(|i| {
                let a = data + (i * entry) as u32;
                argb(match (entry, ifmt) {
                    (3, _) => [mem.read8(a), mem.read8(a + 1), mem.read8(a + 2), 0xff],
                    (2, 0x8b97) | (2, 0x8b92) => {
                        let v = mem.read16(a);
                        let (r, g, b) = ((v >> 11) & 0x1f, (v >> 5) & 0x3f, v & 0x1f);
                        [
                            ((r * 255 + 15) / 31) as u8,
                            ((g * 255 + 31) / 63) as u8,
                            ((b * 255 + 15) / 31) as u8,
                            0xff,
                        ]
                    }
                    (2, 0x8b98) | (2, 0x8b93) => {
                        let v = mem.read16(a);
                        let n = |x: u16| ((x * 255 + 7) / 15) as u8;
                        [
                            n((v >> 12) & 0xf),
                            n((v >> 8) & 0xf),
                            n((v >> 4) & 0xf),
                            n(v & 0xf),
                        ]
                    }
                    (2, _) => {
                        let v = mem.read16(a);
                        let (r, g, b) = ((v >> 11) & 0x1f, (v >> 6) & 0x1f, (v >> 1) & 0x1f);
                        let n = |x: u16| ((x * 255 + 15) / 31) as u8;
                        [n(r), n(g), n(b), if v & 1 != 0 { 0xff } else { 0 }]
                    }
                    _ => [
                        mem.read8(a),
                        mem.read8(a + 1),
                        mem.read8(a + 2),
                        mem.read8(a + 3),
                    ],
                })
            })
            .collect();
        let base = data + (entries * entry) as u32;
        // An upload whose size is the palette alone replaces only the
        // palette and keeps the texture's indices: Sonic animates its water
        // and scenery this way every frame.
        let palette_only = image_size as usize == entries * entry;
        let indices: Vec<u8> = match self.paletted_indices.remove(&self.bound_texture) {
            Some((pw, ph, idx)) if palette_only && pw == w && ph == h => idx,
            _ if four_bit => {
                let raw = mem.fetch(base, (w * h + 1) / 2);
                (0..w * h).map(|i| if i % 2 == 0 { raw[i / 2] >> 4 } else { raw[i / 2] & 0xf }).collect()
            }
            _ => mem.fetch(base, w * h).into_owned(),
        };
        let px: Vec<u32> = indices.iter().map(|&index| palette[index as usize]).collect();
        self.paletted_indices.insert(self.bound_texture, (w, h, indices));
        dump_texture(self.bound_texture, w, h, &px);
        self.textures.insert(
            self.bound_texture,
            Texture {
                w,
                h,
                px,
                alpha_only: false,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn upload_sub<M: Memory>(
        &mut self,
        mem: &mut GuestMem<M>,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        format: u32,
        ty: u32,
        data: u32,
    ) {
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return;
        }
        let name = self.bound_texture;
        let Some(dst) = self.textures.get(&name).map(|t| (t.w, t.h)) else {
            return;
        };
        const SCRATCH: u32 = u32::MAX;
        self.bound_texture = SCRATCH;
        self.upload_plain(mem, w, h, format, ty, data);
        let patch = self.textures.remove(&SCRATCH);
        self.bound_texture = name;
        let Some(patch) = patch else { return };
        let (dw, dh) = dst;
        if let Some(t) = self.textures.get_mut(&name) {
            for row in 0..h.min(dh.saturating_sub(y)) {
                let n = w.min(dw.saturating_sub(x));
                let di = (y + row) * dw + x;
                if n > 0 {
                    t.px[di..di + n].copy_from_slice(&patch.px[row * w..row * w + n]);
                }
            }
        }
    }

    /// `glCopyTexImage2D`: GL's origin is bottom-left, so rows are taken
    /// bottom-up to match the flip the rasteriser applies when sampling.
    fn copy_framebuffer_to_texture(&mut self, x: i64, y: i64, w: usize, h: usize) {
        if w == 0 || h == 0 || w > 2048 || h > 2048 {
            return;
        }
        let mut px = Vec::with_capacity(w * h);
        for row in 0..h {
            let sy = FB_HEIGHT as i64 - 1 - (y + row as i64);
            for col in 0..w {
                let sx = x + col as i64;
                if sx < 0 || sy < 0 || sx >= FB_WIDTH as i64 || sy >= FB_HEIGHT as i64 {
                    px.push(OPAQUE);
                    continue;
                }
                px.push(self.framebuffer[(sy as usize) * FB_WIDTH + sx as usize]);
            }
        }
        self.textures.insert(
            self.bound_texture,
            Texture {
                w,
                h,
                px,
                alpha_only: false,
            },
        );
    }

    fn upload_plain<M: Memory>(
        &mut self,
        mem: &mut GuestMem<M>,
        w: usize,
        h: usize,
        format: u32,
        ty: u32,
        data: u32,
    ) {
        const GL_ALPHA: u32 = 0x1906;
        const GL_LUMINANCE: u32 = 0x1909;
        const GL_LUMINANCE_ALPHA: u32 = 0x190a;
        const GL_RGB: u32 = 0x1907;
        const GL_RGBA: u32 = 0x1908;
        const GL_UNSIGNED_BYTE: u32 = 0x1401;
        const GL_UNSIGNED_SHORT_4_4_4_4: u32 = 0x8033;
        const GL_UNSIGNED_SHORT_5_5_5_1: u32 = 0x8034;
        const GL_UNSIGNED_SHORT_5_6_5: u32 = 0x8363;
        if w == 0 || h == 0 || w > 2048 || h > 2048 {
            return;
        }
        if self.trace {
            eprintln!(
                "GLTRACE upload tex={} {}x{} format={:#06x} type={:#06x} data={:#x}",
                self.bound_texture, w, h, format, ty, data
            );
        }
        // A null pointer allocates the texture for later glTexSubImage2D
        // calls (musika builds its font and panels this way).
        if data == 0 {
            let px = vec![0; w * h];
            self.textures.insert(
                self.bound_texture,
                Texture {
                    w,
                    h,
                    px,
                    alpha_only: format == GL_ALPHA,
                },
            );
            return;
        }
        let mut px: Vec<u32> = Vec::with_capacity(w * h);
        let mut each = |bytes: usize, f: &dyn Fn(&[u8]) -> [u8; 4]| {
            px.extend(mem.fetch(data, w * h * bytes).chunks_exact(bytes).map(|p| argb(f(p))));
        };
        let two = |p: &[u8]| u16::from_le_bytes([p[0], p[1]]) as usize;
        // five and six bits to eight, rounded
        let five: [u8; 32] = std::array::from_fn(|v| ((v * 255 + 15) / 31) as u8);
        let six: [u8; 64] = std::array::from_fn(|v| ((v * 255 + 31) / 63) as u8);
        match (format, ty) {
            (GL_RGB, GL_UNSIGNED_BYTE) => each(3, &|p| [p[0], p[1], p[2], 0xff]),
            (GL_RGBA, GL_UNSIGNED_BYTE) => each(4, &|p| [p[0], p[1], p[2], p[3]]),
            (GL_LUMINANCE_ALPHA, GL_UNSIGNED_BYTE) => each(2, &|p| [p[0], p[0], p[0], p[1]]),
            (GL_LUMINANCE, GL_UNSIGNED_BYTE) => each(1, &|p| [p[0], p[0], p[0], 0xff]),
            (GL_ALPHA, GL_UNSIGNED_BYTE) => each(1, &|p| [0, 0, 0, p[0]]),
            (_, GL_UNSIGNED_SHORT_5_6_5) => each(2, &|p| { let p = two(p); [five[p >> 11], six[p >> 5 & 63], five[p & 31], 0xff] }),
            (_, GL_UNSIGNED_SHORT_5_5_5_1) => each(2, &|p| { let p = two(p); [five[p >> 11], five[p >> 6 & 31], five[p >> 1 & 31], if p & 1 == 1 { 0xff } else { 0 }] }),
            (_, GL_UNSIGNED_SHORT_4_4_4_4) => each(2, &|p| { let p = two(p); [p >> 12, p >> 8 & 15, p >> 4 & 15, p & 15].map(|v| (v * 17) as u8) }),
            _ => {
                if self.trace {
                    eprintln!(
                        "GLTRACE upload unhandled {}x{} format={:#06x} type={:#06x}",
                        w, h, format, ty
                    );
                }
                debug!(target: "EAPP_GL", "retail texImage2D {}x{} unhandled format={:#06x} type={:#06x}", w, h, format, ty);
                return;
            }
        }
        let alpha_only = format == GL_ALPHA;
        dump_texture(self.bound_texture, w, h, &px);
        self.textures.insert(
            self.bound_texture,
            Texture {
                w,
                h,
                px,
                alpha_only,
            },
        );
    }

    /// One attribute component, in pixels. A stride of 0 means tightly packed.
    fn attr<M: Memory>(
        &self,
        mem: &mut GuestMem<M>,
        index: usize,
        vertex: u32,
        comp: usize,
    ) -> f32 {
        if !self.attr_enabled[index] {
            return 0.0;
        }
        let Some(a) = self.arrays[index].as_ref() else {
            return 0.0;
        };
        if comp >= a.size {
            return 0.0;
        }
        const GL_BYTE: u32 = 0x1400;
        const GL_UNSIGNED_BYTE: u32 = 0x1401;
        const GL_SHORT: u32 = 0x1402;
        const GL_UNSIGNED_SHORT: u32 = 0x1403;
        const GL_FLOAT: u32 = 0x1406;
        let width = match a.ty {
            GL_BYTE | GL_UNSIGNED_BYTE => 1,
            GL_SHORT | GL_UNSIGNED_SHORT => 2,
            _ => 4,
        };
        let stride = if a.stride == 0 {
            a.size * width
        } else {
            a.stride
        };
        let addr = a.ptr + vertex * stride as u32 + (comp * width) as u32;
        if a.buffer != 0 {
            let Some(buf) = self.buffers.get(&a.buffer) else { return 0.0 };
            let at = addr as usize;
            let Some(b) = buf.get(at..at + width) else { return 0.0 };
            return match a.ty {
                GL_BYTE => b[0] as i8 as f32,
                GL_UNSIGNED_BYTE => b[0] as f32,
                GL_SHORT => i16::from_le_bytes([b[0], b[1]]) as f32,
                GL_UNSIGNED_SHORT => u16::from_le_bytes([b[0], b[1]]) as f32,
                GL_FLOAT => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 65536.0,
            };
        }
        match a.ty {
            GL_BYTE => mem.read8(addr) as i8 as f32,
            GL_UNSIGNED_BYTE => mem.read8(addr) as f32,
            GL_SHORT => mem.read16(addr) as i16 as f32,
            GL_UNSIGNED_SHORT => mem.read16(addr) as f32,
            GL_FLOAT => f32::from_bits(mem.read32(addr)),
            _ => mem.read32(addr) as i32 as f32 / 65536.0,
        }
    }

    fn transforming(&self) -> bool {
        const IDENTITY: [f32; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        self.mvp.is_some_and(|m| m != IDENTITY)
    }

    /// Transform by the MVP and the viewport. An identity MVP means the game
    /// supplies screen coordinates already.
    fn project(&self, x: f32, y: f32, z: f32, w: f32) -> (f32, f32) {
        let Some(m) = self.mvp else { return (x, y) };
        if !self.transforming() {
            return (x, y);
        }
        let v = [x, y, z, w];
        let mut o = [0f32; 4];
        for (r, out) in o.iter_mut().enumerate() {
            *out = (0..4).map(|c| m[c * 4 + r] * v[c]).sum();
        }
        let iw = if o[3].abs() > 1e-6 { 1.0 / o[3] } else { 1.0 };
        (
            (o[0] * iw + 1.0) * 0.5 * FB_WIDTH as f32,
            (o[1] * iw + 1.0) * 0.5 * FB_HEIGHT as f32,
        )
    }

    fn has_attr(&self, index: usize) -> bool {
        self.arrays[index].is_some() && self.attr_enabled[index]
    }

    fn draw_arrays<M: Memory>(&mut self, mem: &mut GuestMem<M>, mode: u32, first: u32, count: u32) {
        if !(3..=4096).contains(&count) {
            return;
        }
        let idx: Vec<u32> = (0..count).map(|i| first + i).collect();
        self.draw_indexed(mem, mode, &idx);
    }

    fn draw_elements<M: Memory>(
        &mut self,
        mem: &mut GuestMem<M>,
        mode: u32,
        count: u32,
        ty: u32,
        ptr: u32,
    ) {
        const GL_UNSIGNED_BYTE: u32 = 0x1401;
        const GL_UNSIGNED_INT: u32 = 0x1405;
        if self.bound_element_buffer != 0 {
            // Indices come from the bound element buffer; `ptr` is an offset.
            if !(3..=65536).contains(&count) {
                return;
            }
            let Some(buf) = self.buffers.get(&self.bound_element_buffer) else { return };
            let width = match ty {
                GL_UNSIGNED_BYTE => 1,
                GL_UNSIGNED_INT => 4,
                _ => 2,
            };
            let idx: Vec<u32> = (0..count as usize)
                .map_while(|i| {
                    let at = ptr as usize + i * width;
                    let b = buf.get(at..at + width)?;
                    Some(match width {
                        1 => b[0] as u32,
                        4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                        _ => u16::from_le_bytes([b[0], b[1]]) as u32,
                    })
                })
                .collect();
            self.draw_indexed(mem, mode, &idx);
            return;
        }
        if !(3..=65536).contains(&count) || ptr == 0 {
            return;
        }
        let idx: Vec<u32> = (0..count)
            .map(|i| match ty {
                GL_UNSIGNED_BYTE => mem.read8(ptr + i) as u32,
                GL_UNSIGNED_INT => mem.read32(ptr + i * 4),
                _ => mem.read16(ptr + i * 2) as u32,
            })
            .collect();
        self.draw_indexed(mem, mode, &idx);
    }

    fn draw_indexed<M: Memory>(&mut self, mem: &mut GuestMem<M>, mode: u32, idx: &[u32]) {
        let count = idx.len();
        if count < 3 {
            return;
        }
        // Attribute 1 is (u,v) when size=2 and a colour when size=4.
        let attr1_is_colour = matches!(self.arrays[1], Some(a) if a.size == 4);
        // The texture-only pipelines read no colour attribute: Peggle leaves
        // a dark-blue colour array enabled from its background gradient, and
        // honouring it tinted every sprite drawn after.
        // Pipeline 10 (texture times the colour register) is one of them:
        // Spore leaves a colour array with zero alpha enabled, and honouring
        // it hid its green "Tutorial" banner. So is 25: Lode Runner draws its
        // levels with it while the battery icon's fill colour array is still
        // enabled, which tinted every level red (battery empty) or green.
        let has_colour = self.has_attr(2)
            && !matches!(self.pipeline, 8 | 10 | 13 | 14 | 16 | 17 | 18 | 21 | 25 | 39);
        // A four-component colour array carries alpha (iQuiz fades its
        // "Time's Up!" label in and out this way).
        let colour_alpha = matches!(self.arrays[2], Some(a) if a.size >= 4);
        let pos_size = self.arrays[0].map_or(4, |a| a.size);
        let v: Vec<Vertex> = idx
            .iter()
            .map(|&n| {
                let (rgb, a) = if attr1_is_colour {
                    (
                        [
                            self.attr(mem, 1, n, 0),
                            self.attr(mem, 1, n, 1),
                            self.attr(mem, 1, n, 2),
                        ],
                        self.attr(mem, 1, n, 3),
                    )
                } else if has_colour {
                    (
                        [
                            self.attr(mem, 2, n, 0),
                            self.attr(mem, 2, n, 1),
                            self.attr(mem, 2, n, 2),
                        ],
                        if colour_alpha {
                            self.attr(mem, 2, n, 3)
                        } else {
                            1.0
                        },
                    )
                } else {
                    ([1.0, 1.0, 1.0], 1.0)
                };
                let (ax, ay, az) = (
                    self.attr(mem, 0, n, 0),
                    self.attr(mem, 0, n, 1),
                    self.attr(mem, 0, n, 2),
                );
                let aw = if pos_size >= 4 {
                    self.attr(mem, 0, n, 3)
                } else {
                    1.0
                };
                let (vx, vy) = self.project(ax, ay, az, aw);
                Vertex {
                    x: vx,
                    y: vy,
                    u: self.attr(mem, 1, n, 0),
                    w: self.attr(mem, 1, n, 1),
                    rgb,
                    a,
                }
            })
            .collect();
        // Built-in pipeline 1 fills with the colour register and samples no
        // texture: Tamagotchi paints its sky bands with it while a texture
        // and a meaningless texcoord are still bound.
        let textured = self.pipeline != 1
            && self.has_attr(1)
            && !attr1_is_colour
            && self.textures.contains_key(&self.bound_texture_u0);

        // Mode 7 is Apple's quad list: independent groups of four.
        const GL_TRIANGLE_STRIP: u32 = 5;
        const QUAD_LIST: u32 = 7;
        let n = count;
        let tris: Vec<[usize; 3]> = if mode == GL_TRIANGLE_STRIP {
            (0..n - 2).map(|i| [i, i + 1, i + 2]).collect()
        } else if mode == QUAD_LIST && n >= 4 && n % 4 == 0 {
            (0..n / 4)
                .flat_map(|q| {
                    let b = q * 4;
                    [[b, b + 1, b + 2], [b, b + 2, b + 3]]
                })
                .collect()
        } else if mode == 4 {
            // GL_TRIANGLES
            (0..n / 3).map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).collect()
        } else {
            (1..n - 1).map(|i| [0, i, i + 1]).collect()
        };
        // A 1:1 blit samples the nearest texel; scaled draws filter bilinearly.
        let one_to_one = textured && {
            let ext = |f: fn(&Vertex) -> f32| {
                let (lo, hi) = v
                    .iter()
                    .map(f)
                    .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
                hi - lo
            };
            let (pw, ph) = (ext(|p| p.x), ext(|p| p.y));
            let (uw, vh) = (ext(|p| p.u), ext(|p| p.w));
            pw > 0.5 && ph > 0.5 && (uw / pw - 1.0).abs() < 0.02 && (vh / ph - 1.0).abs() < 0.02
        };
        if self.trace {
            let (lo_x, hi_x) = v
                .iter()
                .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
            let (lo_y, hi_y) = v
                .iter()
                .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
            let tex = self
                .textures
                .get(&self.bound_texture_u0)
                .map(|t| (t.w, t.h, t.alpha_only));
            eprintln!(
                "GLTRACEA a0={:?} a1={:?} a2={:?} en={:?} mvp={:?}",
                self.arrays[0], self.arrays[1], self.arrays[2], self.attr_enabled, self.mvp
            );
            eprintln!(
                "GLTRACE f={} d={} mode={} n={} box=({:.0},{:.0})-({:.0},{:.0}) tex={}:{:?} attr1col={} col2={} rgb0={:?} a0={:.2} reg={:?} pipe={} uv0=({:.1},{:.1}) u0={} u1={} known={:?}",
                self.frames_presented,
                self.draws_this_frame,
                mode,
                count,
                lo_x,
                lo_y,
                hi_x,
                hi_y,
                if textured { self.bound_texture_u0 as i64 } else { -1 },
                tex,
                attr1_is_colour,
                has_colour,
                v[0].rgb,
                v[0].a,
                self.modulate,
                self.pipeline,
                v[0].u,
                v[0].w,
                self.bound_texture_u0,
                self.bound_texture_u1,
                {
                    let mut k: Vec<_> = self.textures.keys().copied().collect();
                    k.sort();
                    k
                }
            );
        }
        if self.trace
            && (std::env::var_os("LITEWHEEL_RETAIL_GL_TRACE_VERTS").is_some()
                || std::env::var_os("FLIWHEEL_RETAIL_GL_TRACE_VERTS").is_some())
        {
            for p in &v {
                eprintln!("  v x={:.3} y={:.3} u={:.3} v={:.3}", p.x, p.y, p.u, p.w);
            }
            eprintln!("  one_to_one={one_to_one}");
        }
        let mut left = &tris[..];
        while let [t, rest @ ..] = left {
            left = rest;
            let t = t.map(|i| &v[i]);
            if let [next, more @ ..] = rest {
                if let Some(rect) = rectangle(t, next.map(|i| &v[i])) {
                    self.fill(t, Some(rect), textured, one_to_one);
                    left = more;
                    continue;
                }
            }
            self.fill(t, None, textured, one_to_one);
        }
        self.draws_this_frame += 1;
    }

    /// Fill a triangle, or the whole `rect` it is half of (see `rectangle`).
    fn fill(&mut self, [a, b, c]: [&Vertex; 3], rect: Option<Rect>, textured: bool, one_to_one: bool) {
        let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
        if area.abs() < 1e-6 {
            return;
        }
        let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
        let max_x = (a.x.max(b.x).max(c.x).ceil()).min(FB_WIDTH as f32 - 1.0);
        let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
        let max_y = (a.y.max(b.y).max(c.y).ceil()).min(FB_HEIGHT as f32 - 1.0);
        if max_x < 0.0 || max_y < 0.0 {
            return;
        }
        let colour_array = self.attr_enabled[2] && self.arrays[2].is_some();
        let flip = !(self.proj_flips_y && !self.transforming());
        // Per-triangle state, looked up once instead of for every pixel (a
        // HashMap lookup per texel cost Zuma ~150 ms a frame on the Y2).
        let tex = if textured { self.textures.get(&self.bound_texture_u0) } else { None };
        let tex_alpha_only = tex.map_or(false, |t| t.alpha_only);
        let additive = self.additive_pipes.contains(&self.pipeline);
        // An all-zero colour register draws nothing when it is the
        // colour source (SAT Prep's full-screen font atlas). A draw
        // with a colour array takes its colour from the vertices:
        // iQuiz leaves the register at zero for its backgrounds and
        // text, which skipping turned into a black screen.
        // Built-in pipelines 13, 14 and 18 draw the texture alone:
        // Chess and Backgammon leaves the register at zero for its
        // backgrounds and panels on them.
        let texture_only = matches!(self.pipeline, 13 | 14 | 18 | 39);
        if self.modulate == [0.0; 4] && !colour_array && !texture_only {
            return;
        }
        // The register is the ink of an alpha-only texture when no
        // colour array supplies one (SAT Prep's black question text).
        // Built-in pipeline 16 is texture times the colour register:
        // UNO draws all its coloured text with it (highlighted menu
        // items, the name being typed); no title seen uses it with
        // an unrelated register.
        let modulate_by_register = self.modulate != [1.0; 4]
            && (!self.no_modulate
                || matches!(self.pipeline, 1 | 8 | 10 | 16 | 17)
                || (tex_alpha_only && !colour_array));
        // The texels this triangle maps, so filtering never reaches past them. Titles cut large
        // sprites into tiles from one atlas, and a fixed-point projection (CSI Miami scales x by
        // 409/409.6) leaves a tile's last pixel a fraction past its edge: unclamped, that pixel
        // blended in the transparent atlas column beside the tile and drew a pale seam through
        // characters and panels. Axis-aligned quads split into two triangles each span the whole
        // quad's texture rectangle, so per-triangle bounds are the quad's.
        let tex_bounds = |lo: f32, hi: f32, size: usize| -> (usize, usize) {
            let last = size.saturating_sub(1);
            let lo_t = (lo.floor().max(0.0) as usize).min(last);
            let hi_t = ((hi.ceil() as isize - 1).max(lo_t as isize) as usize).min(last);
            (lo_t, hi_t)
        };
        // Whether this triangle copies texels 1:1, judged on its own corners. Deciding it once
        // per draw from the whole draw's extents failed for a background built from atlas tiles
        // in one draw (CSI Miami's crime scenes): the tiles' texture extents are unrelated to
        // their screen extents, so the answer flipped as the camera moved and the scene
        // alternated between sharp and blurred every other frame. Checking it before `blit` also
        // lets those 1:1 atlas tiles take our fast row-copy path.
        let one_to_one = one_to_one
            || (tex.is_some() && {
                let ext = |f: fn(&Vertex) -> f32| {
                    let (lo, hi) = [a, b, c]
                        .iter()
                        .map(|p| f(p))
                        .fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
                    hi - lo
                };
                let (pw, ph) = (ext(|p| p.x), ext(|p| p.y));
                let (uw, vh) = (ext(|p| p.u), ext(|p| p.w));
                pw > 0.5 && ph > 0.5 && (uw / pw - 1.0).abs() < 0.02 && (vh / ph - 1.0).abs() < 0.02
            });
        let (u_rect, v_rect) = if let Some(t) = tex {
            (
                tex_bounds(a.u.min(b.u).min(c.u), a.u.max(b.u).max(c.u), t.w),
                tex_bounds(a.w.min(b.w).min(c.w), a.w.max(b.w).max(c.w), t.h),
            )
        } else {
            ((0, 0), (0, 0))
        };
        let sgn = if area > 0.0 { 1.0 } else { -1.0 };
        let max_x = max_x as usize;
        // An axis-aligned 1:1 blit whose texel offset is a whole number and
        // whose vertices share one colour (sprites, glyphs, backgrounds: 92%
        // of the pixels Zuma and Bejeweled draw) takes the texel at that
        // offset directly. The per-pixel barycentrics would land within float
        // noise of the same texel centre; half-texel offsets, where that noise
        // picks the texel, keep the general loop.
        let blit = match tex {
            Some(t) if one_to_one => {
                // u = su * x + du and v = sv * y + dv with su, sv = +-1: the
                // texture may run against the screen axes (Zuma's background
                // has v = 241 - y).
                let axis = |s: f32, pos: fn(&Vertex) -> f32, tc: fn(&Vertex) -> f32| {
                    let d = tc(a) - s * pos(a);
                    [b, c].iter().all(|p| (tc(p) - s * pos(p) - d).abs() < 1e-3).then_some(d)
                };
                let pick = |tie: f32, pos: fn(&Vertex) -> f32, tc: fn(&Vertex) -> f32| {
                    [1.0f32, -1.0].iter().find_map(|&s| {
                        let d = axis(s, pos, tc)?;
                        // The sample position at pixel n is s * n + (s * 0.5 + d - 0.5):
                        // its fraction, the same for every n, picks the texel as
                        // `Span::texel` would.
                        let off = s * 0.5 + d - 0.5;
                        let k = off.floor();
                        let part = off - k;
                        ((part - tie).abs() > 2e-3).then_some((s as i64, k as i64 + (part > tie) as i64))
                    })
                };
                let uniform = [b, c].iter().all(|p| p.rgb == a.rgb && p.a == a.a);
                match (uniform, pick(TIE_U, |p| p.x, |p| p.u), pick(TIE_V, |p| p.y, |p| p.w)) {
                    (true, Some(u), Some(v)) => Some((t, u, v)),
                    _ => None,
                }
            }
            _ => None,
        };
        // Everything else runs along the row in 16.16 steps: a texel
        // coordinate or a colour is a plane over the screen, so a pixel costs
        // an addition where barycentrics cost two divisions.
        let plane = |f: &dyn Fn(&Vertex) -> f32| {
            let (fa, fb, fc) = (f(a), f(b), f(c));
            if fa == fb && fb == fc {
                return Plane { at: fa, dx: 0.0, dy: 0.0 };
            }
            let dx = ((fb - fa) * (c.y - a.y) - (fc - fa) * (b.y - a.y)) / area;
            let dy = ((fc - fa) * (b.x - a.x) - (fb - fa) * (c.x - a.x)) / area;
            Plane { at: fa - dx * a.x - dy * a.y, dx, dy }
        };
        let uniform = [b, c].iter().all(|p| p.rgb == a.rgb && p.a == a.a);
        let shade = Shade::new(a, modulate_by_register.then_some(self.modulate), tex_alpha_only, self.ignore_colour_key);
        if uniform && (a.a.clamp(0.0, 1.0) * 255.0) as u8 == 0 {
            return;
        }
        let (pu, pv, colour) = if blit.is_some() {
            Default::default()
        } else {
            let colour = if uniform { None } else {
                Some([plane(&|p| p.rgb[0]), plane(&|p| p.rgb[1]), plane(&|p| p.rgb[2]), plane(&|p| p.a)])
            };
            let (pu, pv) = if tex.is_some() { (plane(&|p| p.u), plane(&|p| p.w)) } else { Default::default() };
            (pu, pv, colour)
        };
        let inside = |fx: f32, fy: f32| {
            let e0 = (b.x - fx) * (c.y - fy) - (c.x - fx) * (b.y - fy);
            let e1 = (c.x - fx) * (a.y - fy) - (a.x - fx) * (c.y - fy);
            let e2 = (a.x - fx) * (b.y - fy) - (b.x - fx) * (a.y - fy);
            // On the seam a quad's two triangles share, w2 = 1 - w0 - w1
            // decides, so seam pixels are drawn once or twice the same way.
            !(e0 * sgn < 0.0 || e1 * sgn < 0.0 || (e2 * sgn < area.abs() * 1e-3 && 1.0 - e0 / area - e1 / area < 0.0))
        };
        // Each edge as e(fx, fy) = k1 * fx + c0 + c1 * fy (signed so inside is
        // >= 0) and the column where it crosses zero, x = xa + xb * fy: set
        // up once, so a row pays no division or libm call (floorf, ceilf and
        // float-to-i64 are calls on the Y2's ARMv7).
        let edges = [(b, c), (c, a), (a, b)].map(|(p, q)| {
            let k1 = (p.y - q.y) * sgn;
            let c0 = (p.x * q.y - q.x * p.y) * sgn;
            let c1 = (q.x - p.x) * sgn;
            let (xa, xb) = if k1 != 0.0 { (-c0 / k1 - 0.5, -c1 / k1) } else { (0.0, 0.0) };
            Edge { k1, c0, c1, xa, xb }
        });
        // A rectangle's rows and columns: every pixel centre in it.
        let (min_y, max_y, columns) = match &rect {
            None => (min_y, max_y as i32, None),
            Some(r) => (
                ceil_i32(r.y0 - 0.5).max(0) as usize,
                floor_i32(r.y1 - 0.5).min(FB_HEIGHT as i32 - 1),
                Some((ceil_i32(r.x0 - 0.5).max(0), floor_i32(r.x1 - 0.5).min(FB_WIDTH as i32 - 1))),
            ),
        };
        for py in min_y as i32..=max_y {
            let py = py as usize;
            let fy = py as f32 + 0.5;
            // The columns the three edges allow on this row, a pixel wider on
            // each side than solving them gives: the exact tests below still
            // decide every pixel, so this only skips the ones they reject.
            let (mut lo, mut hi) = (min_x as i32, max_x as i32);
            // Columns at least two pixels inside every edge, where the blit
            // below can skip the exact tests: empty when an edge is too flat
            // to trust a two-pixel margin.
            let (mut in_lo, mut in_hi) = (min_x as i32, max_x as i32);
            if let Some((from, to)) = columns {
                (lo, hi, in_lo, in_hi) = (from, to, from, to);
            }
            for e in if columns.is_some() { &[][..] } else { &edges[..] } {
                if e.k1 == 0.0 {
                    // A horizontal edge holds for the whole row or none of it.
                    if e.c0 + e.c1 * fy < area.abs() * 1e-3 {
                        in_lo = i32::MAX;
                    }
                    continue;
                }
                if e.k1.abs() < 0.5 {
                    in_lo = i32::MAX;
                    if e.k1.abs() < 1e-6 {
                        continue;
                    }
                }
                let x = e.xa + e.xb * fy;
                if e.k1 > 0.0 {
                    lo = lo.max(floor_i32(x) - 1);
                    in_lo = in_lo.max(ceil_i32(x) + 2);
                } else {
                    hi = hi.min(ceil_i32(x) + 1);
                    in_hi = in_hi.min(floor_i32(x) - 2);
                }
            }
            if lo > hi {
                continue;
            }
            let (lo, hi) = (lo as usize, hi as usize);
            if let Some((t, (su, ku), (sv, kv))) = blit {
                let ty = (sv * py as i64 + kv).clamp(v_rect.0 as i64, v_rect.1 as i64) as usize;
                // White, opaque, unmodulated: an opaque texel is the pixel.
                let plain = shade.white && shade.alpha == 65536 && shade.modulate.is_none() && !t.alpha_only && !additive;
                let row = if flip { FB_HEIGHT - 1 - py } else { py };
                let (u0, u1) = (u_rect.0 as i64, u_rect.1 as i64);
                let src_row = &t.px[ty * t.w..(ty + 1) * t.w];
                let dst_row = &mut self.framebuffer[row * FB_WIDTH..(row + 1) * FB_WIDTH];
                // A pixel near the row's ends, or whose texel lies off the
                // tile: the exact edge tests, then the clamped texel.
                let careful = |dst_row: &mut [u32], px: usize| {
                    if px >= FB_WIDTH || columns.is_none() && !inside(px as f32 + 0.5, fy) {
                        return;
                    }
                    let tx = (su * px as i64 + ku).clamp(u0, u1) as usize;
                    shade.texel(&mut dst_row[px], src_row[tx], shade.vtx, shade.alpha, plain, additive);
                };
                // The columns two pixels inside every edge whose texels are on
                // the tile: a straight copy along the row and texture row.
                let (tlo, thi) = if su == 1 { (u0 - ku, u1 - ku) } else { (ku - u1, ku - u0) };
                let f_lo = (in_lo as i64).max(tlo).max(lo as i64);
                let f_hi = (in_hi as i64).min(thi).min(hi as i64);
                if f_lo > f_hi {
                    for px in lo..=hi {
                        careful(dst_row, px);
                    }
                    continue;
                }
                let (f_lo, f_hi) = (f_lo as usize, f_hi as usize);
                for px in lo..f_lo {
                    careful(dst_row, px);
                }
                let dst = &mut dst_row[f_lo..=f_hi];
                let n = dst.len();
                if su == 1 {
                    let s0 = (f_lo as i64 + ku) as usize;
                    shade.blit(dst.iter_mut().zip(&src_row[s0..s0 + n]), plain, additive);
                } else {
                    let s0 = (ku - f_hi as i64) as usize;
                    shade.blit(dst.iter_mut().zip(src_row[s0..s0 + n].iter().rev()), plain, additive);
                }
                for px in f_hi + 1..=hi {
                    careful(dst_row, px);
                }
                continue;
            }
            let row = if flip { FB_HEIGHT - 1 - py } else { py };
            let dst = &mut self.framebuffer[row * FB_WIDTH..(row + 1) * FB_WIDTH];
            let mut span = Span::new(&pu, &pv, colour.as_ref(), lo as f32 + 0.5, fy, hi - lo);
            let hi = hi.min(FB_WIDTH - 1);
            // the columns well inside every edge need no test
            let f_lo = (in_lo.max(lo as i32) as usize).min(hi + 1);
            let f_hi = if in_hi < f_lo as i32 { f_lo } else { (in_hi as usize).min(hi) + 1 };
            let paint = Paint { tex, u_rect, v_rect, nearest: one_to_one, additive, shade: &shade };
            for px in lo..f_lo {
                if inside(px as f32 + 0.5, fy) {
                    paint.run(&mut dst[px..=px], &mut span);
                } else {
                    span.step();
                }
            }
            if f_hi > f_lo {
                paint.run(&mut dst[f_lo..f_hi], &mut span);
            }
            for px in f_hi..=hi {
                if inside(px as f32 + 0.5, fy) {
                    paint.run(&mut dst[px..=px], &mut span);
                } else {
                    span.step();
                }
            }
        }
    }
}

/// The part of the screen two triangles fill together.
struct Rect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

/// Two triangles that are the halves of an upright rectangle of one colour,
/// its texture straight along its sides: how every sprite, glyph and
/// background is drawn. Filled as one it needs no edge tests, and the pixels
/// on the diagonal are drawn once, as the iPod's GPU does, where a triangle
/// at a time blends them twice.
fn rectangle(s: [&Vertex; 3], t: [&Vertex; 3]) -> Option<Rect> {
    let all = [s[0], s[1], s[2], t[0], t[1], t[2]];
    let a = all[0];
    let low = |f: fn(&Vertex) -> f32| all.iter().fold(f32::MAX, |m, p| m.min(f(p)));
    let high = |f: fn(&Vertex) -> f32| all.iter().fold(f32::MIN, |m, p| m.max(f(p)));
    let r = Rect { x0: low(|p| p.x), y0: low(|p| p.y), x1: high(|p| p.x), y1: high(|p| p.y) };
    if !(r.x0 < r.x1 && r.y0 < r.y1) {
        return None;
    }
    // which corner each one is at: bit 0 right, bit 1 bottom
    let mut corners = [0usize; 6];
    let mut at: [Option<&Vertex>; 4] = [None; 4];
    for (p, c) in all.iter().zip(&mut corners) {
        if p.x != r.x0 && p.x != r.x1 || p.y != r.y0 && p.y != r.y1 || p.rgb != a.rgb || p.a != a.a {
            return None;
        }
        *c = (p.x == r.x1) as usize | ((p.y == r.y1) as usize) << 1;
        if at[*c].get_or_insert(p).u != p.u || at[*c].unwrap().w != p.w {
            return None;
        }
    }
    // each has three corners, and they lack opposite ones
    let lacks = |c: &[usize]| 15 ^ (1 << c[0] | 1 << c[1] | 1 << c[2]);
    if !matches!((lacks(&corners[..3]), lacks(&corners[3..])), (1, 8) | (8, 1) | (2, 4) | (4, 2)) {
        return None;
    }
    let [Some(tl), Some(tr), Some(bl), Some(br)] = at else { return None };
    (tl.u == bl.u && tr.u == br.u && tl.w == tr.w && bl.w == br.w).then_some(r)
}

/// Where a sample lies half-way between two texels: across, the later one
/// wins; down, the earlier (lower v). The iPod keeps rows top down, so its
/// rounding runs the other way from ours: PAC-MAN puts every sprite exactly
/// there (v = n + 0.5 at a pixel's edge), and the other choice drew each one a
/// row off, with a line of its neighbour in the sheet. The margin is for
/// float noise around the tie.
const TIE_U: f32 = 0.496;
const TIE_V: f32 = 0.504;

/// A value linear over the screen: at + dx * x + dy * y.
#[derive(Default)]
struct Plane {
    at: f32,
    dx: f32,
    dy: f32,
}

/// Texel coordinates and colours along a row, in 16.16 (a colour from 0 to
/// 255, the alpha from 0 to 1).
struct Span {
    u: i32,
    v: i32,
    du: i32,
    dv: i32,
    colour: Option<([i32; 4], [i32; 4])>,
}

impl Span {
    fn new(pu: &Plane, pv: &Plane, colour: Option<&[Plane; 4]>, fx: f32, fy: f32, length: usize) -> Span {
        let fixed = |x: f32| (x * 65536.0) as i32;
        let start = |p: &Plane, scale: f32| fixed((p.at + p.dx * fx + p.dy * fy) * scale);
        let step = |p: &Plane, scale: f32| {
            let d = p.dx * scale;
            // noise that never adds up to anything along the row
            if (d * length as f32).abs() < 1.0 / 1024.0 { 0 } else { floor_i32(d * 65536.0 + 0.5) }
        };
        const HALF: i32 = 1 << 15;
        Span {
            u: start(pu, 1.0).saturating_sub(HALF),
            v: start(pv, 1.0).saturating_sub(HALF),
            du: step(pu, 1.0),
            dv: step(pv, 1.0),
            colour: colour.map(|c| {
                let scale = [255.0, 255.0, 255.0, 1.0];
                (std::array::from_fn(|i| start(&c[i], scale[i])), std::array::from_fn(|i| step(&c[i], scale[i])))
            }),
        }
    }
    #[inline(always)]
    fn step(&mut self) {
        self.u = self.u.wrapping_add(self.du);
        self.v = self.v.wrapping_add(self.dv);
        if let Some((c, d)) = &mut self.colour {
            for (c, d) in c.iter_mut().zip(d) {
                *c = c.wrapping_add(*d);
            }
        }
    }
}

/// (x + 127) / 255 for x up to 65025, as a multiplication.
#[inline(always)]
fn div255(x: u32) -> u32 {
    ((x + 127) * 0x8081) >> 23
}

/// What fills a span.
struct Paint<'a> {
    tex: Option<&'a Texture>,
    u_rect: (usize, usize),
    v_rect: (usize, usize),
    nearest: bool,
    additive: bool,
    shade: &'a Shade,
}

impl Paint<'_> {
    /// Colour every pixel of `dst`, stepping `span` past them.
    fn run(&self, dst: &mut [u32], span: &mut Span) {
        let Some(t) = self.tex else {
            if span.colour.as_ref().map_or(true, |(_, d)| *d == [0; 4]) {
                // One colour from end to end (a shading that runs down the
                // screen is one too, on each row).
                let (vtx, vertex_alpha) = self.vertex(span);
                if let Some((rgb, alpha)) = self.shade.modulated(vtx, vertex_alpha * 255 >> 16) {
                    if alpha == 255 && !self.additive {
                        dst.fill(OPAQUE | pack(rgb));
                    } else {
                        for d in dst {
                            put(d, pack(rgb), alpha, self.additive);
                        }
                    }
                }
                return;
            }
            for d in dst {
                let (vtx, alpha) = self.vertex(span);
                span.step();
                if let Some((rgb, alpha)) = self.shade.modulated(vtx, alpha * 255 >> 16) {
                    put(d, pack(rgb), alpha, self.additive);
                }
            }
            return;
        };
        let texels = &t.px[..];
        let (v0, v1) = ((self.v_rect.0 as i32) << 16, (self.v_rect.1 as i32) << 16);
        if span.dv == 0 {
            // the texture lies along the row: its two rows are the same throughout
            let v = span.v.clamp(v0, v1);
            let (y, part) = ((v >> 16) as usize, (v & 0xffff) as u32);
            let below = (y + 1).min(self.v_rect.1);
            if self.nearest {
                let y = if part > (TIE_V * 65536.0) as u32 { below } else { y };
                self.nearest_row(dst, span, &texels[y * t.w..(y + 1) * t.w]);
            } else {
                self.smooth_row(dst, span, &texels[y * t.w..(y + 1) * t.w], &texels[below * t.w..(below + 1) * t.w], part >> 8);
            }
            return;
        }
        for d in dst {
            let v = span.v.clamp(v0, v1);
            let (y, part) = ((v >> 16) as usize, (v & 0xffff) as u32);
            let below = (y + 1).min(self.v_rect.1);
            if self.nearest {
                let y = if part > (TIE_V * 65536.0) as u32 { below } else { y };
                self.nearest_row(std::slice::from_mut(d), span, &texels[y * t.w..(y + 1) * t.w]);
            } else {
                self.smooth_row(std::slice::from_mut(d), span, &texels[y * t.w..(y + 1) * t.w], &texels[below * t.w..(below + 1) * t.w], part >> 8);
            }
        }
    }

    /// The vertex colour and alpha (65536 is opaque) here.
    #[inline(always)]
    fn vertex(&self, span: &Span) -> ([u32; 3], u32) {
        match &span.colour {
            None => (self.shade.vtx, self.shade.alpha),
            Some((c, _)) => ([0, 1, 2].map(|i| (c[i] >> 16).clamp(0, 255) as u32), c[3].clamp(0, 65536) as u32),
        }
    }

    #[inline(always)]
    fn nearest_row(&self, dst: &mut [u32], span: &mut Span, row: &[u32]) {
        let (u0, u1) = ((self.u_rect.0 as i32) << 16, (self.u_rect.1 as i32) << 16);
        const UP: i32 = 65536 - (TIE_U * 65536.0) as i32;
        for d in dst {
            let s = row[((span.u.clamp(u0, u1) + UP) >> 16) as usize];
            let (vtx, alpha) = self.vertex(span);
            span.step();
            self.texel(d, s, vtx, alpha);
        }
    }

    /// Bilinear at texel centres, with colour weighted by alpha so colour-keyed
    /// magenta drops out. `fv` is how far down between the rows, of 256.
    #[inline(always)]
    fn smooth_row(&self, dst: &mut [u32], span: &mut Span, row: &[u32], below: &[u32], fv: u32) {
        let (u0, u1) = ((self.u_rect.0 as i32) << 16, (self.u_rect.1 as i32) << 16);
        for d in dst {
            let u = span.u.clamp(u0, u1);
            let (vtx, vertex_alpha) = self.vertex(span);
            span.step();
            let (x, fu) = ((u >> 16) as usize, (u >> 8 & 255) as u32);
            let x1 = (x + 1).min(self.u_rect.1);
            let (p, q, r, s) = (row[x], row[x1], below[x], below[x1]);
            if p == q && p == r && p == s {
                self.texel(d, p, vtx, vertex_alpha); // nothing to mix
                continue;
            }
            let w = [(256 - fu) * (256 - fv), fu * (256 - fv), (256 - fu) * fv, fu * fv];
            if p & q & r & s >= OPAQUE {
                // green alone, red and blue in turn: eight bits over, sixteen under
                let mix = |by: u32| (w[0] * (p >> by & 255) + w[1] * (q >> by & 255) + w[2] * (r >> by & 255) + w[3] * (s >> by & 255) + 32768) >> 16;
                self.texel(d, OPAQUE | mix(16) << 16 | mix(8) << 8 | mix(0), vtx, vertex_alpha);
            } else if (p | q | r | s) >> 24 == 0 {
                self.texel(d, 0, vtx, vertex_alpha);
            } else {
                let a = [w[0] * (p >> 24) >> 8, w[1] * (q >> 24) >> 8, w[2] * (r >> 24) >> 8, w[3] * (s >> 24) >> 8];
                let sum = a[0] + a[1] + a[2] + a[3];
                if sum == 0 {
                    continue;
                }
                let mix = |by: u32| (a[0] * (p >> by & 255) + a[1] * (q >> by & 255) + a[2] * (r >> by & 255) + a[3] * (s >> by & 255) + sum / 2) / sum;
                self.texel(d, ((sum + 128) >> 8) << 24 | mix(16) << 16 | mix(8) << 8 | mix(0), vtx, vertex_alpha);
            }
        }
    }

    #[inline(always)]
    fn texel(&self, d: &mut u32, s: u32, vtx: [u32; 3], vertex_alpha: u32) {
        let plain = self.shade.white && vertex_alpha == 65536 && self.shade.modulate.is_none();
        self.shade.texel(d, s, vtx, vertex_alpha, plain && !self.shade.alpha_only, self.additive);
    }
}


struct Edge {
    k1: f32,
    c0: f32,
    c1: f32,
    xa: f32,
    xb: f32,
}

/// `x.floor() as i32` and `x.ceil() as i32` with a native conversion (the
/// cast saturates, as `as` does).
#[inline(always)]
fn floor_i32(x: f32) -> i32 {
    let t = x as i32;
    t - (x < t as f32) as i32
}

#[inline(always)]
fn ceil_i32(x: f32) -> i32 {
    let t = x as i32;
    t + (x > t as f32) as i32
}

/// How a texel is coloured: the vertex colour and alpha where they are the
/// same throughout, the colour register when it modulates, the colour key.
struct Shade {
    vtx: [u32; 3],
    white: bool,
    /// 65536 is opaque.
    alpha: u32,
    alpha_only: bool,
    modulate: Option<[u32; 4]>,
    ignore_colour_key: bool,
}

impl Shade {
    fn new(v: &Vertex, modulate: Option<[f32; 4]>, alpha_only: bool, ignore_colour_key: bool) -> Shade {
        let vtx = v.rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u32);
        Shade {
            vtx,
            white: vtx == [255; 3],
            alpha: (v.a.clamp(0.0, 1.0) * 65536.0) as u32,
            alpha_only,
            modulate: modulate.map(|m| m.map(|x| (x.clamp(0.0, 16.0) * 65536.0) as u32)),
            ignore_colour_key,
        }
    }

    /// Times the colour register; None when nothing of it is left to see.
    #[inline(always)]
    fn modulated(&self, mut rgb: [u32; 3], mut alpha: u32) -> Option<([u32; 3], u32)> {
        if let Some(m) = &self.modulate {
            for (v, m) in rgb.iter_mut().zip(m) {
                *v = ((*v * m + 32768) >> 16).min(255);
            }
            alpha = ((alpha * m[3] + 32768) >> 16).min(255);
            if alpha < 8 && !self.ignore_colour_key {
                return None;
            }
        }
        (alpha != 0).then_some((rgb, alpha))
    }

    /// One texel onto one framebuffer pixel. `plain` (white, opaque,
    /// unmodulated) leaves the texel's own colour.
    #[inline(always)]
    fn texel(&self, d: &mut u32, s: u32, vtx: [u32; 3], vertex_alpha: u32, plain: bool, additive: bool) {
        if plain && s >= OPAQUE && !additive {
            *d = s;
            return;
        }
        let a_t = s >> 24;
        if a_t < 8 && !self.ignore_colour_key {
            return;
        }
        let alpha = (a_t * vertex_alpha + 32768) >> 16;
        if alpha == 0 {
            return;
        }
        if plain && !additive {
            blend(d, s, alpha);
            return;
        }
        // The texture modulates the fragment colour: Cv = Cp * Cs.
        let c = unpack(s);
        let rgb = if self.alpha_only { vtx } else if plain { c } else { [0, 1, 2].map(|i| div255(c[i] * vtx[i])) };
        if let Some((rgb, alpha)) = self.modulated(rgb, alpha) {
            put(d, pack(rgb), alpha, additive);
        }
    }

    /// A run of texels, each onto its pixel.
    #[inline(always)]
    fn blit<'a>(&self, run: impl Iterator<Item = (&'a mut u32, &'a u32)>, plain: bool, additive: bool) {
        if plain && !additive {
            // most of every frame
            for (d, &s) in run {
                if s >= OPAQUE { *d = s; } else if s != 0 { self.texel(d, s, self.vtx, self.alpha, true, false); }
            }
        } else {
            for (d, &s) in run {
                self.texel(d, s, self.vtx, self.alpha, plain, additive);
            }
        }
    }
}

/// `s` over `d` by `alpha`, 0 to 255: each channel (s * alpha + d * (255 -
/// alpha)) / 255 to the nearest, two at a time.
#[inline(always)]
fn blend(d: &mut u32, s: u32, alpha: u32) {
    let two = |s: u32, d: u32| {
        let t = (s & 0xff_00ff) * alpha + (d & 0xff_00ff) * (255 - alpha) + 0x80_0080;
        (t + (t >> 8 & 0xff_00ff)) >> 8 & 0xff_00ff
    };
    *d = OPAQUE | two(s, *d) | two(s >> 8, *d >> 8) << 8;
}

/// Writes one fragment: additive, blended by `alpha`, or opaque.
#[inline(always)]
fn put(d: &mut u32, s: u32, alpha: u32, additive: bool) {
    if additive {
        let (over, under) = (unpack(s), unpack(*d));
        *d = OPAQUE | pack([0, 1, 2].map(|i| (under[i] + div255(over[i] * alpha)).min(255)));
    } else if alpha < 255 {
        blend(d, s, alpha);
    } else {
        *d = OPAQUE | s & 0xff_ffff;
    }
}

#[cfg(test)]
#[path = "retail_gl_tests.rs"]
mod tests;
