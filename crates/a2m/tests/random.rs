//! Random programs, run by the interpreter and by the recompiled code (in the
//! MIPS simulator). Every register, flag, byte of memory and the instruction
//! count must agree.
#![cfg(feature = "sim")]
use a2m::{ir, sim::Sim, Arena, Guest, Jit, State, Why};
use armv4t_emu::{reg, Cpu, Memory, Mode};

const CODE: u32 = 0x1800_0000;
const RAM: usize = 64 * 1024; // seen at every address, repeated

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 17; self.0 ^= self.0 << 5; self.0.wrapping_mul(0x9e37_79b1) }
    fn below(&mut self, n: u32) -> u32 { (self.next() >> 8) % n }
}
#[derive(Clone)]
struct Mem { ram: Vec<u8>, code: Vec<u8> }
impl Mem {
    fn at(&self, a: u32, n: usize) -> usize { a as usize % RAM & !(n - 1) }
}
impl Memory for Mem {
    fn r8(&mut self, a: u32) -> u8 { self.ram[self.at(a, 1)] }
    fn r16(&mut self, a: u32) -> u16 { let i = self.at(a, 2); u16::from_le_bytes([self.ram[i], self.ram[i + 1]]) }
    fn r32(&mut self, a: u32) -> u32 { let i = self.at(a, 4); u32::from_le_bytes(self.ram[i..i + 4].try_into().unwrap()) }
    fn w8(&mut self, a: u32, v: u8) { let i = self.at(a, 1); self.ram[i] = v; }
    fn w16(&mut self, a: u32, v: u16) { let i = self.at(a, 2); self.ram[i..i + 2].copy_from_slice(&v.to_le_bytes()); }
    fn w32(&mut self, a: u32, v: u32) { let i = self.at(a, 4); self.ram[i..i + 4].copy_from_slice(&v.to_le_bytes()); }
    fn x16(&mut self, a: u32) -> u16 { let i = (a - CODE) as usize; u16::from_le_bytes([self.code[i], self.code[i + 1]]) }
    fn x32(&mut self, a: u32) -> u32 { let i = (a - CODE) as usize; u32::from_le_bytes(self.code[i..i + 4].try_into().unwrap()) }
}
impl Guest for Mem {
    fn code32(&mut self, a: u32) -> Option<u32> { ((a - CODE) as usize + 4 <= self.code.len()).then(|| self.x32(a)) }
    fn code16(&mut self, a: u32) -> Option<u16> { ((a - CODE) as usize + 2 <= self.code.len()).then(|| self.x16(a)) }
    fn stop(&self, a: u32) -> bool { a % 0x3a4 == 0x120 } // now and then
}

fn arm(r: &mut Rng, pc: u32, end: u32) -> u32 {
    loop {
        if r.below(9) == 0 && end > pc + 8 { // forward branch, sometimes with link
            let to = pc + 4 + 4 * r.below(((end - pc) / 4).min(12));
            let cond = r.below(15);
            return cond << 28 | 0x0a00_0000 | r.below(2) << 24 | (to.wrapping_sub(pc + 8) >> 2 & 0xff_ffff);
        }
        let mut i = r.next() & 0x0fff_ffff;
        i |= if r.below(3) == 0 { r.below(15) } else { 14 } << 28;
        if r.below(3) == 0 { i = i & 0xf000_0000 | 0x0080_0090 | r.next() & 0x008f_ff0f | r.below(8) << 21; } // long multiplies
        if r.below(8) == 0 { i = i & !0x0e00_0000 | 0x0800_0000; }
        if r.below(8) == 0 { i = i & !0x0e00_0f90 | 0x90 | 0x20; } // halfword
        match ir::arm(pc, i) {
            Some(d) if !d.ends_block() && !matches!(d.op, ir::Op::Multi { load: false, list, .. } if list & 0x8000 != 0 && false) => return i,
            Some(_) => continue,
            None => {
                let regs = [16, 12, 8, 0].map(|s| i >> s & 15);
                if regs.contains(&15) || regs[0] == regs[1] || regs[1] & 1 != 0 || regs[1] == 14 { continue; }
                let swp = i & 0x0fb0_0ff0 == 0x0100_0090;
                let dsp = i & 0x0f90_0090 == 0x0100_0080 || i & 0x0f90_0ff0 == 0x0100_0050;
                let dual = i & 0x0e50_00d0 == 0x0040_00d0;
                let mrs = i & 0x0fff_0fff == 0x010f_0000;
                if swp || dsp || dual || mrs { return i; }
            }
        }
    }
}
fn thumb(r: &mut Rng, pc: u32, end: u32) -> u16 {
    loop {
        if r.below(9) == 0 && end > pc + 6 {
            let to = pc + 4 + 2 * r.below(((end - pc - 4) / 2).min(20) + 1);
            return if r.below(4) == 0 { 0xe000 | ((to - pc - 4) >> 1) as u16 } else { 0xd000 | (r.below(14) << 8) as u16 | ((to - pc - 4) >> 1) as u16 };
        }
        let i = (r.next() >> 9) as u16;
        if i >> 11 == 0x1e || i >> 11 == 0x1f || i >> 11 == 0x1d { continue; }
        if let Some(d) = ir::thumb(pc, i, 0) { if !d.ends_block() { return i; } }
    }
}

fn program(r: &mut Rng) -> (Vec<u8>, u32) {
    let mut code = Vec::new();
    let is_thumb = r.below(2) == 1;
    let n = 20 + r.below(200);
    let mut now_thumb = is_thumb;
    for part in 0..2 {
        let start = CODE + code.len() as u32;
        let size = if now_thumb { 2 } else { 4 };
        let end = start + n * size;
        for k in 0..n {
            let pc = start + k * size;
            if now_thumb { code.extend(thumb(r, pc, end).to_le_bytes()); } else { code.extend(arm(r, pc, end).to_le_bytes()); }
        }
        if part == 0 { // cross to the other instruction set, both ways round
            let here = CODE + code.len() as u32;
            if now_thumb {
                if here & 2 != 0 { code.extend(0x46c0u16.to_le_bytes()); }
                code.extend(0x4778u16.to_le_bytes()); // bx pc
                code.extend(0x46c0u16.to_le_bytes());
            } else {
                code.extend(0xe28f_0001u32.to_le_bytes()); // add r0, pc, #1
                code.extend(0xe12f_ff10u32.to_le_bytes()); // bx r0
            }
            now_thumb = !now_thumb;
        }
    }
    if now_thumb { code.extend(0xe7feu16.to_le_bytes()); code.extend(0u16.to_le_bytes()); } else { code.extend(0xeaff_fffeu32.to_le_bytes()); }
    code.extend([0; 8]);
    (code, is_thumb as u32)
}

fn cpu_state(c: &Cpu) -> State {
    let g = |r| c.reg_get(Mode::User, r);
    let mut s = State { pc: g(reg::PC) | g(reg::CPSR) >> 5 & 1, flags: g(reg::CPSR) & 0xf000_0000, ..Default::default() };
    for i in 0..15 { s.r[i] = g(i as u8); }
    s
}
fn cpu_set(c: &mut Cpu, s: &State) {
    for i in 0..15 { c.reg_set(Mode::User, i as u8, s.r[i]); }
    c.reg_set(Mode::User, reg::PC, s.pc & !1);
    let keep = c.reg_get(Mode::User, reg::CPSR) & 0x0fff_ffdf;
    c.reg_set(Mode::User, reg::CPSR, keep | s.flags | (s.pc & 1) << 5);
}

fn check(seed: u32) -> (u64, u64) {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9) | 1);
    let (code, t) = program(&mut r);
    let mut one = Mem { ram: (0..RAM).map(|_| r.next() as u8).collect(), code };
    let mut two = one.clone();
    let mut cpu = Cpu::new();
    cpu.reg_set(Mode::User, reg::CPSR, 0x10);
    let mut s = State { pc: CODE | t, flags: r.next() & 0xf000_0000, ..Default::default() };
    for v in s.r.iter_mut() { *v = match r.below(5) { 0 => r.next(), 1 => r.below(70), 2 => r.next() | 0xffff_ff00, _ => r.next() & !3 }; }
    cpu_set(&mut cpu, &s);
    let mut other = cpu;
    let steps = 900u32;
    for _ in 0..steps { assert!(cpu.step(&mut one)); }

    let code = if seed % 2 == 0 { a2m::CODE_BYTES } else { a2m::CODE_BYTES_SMALL };
    let mut space = vec![0u64; Arena::bytes(code) / 8 + 1];
    let ptr = space.as_mut_ptr() as *mut u8;
    let mut sim = Sim::default();
    sim.regions.push((0x4000_0000, ptr, Arena::bytes(code)));
    sim.regions.push((0x6000_0000, two.ram.as_mut_ptr(), RAM));
    let mut jit = Jit::new(Arena { ptr, at: 0x4000_0000, code }, sim);
    let holes = r.next();
    for page in 0..1u32 << 20 {
        if (page.wrapping_mul(0x9e37_79b1) >> 20) & 15 == holes & 15 { continue; } // left to the interpreter
        jit.map(page << 12, 0x6000_0000 + (page % 16 << 12), 4096, page.wrapping_mul(0x5bd1_e995) >> 28 != holes >> 28);
    }
    let mut left = steps;
    let mut s = cpu_state(&other);
    while left > 0 {
        let (n, why) = jit.run(&mut s, left, &mut two);
        left -= n;
        if left == 0 { break; }
        cpu_set(&mut other, &s);
        for _ in 0..if why == Why::Budget { left } else { 1 } { assert!(other.step(&mut two)); left -= 1; }
        s = cpu_state(&other);
    }
    let want = cpu_state(&cpu);
    assert!(s == want, "seed {seed}\n got {s:08x?}\nwant {want:08x?}");
    assert!(one.ram == two.ram, "seed {seed}: memory differs");
    (jit.stats.blocks, jit.stats.interp)
}

#[test]
fn recompiled_code_matches_the_interpreter() {
    let count: u32 = std::env::var("A2M_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let from: u32 = std::env::var("A2M_FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let (mut blocks, mut interp) = (0, 0);
    for seed in from..from + count { let (b, i) = check(seed); blocks += b; interp += i; }
    println!("{count} programs, {blocks} blocks, {interp} handed to the interpreter");
}
