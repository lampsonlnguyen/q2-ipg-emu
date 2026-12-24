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

/// The games in the player's folder and those that come with the app; the
/// player's own copy wins over one of the same name.
pub fn all(dir: &Path, own: &Path) -> Vec<Game> {
    let mut games = scan(dir);
    let more: Vec<Game> = scan(own).into_iter().filter(|o| !games.iter().any(|g| g.name.eq_ignore_ascii_case(&o.name))).collect();
    games.extend(more);
    games.sort_by_key(|g| g.name.to_lowercase());
    games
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

/// The bundle folder to run. An .ipg is unpacked once into `cache`, and only
/// when its program is not encrypted, so a locked copy costs no card space.
pub fn prepare(game: &Path, cache: &Path) -> io::Result<PathBuf> {
    if game.is_dir() { return check_bundle(game); }
    let meta = fs::metadata(game)?;
    let stem = game.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let to = cache.join(format!("{stem}-{}", meta.len()));
    if to.join(".complete").exists() { return bundle_in(&to).ok_or_else(none); }
    let zip = Zip::open(game)?;
    check_zip(&zip)?;
    let _ = fs::remove_dir_all(&to); // our own half-finished unpack, if any
    fs::create_dir_all(&to)?;
    zip.unpack(&to)?;
    fs::write(to.join(".complete"), b"")?;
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
