//! Just enough ZIP to open an .ipg: stored and deflated entries.
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

const MAX_ENTRY: usize = 48 << 20; // the Q2 has 128 MB in all

fn bad(why: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why.to_string()) }
fn u16_at(d: &[u8], p: usize) -> io::Result<usize> {
    d.get(p..p + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(|| bad("truncated zip"))
}
fn u32_at(d: &[u8], p: usize) -> io::Result<usize> {
    d.get(p..p + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| bad("truncated zip"))
}

pub struct Entry { pub name: String, method: usize, packed: usize, size: usize, crc: u32, at: u64 }
pub struct Zip { file: File, pub entries: Vec<Entry> }

impl Zip {
    pub fn open(path: &Path) -> io::Result<Zip> {
        let mut file = File::open(path)?;
        let len = file.seek(SeekFrom::End(0))?;
        let tail_at = len.saturating_sub(66_000);
        file.seek(SeekFrom::Start(tail_at))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(|| bad("not a zip file"))?;
        let (size, at) = (u32_at(&tail, end + 12)?, u32_at(&tail, end + 16)?);
        if (at + size) as u64 > len { return Err(bad("truncated zip")); }
        file.seek(SeekFrom::Start(at as u64))?;
        let mut dir = vec![0; size];
        file.read_exact(&mut dir)?;
        let (mut p, mut entries) = (0, Vec::new());
        while dir.get(p..p + 4) == Some(b"PK\x01\x02") {
            let (n, extra, note) = (u16_at(&dir, p + 28)?, u16_at(&dir, p + 30)?, u16_at(&dir, p + 32)?);
            let name = dir.get(p + 46..p + 46 + n).ok_or_else(|| bad("truncated zip"))?;
            entries.push(Entry {
                name: String::from_utf8_lossy(name).into_owned(),
                method: u16_at(&dir, p + 10)?, crc: u32_at(&dir, p + 16)? as u32,
                packed: u32_at(&dir, p + 20)?, size: u32_at(&dir, p + 24)?, at: u32_at(&dir, p + 42)? as u64,
            });
            p += 46 + n + extra + note;
        }
        Ok(Zip { file, entries })
    }

    pub fn read(&mut self, index: usize) -> io::Result<Vec<u8>> {
        let e = &self.entries[index];
        if e.size > MAX_ENTRY || e.packed > MAX_ENTRY { return Err(bad("file in the ipg is too large")); }
        let mut head = [0; 30];
        self.file.seek(SeekFrom::Start(e.at))?;
        self.file.read_exact(&mut head)?;
        if &head[..4] != b"PK\x03\x04" { return Err(bad("damaged zip")); }
        self.file.seek(SeekFrom::Current((u16_at(&head, 26)? + u16_at(&head, 28)?) as i64))?;
        let mut packed = vec![0; e.packed];
        self.file.read_exact(&mut packed)?;
        let data = match e.method {
            0 => packed,
            8 => inflate(&packed, e.size).ok_or_else(|| bad("damaged file in the ipg"))?,
            _ => return Err(bad("unsupported compression")),
        };
        if data.len() != e.size || crc32(&data) != e.crc { return Err(bad("damaged file in the ipg")); }
        Ok(data)
    }

    pub fn find(&self, name: &str) -> Option<usize> { self.entries.iter().position(|e| e.name.rsplit('/').next() == Some(name)) }

    /// Write every file under `to`. Names that would leave it are refused.
    pub fn unpack(&mut self, to: &Path) -> io::Result<()> {
        for i in 0..self.entries.len() {
            let name = self.entries[i].name.clone();
            let rel = PathBuf::from(&name);
            if name.contains('\\') || !rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
                return Err(bad("unsafe file name in the ipg"));
            }
            let path = to.join(rel);
            if name.ends_with('/') { std::fs::create_dir_all(&path)?; continue; }
            if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
            std::fs::write(path, self.read(i)?)?;
        }
        Ok(())
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        *t = (0..8).fold(i as u32, |c, _| if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 });
    }
    !data.iter().fold(!0, |c, &b| table[((c ^ b as u32) & 255) as usize] ^ (c >> 8))
}

struct Bits<'a> { data: &'a [u8], at: usize, hold: u32, n: u32 }
impl Bits<'_> {
    fn take(&mut self, want: u32) -> Option<u32> {
        while self.n < want { self.hold |= (*self.data.get(self.at)? as u32) << self.n; self.at += 1; self.n += 8; }
        let v = self.hold & ((1u32 << want) - 1);
        self.hold >>= want; self.n -= want;
        Some(v)
    }
}
struct Huffman { count: [u16; 16], symbol: Vec<u16> }
impl Huffman {
    fn new(lengths: &[u8]) -> Huffman {
        let mut count = [0u16; 16];
        for &l in lengths { count[l as usize] += 1; }
        count[0] = 0;
        let mut at = [0u16; 16];
        for i in 1..15 { at[i + 1] = at[i] + count[i]; }
        let mut symbol = vec![0; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() { if l > 0 { symbol[at[l as usize] as usize] = s as u16; at[l as usize] += 1; } }
        Huffman { count, symbol }
    }
    fn read(&self, b: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= b.take(1)? as i32;
            let n = self.count[len] as i32;
            if code - n < first { return self.symbol.get((index + code - first) as usize).map(|&s| s as usize); }
            index += n; first = (first + n) << 1; code <<= 1;
        }
        None
    }
}

pub fn inflate(data: &[u8], size: usize) -> Option<Vec<u8>> {
    const LEN: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
    const LEN_X: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
    const DIST: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut b = Bits { data, at: 0, hold: 0, n: 0 };
    let mut out = Vec::with_capacity(size);
    loop {
        let last = b.take(1)?;
        let (lit, dist) = match b.take(2)? {
            0 => {
                b.hold = 0; b.n = 0;
                let n = u16::from_le_bytes([*data.get(b.at)?, *data.get(b.at + 1)?]) as usize;
                out.extend_from_slice(data.get(b.at + 4..b.at + 4 + n)?);
                b.at += 4 + n;
                if out.len() > size { return None; }
                if last == 1 { break; }
                continue;
            }
            1 => {
                let mut l = [8u8; 288];
                l[144..256].fill(9); l[256..280].fill(7);
                (Huffman::new(&l), Huffman::new(&[5; 30]))
            }
            2 => {
                let (nl, nd, nc) = (b.take(5)? as usize + 257, b.take(5)? as usize + 1, b.take(4)? as usize + 4);
                let mut cl = [0u8; 19];
                for &o in &ORDER[..nc] { cl[o] = b.take(3)? as u8; }
                let codes = Huffman::new(&cl);
                let mut l = Vec::with_capacity(nl + nd);
                while l.len() < nl + nd {
                    let (v, n) = match codes.read(&mut b)? {
                        s @ 0..=15 => (s as u8, 1),
                        16 => (*l.last()?, 3 + b.take(2)?),
                        17 => (0, 3 + b.take(3)?),
                        _ => (0, 11 + b.take(7)?),
                    };
                    for _ in 0..n { l.push(v); }
                }
                if l.len() > nl + nd { return None; }
                (Huffman::new(&l[..nl]), Huffman::new(&l[nl..]))
            }
            _ => return None,
        };
        loop {
            let s = lit.read(&mut b)?;
            if s < 256 { out.push(s as u8); }
            else if s == 256 { break; }
            else {
                let i = s - 257;
                let n = *LEN.get(i)? as usize + b.take(LEN_X[i] as u32)? as usize;
                let d = dist.read(&mut b)?;
                let back = *DIST.get(d)? as usize + b.take((d as u32 / 2).saturating_sub(1))? as usize;
                let from = out.len().checked_sub(back)?;
                for k in 0..n { let v = out[from + k]; out.push(v); }
            }
            if out.len() > size { return None; }
        }
        if last == 1 { break; }
    }
    Some(out)
}
