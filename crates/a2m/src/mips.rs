//! MIPS32r2 encodings, and a buffer to put them in.
#![allow(dead_code)]
pub type R = u32;
pub const ZERO: R = 0; pub const AT: R = 1; pub const RA: R = 31; pub const SP: R = 29; pub const A0: R = 4; pub const A1: R = 5;

#[derive(Default)]
pub struct Asm { pub code: Vec<u32> }
fn rrr(f: u32, rs: R, rt: R, rd: R, sh: u32) -> u32 { rs << 21 | rt << 16 | rd << 11 | sh << 6 | f }
fn imm(op: u32, rs: R, rt: R, v: u32) -> u32 { op << 26 | rs << 21 | rt << 16 | (v & 0xffff) }

macro_rules! three { ($($n:ident $f:expr),*) => { $(pub fn $n(&mut self, d: R, s: R, t: R) { self.w(rrr($f, s, t, d, 0)); })* } }
macro_rules! shift { ($($n:ident $f:expr),*) => { $(pub fn $n(&mut self, d: R, t: R, by: u32) { debug_assert!(by < 32); self.w(rrr($f, 0, t, d, by)); })* } }
macro_rules! shiftv { ($($n:ident $f:expr, $hint:expr),*) => { $(pub fn $n(&mut self, d: R, t: R, s: R) { self.w(rrr($f, s, t, d, $hint)); })* } }
macro_rules! immed { ($($n:ident $op:expr),*) => { $(pub fn $n(&mut self, t: R, s: R, v: i32) { self.w(imm($op, s, t, v as u32)); })* } }
macro_rules! memory { ($($n:ident $op:expr),*) => { $(pub fn $n(&mut self, t: R, off: i32, base: R) { debug_assert!((-32768..32768).contains(&off)); self.w(imm($op, base, t, off as u32)); })* } }

impl Asm {
    pub fn w(&mut self, w: u32) { self.code.push(w); }
    pub fn at(&self) -> usize { self.code.len() }
    three!(addu 0x21, subu 0x23, and 0x24, or 0x25, xor 0x26, nor 0x27, sltu 0x2b, movz 0x0a, movn 0x0b);
    shift!(sll 0, srl 2, sra 3);
    shiftv!(sllv 4, 0, srlv 6, 0, srav 7, 0, rotrv 6, 1);
    immed!(addiu 9, sltiu 11, andi 12, ori 13, xori 14);
    memory!(lw 0x23, lbu 0x24, lb 0x20, lhu 0x25, lh 0x21, sw 0x2b, sb 0x28, sh 0x29);
    pub fn rotr(&mut self, d: R, t: R, by: u32) { self.w(rrr(2, 1, t, d, by)); }
    pub fn lui(&mut self, t: R, v: u32) { self.w(imm(15, 0, t, v)); }
    pub fn mul(&mut self, d: R, s: R, t: R) { self.w(0x1c << 26 | rrr(2, s, t, d, 0)); }
    pub fn clz(&mut self, d: R, s: R) { self.w(0x1c << 26 | rrr(0x20, s, d, d, 0)); }
    pub fn mult(&mut self, s: R, t: R, signed: bool) { self.w(rrr(if signed { 0x18 } else { 0x19 }, s, t, 0, 0)); }
    pub fn mflo(&mut self, d: R) { self.w(rrr(0x12, 0, 0, d, 0)); }
    pub fn mfhi(&mut self, d: R) { self.w(rrr(0x10, 0, 0, d, 0)); }
    pub fn ext(&mut self, t: R, s: R, pos: u32, size: u32) { self.w(0x1f << 26 | s << 21 | t << 16 | (size - 1) << 11 | pos << 6); }
    pub fn ins(&mut self, t: R, s: R, pos: u32, size: u32) { self.w(0x1f << 26 | s << 21 | t << 16 | (pos + size - 1) << 11 | pos << 6 | 4); }
    pub fn jr(&mut self, s: R) { self.w(rrr(8, s, 0, 0, 0)); }
    pub fn nop(&mut self) { self.w(0); }
    pub fn mv(&mut self, d: R, s: R) { if d != s { self.or(d, s, 0); } }
    pub fn li(&mut self, d: R, v: u32) {
        if v as i32 >= -32768 && (v as i32) < 32768 { self.addiu(d, 0, v as i32); }
        else if v < 65536 { self.ori(d, 0, v as i32); }
        else { self.lui(d, v >> 16); if v & 0xffff != 0 { self.ori(d, d, (v & 0xffff) as i32); } }
    }
    /// Branches: returned index is patched by `land` or `land_at`.
    pub fn beq(&mut self, s: R, t: R) -> usize { self.w(imm(4, s, t, 0)); self.at() - 1 }
    pub fn bne(&mut self, s: R, t: R) -> usize { self.w(imm(5, s, t, 0)); self.at() - 1 }
    pub fn bltz(&mut self, s: R) -> usize { self.w(imm(1, s, 0, 0)); self.at() - 1 }
    pub fn bgez(&mut self, s: R) -> usize { self.w(imm(1, s, 1, 0)); self.at() - 1 }
    pub fn land_at(&mut self, site: usize, to: usize) {
        let off = to as i64 - site as i64 - 1;
        assert!((-32768..32768).contains(&off));
        self.code[site] = self.code[site] & 0xffff_0000 | off as u32 & 0xffff;
    }
    pub fn land(&mut self, site: usize) { let to = self.at(); self.land_at(site, to); }
    pub fn j(&mut self, to: u32) { self.w(jump(to)); }
    pub fn jal(&mut self, to: u32) { self.w(jump(to) | 1 << 26); }
}
pub fn jump(to: u32) -> u32 { 2 << 26 | to >> 2 & 0x03ff_ffff }
