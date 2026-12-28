//! The games on the card: bundles (folders with Executables/) and .ipg files.
use crate::zip::Zip;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub struct Game { pub name: String, pub path: PathBuf }

pub fn scan(dir: &Path) -> Vec<Game> {
    let mut games = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') { continue; }
        let ipg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ipg"));
        if path.is_dir() && bundle_in(&path).is_some() { games.push(Game { name, path }); }
        else if ipg && path.is_file() { games.push(Game { name: name[..name.len() - 4].to_string(), path }); }
    }
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

fn bundle_in(dir: &Path) -> Option<PathBuf> {
    if dir.join("Executables").is_dir() { return Some(dir.to_path_buf()); }
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.join("Executables").is_dir())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State { Ready, Locked, Damaged }
/// Whether a game can run, from the first bytes of its program.
pub fn state(game: &Path) -> State {
    let checked = if game.is_dir() { check_bundle(game).map(|_| ()) } else { Zip::open(game).and_then(|z| check_zip(&z)) };
    match checked { Ok(()) => State::Ready, Err(e) if e.kind() == io::ErrorKind::PermissionDenied => State::Locked, Err(_) => State::Damaged }
}

pub const ENCRYPTED: &str = "This copy is still encrypted (FairPlay). Only decrypted games run.";

fn none() -> io::Error { io::Error::new(io::ErrorKind::NotFound, "No game program found in this file.") }
fn locked() -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied, ENCRYPTED) }

fn check_bundle(game: &Path) -> io::Result<PathBuf> {
    let bundle = bundle_in(game).ok_or_else(none)?;
    let mut head = [0; 4];
    let mut seen = false;
    for e in fs::read_dir(bundle.join("Executables"))?.flatten() {
        if !is_program(&e.file_name().to_string_lossy()) { continue; }
        seen = true;
        if fs::File::open(e.path())?.read_exact(&mut head).is_ok() && &head == b"eapp" { return Ok(bundle); }
    }
    Err(if seen { locked() } else { none() })
}
fn check_zip(zip: &Zip) -> io::Result<()> {
    let programs: Vec<usize> = (0..zip.entries.len())
        .filter(|&i| { let n = &zip.entries[i].name; n.contains("Executables/") && is_program(n.rsplit('/').next().unwrap_or("")) })
        .collect();
    if programs.is_empty() { return Err(none()); }
    for i in programs { if zip.starts(i)?.starts_with(b"eapp") { return Ok(()); } }
    Err(locked())
}

extern "C" {
    fn q2_free_mb(path: *const std::os::raw::c_char) -> i32;
    fn q2_sync(path: *const std::os::raw::c_char);
}
fn c_path(p: &Path) -> std::ffi::CString { use std::os::unix::ffi::OsStrExt; std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap_or_default() }

/// Where an .ipg is unpacked: a changed file gets a new folder.
fn unpacked(game: &Path, cache: &Path) -> io::Result<PathBuf> {
    Ok(cache.join(format!("{}-{}", game.file_stem().unwrap_or_default().to_string_lossy(), fs::metadata(game)?.len())))
}
/// Drop what was unpacked for games that are gone or have changed.
pub fn tidy(cache: &Path, games: &[Game]) {
    let keep: Vec<PathBuf> = games.iter().filter_map(|g| unpacked(&g.path, cache).ok()).collect();
    for e in fs::read_dir(cache).into_iter().flatten().flatten() {
        let p = e.path();
        // only folders named as `unpacked` names them
        let ours = e.file_name().to_string_lossy().rsplit_once('-').is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if ours && !keep.contains(&p) && e.file_type().is_ok_and(|t| t.is_dir()) { eprintln!("removing {}: its game is gone", p.display()); let _ = fs::remove_dir_all(&p); }
    }
}
pub fn no_room(e: &io::Error) -> bool { e.kind() == io::ErrorKind::StorageFull || e.raw_os_error() == Some(28) }
/// The player's own doing, not a failure.
pub fn cancelled(e: &io::Error) -> bool { e.kind() == io::ErrorKind::ConnectionAborted }

/// The bundle folder to run. An .ipg is unpacked once into `cache`, and only
/// when its program is not encrypted, so a locked copy costs no card space.
/// `go_on` hears (done, all) in bytes, and cancels with false.
pub fn prepare(game: &Path, cache: &Path, go_on: &mut dyn FnMut(u64, u64) -> bool) -> io::Result<PathBuf> {
    if game.is_dir() { return check_bundle(game); }
    let to = unpacked(game, cache)?;
    if to.join(".complete").exists() { return bundle_in(&to).ok_or_else(none); }
    let zip = Zip::open(game)?;
    check_zip(&zip)?;
    let _ = fs::remove_dir_all(&to); // our own half-finished unpack, if any
    fs::create_dir_all(&to)?;
    let all = zip.size();
    let free = unsafe { q2_free_mb(c_path(&to).as_ptr()) };
    let result = if free >= 0 && (free as u64) < (all >> 20) + 8 { Err(io::ErrorKind::StorageFull.into()) } else {
        zip.unpack(&to, &mut |done| go_on(done, all)).and_then(|_| {
            // all of it is on the card before the mark that says so
            unsafe { q2_sync(c_path(&to).as_ptr()); }
            fs::write(to.join(".complete"), b"")
        })
    };
    if let Err(e) = result { let _ = fs::remove_dir_all(&to); return Err(e); }
    bundle_in(&to).ok_or_else(none)
}

/// The picture for a game: one beside it with the same name, or iTunes' own
/// from the package.
pub fn artwork(game: &Path) -> Option<Vec<u8>> {
    let base = if game.is_dir() { game.to_path_buf() } else { game.with_extension("") };
    for ext in ["png", "jpg", "jpeg", "PNG", "JPG", "JPEG"] {
        let mut p = base.clone().into_os_string();
        p.push(".");
        p.push(ext);
        if let Ok(d) = fs::read(PathBuf::from(p)) { return Some(d); }
    }
    if game.is_dir() { return ["iTunesArtwork", "../iTunesArtwork"].iter().find_map(|n| fs::read(bundle_in(game)?.join(n)).ok()); }
    let zip = Zip::open(game).ok()?;
    let i = zip.find("iTunesArtwork")?;
    zip.read(i).ok()
}

fn is_program(name: &str) -> bool { !name.starts_with('.') && name.to_ascii_lowercase().ends_with(".bin") }
