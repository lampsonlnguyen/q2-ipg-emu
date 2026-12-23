//! One block of decoded instructions to MIPS code.
//!
//! r0-r14 and the flags stay in MIPS registers for as long as translated code
//! runs. N is bit 31 of its register, Z is set when its register is zero, C is
//! 0 or 1, V is bit 31. Memory goes through two page tables (read and write)
//! holding "host minus guest" for each 4 KB page. In the write table bit 0 marks
//! a page that also holds translated code: a store there first looks up its own
//! word in a bitmap. A zero entry, a store over code, an unaligned word or a transfer across pages leaves the block just before that
//! instruction and the interpreter does it.
use crate::ir::*;
use crate::mips::*;

pub const ARM: [R; 15] = [2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 22, 23, 30];
pub const FN: R = 8;
pub const FZ: R = 9;
pub const FC: R = 10;
pub const FV: R = 11;
pub const CTX: R = 28;
pub const CYC: R = 25;
const TA: R = 12;
const TB: R = 13;
const TD: R = 14;
const TE: R = 15;
const TR: R = 24;
const TC: R = 31;

/// Word offsets in the context.
pub mod ctx {
    pub const N: usize = 15; pub const Z: usize = 16; pub const C: usize = 17; pub const V: usize = 18;
    pub const CYC: usize = 19; pub const PC: usize = 20; pub const LINK: usize = 21;
    pub const READ: usize = 22; pub const WRITE: usize = 23; pub const LOOK: usize = 24;
    pub const WORDS: usize = 32;
}
fn slot(i: usize) -> i32 { i as i32 * 4 }
pub const LOOK_BITS: u32 = 12;

/// Fixed code at the start of the buffer: entry, and the shared ways out.
#[derive(Clone, Copy, Default)]
pub struct Gates { pub enter: u32, pub leave: u32, pub interp: u32, pub link: u32, pub store: u32 }
/// Values left in `ctx::LINK` when it isn't a jump to patch.
pub const OUT_PLAIN: u32 = 0;
pub const OUT_INTERP: u32 = 1;

/// `bitmap`: one bit for each word of guest memory, set where code came from.
pub fn gates(base: u32, bitmap: u32) -> (Vec<u32>, Gates) {
    let mut a = Asm::default();
    let saved: [R; 11] = [16, 17, 18, 19, 20, 21, 22, 23, 28, 30, 31];
    let mut g = Gates { enter: base, ..Default::default() };
    a.addiu(SP, SP, -48);
    for (i, &r) in saved.iter().enumerate() { a.sw(r, i as i32 * 4, SP); }
    a.mv(CTX, A0); a.mv(TA, A1);
    for (i, &r) in ARM.iter().enumerate() { a.lw(r, slot(i), CTX); }
    for (r, i) in [(FN, ctx::N), (FZ, ctx::Z), (FC, ctx::C), (FV, ctx::V), (CYC, ctx::CYC)] { a.lw(r, slot(i), CTX); }
    a.jr(TA); a.nop();
    // in: AT = next guest address
    g.interp = base + a.at() as u32 * 4;
    a.addiu(TA, 0, OUT_INTERP as i32);
    let skip = a.beq(0, 0); a.nop();
    g.leave = base + a.at() as u32 * 4;
    a.addiu(TA, 0, OUT_PLAIN as i32);
    g.link = base + a.at() as u32 * 4; // in: TA = the jump to patch
    a.land(skip);
    a.sw(TA, slot(ctx::LINK), CTX); a.sw(AT, slot(ctx::PC), CTX);
    for (i, &r) in ARM.iter().enumerate() { a.sw(r, slot(i), CTX); }
    for (r, i) in [(FN, ctx::N), (FZ, ctx::Z), (FC, ctx::C), (FV, ctx::V), (CYC, ctx::CYC)] { a.sw(r, slot(i), CTX); }
    for (i, &r) in saved.iter().enumerate() { a.lw(r, i as i32 * 4, SP); }
    a.jr(RA); a.addiu(SP, SP, 48);
    // A store the page test stopped. In: TA = guest + TD, AT = where to go on
    // with TA = the host address; returns when the interpreter has to do it.
    g.store = base + a.at() as u32 * 4;
    a.andi(TE, TD, 1);
    let no = a.beq(TE, 0);
    a.subu(TB, TA, TD);                  // the guest address
    a.srl(TE, TB, 7); a.sll(TE, TE, 2);
    a.lui(TD, bitmap >> 16); a.ori(TD, TD, (bitmap & 0xffff) as i32);
    a.addu(TE, TE, TD); a.lw(TE, 0, TE);
    a.srl(TB, TB, 2); a.srlv(TE, TE, TB); a.andi(TE, TE, 1);
    let code = a.bne(TE, 0); a.nop();
    a.jr(AT); a.addiu(TA, TA, -1);
    a.land(no); a.land(code);
    a.jr(RA); a.nop();
    (a.code, g)
}

enum Stub { Interp { pc: Key, refund: u32 }, Store { pc: Key, refund: u32, word: bool }, Budget { pc: Key, refund: u32 }, Link { to: Key } }

pub struct Emitter<'a> {
    pub a: Asm,
    base: u32,
    gates: Gates,
    thumb: u32,
    /// host address of a guest address whose page can be read directly
    host: &'a dyn Fn(u32) -> Option<u32>,
    stubs: Vec<(usize, Stub)>,
    total: u32,
    done: u32,
}

fn m(r: u8) -> R { ARM[r as usize] }

/// `live`: for each instruction, the flags somebody reads after it.
pub fn block(ins: &[Ins], live: &[u8], next: Key, base: u32, gates: Gates, host: &dyn Fn(u32) -> Option<u32>) -> Vec<u32> {
    let total = ins.iter().map(|i| i.steps).sum();
    let mut e = Emitter { a: Asm::default(), base, gates, thumb: next & 1, host, stubs: Vec::new(), total, done: 0 };
    e.a.addiu(CYC, CYC, -(total as i32));
    let b = e.a.bltz(CYC); e.a.nop();
    e.stubs.push((b, Stub::Budget { pc: ins[0].pc | e.thumb, refund: total }));
    let mut open: Option<(u8, usize)> = None;
    let mut ended = false;
    for (i, (ins, &live)) in ins.iter().zip(live).enumerate() {
        if let Some((cond, site)) = open { if cond != ins.cond { e.a.land(site); open = None; } let _ = site; }
        if ins.cond < AL && open.is_none() { open = Some((ins.cond, e.skip_unless(ins.cond))); }
        e.one(ins, live);
        e.done += ins.steps;
        // a conditional instruction that changes flags ends its run of conditionals
        if ins.flags().1 & cond_reads(ins.cond) != 0 { if let Some((_, site)) = open.take() { e.a.land(site); } }
        ended = ins.ends_block() && ins.cond >= AL;
        let _ = i;
    }
    if let Some((_, site)) = open { e.a.land(site); }
    if !ended { e.go(next); }
    e.finish()
}

impl Emitter<'_> {
    fn finish(mut self) -> Vec<u32> {
        for (site, stub) in std::mem::take(&mut self.stubs) {
            let here = self.a.at();
            let (gate, pc, refund) = match stub {
                Stub::Interp { pc, refund } => (self.gates.interp, pc, refund),
                Stub::Store { pc, refund, word } => {
                    let back = self.base + (site as u32 + 2) * 4;
                    self.a.land_at(site, here);
                    let odd = if word { // an unaligned word is the interpreter's whatever the page
                        self.a.subu(TB, TA, TD); self.a.andi(TB, TB, 3);
                        let b = self.a.bne(TB, 0); self.a.nop(); Some(b)
                    } else { None };
                    self.a.lui(AT, back >> 16);
                    self.a.jal(self.gates.store);
                    self.a.ori(AT, AT, (back & 0xffff) as i32);
                    if let Some(b) = odd { self.a.land(b); }
                    self.a.li(AT, pc);
                    self.a.j(self.gates.interp);
                    self.a.addiu(CYC, CYC, refund as i32);
                    continue;
                }
                Stub::Budget { pc, refund } => (self.gates.leave, pc, refund),
                Stub::Link { to } => {
                    self.a.code[site] = jump(self.base + here as u32 * 4);
                    let at = self.base + site as u32 * 4;
                    self.a.li(AT, to);
                    self.a.lui(TA, at >> 16);
                    self.a.j(self.gates.link);
                    self.a.ori(TA, TA, (at & 0xffff) as i32);
                    continue;
                }
            };
            self.a.land_at(site, here);
            self.a.li(AT, pc);
            self.a.j(gate);
            self.a.addiu(CYC, CYC, refund as i32);
        }
        self.a.code
    }
    /// Jump to a known address: goes through a stub until that block exists.
    fn go(&mut self, to: Key) { let site = self.a.at(); self.a.nop(); self.a.nop(); self.stubs.push((site, Stub::Link { to })); }
    /// Branch taken when `cond` fails.
    fn skip_unless(&mut self, cond: u8) -> usize {
        let a = &mut self.a;
        let site = match cond {
            0 => a.bne(FZ, 0),
            1 => a.beq(FZ, 0),
            2 => a.beq(FC, 0),
            3 => a.bne(FC, 0),
            4 => a.bgez(FN),
            5 => a.bltz(FN),
            6 => a.bgez(FV),
            7 => a.bltz(FV),
            8 | 9 => { a.mv(AT, FC); a.movz(AT, 0, FZ); if cond == 8 { a.beq(AT, 0) } else { a.bne(AT, 0) } }
            10 => { a.xor(AT, FN, FV); a.bltz(AT) }
            11 => { a.xor(AT, FN, FV); a.bgez(AT) }
            _ => { a.addiu(TA, 0, -1); a.xor(AT, FN, FV); a.movz(AT, TA, FZ); if cond == 12 { a.bltz(AT) } else { a.bgez(AT) } }
        };
        a.nop();
        site
    }
    fn src(&mut self, s: Src, tmp: R) -> R {
        match s { Src::Reg(r) => m(r), Src::Const(0) => 0, Src::Const(v) => { self.a.li(tmp, v); tmp } }
    }
    /// The second operand in a register (its own, or TB), and the carry-out in TC if wanted.
    fn op2(&mut self, b: Op2, carry: bool) -> (R, bool) {
        match b {
            Op2::Imm { v, carry: c } => {
                let r = self.src(Src::Const(v), TB);
                if let (true, Some(c)) = (carry, c) { self.a.addiu(TC, 0, c as i32); return (r, true); }
                (r, false)
            }
            Op2::Plain(s) => (self.src(s, TB), false),
            Op2::Rrx(s) => {
                let r = self.src(s, TB);
                if carry { self.a.andi(TC, r, 1); }
                self.a.srl(TB, r, 1); self.a.ins(TB, FC, 31, 1);
                (TB, carry)
            }
            Op2::ByImm { rm, kind, by } => {
                let r = self.src(rm, TB);
                let by = by as u32;
                if carry { if kind == 0 { self.a.ext(TC, r, 32 - by, 1); } else { self.a.ext(TC, r, by - 1, 1); } }
                match kind {
                    0 => self.a.sll(TB, r, by),
                    1 => if by == 32 { self.a.mv(TB, 0); } else { self.a.srl(TB, r, by); },
                    2 => self.a.sra(TB, r, by.min(31)),
                    _ => self.a.rotr(TB, r, by),
                }
                (TB, carry)
            }
            Op2::ByReg { rm, kind, rs } => {
                let r = self.src(rm, TB);
                let a = &mut self.a;
                a.andi(TD, m(rs), 255);
                if carry {
                    // the last bit shifted out: shift by one less, look at the end bit
                    a.addiu(TE, TD, -1);
                    match kind {
                        0 => { a.sllv(TC, r, TE); a.srl(TC, TC, 31); }
                        1 => { a.srlv(TC, r, TE); a.andi(TC, TC, 1); }
                        2 => { a.sltiu(AT, TE, 32); a.srav(TC, r, TE); a.andi(TC, TC, 1); a.srl(TE, r, 31); a.movz(TC, TE, AT); }
                        _ => { a.srlv(TC, r, TE); a.andi(TC, TC, 1); }
                    }
                    if kind < 2 { a.sltiu(AT, TE, 32); a.movz(TC, 0, AT); }
                    a.movz(TC, FC, TD);
                }
                match kind {
                    0 | 1 => {
                        a.sltiu(AT, TD, 32);
                        if kind == 0 { a.sllv(TB, r, TD); } else { a.srlv(TB, r, TD); }
                        a.movz(TB, 0, AT);
                    }
                    2 => { a.sltiu(AT, TD, 32); a.addiu(TE, 0, 31); a.movz(TD, TE, AT); a.srav(TB, r, TD); }
                    _ => a.rotrv(TB, r, TD),
                }
                (TB, carry)
            }
        }
    }
    fn nz(&mut self, live: u8, r: R) {
        if live & N != 0 { self.a.mv(FN, r); }
        if live & Z != 0 { self.a.mv(FZ, r); }
    }
    fn one(&mut self, ins: &Ins, live: u8) {
        match ins.op {
            Op::Nop => {}
            Op::Dp { op, s, rd, a, b } => self.dp(op, if s { live } else { 0 }, rd, a, b),
            Op::Mul { rd, rm, rs, acc, s } => {
                let d = m(rd);
                match acc { None => self.a.mul(d, m(rm), m(rs)), Some(rn) => { self.a.mul(TR, m(rm), m(rs)); self.a.addu(d, TR, m(rn)); } }
                if s { self.nz(live, d); if live & C != 0 { self.a.mv(FC, 0); } }
            }
            Op::MulLong { hi, lo, rm, rs, signed, acc, s } => {
                self.a.mult(m(rm), m(rs), signed);
                if acc {
                    self.a.mflo(TA); self.a.mfhi(TB);
                    self.a.addu(TA, TA, m(lo)); self.a.sltu(TD, TA, m(lo));
                    self.a.addu(TB, TB, m(hi)); self.a.mv(m(lo), TA); self.a.addu(m(hi), TB, TD);
                } else { self.a.mflo(m(lo)); self.a.mfhi(m(hi)); }
                if s {
                    if live & N != 0 { self.a.mv(FN, m(hi)); }
                    if live & Z != 0 { self.a.or(FZ, m(hi), m(lo)); }
                    if live & C != 0 { self.a.mv(FC, 0); }
                    if live & V != 0 { self.a.mv(FV, 0); }
                }
            }
            Op::Clz { rd, rm } => self.a.clz(m(rd), m(rm)),
            Op::Mem { load, size, signed, rd, stored, base, off, sub, pre, wb } => self.mem(ins, load, size, signed, rd, stored, base, off, sub, pre, wb),
            Op::Multi { load, rn, list, first, delta, wb, pc_value, to } => self.multi(ins, load, rn, list, first, delta, wb, pc_value, to),
            Op::Branch { to, link } => { if let Some(l) = link { self.a.li(m(14), l); } self.go(to); }
            Op::Jump { reg, how, link } => {
                self.a.mv(AT, m(reg));
                if let Some(l) = link { self.a.li(m(14), l); }
                self.jump(how);
            }
        }
    }
    /// To the guest address in AT, by the table of known blocks.
    fn jump(&mut self, how: To) {
        let a = &mut self.a;
        match how {
            To::BxArm => {}
            To::StayThumb => a.ori(AT, AT, 1),
            To::StayArm => a.ins(AT, 0, 0, 2),
            To::Interwork => { a.nor(TA, AT, 0); a.andi(TA, TA, 1); a.sll(TA, TA, 1); a.nor(TA, TA, 0); a.and(AT, AT, TA); } // bit 1 only counts in Thumb
        }
        a.ext(TA, AT, 1, LOOK_BITS); a.sll(TA, TA, 3);
        a.lw(TB, slot(ctx::LOOK), CTX);
        a.addu(TA, TA, TB);
        a.lw(TB, 0, TA); a.lw(TD, 4, TA);
        let miss = a.bne(TB, AT); a.nop();
        a.jr(TD); a.nop();
        a.land(miss);
        a.j(self.gates.leave); a.nop();
    }
    fn dp(&mut self, op: u8, live: u8, rd: u8, x: Src, y: Op2) {
        let writes = !(8..12).contains(&op);
        let logical = matches!(op, 0 | 1 | 8 | 9 | 12..=15);
        // r = r +- small constant, no flags: one instruction
        if let (true, true, 0, Op2::Imm { v, .. }, Src::Reg(rn)) = (writes, matches!(op, 2 | 4), live, y, x) {
            let v = if op == 2 { v.wrapping_neg() } else { v } as i32;
            if rd != 15 && (-32768..32768).contains(&v) { self.a.addiu(m(rd), m(rn), v); return; }
        }
        if let (true, 13, Op2::Imm { v, carry: None }, true) = (rd != 15, op, y, live & C == 0) {
            self.a.li(m(rd), v); self.nz(live, m(rd)); return;
        }
        let (b, carried) = self.op2(y, logical && live & C != 0);
        let a = if matches!(op, 13 | 15) { 0 } else { self.src(x, TA) };
        let fused = !logical && live & (C | V) != 0;
        let d = if rd == 15 || !writes || (fused && (m(rd) == a || m(rd) == b)) { TR } else { m(rd) };
        match op {
            0 | 8 => self.a.and(d, a, b),
            1 | 9 => self.a.xor(d, a, b),
            12 => self.a.or(d, a, b),
            13 => self.a.mv(d, b),
            14 => { self.a.nor(TE, b, 0); self.a.and(d, a, TE); }
            15 => self.a.nor(d, b, 0),
            4 | 11 => {
                self.a.addu(d, a, b);
                if live & C != 0 { if a == 0 { self.a.mv(FC, 0); } else { self.a.sltu(FC, d, a); } }
                if live & V != 0 { self.a.xor(AT, a, d); self.a.xor(TE, b, d); self.a.and(FV, AT, TE); }
            }
            5 => {
                self.a.addu(TD, a, b);
                if live & C != 0 { self.a.sltu(AT, TD, a); }
                self.a.addu(d, TD, FC);
                if live & C != 0 { self.a.sltu(TD, d, TD); self.a.or(FC, AT, TD); }
                if live & V != 0 { self.a.xor(AT, a, d); self.a.xor(TE, b, d); self.a.and(FV, AT, TE); }
            }
            2 | 10 | 3 => {
                let (p, q) = if op == 3 { (b, a) } else { (a, b) };
                self.a.subu(d, p, q);
                if live & C != 0 { self.a.sltu(FC, p, q); self.a.xori(FC, FC, 1); }
                if live & V != 0 { self.a.xor(AT, p, q); self.a.xor(TE, p, d); self.a.and(FV, AT, TE); }
            }
            _ => { // SBC, RSC
                let (p, q) = if op == 7 { (b, a) } else { (a, b) };
                self.a.subu(TD, p, q);
                self.a.xori(TE, FC, 1);
                if live & C != 0 { self.a.sltu(AT, p, q); self.a.sltu(FC, TD, TE); self.a.or(FC, FC, AT); self.a.xori(FC, FC, 1); }
                self.a.subu(d, TD, TE);
                if live & V != 0 { self.a.xor(AT, p, q); self.a.xor(TE, p, d); self.a.and(FV, AT, TE); }
            }
        }
        self.nz(live, d);
        if carried { self.a.mv(FC, TC); }
        if writes {
            if rd == 15 { self.a.mv(AT, d); self.jump(if self.thumb == 1 { To::StayThumb } else { To::StayArm }); } else { self.a.mv(m(rd), d); }
        }
    }
    fn to_interp(&mut self, ins: &Ins, site: usize) { self.stubs.push((site, Stub::Interp { pc: ins.pc | self.thumb, refund: self.total - self.done })); }
    /// Guest address in `at`; leaves the host address there. `test`: a register
    /// that must be zero for the direct way.
    fn page(&mut self, ins: &Ins, at: R, write: bool, test: Option<R>) {
        let a = &mut self.a;
        a.srl(TD, at, 12); a.sll(TD, TD, 2);
        a.lw(AT, slot(if write { ctx::WRITE } else { ctx::READ }), CTX);
        a.addu(TD, TD, AT); a.lw(TD, 0, TD);
        let site = match test {
            None => a.beq(TD, 0),
            Some(t) => { a.movz(t, CTX, TD); a.bne(t, 0) }
        };
        a.addu(at, at, TD); // in the delay slot: only a temporary
        self.to_interp(ins, site);
    }
    #[allow(clippy::too_many_arguments)]
    fn mem(&mut self, ins: &Ins, load: bool, size: Size, signed: bool, rd: u8, stored: Src, base: Src, off: Op2, sub: bool, pre: bool, wb: Option<u8>) {
        // a literal: its host address is already known
        if let (true, Size::Word, Src::Const(b), Op2::Imm { v, .. }, true, None) = (load, size, base, off, rd != 15, wb) {
            let at = if sub { b.wrapping_sub(v) } else { b.wrapping_add(v) };
            if let (0, Some(h)) = (at & 3, (self.host)(at)) {
                self.a.lui(TA, h.wrapping_add(0x8000) >> 16); self.a.lw(m(rd), h as i16 as i32, TA);
                return;
            }
        }
        let b = self.src(base, TA);
        // TR: the updated address; TA: the one to use
        let moved = match off {
            Op2::Imm { v: 0, .. } => b,
            Op2::Imm { v, .. } => {
                let v = if sub { v.wrapping_neg() } else { v };
                if (-32768..32768).contains(&(v as i32)) { self.a.addiu(TR, b, v as i32); } else { self.a.li(TB, v); self.a.addu(TR, b, TB); }
                TR
            }
            _ => { let (o, _) = self.op2(off, false); if sub { self.a.subu(TR, b, o); } else { self.a.addu(TR, b, o); } TR }
        };
        self.a.mv(TA, if pre { moved } else { b });
        if size == Size::Half { self.a.ins(TA, 0, 0, 1); }
        if load {
            let test = (size == Size::Word).then_some(TE);
            if test.is_some() { self.a.andi(TE, TA, 3); }
            self.page(ins, TA, false, test);
        } else {
            let a = &mut self.a;
            a.srl(TD, TA, 12); a.sll(TD, TD, 2);
            a.lw(AT, slot(ctx::WRITE), CTX);
            a.addu(TD, TD, AT); a.lw(TD, 0, TD);
            // bit 0 of the entry: code in this page; low bits of a word's address: unaligned
            if size == Size::Word { a.or(TE, TA, TD); a.andi(TE, TE, 3); } else { a.andi(TE, TD, 1); }
            a.movz(TE, CTX, TD);
            let site = a.bne(TE, 0);
            a.addu(TA, TA, TD);
            self.stubs.push((site, Stub::Store { pc: ins.pc | self.thumb, refund: self.total - self.done, word: size == Size::Word }));
        }
        if load {
            let d = if rd == 15 { AT } else { m(rd) };
            match (size, signed) {
                (Size::Word, _) => self.a.lw(d, 0, TA),
                (Size::Half, false) => self.a.lhu(d, 0, TA),
                (Size::Half, true) => self.a.lh(d, 0, TA),
                (Size::Byte, false) => self.a.lbu(d, 0, TA),
                (Size::Byte, true) => self.a.lb(d, 0, TA),
            }
        } else {
            let v = self.src(stored, TB);
            match size { Size::Word => self.a.sw(v, 0, TA), Size::Half => self.a.sh(v, 0, TA), Size::Byte => self.a.sb(v, 0, TA) }
        }
        if let Some(rn) = wb { self.a.mv(m(rn), moved); }
        if load && rd == 15 { self.jump(To::Interwork); }
    }
    #[allow(clippy::too_many_arguments)]
    fn multi(&mut self, ins: &Ins, load: bool, rn: u8, list: u16, first: i32, delta: i32, wb: bool, pc_value: u32, to: To) {
        let bytes = list.count_ones() as i32 * 4;
        self.a.addiu(TA, m(rn), first);
        // both ends in one page, and aligned
        self.a.addiu(TE, TA, bytes - 4);
        self.a.xor(TE, TE, TA); self.a.srl(TE, TE, 12);
        self.a.andi(TR, TA, 3); self.a.or(TE, TE, TR);
        self.page(ins, TA, !load, Some(TE));
        if !load { self.a.andi(AT, TD, 1); let site = self.a.bne(AT, 0); self.a.nop(); self.to_interp(ins, site); } // code in this page
        let mut off = 0;
        if !load {
            let mut value_of_base = m(rn);
            if wb && list & 1 << rn != 0 && list.trailing_zeros() != rn as u32 { self.a.addiu(TR, m(rn), delta); value_of_base = TR; }
            for r in 0..16u8 {
                if list & 1 << r == 0 { continue; }
                let v = if r == 15 { self.a.li(TB, pc_value); TB } else if r == rn { value_of_base } else { m(r) };
                self.a.sw(v, off, TA);
                off += 4;
            }
            if wb { self.a.addiu(m(rn), m(rn), delta); }
        } else {
            if wb && list & 1 << rn == 0 { self.a.addiu(m(rn), m(rn), delta); }
            for r in 0..16u8 {
                if list & 1 << r == 0 { continue; }
                self.a.lw(if r == 15 { AT } else { m(r) }, off, TA);
                off += 4;
            }
            if list & 0x8000 != 0 { self.jump(to); }
        }
    }
}
