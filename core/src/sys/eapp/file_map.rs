//! A game file's contents, mapped from the card instead of copied: a big game
//! keeps many files open and never closes some, and the Q2 has 128 MB in all.
//! Mapped pages belong to the system, which drops and reads them again as it
//! needs to.
use std::convert::TryFrom;
use std::fs::File;
use std::ops::{Deref, Range};
use std::os::raw::{c_int, c_long, c_void};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::sync::Arc;

extern "C" {
    fn mmap(at: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: c_long) -> *mut c_void;
    fn munmap(at: *mut c_void, len: usize) -> c_int;
}

#[derive(Debug)]
pub struct Map { at: *mut c_void, len: usize }
// Read-only for as long as it exists.
unsafe impl Send for Map {}
unsafe impl Sync for Map {}
impl Map {
    fn open(path: &Path) -> Option<Map> {
        let file = File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok().filter(|&n| n > 0)?;
        const READ: c_int = 1;
        const PRIVATE: c_int = 2;
        let at = unsafe { mmap(std::ptr::null_mut(), len, READ, PRIVATE, file.as_raw_fd(), 0) };
        (at as isize != -1).then_some(Map { at, len })
    }
}
impl Drop for Map { fn drop(&mut self) { unsafe { munmap(self.at, self.len); } } }

#[derive(Clone, Debug)]
pub enum FileBytes { Own(Vec<u8>), Mapped(Arc<Map>, Range<usize>) }
impl FileBytes {
    /// None where the file can't be read.
    pub fn open(path: &Path) -> Option<FileBytes> {
        match Map::open(path) {
            Some(m) => { let all = 0..m.len; Some(FileBytes::Mapped(Arc::new(m), all)) }
            None => std::fs::read(path).ok().map(FileBytes::Own),
        }
    }
    pub fn part(&self, r: Range<usize>) -> FileBytes {
        match self {
            FileBytes::Own(v) => FileBytes::Own(v[r].to_vec()),
            FileBytes::Mapped(m, all) => { assert!(r.start <= r.end && r.end <= all.len()); FileBytes::Mapped(m.clone(), all.start + r.start..all.start + r.end) }
        }
    }
    /// Its own copy, to change.
    pub fn to_mut(&mut self) -> &mut Vec<u8> {
        if let FileBytes::Mapped(..) = self { *self = FileBytes::Own(self.to_vec()); }
        match self { FileBytes::Own(v) => v, FileBytes::Mapped(..) => unreachable!() }
    }
}
impl Deref for FileBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            FileBytes::Own(v) => v,
            FileBytes::Mapped(m, r) => unsafe { std::slice::from_raw_parts((m.at as *const u8).add(r.start), r.len()) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_shares_parts_and_copies_to_change() {
        let p = std::env::temp_dir().join(format!("file-map-{}", std::process::id()));
        let want: Vec<u8> = (0..100_000u32).map(|i| (i * 7) as u8).collect();
        std::fs::write(&p, &want).unwrap();
        let mut f = FileBytes::open(&p).unwrap();
        assert!(matches!(f, FileBytes::Mapped(..)));
        assert_eq!(&f[..], &want[..]);
        let part = f.part(5000..9000);
        assert_eq!((&part[..], &part.part(10..20)[..]), (&want[5000..9000], &want[5010..5020]));
        f.to_mut()[0] = 99;
        assert_eq!((f[0], std::fs::read(&p).unwrap()[0]), (99, 0));
        drop((f, part));
        std::fs::write(&p, b"").unwrap();
        assert_eq!(FileBytes::open(&p).unwrap().len(), 0);
        std::fs::remove_file(&p).unwrap();
        assert!(FileBytes::open(&p).is_none());
    }
}
