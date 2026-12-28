//! The app's own texts in the language Q2 Pod is set to: see q2/c/q2_lang.h.
//! What a language lacks stays English, in the app's own font.
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::path::Path;

type Reader = extern "C" fn(*const c_char, *mut c_void, c_ulong) -> c_long;
type Put = extern "C" fn(*mut c_void, c_int, c_int, c_uint);
extern "C" {
    fn q2l_init(read: Reader, data_dir: *const c_char, lang_dir: *const c_char) -> c_int;
    fn q2l_tr(english: *const c_char) -> *const c_char;
    fn q2l_fit(text: *const c_char, px: c_int, max_w: c_int) -> c_int;
    fn q2l_width(text: *const c_char, size: c_int) -> c_int;
    fn q2l_height(size: c_int) -> c_int;
    fn q2l_draw(text: *const c_char, size: c_int, x: c_int, y: c_int, put: Put, ctx: *mut c_void);
}
extern "C" fn read(path: *const c_char, to: *mut c_void, cap: c_ulong) -> c_long {
    use std::io::Read;
    use std::os::unix::ffi::OsStrExt;
    let path = Path::new(std::ffi::OsStr::from_bytes(unsafe { CStr::from_ptr(path) }.to_bytes()));
    let mut out = Vec::new();
    let Ok(f) = std::fs::File::open(path) else { return -1 };
    if f.take(cap as u64).read_to_end(&mut out).is_err() { return -1; }
    unsafe { std::ptr::copy_nonoverlapping(out.as_ptr(), to as *mut u8, out.len()); }
    out.len() as c_long
}
/// Once, before anything is drawn.
pub fn start(data: &Path, packs: &Path) -> bool {
    let c = |p: &Path| CString::new(p.to_string_lossy().as_bytes()).unwrap_or_default();
    unsafe { q2l_init(read, c(data).as_ptr(), c(packs).as_ptr()) != 0 }
}

/// A translated line at the size that fits.
pub struct Line { text: CString, size: c_int }
impl Line {
    pub fn width(&self) -> i32 { unsafe { q2l_width(self.text.as_ptr(), self.size) } }
    pub fn height(&self) -> i32 { unsafe { q2l_height(self.size) } }
    /// `put(x, y, alpha 1-255)` for each pixel with ink; (x, y) is the top left.
    pub fn draw(&self, x: i32, y: i32, put: &mut dyn FnMut(i32, i32, u32)) {
        extern "C" fn each(ctx: *mut c_void, x: c_int, y: c_int, a: c_uint) { unsafe { (*(ctx as *mut &mut dyn FnMut(i32, i32, u32)))(x, y, a) } }
        let mut put = put;
        unsafe { q2l_draw(self.text.as_ptr(), self.size, x, y, each, &mut put as *mut &mut dyn FnMut(i32, i32, u32) as *mut c_void); }
    }
}
/// The lines of a text's translation (packs come already wrapped); None: use the English.
pub fn lines(english: &str, big: bool, room: i32) -> Option<Vec<Line>> {
    let key = CString::new(english).ok()?;
    let t = unsafe { q2l_tr(key.as_ptr()) };
    if t.is_null() { return None; }
    let px = if big { 18 } else { 14 };
    Some(unsafe { CStr::from_ptr(t) }.to_bytes().split(|&b| b == b'\n').map(|l| {
        let text = CString::new(l).unwrap_or_default();
        let size = unsafe { q2l_fit(text.as_ptr(), px, room) };
        Line { text, size }
    }).collect())
}
