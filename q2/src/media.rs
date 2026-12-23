//! Sound files: WAV (PCM and IMA ADPCM) whole, AAC in MP4 or ADTS as a stream.
use std::os::raw::{c_int, c_uint, c_ulong, c_void};
use std::sync::Arc;

extern "C" {
    fn q2_aac_open(config: *mut u8, len: c_ulong, rate: *mut c_uint, channels: *mut c_uint) -> *mut c_void;
    fn q2_aac_decode(h: *mut c_void, data: *mut u8, len: c_ulong, out: *mut i16, room: c_uint, rate: *mut c_uint, channels: *mut c_uint) -> c_int;
    fn q2_aac_close(h: *mut c_void);
}

/// Interleaved stereo.
pub struct Pcm { pub rate: u32, pub data: Vec<i16> }

fn le16(d: &[u8], p: usize) -> Option<u32> { Some(u16::from_le_bytes([*d.get(p)?, *d.get(p + 1)?]) as u32) }
fn le32(d: &[u8], p: usize) -> Option<u32> { Some(le16(d, p)? | le16(d, p + 2)? << 16) }
fn be32(d: &[u8], p: usize) -> Option<usize> { d.get(p..p + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize) }

pub fn wav(d: &[u8]) -> Option<Pcm> {
    if d.get(..4)? != b"RIFF" || d.get(8..12)? != b"WAVE" { return None; }
    let (mut p, mut fmt) = (12, None);
    while p + 8 <= d.len() {
        let len = le32(d, p + 4)? as usize;
        let body = p + 8;
        match &d[p..p + 4] {
            b"fmt " => fmt = Some((le16(d, body)?, le16(d, body + 2)?, le32(d, body + 4)?, le16(d, body + 12)? as usize, le16(d, body + 14)?)),
            b"data" => {
                let (kind, channels, rate, block, bits) = fmt?;
                let raw = &d[body..(body + len).min(d.len())];
                if !(1..=2).contains(&channels) || rate == 0 { return None; }
                let mono: Vec<i16> = match (kind, bits) {
                    (1, 8) => raw.iter().map(|&b| (b as i16 - 128) << 8).collect(),
                    (1, 16) => raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect(),
                    (0x11, 4) => ima(raw, block, channels as usize)?,
                    _ => return None,
                };
                let data = if channels == 2 { mono } else { mono.iter().flat_map(|&s| [s, s]).collect() };
                return Some(Pcm { rate, data });
            }
            _ => {}
        }
        p = body.checked_add(len)?.checked_add(len & 1)?;
    }
    None
}

fn ima(raw: &[u8], block: usize, ch: usize) -> Option<Vec<i16>> {
    const STEP: [i32; 89] = [7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767];
    const MOVE: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
    if block < 4 * ch { return None; }
    let mut out = Vec::new();
    for b in raw.chunks(block) {
        if b.len() < 4 * ch { break; }
        let mut state: Vec<(i32, i32)> = (0..ch).map(|c| (i16::from_le_bytes([b[c * 4], b[c * 4 + 1]]) as i32, (b[c * 4 + 2] as i32).min(88))).collect();
        out.extend(state.iter().map(|s| s.0 as i16));
        for group in b[4 * ch..].chunks_exact(4 * ch) {
            let at = out.len();
            out.resize(at + 8 * ch, 0);
            for c in 0..ch { for i in 0..8 {
                let n = (group[c * 4 + i / 2] >> (i % 2 * 4) & 15) as i32;
                let (v, k) = &mut state[c];
                let step = STEP[*k as usize];
                let diff = step / 8 + if n & 1 != 0 { step / 4 } else { 0 } + if n & 2 != 0 { step / 2 } else { 0 } + if n & 4 != 0 { step } else { 0 };
                *v = (*v + if n & 8 != 0 { -diff } else { diff }).clamp(-32768, 32767);
                *k = (*k + MOVE[(n & 7) as usize]).clamp(0, 88);
                out[at + i * ch + c] = *v as i16;
            } }
        }
    }
    Some(out)
}

/// An AAC file, decoded a frame at a time.
pub struct Aac { file: Arc<Vec<u8>>, config: Vec<u8>, frames: Vec<(u32, u32)>, next: usize, handle: *mut c_void, pub rate: u32, channels: u32, bad: u32 }
unsafe impl Send for Aac {}

impl Aac {
    pub fn open(file: Arc<Vec<u8>>) -> Option<Aac> {
        let (config, frames) = mp4(&file).or_else(|| adts(&file))?;
        let mut a = Aac { file, config, frames, next: 0, handle: std::ptr::null_mut(), rate: 0, channels: 0, bad: 0 };
        a.restart().then_some(a)
    }
    pub fn restart(&mut self) -> bool {
        self.close();
        self.next = 0;
        self.handle = unsafe { q2_aac_open(self.config.as_mut_ptr(), self.config.len() as c_ulong, &mut self.rate, &mut self.channels) };
        !self.handle.is_null()
    }
    fn close(&mut self) { if !self.handle.is_null() { unsafe { q2_aac_close(self.handle) }; self.handle = std::ptr::null_mut(); } }
    /// Append the next stretch as interleaved stereo; false at the end.
    pub fn more(&mut self, out: &mut Vec<i16>) -> bool {
        let mut pcm = [0i16; 4096 * 2];
        while let Some(&(at, len)) = self.frames.get(self.next) {
            self.next += 1;
            let mut frame = self.file[at as usize..(at + len) as usize].to_vec();
            frame.extend([0; 16]); // the decoder may read a little ahead
            let n = unsafe { q2_aac_decode(self.handle, frame.as_mut_ptr(), len as c_ulong, pcm.as_mut_ptr(), pcm.len() as c_uint, &mut self.rate, &mut self.channels) };
            if n < 0 { self.bad += 1; if self.bad > 50 { return false; } continue; }
            let pcm = &pcm[..n as usize];
            match self.channels { 2 => out.extend_from_slice(pcm), 1 => out.extend(pcm.iter().flat_map(|&s| [s, s])), _ => return false }
            if n > 0 { return true; }
        }
        false
    }
}
impl Drop for Aac { fn drop(&mut self) { self.close(); } }

type Frames = (Vec<u8>, Vec<(u32, u32)>);

fn boxes(d: &[u8], mut at: usize, end: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut v = Vec::new();
    while at + 8 <= end {
        let (Some(mut n), Some(tag)) = (be32(d, at), d.get(at + 4..at + 8)) else { break };
        let mut head = 8;
        if n == 1 { n = be32(d, at + 12).unwrap_or(0); head = 16; } else if n == 0 { n = end - at; }
        if n < head || at + n > end { break; }
        v.push(([tag[0], tag[1], tag[2], tag[3]], at + head, at + n));
        at += n;
    }
    v
}
fn find(d: &[u8], at: usize, end: usize, tag: &[u8; 4]) -> Option<(usize, usize)> { boxes(d, at, end).into_iter().find(|b| &b.0 == tag).map(|b| (b.1, b.2)) }

fn mp4(d: &[u8]) -> Option<Frames> {
    let (m, me) = find(d, 0, d.len(), b"moov")?;
    for (tag, t, te) in boxes(d, m, me) {
        if &tag == b"trak" { if let Some(f) = track(d, t, te) { return Some(f); } }
    }
    None
}
fn track(d: &[u8], t: usize, te: usize) -> Option<Frames> {
    let (a, ae) = find(d, t, te, b"mdia")?;
    let (h, _) = find(d, a, ae, b"hdlr")?;
    if d.get(h + 8..h + 12)? != b"soun" { return None; }
    let (a, ae) = find(d, a, ae, b"minf")?;
    let (s, se) = find(d, a, ae, b"stbl")?;
    let (e, ee) = find(d, s, se, b"stsd")?;
    let (e, ee) = boxes(d, e + 8, ee).into_iter().find(|b| &b.0 == b"mp4a").map(|b| (b.1, b.2))?;
    let version = u16::from_be_bytes([*d.get(e + 8)?, *d.get(e + 9)?]);
    let (e, ee) = find(d, e + 28 + if version == 1 { 16 } else { 0 }, ee, b"esds")?;
    let config = esds(d.get(e + 4..ee)?)?;
    let (z, ze) = find(d, s, se, b"stsz")?;
    let (same, count) = (be32(d, z + 4)?, be32(d, z + 8)?);
    if same == 0 && z + 12 + count.checked_mul(4)? > ze || count > 4_000_000 { return None; }
    let (c, ce) = find(d, s, se, b"stsc")?;
    let runs = be32(d, c + 4)?;
    if c + 8 + runs.checked_mul(12)? > ce { return None; }
    let (o, oe) = find(d, s, se, b"stco")?;
    let chunks = be32(d, o + 4)?;
    if o + 8 + chunks.checked_mul(4)? > oe { return None; }
    let (mut frames, mut run) = (Vec::with_capacity(count), 0);
    for chunk in 0..chunks {
        while run + 1 < runs && be32(d, c + 8 + (run + 1) * 12)? <= chunk + 1 { run += 1; }
        let mut at = be32(d, o + 8 + chunk * 4)?;
        for _ in 0..be32(d, c + 12 + run * 12)? {
            if frames.len() == count { break; }
            let n = if same != 0 { same } else { be32(d, z + 12 + frames.len() * 4)? };
            if at + n > d.len() { return Some((config, frames)); }
            frames.push((at as u32, n as u32));
            at += n;
        }
    }
    Some((config, frames))
}
/// The decoder's setup out of an MPEG-4 elementary stream descriptor.
fn esds(d: &[u8]) -> Option<Vec<u8>> {
    let mut p = 0;
    loop {
        let tag = *d.get(p)?;
        p += 1;
        let mut n = 0usize;
        for _ in 0..4 { let b = *d.get(p)?; p += 1; n = n << 7 | (b & 127) as usize; if b & 128 == 0 { break; } }
        match tag { 3 => p += 3, 4 => p += 13, 5 => return d.get(p..p + n).map(|c| c.to_vec()), _ => p += n }
    }
}
fn adts(d: &[u8]) -> Option<Frames> {
    let (mut p, mut frames, mut config) = (0, Vec::new(), None);
    while let Some(h) = d.get(p..p + 7) {
        if h[0] != 0xff || h[1] & 0xf6 != 0xf0 { break; }
        let len = (h[3] as usize & 3) << 11 | (h[4] as usize) << 3 | h[5] as usize >> 5;
        let head = if h[1] & 1 == 1 { 7 } else { 9 };
        if len <= head || p + len > d.len() { break; }
        config.get_or_insert_with(|| { let (o, f, c) = ((h[2] >> 6) + 1, h[2] >> 2 & 15, (h[2] & 1) << 2 | h[3] >> 6); vec![o << 3 | f >> 1, f << 7 | c << 3] });
        frames.push(((p + head) as u32, (len - head) as u32));
        p += len;
    }
    Some((config?, frames))
}
