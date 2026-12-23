//! ARM and Thumb instructions, decoded to the few operations the emitter
//! knows. PC reads are folded to constants here. `None` from a decoder means
//! "leave this one to the interpreter".

pub const N: u8 = 8;
pub const Z: u8 = 4;
pub const C: u8 = 2;
pub const V: u8 = 1;
pub const AL: u8 = 14;
pub const ALL: u8 = 15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Src { Reg(u8), Const(u32) }
/// The second operand. `carry` of `Imm`: the shifter's carry-out, if it has one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op2 { Imm { v: u32, carry: Option<bool> }, Plain(Src), ByImm { rm: Src, kind: u8, by: u8 }, Rrx(Src), ByReg { rm: Src, kind: u8, rs: u8 } }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size { Byte, Half, Word }
/// How a value read into the PC picks the instruction set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To { Interwork, StayArm, StayThumb, BxArm }

/// A code address: bit 0 set means Thumb.
pub type Key = u32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    /// ARM's data-processing opcodes by number; `rd` 15 jumps.
    Dp { op: u8, s: bool, rd: u8, a: Src, b: Op2 },
    Mul { rd: u8, rm: u8, rs: u8, acc: Option<u8>, s: bool },
    MulLong { hi: u8, lo: u8, rm: u8, rs: u8, signed: bool, acc: bool, s: bool },
    Clz { rd: u8, rm: u8 },
    /// `wb`: the base register to update.
    Mem { load: bool, size: Size, signed: bool, rd: u8, stored: Src, base: Src, off: Op2, sub: bool, pre: bool, wb: Option<u8> },
    /// Registers of `list` at base+first, +4, ...; then base += delta if `wb`.
    Multi { load: bool, rn: u8, list: u16, first: i32, delta: i32, wb: bool, pc_value: u32, to: To },
    Branch { to: Key, link: Option<u32> },
    Jump { reg: u8, how: To, link: Option<u32> },
    Nop,
}

#[derive(Clone, Copy, Debug)]
pub struct Ins { pub pc: u32, pub len: u32, pub steps: u32, pub cond: u8, pub op: Op }

impl Ins {
    pub fn ends_block(&self) -> bool {
        match self.op {
            Op::Branch { .. } | Op::Jump { .. } => true,
            Op::Dp { op, rd, .. } => rd == 15 && !(8..12).contains(&op),
            Op::Mem { load, rd, .. } => load && rd == 15,
            Op::Multi { load, list, .. } => load && list & 0x8000 != 0,
            _ => false,
        }
    }
    /// (flags read, flags written) when it executes; the condition's own reads are in `read`.
    pub fn flags(&self) -> (u8, u8) {
        let mut read = cond_reads(self.cond);
        let mut wrote = 0;
        let mut shifter = |b: &Op2, wants_carry: bool| match b {
            Op2::Rrx(_) => { read |= C; if wants_carry { C } else { 0 } }
            Op2::ByReg { .. } => { if wants_carry { read |= C; C } else { 0 } }
            Op2::ByImm { .. } | Op2::Imm { carry: Some(_), .. } => if wants_carry { C } else { 0 },
            _ => 0,
        };
        match &self.op {
            Op::Dp { op, s, b, .. } => {
                let logical = matches!(op, 0 | 1 | 8 | 9 | 12..=15);
                let c = shifter(b, *s && logical);
                if matches!(op, 5..=7) { read |= C; }
                if *s { wrote = if logical { N | Z | c } else { ALL }; }
            }
            Op::Mul { s: true, .. } => wrote = N | Z | C,
            Op::MulLong { s: true, .. } => wrote = ALL,
            Op::Mem { off, .. } => { shifter(off, false); }
            _ => {}
        }
        (read, wrote)
    }
}

pub fn cond_reads(cond: u8) -> u8 {
    match cond { 0 | 1 => Z, 2 | 3 => C, 4 | 5 => N, 6 | 7 => V, 8 | 9 => C | Z, 10 | 11 => N | V, 12 | 13 => N | Z | V, _ => 0 }
}

fn bits(i: u32, at: u32, n: u32) -> u32 { i >> at & ((1 << n) - 1) }

fn by_imm(rm: Src, kind: u8, by: u8) -> Op2 {
    match (kind, by) {
        (0, 0) => Op2::Plain(rm),
        (3, 0) => Op2::Rrx(rm),
        (_, 0) => Op2::ByImm { rm, kind, by: 32 },
        _ => Op2::ByImm { rm, kind, by },
    }
}

pub fn arm(pc: u32, i: u32) -> Option<Ins> {
    let cond = (i >> 28) as u8;
    let ins = |op| Some(Ins { pc, len: 4, steps: 1, cond, op });
    let branch_to = pc.wrapping_add(8).wrapping_add(((i << 8) as i32 >> 6) as u32);
    if cond == 15 {
        let op = if bits(i, 25, 3) == 5 { Op::Branch { to: branch_to.wrapping_add(bits(i, 24, 1) << 1) | 1, link: Some(pc + 4) } } else { Op::Nop };
        return Some(Ins { pc, len: 4, steps: 1, cond: AL, op });
    }
    let reg = |at: u32| bits(i, at, 4) as u8;
    let (rn, rd, rs, rm) = (reg(16), reg(12), reg(8), reg(0));
    let src = |r: u8, ahead: u32| if r == 15 { Src::Const(pc.wrapping_add(ahead)) } else { Src::Reg(r) };
    let (p, u, w, l) = (bits(i, 24, 1) == 1, bits(i, 23, 1) == 1, bits(i, 21, 1) == 1, bits(i, 20, 1) == 1);
    match bits(i, 25, 3) {
        0 if i & 0x0fff_fff0 == 0x012f_ff10 => { if rm == 15 { return None; } ins(Op::Jump { reg: rm, how: To::BxArm, link: None }) }
        0 if i & 0x0fff_fff0 == 0x012f_ff30 => { if rm == 15 { return None; } ins(Op::Jump { reg: rm, how: To::BxArm, link: Some(pc + 4) }) }
        0 if i & 0x0fff_0ff0 == 0x016f_0f10 => { if rm == 15 || rd == 15 { return None; } ins(Op::Clz { rd, rm }) }
        0 if i & 0x90 == 0x90 => {
            let sh = bits(i, 5, 2);
            if sh == 0 {
                if i & 0x0fc0_0000 == 0 {
                    if rn == 15 || rs == 15 || rm == 15 || (w && rd == 15) { return None; }
                    return ins(Op::Mul { rd: rn, rm, rs, acc: w.then_some(rd), s: l });
                }
                if i & 0x0f80_0000 == 0x0080_0000 {
                    if rn == 15 || rd == 15 || rs == 15 || rm == 15 || rn == rd { return None; }
                    return ins(Op::MulLong { hi: rn, lo: rd, rm, rs, signed: bits(i, 22, 1) == 1, acc: w, s: l });
                }
                return None; // SWP
            }
            if !l && sh != 1 { return None; } // LDRD, STRD
            let imm = bits(i, 22, 1) == 1;
            if rd == 15 || (!imm && (rm == 15 || rs != 0)) { return None; }
            let off = if imm { Op2::Imm { v: (rs as u32) << 4 | rm as u32, carry: None } } else { Op2::Plain(Src::Reg(rm)) };
            mem(ins, l, if sh == 2 { Size::Byte } else { Size::Half }, sh >= 2, rd, src(rd, 12), rn, src(rn, 8), off, !u, p, w)
        }
        0 | 1 => {
            let (op, s) = (bits(i, 21, 4) as u8, l);
            if (8..12).contains(&op) && !s { return None; } // MRS, MSR, DSP multiplies
            if rd == 15 && s { return None; } // returns from exceptions
            let (b, ahead) = if bits(i, 25, 1) == 1 {
                let r = rs as u32 * 2;
                let v = (i & 255).rotate_right(r);
                (Op2::Imm { v, carry: (r != 0).then_some(v >> 31 == 1) }, 8)
            } else if i & 0x10 == 0 { (by_imm(src(rm, 8), bits(i, 5, 2) as u8, bits(i, 7, 5) as u8), 8) }
            else { if rs == 15 || i & 0x80 != 0 { return None; } (Op2::ByReg { rm: src(rm, 12), kind: bits(i, 5, 2) as u8, rs }, 12) };
            ins(Op::Dp { op, s, rd, a: src(rn, ahead), b })
        }
        2 => mem(ins, l, if bits(i, 22, 1) == 1 { Size::Byte } else { Size::Word }, false, rd, src(rd, 12), rn, src(rn, 8), Op2::Imm { v: i & 0xfff, carry: None }, !u, p, w),
        3 => {
            if i & 0x10 != 0 || rm == 15 { return None; }
            mem(ins, l, if bits(i, 22, 1) == 1 { Size::Byte } else { Size::Word }, false, rd, src(rd, 12), rn, src(rn, 8), by_imm(Src::Reg(rm), bits(i, 5, 2) as u8, bits(i, 7, 5) as u8), !u, p, w)
        }
        4 => {
            let list = i as u16;
            if bits(i, 22, 1) == 1 || rn == 15 || list == 0 { return None; }
            let bytes = list.count_ones() as i32 * 4;
            let first = if u { 0 } else { -bytes } + if p == u { 4 } else { 0 };
            ins(Op::Multi { load: l, rn, list, first, delta: if u { bytes } else { -bytes }, wb: w, pc_value: pc.wrapping_add(12), to: To::Interwork })
        }
        5 => ins(Op::Branch { to: branch_to, link: p.then(|| pc.wrapping_add(4)) }),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn mem(ins: impl Fn(Op) -> Option<Ins>, load: bool, size: Size, signed: bool, rd: u8, stored: Src, rn: u8, base: Src, off: Op2, sub: bool, pre: bool, w: bool) -> Option<Ins> {
    let wb = !pre || w;
    if wb && rn == 15 { return None; }
    if load && rd == 15 && size != Size::Word { return None; }
    ins(Op::Mem { load, size, signed, rd, stored, base, off, sub, pre, wb: (wb && !(load && rd == rn)).then_some(rn) })
}

pub fn thumb(pc: u32, i: u16, next: u16) -> Option<Ins> {
    let i = i as u32;
    let ins = |op| Some(Ins { pc, len: 2, steps: 1, cond: AL, op });
    let r = |at: u32| bits(i, at, 3) as u8;
    let (lo, mid, hi) = (r(0), r(3), r(6));
    let imm = |v: u32| Op2::Imm { v, carry: None };
    let reg = |r: u8| Op2::Plain(Src::Reg(r));
    let dp = |op: u8, s: bool, rd: u8, a: Src, b: Op2| ins(Op::Dp { op, s, rd, a, b });
    let m = |load, size, signed, rd: u8, base: Src, off| ins(Op::Mem { load, size, signed, rd, stored: Src::Reg(rd), base, off, sub: false, pre: true, wb: None });
    let ahead = pc.wrapping_add(4);
    match i >> 12 {
        0 | 1 if i & 0xf800 != 0x1800 => dp(13, true, lo, Src::Const(0), by_imm(Src::Reg(mid), bits(i, 11, 2) as u8, bits(i, 6, 5) as u8)),
        0 | 1 => dp(if i & 0x200 != 0 { 2 } else { 4 }, true, lo, Src::Reg(mid), if i & 0x400 != 0 { imm(hi as u32) } else { reg(hi) }),
        2 | 3 => dp([13, 10, 4, 2][bits(i, 11, 2) as usize], true, r(8), Src::Reg(r(8)), imm(i & 255)),
        4 if i & 0x800 != 0 => m(true, Size::Word, false, r(8), Src::Const((ahead & !3) + (i & 255) * 4), imm(0)),
        4 if i & 0x400 != 0 => {
            let (rs, rd) = (bits(i, 3, 4) as u8, lo | (i >> 4 & 8) as u8);
            let val = if rs == 15 { Src::Const(ahead) } else { Src::Reg(rs) };
            match bits(i, 8, 2) {
                0 | 2 if rd == 15 => { // MOV pc / ADD pc: stays Thumb
                    if bits(i, 8, 2) == 0 || rs == 15 { return None; }
                    ins(Op::Jump { reg: rs, how: To::StayThumb, link: None })
                }
                0 => dp(4, false, rd, Src::Reg(rd), Op2::Plain(val)),
                1 => { if rd == 15 { return None; } dp(10, true, 0, Src::Reg(rd), Op2::Plain(val)) }
                2 => dp(13, false, rd, Src::Const(0), Op2::Plain(val)),
                _ => {
                    let link = (i & 0x80 != 0).then(|| (pc + 2) | 1);
                    if rs == 15 { if link.is_some() { return None; } return ins(Op::Branch { to: ahead & !3, link: None }); }
                    ins(Op::Jump { reg: rs, how: To::Interwork, link })
                }
            }
        }
        4 => {
            let (d, s) = (Src::Reg(lo), reg(mid));
            let shift = |kind| dp(13, true, lo, Src::Const(0), Op2::ByReg { rm: d, kind, rs: mid });
            match bits(i, 6, 4) {
                2 => shift(0), 3 => shift(1), 4 => shift(2), 7 => shift(3),
                9 => dp(3, true, lo, Src::Reg(mid), imm(0)),
                13 => ins(Op::Mul { rd: lo, rm: lo, rs: mid, acc: None, s: true }),
                op => dp([0, 1, 0, 0, 0, 5, 6, 0, 8, 0, 10, 11, 12, 0, 14, 15][op as usize], true, lo, d, s),
            }
        }
        5 => {
            let (load, size, signed) = [(false, Size::Word, false), (false, Size::Half, false), (false, Size::Byte, false), (true, Size::Byte, true),
                (true, Size::Word, false), (true, Size::Half, false), (true, Size::Byte, false), (true, Size::Half, true)][bits(i, 9, 3) as usize];
            m(load, size, signed, lo, Src::Reg(mid), reg(hi))
        }
        6 => m(i & 0x800 != 0, Size::Word, false, lo, Src::Reg(mid), imm(bits(i, 6, 5) * 4)),
        7 => m(i & 0x800 != 0, Size::Byte, false, lo, Src::Reg(mid), imm(bits(i, 6, 5))),
        8 => m(i & 0x800 != 0, Size::Half, false, lo, Src::Reg(mid), imm(bits(i, 6, 5) * 2)),
        9 => m(i & 0x800 != 0, Size::Word, false, r(8), Src::Reg(13), imm((i & 255) * 4)),
        10 => if i & 0x800 == 0 { dp(13, false, r(8), Src::Const(0), imm((ahead & !3) + (i & 255) * 4)) } else { dp(4, false, r(8), Src::Reg(13), imm((i & 255) * 4)) },
        11 if i & 0xff00 == 0xb000 => dp(if i & 0x80 != 0 { 2 } else { 4 }, false, 13, Src::Reg(13), imm((i & 127) * 4)),
        11 if i & 0xf600 == 0xb400 => {
            let load = i & 0x800 != 0;
            let list = (i & 255) as u16 | if i & 0x100 != 0 { if load { 0x8000 } else { 0x4000 } } else { 0 };
            if list == 0 { return None; }
            let bytes = list.count_ones() as i32 * 4;
            ins(Op::Multi { load, rn: 13, list, first: if load { 0 } else { -bytes }, delta: if load { bytes } else { -bytes }, wb: true, pc_value: 0, to: To::Interwork })
        }
        12 => {
            let list = (i & 255) as u16;
            if list == 0 { return None; }
            ins(Op::Multi { load: i & 0x800 != 0, rn: r(8), list, first: 0, delta: list.count_ones() as i32 * 4, wb: true, pc_value: 0, to: To::Interwork })
        }
        13 => {
            let cond = bits(i, 8, 4) as u8;
            if cond >= 14 { return None; }
            Some(Ins { pc, len: 2, steps: 1, cond, op: Op::Branch { to: ahead.wrapping_add((i as u8 as i8 as u32) << 1) | 1, link: None } })
        }
        14 if i & 0x800 == 0 => ins(Op::Branch { to: ahead.wrapping_add(((i << 21) as i32 >> 20) as u32) | 1, link: None }),
        15 if i & 0x800 == 0 => {
            let base = ahead.wrapping_add(((i << 21) as i32 >> 9) as u32);
            let to = base.wrapping_add((next as u32 & 0x7ff) << 1);
            let link = Some(pc.wrapping_add(4) | 1);
            match next >> 11 {
                0x1f => Some(Ins { pc, len: 4, steps: 2, cond: AL, op: Op::Branch { to: to | 1, link } }),
                0x1d => Some(Ins { pc, len: 4, steps: 2, cond: AL, op: Op::Branch { to: to & !3, link } }),
                _ => dp(13, false, 14, Src::Const(0), imm(base)),
            }
        }
        _ => None,
    }
}
