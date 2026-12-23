//! A MIPS32r2 interpreter for the instructions the emitter uses, so the
//! translated code can be checked on any computer.
use crate::Machine;

#[derive(Default)]
pub struct Sim { pub regions: Vec<(u32, *mut u8, usize)>, pub ran: u64 }
impl Sim {
    fn host(&self, at: u32, n: usize) -> *mut u8 {
        assert_eq!(at as usize % n, 0, "unaligned access at {at:#x}");
        for &(base, p, len) in &self.regions {
            let off = at.wrapping_sub(base) as usize;
            if off < len && off + n <= len { return unsafe { p.add(off) }; }
        }
        panic!("translated code touched {at:#010x}");
    }
}
impl Machine for Sim {
    fn flush(&mut self, _: u32, _: usize) {}
    fn call(&mut self, enter: u32, ctx: u32, to: u32) {
        const BACK: u32 = 0xffff_fff0;
        let mut stack = [0u32; 64];
        self.regions.push((0x7000_0000, stack.as_mut_ptr() as *mut u8, 256));
        let mut r = [0xdead_0000u32; 32];
        for (i, v) in r.iter_mut().enumerate() { *v += i as u32; }
        r[0] = 0; r[4] = ctx; r[5] = to; r[29] = 0x7000_0080; r[31] = BACK;
        let saved = r;
        let (mut hi, mut lo) = (0u32, 0u32);
        let (mut pc, mut next) = (enter, enter + 4);
        let mut in_slot = false;
        while pc != BACK {
            let i = unsafe { (self.host(pc, 4) as *const u32).read_volatile() };
            self.ran += 1;
            let at = pc;
            pc = next;
            next = next.wrapping_add(4);
            let (op, s, t, d, sh, f) = (i >> 26, (i >> 21 & 31) as usize, (i >> 16 & 31) as usize, (i >> 11 & 31) as usize, i >> 6 & 31, i & 63);
            let se = i as i16 as i32 as u32;
            let ze = i & 0xffff;
            let branch = at.wrapping_add(4).wrapping_add(se << 2);
            let mut jumped = false;
            let mut go = |to: u32| { assert!(!in_slot, "branch in a delay slot at {at:#x}"); next = to; jumped = true; };
            match op {
                0 => match f {
                    0 => r[d] = r[t] << sh,
                    2 => r[d] = if s == 1 { r[t].rotate_right(sh) } else { r[t] >> sh },
                    3 => r[d] = (r[t] as i32 >> sh) as u32,
                    4 => r[d] = r[t] << (r[s] & 31),
                    6 => r[d] = if sh == 1 { r[t].rotate_right(r[s] & 31) } else { r[t] >> (r[s] & 31) },
                    7 => r[d] = (r[t] as i32 >> (r[s] & 31)) as u32,
                    8 => go(r[s]),
                    0x0a => if r[t] == 0 { r[d] = r[s] },
                    0x0b => if r[t] != 0 { r[d] = r[s] },
                    0x10 => r[d] = hi,
                    0x12 => r[d] = lo,
                    0x18 => { let p = r[s] as i32 as i64 * r[t] as i32 as i64; hi = (p >> 32) as u32; lo = p as u32; }
                    0x19 => { let p = r[s] as u64 * r[t] as u64; hi = (p >> 32) as u32; lo = p as u32; }
                    0x21 => r[d] = r[s].wrapping_add(r[t]),
                    0x23 => r[d] = r[s].wrapping_sub(r[t]),
                    0x24 => r[d] = r[s] & r[t],
                    0x25 => r[d] = r[s] | r[t],
                    0x26 => r[d] = r[s] ^ r[t],
                    0x27 => r[d] = !(r[s] | r[t]),
                    0x2b => r[d] = (r[s] < r[t]) as u32,
                    _ => panic!("instruction {i:#010x}"),
                },
                1 => if ((r[s] as i32) < 0) == (t == 0) { go(branch) },
                2 | 3 => { if op == 3 { r[31] = at.wrapping_add(8); } go(at.wrapping_add(4) & 0xf000_0000 | (i & 0x03ff_ffff) << 2); }
                4 => if r[s] == r[t] { go(branch) },
                5 => if r[s] != r[t] { go(branch) },
                9 => r[t] = r[s].wrapping_add(se),
                11 => r[t] = (r[s] < se) as u32,
                12 => r[t] = r[s] & ze,
                13 => r[t] = r[s] | ze,
                14 => r[t] = r[s] ^ ze,
                15 => r[t] = ze << 16,
                0x1c => match f { 2 => r[d] = r[s].wrapping_mul(r[t]), 0x20 => r[d] = r[s].leading_zeros(), _ => panic!("instruction {i:#010x}") },
                0x1f => {
                    let mask = |n: u32| if n == 32 { !0 } else { (1u32 << n) - 1 };
                    match f {
                        0 => r[t] = r[s] >> sh & mask(d as u32 + 1),
                        4 => { let k = mask(d as u32 + 1 - sh) << sh; r[t] = r[t] & !k | r[s] << sh & k; }
                        _ => panic!("instruction {i:#010x}"),
                    }
                }
                0x20..=0x2b => {
                    let a = r[s].wrapping_add(se);
                    unsafe {
                        match op {
                            0x20 => r[t] = *(self.host(a, 1) as *const i8) as u32,
                            0x21 => r[t] = *(self.host(a, 2) as *const i16) as u32,
                            0x23 => r[t] = *(self.host(a, 4) as *const u32),
                            0x24 => r[t] = *self.host(a, 1) as u32,
                            0x25 => r[t] = *(self.host(a, 2) as *const u16) as u32,
                            0x28 => *self.host(a, 1) = r[t] as u8,
                            0x29 => *(self.host(a, 2) as *mut u16) = r[t] as u16,
                            0x2b => *(self.host(a, 4) as *mut u32) = r[t],
                            _ => panic!("instruction {i:#010x}"),
                        }
                    }
                }
                _ => panic!("instruction {i:#010x} at {at:#x}"),
            }
            r[0] = 0;
            in_slot = jumped;
        }
        for k in (16..24).chain(28..31) { assert_eq!(r[k], saved[k], "register {k} not restored"); }
        self.regions.pop();
    }
}
