//! Runs ARMv4T/v5T code by recompiling it to MIPS32r2, block by block.
//!
//! The embedder owns the CPU state and the guest's memory. It maps memory in
//! 4 KB pages, supplies code to translate, and interprets what `run` hands back.
pub mod emit;
pub mod ir;
pub mod mips;
#[cfg(any(test, feature = "sim"))]
pub mod sim;

use emit::{ctx, Gates, LOOK_BITS, OUT_INTERP, OUT_PLAIN};
use ir::{Ins, Key, ALL};
use std::collections::HashMap;

/// Room for translated code: as much as helps, and what still works when
/// there isn't that much address space (everything is forgotten more often).
pub const CODE_BYTES: usize = 8 << 20;
pub const CODE_BYTES_SMALL: usize = 2 << 20;
const MAX_BLOCK: usize = 64;
const PAGES: usize = 1 << 20;
/// Where guest code can be: nothing outside is translated.
const CODE_FROM: u32 = 1 << 28;
const CODE_TO: u32 = 1 << 29;
/// One bit for each word there. Only the parts in use take memory.
const BITMAP: usize = (CODE_TO - CODE_FROM) as usize / 32;

/// Memory the translated code can address: where it is, and its address as
/// that code sees it (the same thing on the device).
pub struct Arena { pub ptr: *mut u8, pub at: u32, /** `CODE_BYTES`, or less */ pub code: usize }
impl Arena {
    /// What an arena with `code` bytes for code takes in all.
    pub const fn bytes(code: usize) -> usize { code + 4096 + (8 << LOOK_BITS) + PAGES * 8 + BITMAP }
}

pub trait Machine {
    /// Call the code at `enter` with (`ctx`, `to`).
    fn call(&mut self, enter: u32, ctx: u32, to: u32);
    /// `bytes` of code at `at` have changed.
    fn flush(&mut self, at: u32, bytes: usize);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State { pub r: [u32; 15], /** bit 0: Thumb */ pub pc: Key, /** NZCV in bits 31-28 */ pub flags: u32 }

/// What the embedder tells the translator about the guest.
pub trait Guest {
    fn code32(&mut self, at: u32) -> Option<u32>;
    fn code16(&mut self, at: u32) -> Option<u16>;
    /// Addresses the embedder must see: never translated past.
    fn stop(&self, at: u32) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why { /** The instruction at `pc` is the interpreter's. */ Interpret, /** The next block doesn't fit in the budget. */ Budget }

pub struct Jit<M: Machine> {
    pub machine: M,
    arena: Arena,
    gates: Gates,
    used: usize,
    fixed: usize,
    blocks: HashMap<Key, u32>,
    refused: HashMap<Key, ()>,
    /// guest pages holding translated code, one bit a word
    code: HashMap<u32, [u32; 32]>,
    writable: HashMap<u32, u32>,
    pub stats: Stats,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats { pub blocks: u64, pub flushes: u64, pub leaves: u64, pub interp: u64, pub bytes: usize }

impl<M: Machine> Jit<M> {
    /// `arena`: `Arena::bytes(code)` zeroed bytes, the code within one 256 MB span.
    pub fn new(arena: Arena, machine: M) -> Jit<M> {
        assert_eq!(arena.at >> 28, (arena.at + arena.code as u32) >> 28);
        let mut j = Jit { machine, gates: Gates::default(), used: 0, fixed: 0, arena, blocks: HashMap::new(), refused: HashMap::new(), code: HashMap::new(), writable: HashMap::new(), stats: Stats::default() };
        let (code, gates) = emit::gates(j.arena.at, j.bitmap_at());
        j.gates = gates;
        j.put(&code);
        j.fixed = j.used;
        j.clear_table();
        let (look, read, write) = (j.look_at(), j.read_at(), j.write_at());
        for (i, v) in [(ctx::LOOK, look), (ctx::READ, read), (ctx::WRITE, write)] { j.set_ctx(i, v); }
        j
    }
    fn ctx_at(&self) -> u32 { self.arena.at + self.arena.code as u32 }
    fn look_at(&self) -> u32 { self.ctx_at() + 4096 }
    fn read_at(&self) -> u32 { self.look_at() + (8 << LOOK_BITS) }
    fn write_at(&self) -> u32 { self.read_at() + PAGES as u32 * 4 }
    /// Its word for guest address 0, which is before its start.
    fn bitmap_at(&self) -> u32 { (self.write_at() + PAGES as u32 * 4).wrapping_sub((CODE_FROM >> 7) * 4) }
    fn word(&self, at: u32) -> *mut u32 {
        let off = (at - self.arena.at) as usize;
        assert!(off + 4 <= Arena::bytes(self.arena.code));
        unsafe { self.arena.ptr.add(off) as *mut u32 }
    }
    fn set(&mut self, at: u32, v: u32) { unsafe { self.word(at).write_volatile(v) } }
    fn get(&self, at: u32) -> u32 { unsafe { self.word(at).read_volatile() } }
    fn set_ctx(&mut self, i: usize, v: u32) { self.set(self.ctx_at() + i as u32 * 4, v); }
    fn ctx(&self, i: usize) -> u32 { self.get(self.ctx_at() + i as u32 * 4) }
    fn put(&mut self, code: &[u32]) -> u32 {
        let at = self.arena.at + self.used as u32;
        for (i, &w) in code.iter().enumerate() { self.set(at + i as u32 * 4, w); }
        self.used += code.len() * 4;
        self.machine.flush(at, code.len() * 4);
        at
    }

    pub fn arena(&self) -> &Arena { &self.arena }
    /// Let translated code reach guest memory at `guest` directly. All three
    /// numbers are multiples of 4096; `host` is an address it can use.
    pub fn map(&mut self, guest: u32, host: u32, bytes: u32, write: bool) {
        assert_eq!((guest | bytes) & 4095, 0);
        for page in guest >> 12..(guest + bytes) >> 12 { self.map_page(page, host.wrapping_sub(guest), write); }
    }
    fn map_page(&mut self, page: u32, delta: u32, write: bool) {
        self.set(self.read_at() + page * 4, delta);
        if write {
            let mark = if self.code.contains_key(&page) { self.writable.insert(page, delta); 1 } else { 0 };
            self.set(self.write_at() + page * 4, delta | mark);
        }
    }
    /// Leave this page to the interpreter altogether.
    pub fn unmap(&mut self, guest: u32) { self.protect(guest); self.set(self.read_at() + (guest >> 12) * 4, 0); }
    /// Writes to this page go to the interpreter again.
    pub fn protect(&mut self, guest: u32) { let page = guest >> 12; self.writable.remove(&page); self.set(self.write_at() + page * 4, 0); }
    /// True when translated code came from these guest bytes.
    pub fn is_code(&self, at: u32, bytes: u32) -> bool {
        let mut w = at & !3;
        while w < at.wrapping_add(bytes) {
            if self.code.get(&(w >> 12)).is_some_and(|b| b[(w >> 7 & 31) as usize] >> (w >> 2 & 31) & 1 != 0) { return true; }
            w += 4;
        }
        false
    }
    pub fn code_pages(&self) -> impl Iterator<Item = u32> + '_ { self.code.keys().copied() }

    /// No address is all ones, so an empty slot never matches (0 would: a
    /// game returns to the host through address 0).
    fn clear_table(&mut self) { for i in 0..1 << LOOK_BITS { self.set(self.look_at() + i * 8, !0); } }

    /// Forget every block (the guest changed its code).
    pub fn forget(&mut self) {
        self.stats.flushes += 1;
        self.blocks.clear();
        self.refused.clear();
        self.used = self.fixed;
        self.clear_table();
        let write = self.write_at();
        let bitmap = self.bitmap_at();
        for page in std::mem::take(&mut self.code).into_keys() {
            for i in 0..32 { self.set(bitmap.wrapping_add((page * 32 + i) * 4), 0); }
            if let Some(d) = self.writable.remove(&page) { self.set(write + page * 4, d); }
        }
    }

    fn decode(g: &mut impl Guest, pc: u32, thumb: bool) -> Option<Ins> {
        if !(CODE_FROM..CODE_TO).contains(&pc) || g.stop(pc) { return None; }
        if thumb {
            let i = g.code16(pc)?;
            // a BL is two halves; leave them apart if the second has to be seen
            let next = if i >> 11 == 0x1e && !g.stop(pc + 2) { g.code16(pc + 2).unwrap_or(0) } else { 0 };
            ir::thumb(pc, i, next)
        } else { if pc & 3 != 0 { return None; } ir::arm(pc, g.code32(pc)?) }
    }
    /// Flags that may be read after going to `to`: look a little way ahead.
    fn flags_wanted(g: &mut impl Guest, to: Key) -> u8 {
        let (mut pc, thumb) = (to & !1, to & 1 == 1);
        let (mut open, mut wanted) = (ALL, 0);
        for _ in 0..10 {
            let Some(i) = Self::decode(g, pc, thumb) else { break };
            let (r, w) = i.flags();
            wanted |= r & open;
            if i.cond >= ir::AL { open &= !w; }
            if open == 0 || i.ends_block() || matches!(i.op, ir::Op::Branch { .. }) { break; }
            pc += i.len;
        }
        wanted | open
    }

    fn translate(&mut self, g: &mut impl Guest, key: Key) -> Option<u32> {
        if let Some(&at) = self.blocks.get(&key) { return Some(at); }
        if self.refused.contains_key(&key) { return None; }
        let thumb = key & 1 == 1;
        let mut pc = key & !1;
        let mut list = Vec::new();
        while list.len() < MAX_BLOCK {
            let Some(i) = Self::decode(g, pc, thumb) else { break };
            pc += i.len;
            let end = i.ends_block();
            list.push(i);
            if end { break; }
        }
        if list.is_empty() { self.refused.insert(key, ()); return None; }
        // which flags each instruction must really produce
        let last = list[list.len() - 1];
        let mut want = match last.op {
            ir::Op::Branch { to, .. } => Self::flags_wanted(g, to) | if last.cond < ir::AL { Self::flags_wanted(g, pc | key & 1) } else { 0 },
            _ if last.ends_block() => ALL,
            _ => Self::flags_wanted(g, pc | key & 1),
        };
        let mut live = vec![0; list.len()];
        for (i, l) in list.iter().zip(live.iter_mut()).rev() {
            *l = want;
            let (r, w) = i.flags();
            if i.cond >= ir::AL { want &= !w; }
            want |= r;
        }
        if self.used + 64 * 1024 > self.arena.code { self.forget(); }
        let read = self.read_at();
        let at = self.arena.at + self.used as u32;
        let code = {
            let host = |a: u32| match self.get(read + (a >> 12) * 4) { 0 => None, d => Some(a.wrapping_add(d)) };
            emit::block(&list, &live, pc | key & 1, at, self.gates, &host)
        };
        self.put(&code);
        for w in (key & !3..pc).step_by(4) {
            let page = w >> 12;
            if !self.code.contains_key(&page) {
                let entry = self.write_at() + page * 4;
                let d = self.get(entry);
                if d != 0 { self.writable.insert(page, d); self.set(entry, d | 1); }
                self.code.insert(page, [0; 32]);
            }
            let row = &mut self.code.get_mut(&page).unwrap()[(w >> 7 & 31) as usize];
            *row |= 1 << (w >> 2 & 31);
            let v = *row;
            let at = self.bitmap_at().wrapping_add((w >> 7) * 4);
            self.set(at, v);
        }
        self.blocks.insert(key, at);
        let look = self.look_at() + (key >> 1 & ((1 << LOOK_BITS) - 1)) * 8;
        self.set(look, key); self.set(look + 4, at);
        self.stats.blocks += 1;
        self.stats.bytes = self.used;
        Some(at)
    }

    /// Run up to `limit` instructions; returns how many ran.
    pub fn run(&mut self, s: &mut State, limit: u32, g: &mut impl Guest) -> (u32, Why) {
        for (i, &v) in s.r.iter().enumerate() { self.set_ctx(i, v); }
        self.set_ctx(ctx::N, s.flags & 1 << 31);
        self.set_ctx(ctx::Z, !s.flags & 1 << 30);
        self.set_ctx(ctx::C, s.flags >> 29 & 1);
        self.set_ctx(ctx::V, s.flags << 3 & 1 << 31);
        self.set_ctx(ctx::CYC, limit);
        let mut patch = OUT_PLAIN;
        let why = loop {
            let flushes = self.stats.flushes;
            let Some(at) = self.translate(g, s.pc) else { break Why::Interpret };
            if patch > OUT_INTERP && flushes == self.stats.flushes { self.set(patch, mips::jump(at)); self.machine.flush(patch, 4); }
            // the table may hold another block with the same slot
            let look = self.look_at() + (s.pc >> 1 & ((1 << LOOK_BITS) - 1)) * 8;
            self.set(look, s.pc); self.set(look + 4, at);
            let before = self.ctx(ctx::CYC);
            self.machine.call(self.gates.enter, self.ctx_at(), at);
            self.stats.leaves += 1;
            s.pc = self.ctx(ctx::PC);
            patch = self.ctx(ctx::LINK);
            if patch == OUT_INTERP { self.stats.interp += 1; break Why::Interpret; }
            // out of budget: came straight back with nothing run
            if patch == OUT_PLAIN && self.ctx(ctx::CYC) == before { break Why::Budget; }
        };
        for (i, v) in s.r.iter_mut().enumerate() { *v = unsafe { self.word(self.ctx_at() + i as u32 * 4).read_volatile() }; }
        s.flags = self.ctx(ctx::N) & 1 << 31 | ((self.ctx(ctx::Z) == 0) as u32) << 30 | self.ctx(ctx::C) << 29 | self.ctx(ctx::V) >> 3 & 1 << 28;
        (limit - self.ctx(ctx::CYC), why)
    }
}
