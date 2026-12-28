//! Runs the game's ARM code through the recompiler (`crates/a2m`) on MIPS.
//!
//! The interpreter stays the reference: it does what the recompiler leaves
//! out, and every address that `run_step_hooks` or an import cares about is a
//! stop. On other computers the translated code can run in the MIPS simulator
//! (`LITEWHEEL_JIT=sim`, feature `sim`) for tests.
use super::*;
#[allow(unused_imports)] // each machine below uses its own few
use a2m::{Arena, Jit, Machine, State, Why};

#[cfg(target_arch = "mips")]
mod machine {
    use super::*;
    use std::os::raw::{c_int, c_long, c_void};
    extern "C" {
        fn mmap(at: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: c_long) -> *mut c_void;
        fn munmap(at: *mut c_void, len: usize) -> c_int;
        fn _flush_cache(at: *mut c_void, bytes: c_int, which: c_int) -> c_int;
    }
    pub struct Cpu32;
    impl Machine for Cpu32 {
        fn call(&mut self, enter: u32, ctx: u32, to: u32) {
            let f: extern "C" fn(u32, u32) = unsafe { std::mem::transmute(enter as usize) };
            f(ctx, to)
        }
        fn flush(&mut self, at: u32, bytes: usize) { unsafe { _flush_cache(at as *mut c_void, bytes as c_int, 3); } }
    }
    pub fn make() -> Option<(Arena, Cpu32)> {
        [a2m::CODE_BYTES, a2m::CODE_BYTES_SMALL].iter().find_map(|&code| reserve(code)).map(|a| (a, Cpu32)).or_else(|| {
            eprintln!("no room for the recompiler: {}\n{}", std::io::Error::last_os_error(), std::fs::read_to_string("/proc/self/maps").unwrap_or_default());
            None
        })
    }
    fn reserve(code: usize) -> Option<Arena> {
        const RWX: c_int = 7;
        /// NORESERVE: most of it is never touched.
        const PRIVATE_ANON: c_int = 0x0802 | 0x0400;
        let bytes = Arena::bytes(code);
        let map = |len| { let p = unsafe { mmap(std::ptr::null_mut(), len, RWX, PRIVATE_ANON, -1, 0) }; (p as isize != -1).then_some(p as usize) };
        let unmap = |at: usize, len: usize| if len != 0 { unsafe { munmap(at as *mut c_void, len); } };
        let span = |at: usize| at >> 28 == (at + code) >> 28; // what a MIPS jump can reach
        let mut at = map(bytes)?;
        if !span(at) { // take more, keep the part that is past the edge
            unmap(at, bytes);
            at = map(bytes + code)?;
            let to = if span(at) { at } else { (at + code) & !((1 << 28) - 1) };
            unmap(at, to - at);
            unmap(to + bytes, at + code - to);
            at = to;
        }
        Some(Arena { ptr: at as *mut u8, at: at as u32, code })
    }
    pub fn release(a: &Arena) { unsafe { munmap(a.ptr as *mut c_void, Arena::bytes(a.code)); } }
    pub fn host(p: *const u8, _: usize, _: &mut Cpu32) -> u32 { p as usize as u32 }
    pub type Kind = Cpu32;
}

#[cfg(all(not(target_arch = "mips"), feature = "sim"))]
mod machine {
    use super::*;
    pub type Kind = a2m::sim::Sim;
    pub fn make() -> Option<(Arena, Kind)> {
        if fliwheel_var("JIT").as_deref() != Ok("sim") { return None; }
        const BYTES: usize = Arena::bytes(a2m::CODE_BYTES);
        let ptr = Box::leak(vec![0u64; BYTES / 8 + 1].into_boxed_slice()).as_mut_ptr() as *mut u8;
        let mut sim = a2m::sim::Sim::default();
        sim.regions.push((0x4000_0000, ptr, BYTES));
        Some((Arena { ptr, at: 0x4000_0000, code: a2m::CODE_BYTES }, sim))
    }
    pub fn release(_: &Arena) {}
    pub fn host(p: *const u8, len: usize, sim: &mut Kind) -> u32 {
        let at = sim.regions.last().map_or(0x5000_0000, |r| (r.0 + r.2 as u32 + 0x1f_ffff) & !0xf_ffff);
        sim.regions.push((at, p as *mut u8, len));
        at
    }
}

#[cfg(all(not(target_arch = "mips"), not(feature = "sim")))]
mod machine {
    use super::*;
    pub enum Kind {}
    impl Machine for Kind {
        fn call(&mut self, _: u32, _: u32, _: u32) { match *self {} }
        fn flush(&mut self, _: u32, _: usize) { match *self {} }
    }
    pub fn make() -> Option<(Arena, Kind)> { None }
    pub fn release(_: &Arena) {}
    pub fn host(_: *const u8, _: usize, kind: &mut Kind) -> u32 { match *kind {} }
}

const PAGE: u32 = 4096;
const DMA_PAGES: usize = (DMA_FB_SIZE + PAGE as usize - 1) / PAGE as usize;
/// Room for the display buffer's last, half-used page.
pub(super) const DMA_RAM: usize = DMA_PAGES * PAGE as usize;
const MARKS_FROM: u32 = 0x1_0000;

/// What the bus tells the recompiler: writes to pages that hold translated
/// code, and first touches of the display buffer.
#[derive(Default)]
#[derive(Debug)]
pub(super) struct Notes {
    marks: Vec<bool>,
    writes: Vec<(u32, u32)>,
    pub dma: Option<u32>,
}
impl Notes {
    #[inline(always)]
    pub fn write(&mut self, at: u32, bytes: u32) {
        if let Some(true) = self.marks.get((at >> 12).wrapping_sub(MARKS_FROM) as usize) { if self.writes.len() < 4096 { self.writes.push((at, bytes)); } }
    }
    /// A longer run, page by page.
    pub fn write_all(&mut self, mut at: u32, bytes: u32) {
        let end = at.saturating_add(bytes);
        while at < end { let n = (PAGE - at % PAGE).min(end - at); self.write(at, n); at += n; }
    }
}

pub(super) struct Recompiler {
    jit: Jit<machine::Kind>,
    dma_host: u32,
    dma_open: bool,
    marked: u64,
}
// The arena and the guest's memory belong to the Eapp that owns this.
unsafe impl Send for Recompiler {}

impl Drop for Recompiler { fn drop(&mut self) { machine::release(self.jit.arena()); } }

struct Code<'a> { bus: &'a EappBus, title: Title }
#[derive(Clone, Copy)]
struct Title { tetris: bool, tetris_patch: bool, vortex: bool, loops: [bool; 6] }

impl a2m::Guest for Code<'_> {
    fn code32(&mut self, at: u32) -> Option<u32> { self.bus.code_at(at) }
    fn code16(&mut self, at: u32) -> Option<u16> { self.bus.code_at(at & !3).map(|w| (w >> (at & 2) * 8) as u16) }
    fn stop(&self, at: u32) -> bool {
        let t = &self.title;
        (t.tetris && (matches!(at, TEXT_PUSH_CHAR_PC | 0x1800_5498 | 0x1800_3eb8) || (t.tetris_patch && (0x1801_3d4c..=0x1801_4020).contains(&at))))
            || (t.vortex && at == 0x1801_0f4c)
            || hle_blit::Loop::at(at).is_some_and(|l| t.loops[l.index()])
    }
}

impl EappBus {
    /// Guest code, without the side effects of a bus read.
    fn code_at(&self, at: u32) -> Option<u32> {
        let (ram, base, len) = match at {
            _ if at.wrapping_sub(FILE_VMA_BASE) < self.image_len => (&self.image, FILE_VMA_BASE, self.image_len as usize),
            _ if at.wrapping_sub(WORK_RAM_BASE) < WORK_RAM_SIZE as u32 => (&self.work_ram, WORK_RAM_BASE, WORK_RAM_SIZE),
            _ if at.wrapping_sub(GAME_HEAP_BASE) < GAME_HEAP_SIZE as u32 => (&self.game_heap, GAME_HEAP_BASE, GAME_HEAP_SIZE),
            _ => return None,
        };
        let off = (at - base) as usize;
        if off + 4 > len { return None; }
        ram.read_u32_fast(off)
    }
}

impl Recompiler {
    pub fn new(bus: &EappBus) -> Option<Recompiler> {
        if matches!(fliwheel_var("JIT").as_deref(), Ok("0") | Ok("off")) || bus.uncached_sdram_alias { return None; }
        let (arena, mut kind) = machine::make()?;
        let image = machine::host(bus.image.as_ptr(), bus.image_len as usize, &mut kind);
        let work = machine::host(bus.work_ram.as_ptr(), WORK_RAM_SIZE, &mut kind);
        let heap = machine::host(bus.game_heap.as_ptr(), GAME_HEAP_SIZE, &mut kind);
        let dma_host = machine::host(bus.dma_framebuf.as_ptr(), DMA_RAM, &mut kind);
        let mut jit = Jit::new(arena, kind);
        // The image's range wins over the heap's where they meet, as on the bus.
        jit.map(GAME_HEAP_BASE, heap, GAME_HEAP_SIZE as u32, true);
        jit.map(WORK_RAM_BASE, work, WORK_RAM_SIZE as u32, true);
        jit.map(FILE_VMA_BASE, image, bus.image_len & !(PAGE - 1), true);
        if bus.image_len % PAGE != 0 { jit.unmap(FILE_VMA_BASE + (bus.image_len & !(PAGE - 1))); }
        Some(Recompiler { jit, dma_host, dma_open: false, marked: 0 })
    }
    pub fn code_room(&self) -> usize { self.jit.arena().code }
    pub fn stats(&self) -> a2m::Stats { self.jit.stats }

    /// Take in what the interpreter and the imports wrote.
    fn catch_up(&mut self, bus: &mut EappBus) {
        if !bus.notes.writes.is_empty() {
            let full = bus.notes.writes.len() >= 4096;
            let hit = full || bus.notes.writes.iter().any(|&(at, n)| self.jit.is_code(at, n));
            bus.notes.writes.clear();
            if hit { self.jit.forget(); self.marked = u64::MAX; }
        }
        if let Some(at) = bus.notes.dma.take() {
            // Let the rest of this page's pixels go straight in, and count the page as drawn.
            let page = (at - DMA_FB_BASE) & !(PAGE - 1);
            self.jit.map(DMA_FB_BASE + page, self.dma_host + page, PAGE, true);
            self.dma_open = true;
            bus.hw_fb_write_max = bus.hw_fb_write_max.max((page + PAGE).min(DMA_FB_SIZE as u32));
        } else if self.dma_open && !bus.hw_dma_dirty {
            // Shown since: the next write has to be noticed again.
            for p in 0..DMA_PAGES as u32 { self.jit.protect(DMA_FB_BASE + p * PAGE); }
            self.dma_open = false;
        }
    }
    fn mark(&mut self, bus: &mut EappBus) {
        if self.marked == self.jit.stats.blocks { return; }
        self.marked = self.jit.stats.blocks;
        bus.notes.marks.clear();
        bus.notes.marks.resize(0x1_0000, false);
        for page in self.jit.code_pages() { if let Some(m) = bus.notes.marks.get_mut((page - MARKS_FROM) as usize) { *m = true; } }
    }
}

impl Eapp {
    /// Whether the recompiler may run now: no diagnostic wants every instruction.
    pub(super) fn may_recompile(&self) -> bool {
        self.recompiler.is_some()
            && !self.step_hooks_env && !self.pc_hooks.0 && !self.pc_hooks.1
            && self.guest_pc_trace_pcs.is_empty() && self.bus.watch.is_none() && !self.hle_check
    }

    /// `run_plain` with recompiled code. Returns the instructions run; 0
    /// leaves the next one to `step`.
    pub(super) fn run_recompiled(&mut self, limit: u64) -> FatalMemResult<u64> {
        let Some(mut rec) = self.recompiler.take() else { return Ok(0) };
        let result = self.run_recompiled_in(&mut rec, limit.min(1 << 24) as u32);
        self.recompiler = Some(rec);
        result
    }
    fn run_recompiled_in(&mut self, rec: &mut Recompiler, limit: u32) -> FatalMemResult<u64> {
        let title = Title { tetris: self.is_tetris, tetris_patch: self.is_tetris && !self.retail_async_enabled(), vortex: self.is_vortex, loops: self.hle_ok };
        let mode = self.cpu.mode();
        let load = |cpu: &Cpu| {
            let mut s = State { pc: cpu.pc() | cpu.thumb_mode() as u32, flags: cpu.reg_get(mode, reg::CPSR) & 0xf000_0000, ..Default::default() };
            for (i, r) in s.r.iter_mut().enumerate() { *r = cpu.reg_get(mode, i as u8); }
            s
        };
        let store = |cpu: &mut Cpu, s: &State| {
            for (i, &r) in s.r.iter().enumerate() { cpu.reg_set(mode, i as u8, r); }
            cpu.reg_set(mode, reg::PC, s.pc & !1);
            let rest = cpu.reg_get(mode, reg::CPSR) & 0x0fff_ffdf;
            cpu.reg_set(mode, reg::CPSR, rest | s.flags | (s.pc & 1) << 5);
        };
        let mut left = limit;
        while left > 0 {
            rec.catch_up(&mut self.bus);
            let mut s = load(&self.cpu);
            self.record_pc(s.pc & !1);
            let (n, why) = rec.jit.run(&mut s, left, &mut Code { bus: &self.bus, title });
            rec.mark(&mut self.bus);
            store(&mut self.cpu, &s);
            left -= n;
            if left == 0 { break; }
            let pc = s.pc & !1;
            // Imports, returns to the host and hooked addresses are `step`'s.
            if self.bus.code_at(pc & !3).is_none() { break; }
            if let Some(lp) = hle_blit::Loop::at(pc) {
                if self.hle_ok[lp.index()] {
                    if let Some((steps, _)) = self.hle_loop(lp, false) { left = left.saturating_sub(steps as u32); continue; }
                }
            } else if a2m::Guest::stop(&Code { bus: &self.bus, title }, pc) { break; }
            for _ in 0..if why == Why::Budget { left } else { 1 } {
                let pc = self.cpu.pc();
                if self.bus.code_at(pc & !3).is_none() || a2m::Guest::stop(&Code { bus: &self.bus, title }, pc) && hle_blit::Loop::at(pc).is_none() { break; }
                left -= 1;
                let mut mem = MemoryAdapter::new(&mut self.bus);
                self.cpu.step(&mut mem);
                if mem.exception.is_some() || self.cpu.semihost || self.cpu.mode() != mode {
                    let fault = mem.exception.take();
                    let n = (limit - left) as u64;
                    self.step_counter += n;
                    self.finish_step(pc, fault)?;
                    return Ok(n);
                }
            }
            if why == Why::Budget { break; }
        }
        let n = (limit - left) as u64;
        self.step_counter += n;
        Ok(n)
    }
    pub fn recompiler_stats(&self) -> Option<a2m::Stats> { self.recompiler.as_ref().map(|r| r.stats()) }
    /// Run recompiled, or leave everything to the interpreter; at any time.
    pub fn set_recompile(&mut self, on: bool) {
        if on != self.recompiler.is_some() { self.recompiler = if on { Recompiler::new(&self.bus) } else { None }; }
    }
    /// Where the recompiled code is, for a crash report.
    pub fn recompiled_code(&self) -> std::ops::Range<usize> {
        self.recompiler.as_ref().map_or(0..0, |r| { let a = r.jit.arena(); a.ptr as usize..a.ptr as usize + a.code })
    }
    /// Bytes set aside for recompiled code; None: this runs interpreted.
    pub fn recompiler_room(&self) -> Option<usize> { self.recompiler.as_ref().map(|r| r.code_room()) }
}
