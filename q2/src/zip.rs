//! Just enough ZIP to open an .ipg: stored and deflated entries.
use litewheel_core::sys::eapp::file_map::FileBytes;
use std::io;
use std::path::{Component, Path, PathBuf};

const MAX_IN_MEMORY: usize = 32 << 20; // the Q2 has 128 MB in all

fn bad(why: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why.to_string()) }
fn u16_at(d: &[u8], p: usize) -> io::Result<usize> {
    d.get(p..p + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(|| bad("truncated zip"))
}
fn u32_at(d: &[u8], p: usize) -> io::Result<usize> {
    d.get(p..p + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| bad("truncated zip"))
}

pub struct Entry { pub name: String, method: usize, packed: usize, size: usize, crc: u32, at: usize }
/// The archive is mapped, not read, so it can be larger than memory.
pub struct Zip { data: FileBytes, pub entries: Vec<Entry> }

impl Zip {
    pub fn open(path: &Path) -> io::Result<Zip> {
        let data = FileBytes::open(path).ok_or_else(|| bad("can't be read"))?;
        let tail_at = data.len().saturating_sub(66_000);
        let tail = &data[tail_at..];
        let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(|| bad("not a zip file"))?;
        let (size, at) = (u32_at(tail, end + 12)?, u32_at(tail, end + 16)?);
        let dir = at.checked_add(size).and_then(|end| data.get(at..end)).ok_or_else(|| bad("truncated zip"))?;
        let (mut p, mut entries) = (0, Vec::new());
        while dir.get(p..p + 4) == Some(b"PK\x01\x02") {
            let (n, extra, note) = (u16_at(dir, p + 28)?, u16_at(dir, p + 30)?, u16_at(dir, p + 32)?);
            let name = dir.get(p + 46..p + 46 + n).ok_or_else(|| bad("truncated zip"))?;
            entries.push(Entry {
                name: String::from_utf8_lossy(name).into_owned(),
                method: u16_at(dir, p + 10)?, crc: u32_at(dir, p + 16)? as u32,
                packed: u32_at(dir, p + 20)?, size: u32_at(dir, p + 24)?, at: u32_at(dir, p + 42)?,
            });
            p += 46 + n + extra + note;
        }
        Ok(Zip { data, entries })
    }

    pub fn read(&self, index: usize) -> io::Result<Vec<u8>> {
        let size = self.entries[index].size;
        if size > MAX_IN_MEMORY { return Err(bad("file in the ipg is too large")); }
        let mut out = Vec::with_capacity(size);
        self.copy(index, &mut |part| { out.extend_from_slice(part); Ok(()) })?;
        Ok(out)
    }

    /// The first bytes of an entry, without reading (or checking) the rest.
    pub fn starts(&self, index: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        match self.copy(index, &mut |part| { out.extend_from_slice(&part[..part.len().min(16)]); if out.is_empty() { Ok(()) } else { Err(io::ErrorKind::Interrupted.into()) } }) {
            Err(e) if out.is_empty() => Err(e),
            _ => Ok(out),
        }
    }

    /// An entry a piece at a time: the size and checksum are known to be right
    /// only once it returns.
    fn copy(&self, index: usize, to: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let e = &self.entries[index];
        let head = self.data.get(e.at..).and_then(|d| d.get(..30)).ok_or_else(|| bad("truncated zip"))?;
        if &head[..4] != b"PK\x03\x04" { return Err(bad("damaged zip")); }
        let from = e.at + 30 + u16_at(head, 26)? + u16_at(head, 28)?;
        let packed = from.checked_add(e.packed).and_then(|end| self.data.get(from..end)).ok_or_else(|| bad("truncated zip"))?;
        let (mut size, mut crc) = (0, Crc::new());
        let mut write = |part: &[u8]| {
            size += part.len();
            if size > e.size { return Err(bad("damaged file in the ipg")); }
            crc.add(part);
            to(part)
        };
        match e.method {
            0 => for part in packed.chunks(1 << 18) { write(part)?; },
            8 => inflate(packed, &mut write)?,
            _ => return Err(bad("unsupported compression")),
        }
        if size != e.size || crc.done() != e.crc { return Err(bad("damaged file in the ipg")); }
        Ok(())
    }

    pub fn find(&self, name: &str) -> Option<usize> { self.entries.iter().position(|e| e.name.rsplit('/').next() == Some(name)) }

    /// What it all comes to, unpacked.
    pub fn size(&self) -> u64 { self.entries.iter().map(|e| e.size as u64).sum() }

    /// Write every file under `to`. Names that would leave it are refused.
    /// `go_on` hears how many bytes are done, and ends it with false.
    pub fn unpack(&self, to: &Path, go_on: &mut dyn FnMut(u64) -> bool) -> io::Result<()> {
        let mut done = 0;
        for i in 0..self.entries.len() {
            let name = self.entries[i].name.clone();
            let rel = PathBuf::from(&name);
            if name.contains('\\') || !rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
                return Err(bad("unsafe file name in the ipg"));
            }
            let path = to.join(rel);
            if name.ends_with('/') { std::fs::create_dir_all(&path)?; continue; }
            if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
            let mut file = std::fs::File::create(path)?;
            self.copy(i, &mut |part| {
                io::Write::write_all(&mut file, part)?;
                done += part.len() as u64;
                if go_on(done) { Ok(()) } else { Err(io::ErrorKind::ConnectionAborted.into()) }
            })?;
        }
        Ok(())
    }
}

struct Crc { table: [u32; 256], now: u32 }
impl Crc {
    fn new() -> Crc {
        Crc { table: std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 })), now: !0 }
    }
    fn add(&mut self, data: &[u8]) { self.now = data.iter().fold(self.now, |c, &b| self.table[((c ^ b as u32) & 255) as usize] ^ (c >> 8)); }
    fn done(&self) -> u32 { !self.now }
}

/// Bits from the low end up. Past the end they are zero, and `missing` tells.
struct Bits<'a> { data: &'a [u8], at: usize, hold: u32, n: u32, padding: u32 }
impl Bits<'_> {
    /// At least 25 bits to look at.
    #[inline(always)]
    fn fill(&mut self) {
        while self.n <= 24 {
            match self.data.get(self.at) { Some(&b) => { self.hold |= (b as u32) << self.n; self.at += 1; } None => self.padding += 8 }
            self.n += 8;
        }
    }
    #[inline(always)]
    fn skip(&mut self, n: u32) { self.hold >>= n; self.n -= n; }
    /// Up to 16 bits.
    #[inline(always)]
    fn take(&mut self, want: u32) -> u32 { self.fill(); let v = self.hold & ((1 << want) - 1); self.skip(want); v }
    /// More was taken than there was.
    fn missing(&self) -> bool { self.padding > self.n }
}

const FAST: u32 = 10;
/// Canonical Huffman codes: those of up to `FAST` bits by one look in a table
/// (symbol << 4 | length), longer ones bit by bit.
struct Huffman { fast: Vec<u16>, count: [u16; 16], symbol: Vec<u16> }
impl Huffman {
    fn new(lengths: &[u8]) -> Option<Huffman> {
        let mut count = [0u16; 16];
        for &l in lengths { count[l as usize] += 1; }
        count[0] = 0;
        let (mut at, mut code, mut next) = ([0u16; 16], 0u32, [0u32; 16]);
        for i in 1..16 {
            at[i] = at[i - 1] + count[i - 1];
            code = (code + count[i - 1] as u32) << 1;
            next[i] = code;
            if code + count[i] as u32 > 1 << i { return None; } // more codes than fit
        }
        let mut symbol = vec![0; lengths.len()];
        let mut fast = vec![0u16; 1 << FAST];
        for (s, &l) in lengths.iter().enumerate().filter(|(_, &l)| l != 0) {
            symbol[at[l as usize] as usize] = s as u16;
            at[l as usize] += 1;
            let c = next[l as usize];
            next[l as usize] += 1;
            if (l as u32) <= FAST {
                let first = c.reverse_bits() >> (32 - l as u32);
                for i in (first..1 << FAST).step_by(1 << l) { fast[i as usize] = (s as u16) << 4 | l as u16; }
            }
        }
        Some(Huffman { fast, count, symbol })
    }
    #[inline(always)]
    fn read(&self, b: &mut Bits) -> Option<usize> {
        b.fill();
        let f = self.fast[(b.hold & ((1 << FAST) - 1)) as usize];
        if f != 0 { b.skip(f as u32 & 15); return Some(f as usize >> 4); }
        self.long(b)
    }
    #[cold]
    fn long(&self, b: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= (b.hold & 1) as i32;
            b.skip(1);
            let n = self.count[len] as i32;
            if code - n < first { return self.symbol.get((index + code - first) as usize).map(|&s| s as usize); }
            index += n; first = (first + n) << 1; code <<= 1;
        }
        None
    }
}

const WINDOW: usize = 32 << 10;
/// Decompress `data`, handing the result on in pieces of up to 256 KB.
pub fn inflate(data: &[u8], to: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    const PIECE: usize = 224 << 10;
    let mut b = Bits { data, at: 0, hold: 0, n: 0, padding: 0 };
    let mut out = Vec::with_capacity(PIECE + WINDOW + 65_536);
    let mut sent = 0; // of `out`; what is before it is kept for looking back
    loop {
        let more = block(&mut b, &mut out, PIECE + WINDOW, &mut |out| {
            to(&out[sent..])?;
            out.drain(..out.len() - WINDOW.min(out.len()));
            sent = out.len();
            Ok(())
        })?;
        if !more { return to(&out[sent..]); }
    }
}

/// One block; false after the last. `spill` empties `out` when it is `full`.
fn block(b: &mut Bits, out: &mut Vec<u8>, full: usize, spill: &mut dyn FnMut(&mut Vec<u8>) -> io::Result<()>) -> io::Result<bool> {
    const LEN: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
    const LEN_X: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
    const DIST: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let wrong = || bad("damaged file in the ipg");
    let last = b.take(1) == 1;
    let (lit, dist) = match b.take(2) {
        0 => {
            // whole bytes already looked at go back
            b.skip(b.n % 8);
            b.at -= (b.n.saturating_sub(b.padding) / 8) as usize;
            if b.padding > 0 { return Err(wrong()); }
            (b.hold, b.n) = (0, 0);
            let head = b.data.get(b.at..b.at + 4).ok_or_else(wrong)?;
            let n = u16::from_le_bytes([head[0], head[1]]) as usize;
            if n != !u16::from_le_bytes([head[2], head[3]]) as usize { return Err(wrong()); }
            out.extend_from_slice(b.data.get(b.at + 4..b.at + 4 + n).ok_or_else(wrong)?);
            b.at += 4 + n;
            if out.len() >= full { spill(out)?; }
            return Ok(!last);
        }
        1 => {
            let mut l = [8u8; 288];
            l[144..256].fill(9); l[256..280].fill(7);
            (Huffman::new(&l), Huffman::new(&[5; 30]))
        }
        2 => {
            let (nl, nd, nc) = (b.take(5) as usize + 257, b.take(5) as usize + 1, b.take(4) as usize + 4);
            let mut cl = [0u8; 19];
            for &o in &ORDER[..nc] { cl[o] = b.take(3) as u8; }
            let codes = Huffman::new(&cl).ok_or_else(wrong)?;
            let mut l = Vec::with_capacity(nl + nd);
            while l.len() < nl + nd {
                let (v, n) = match codes.read(b).ok_or_else(wrong)? {
                    s @ 0..=15 => (s as u8, 1),
                    16 => (*l.last().ok_or_else(wrong)?, 3 + b.take(2)),
                    17 => (0, 3 + b.take(3)),
                    _ => (0, 11 + b.take(7)),
                };
                for _ in 0..n { l.push(v); }
            }
            if l.len() > nl + nd { return Err(wrong()); }
            (Huffman::new(&l[..nl]), Huffman::new(&l[nl..]))
        }
        _ => return Err(wrong()),
    };
    let (lit, dist) = (lit.ok_or_else(wrong)?, dist.ok_or_else(wrong)?);
    loop {
        let s = lit.read(b).ok_or_else(wrong)?;
        if s < 256 { out.push(s as u8); }
        else if s == 256 { break; }
        else {
            let i = s - 257;
            let n = *LEN.get(i).ok_or_else(wrong)? as usize + b.take(LEN_X[i] as u32) as usize;
            let d = dist.read(b).ok_or_else(wrong)?;
            let back = *DIST.get(d).ok_or_else(wrong)? as usize + b.take((d as u32 / 2).saturating_sub(1)) as usize;
            let from = out.len().checked_sub(back).ok_or_else(wrong)?;
            if back >= n { out.extend_from_within(from..from + n); } else { for k in 0..n { let v = out[from + k]; out.push(v); } }
        }
        if out.len() >= full { if b.missing() { return Err(wrong()); } spill(out)?; }
    }
    if b.missing() { return Err(wrong()); }
    Ok(!last)
}
