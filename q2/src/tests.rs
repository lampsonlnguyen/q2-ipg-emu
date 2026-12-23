use crate::{library, screen::*, zip};
use std::io::Write;

fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let crc = !data.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ b as u32, |c, _| if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 }));
        let mut common = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        for v in [crc, data.len() as u32, data.len() as u32] { common.extend(v.to_le_bytes()); }
        common.extend((name.len() as u16).to_le_bytes()); common.extend([0, 0]);
        dir.extend(b"PK\x01\x02\x14\0"); dir.extend(&common); dir.extend([0; 10]);
        dir.extend((out.len() as u32).to_le_bytes()); dir.extend(name.as_bytes());
        out.extend(b"PK\x03\x04"); out.extend(&common); out.extend(name.as_bytes()); out.extend(*data);
    }
    let at = out.len() as u32;
    out.extend(&dir); out.extend(b"PK\x05\x06\0\0\0\0"); out.extend((files.len() as u16).to_le_bytes().repeat(2));
    out.extend((dir.len() as u32).to_le_bytes()); out.extend(at.to_le_bytes()); out.extend([0, 0]);
    out
}
fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("q2ipg-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d
}
fn ipg(dir: &std::path::Path, files: &[(&str, &[u8])]) -> std::path::PathBuf {
    let p = dir.join("Game.ipg"); std::fs::File::create(&p).unwrap().write_all(&stored_zip(files)).unwrap(); p
}

#[test]
fn encrypted_copy_is_refused_and_not_unpacked() {
    let d = temp("locked");
    let p = ipg(&d, &[("Executables/a.bin", b"\x91\x02garbage")]);
    assert_eq!(library::prepare(&p, &d.join("cache")).unwrap_err().to_string(), library::ENCRYPTED);
    assert!(!d.join("cache").exists());
}
#[test]
fn plain_copy_is_unpacked_once() {
    let d = temp("plain");
    let p = ipg(&d, &[("Executables/a.bin", b"eapp1234"), ("Data/x.txt", b"hi")]);
    let cache = temp("plain-cache");
    let b = library::prepare(&p, &cache).unwrap();
    assert_eq!(std::fs::read(b.join("Data/x.txt")).unwrap(), b"hi");
    assert_eq!(library::prepare(&p, &cache).unwrap(), b);
    assert_eq!(library::scan(&d)[0].name, "Game");
}
#[test]
fn a_name_that_climbs_out_is_refused() {
    let d = temp("climb");
    let p = ipg(&d, &[("Executables/a.bin", b"eapp"), ("../out.txt", b"x")]);
    assert!(library::prepare(&p, &d.join("cache")).is_err());
    assert!(!d.join("out.txt").exists() && !d.join("cache/out.txt").exists());
}
#[test]
fn damaged_input_never_panics() {
    let mut x = 1u32;
    for n in 0..4000 {
        let data: Vec<u8> = (0..n % 90).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
        let _ = zip::inflate(&data, 5000);
    }
}
#[test]
fn picture_sizes() {
    let frame = vec![0x123456; GAME_W * GAME_H];
    let mut c = Canvas::new();
    c.picture(&frame, false);
    assert_eq!((c.px[0], c.px[W * 160 + 187], c.px[W * 160]), (0, 0x123456, 0));
    c.picture(&frame, true);
    assert_eq!((c.px[W * 160], c.px[W * 5]), (0x123456, 0));
}
