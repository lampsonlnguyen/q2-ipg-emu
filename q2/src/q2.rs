//! The Q2 Pod card-app contract: framebuffer, input socket, TERM, logs.
use crate::screen::{Canvas, H, W};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::raw::{c_int, c_ulong, c_void};
use std::os::unix::net::UnixDatagram;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn mmap(at: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: std::os::raw::c_long) -> *mut c_void;
    fn dup2(from: c_int, to: c_int) -> c_int;
    fn signal(sig: c_int, handler: usize) -> usize;
}
const GET_VAR: c_ulong = 0x4600;
const GET_FIX: c_ulong = 0x4602;
const PAN: c_ulong = 0x4606;

pub static QUIT: AtomicBool = AtomicBool::new(false);
extern "C" fn on_term(_: c_int) { QUIT.store(true, Ordering::Relaxed); }
/// Q2 Pod sends TERM when Return is held, and KILL three seconds later.
pub fn catch_term() { unsafe { signal(15, on_term as extern "C" fn(c_int) as usize); signal(2, on_term as extern "C" fn(c_int) as usize); } }

/// stderr goes to a new log each run; the run before is kept beside it.
pub fn log_to(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let log = dir.join("q2-ipg-emu.log");
    let _ = std::fs::rename(&log, dir.join("q2-ipg-emu-previous.log"));
    if let Ok(file) = File::create(log) { unsafe { dup2(file.as_raw_fd(), 2); } }
}

/// `Q2_SCREEN_FILE`: write each screen there as a PPM instead (tests).
pub enum Panel { Real(Fb), File(std::path::PathBuf) }
impl Panel {
    pub fn open() -> io::Result<Panel> { match std::env::var_os("Q2_SCREEN_FILE") { Some(f) => Ok(Panel::File(f.into())), None => Fb::open().map(Panel::Real) } }
    pub fn show(&mut self, c: &Canvas) {
        match self {
            Panel::Real(p) => p.show(c),
            Panel::File(f) => {
                let mut out = format!("P6\n{W} {H}\n255\n").into_bytes();
                for p in &c.px { out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]); }
                let tmp = f.with_extension("new");
                let _ = std::fs::write(&tmp, out).and_then(|_| std::fs::rename(&tmp, &f));
            }
        }
    }
}

pub struct Fb { fb: File, var: [u32; 40], mem: *mut u32, stride: usize, first: u32, shown: u32, pan: bool }

impl Fb {
    fn open() -> io::Result<Fb> {
        let fb = OpenOptions::new().read(true).write(true).open("/dev/fb0")?;
        let (mut var, mut fix) = ([0u32; 40], [0u32; 17]);
        let odd = || io::Error::new(io::ErrorKind::Unsupported, "unexpected display");
        unsafe {
            if ioctl(fb.as_raw_fd(), GET_VAR, var.as_mut_ptr()) != 0 || ioctl(fb.as_raw_fd(), GET_FIX, fix.as_mut_ptr()) != 0 { return Err(io::Error::last_os_error()); }
        }
        // the panel is portrait: 320 wide, 375 high, 32 bits
        if var[0] as usize != H || var[1] as usize != W || var[6] != 32 || fix[11] as usize % 4 != 0 || (fix[11] as usize) < H * 4 { return Err(odd()); }
        let (len, stride) = (fix[5] as usize, fix[11] as usize / 4);
        let rows = (len / fix[11] as usize).min(var[3] as usize) as u32;
        let front = var[5];
        if rows < W as u32 || front > rows - W as u32 { return Err(odd()); }
        let mem = unsafe { mmap(std::ptr::null_mut(), len, 3, 1, fb.as_raw_fd(), 0) };
        if mem as isize == -1 { return Err(io::Error::last_os_error()); }
        let pan = rows >= 2 * W as u32 && (front == 0 || front == W as u32);
        Ok(Fb { fb, var, mem: mem as *mut u32, stride, first: front, shown: front, pan })
    }
    pub fn show(&mut self, c: &Canvas) {
        let to = if self.pan { if self.shown == 0 { W as u32 } else { 0 } } else { self.shown };
        let panel = unsafe { std::slice::from_raw_parts_mut(self.mem.add(to as usize * self.stride), (W - 1) * self.stride + H) };
        turn(&c.px, panel, self.stride);
        if self.pan && !self.flip(to) { self.pan = false; }
    }
    fn flip(&mut self, to: u32) -> bool {
        self.var[5] = to;
        let ok = unsafe { ioctl(self.fb.as_raw_fd(), PAN, self.var.as_mut_ptr()) } == 0;
        if ok { self.shown = to; }
        ok
    }
}
impl Drop for Fb { fn drop(&mut self) { let first = self.first; if self.shown != first { self.flip(first); } } }

/// The canvas onto the portrait panel: one panel row per canvas column, from
/// the bottom up. The top byte is alpha, and 0 shows black. Eight canvas rows
/// at a time, so each stays in the cache for all the columns read from it.
pub fn turn(canvas: &[u32], panel: &mut [u32], stride: usize) {
    for band in (0..H).step_by(8) {
        let rows = (H - band).min(8);
        let from: [&[u32]; 8] = std::array::from_fn(|i| &canvas[(H - 1 - band - i.min(rows - 1)) * W..][..W]);
        for x in 0..W {
            let out = &mut panel[x * stride + band..][..rows];
            for (out, row) in out.iter_mut().zip(&from) { *out = row[x] | 0xff00_0000; }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event { Key(u32, bool), Wheel(i32), Down(i32, i32), Move(i32, i32), Up(i32, i32) }

pub fn parse(msg: &str) -> Option<Event> {
    let mut w = msg.split_whitespace();
    let kind = w.next()?;
    if kind == "w" { return Some(Event::Wheel(w.next()?.trim_start_matches('+').parse().ok()?)); }
    let (what, a) = (w.next()?, w.next()?.parse::<i32>().ok()?);
    Some(match (kind, what) {
        ("k", "d") => Event::Key(a as u32, true),
        ("k", "u") => Event::Key(a as u32, false),
        ("t", t) => { let b = w.next()?.parse().ok()?; match t { "d" => Event::Down(a, b), "m" => Event::Move(a, b), "u" => Event::Up(a, b), _ => return None } }
        _ => return None,
    })
}

pub struct Input(UnixDatagram);
const SOCKET: &str = "/tmp/q2-ipg-emu.input.sock";
impl Input {
    pub fn open() -> io::Result<Input> {
        let _ = std::fs::remove_file(SOCKET);
        let s = UnixDatagram::bind(SOCKET)?;
        Ok(Input(s))
    }
    /// Everything waiting, or what comes within `ms`.
    pub fn wait(&self, ms: u64) -> Vec<Event> {
        let (mut events, mut buf) = (Vec::new(), [0u8; 64]);
        let _ = self.0.set_nonblocking(false);
        let _ = self.0.set_read_timeout(Some(std::time::Duration::from_millis(ms.max(1))));
        while let Ok(n) = self.0.recv(&mut buf) {
            events.extend(std::str::from_utf8(&buf[..n]).ok().and_then(parse));
            let _ = self.0.set_nonblocking(true);
            if events.len() >= 64 { break; }
        }
        events
    }
}
impl Drop for Input { fn drop(&mut self) { let _ = std::fs::remove_file(SOCKET); } }

#[test]
fn messages() {
    assert_eq!(parse("w -12"), Some(Event::Wheel(-12)));
    assert_eq!(parse("k d 218"), Some(Event::Key(218, true)));
    assert_eq!(parse("t m 10 20"), Some(Event::Move(10, 20)));
    assert_eq!(parse("t m 10"), None);
}
