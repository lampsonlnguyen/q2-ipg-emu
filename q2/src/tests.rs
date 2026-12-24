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
fn the_list_knows_what_can_run() {
    use library::State::*;
    let (d, own) = (temp("states"), temp("states-own"));
    let add = |name: &str, data: Vec<u8>| { let p = d.join(name); std::fs::write(&p, data).unwrap(); library::state(&p) };
    assert_eq!(add("Open.ipg", stored_zip(&[("Executables/a.bin", b"eapp1234")])), Ready);
    assert_eq!(add("Locked.ipg", stored_zip(&[("Payload/Executables/a.bin", b"\x91\x02garbage"), ("Data/x", b"hi")])), Locked);
    assert_eq!(add("Empty.ipg", stored_zip(&[("Data/x", b"hi")])), Damaged);
    assert_eq!(add("Noise.ipg", vec![7; 5000]), Damaged);
    assert_eq!(add("Cut.ipg", stored_zip(&[("Executables/a.bin", b"eapp1234")])[..40].to_vec()), Damaged);
    for (at, name, head) in [(&d, "Folder", &b"eapp"[..]), (&d, "Shut", b"\x01\x02\x03\x04"), (&own, "Brick Rally", b"eapp"), (&own, "open", b"eapp")] {
        std::fs::create_dir_all(at.join(name).join("Executables")).unwrap();
        std::fs::write(at.join(name).join("Executables/a.bin"), head).unwrap();
    }
    assert_eq!((library::state(&d.join("Folder")), library::state(&d.join("Shut"))), (Ready, Locked));
    let all = library::all(&d, &own);
    assert_eq!(all.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Brick Rally", "Cut", "Empty", "Folder", "Locked", "Noise", "Open", "Shut"]);
    assert_eq!(library::all(&d.join("nowhere"), &own).len(), 2);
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
fn compressed_files_of_every_kind_unpack() {
    let d = temp("deflate");
    let p = d.join("Game.ipg");
    // text, noise, runs, short and long codes, several windows' worth, stored blocks
    let script = "import random, sys, zipfile, zlib
random.seed(5); z = zipfile.ZipFile(sys.argv[1], 'w', zipfile.ZIP_DEFLATED); o = sys.argv[2]
kinds = {'text': b' '.join(random.choice([b'maze', b'ghost', b'pellet', b'fruit', b'wheel']) for _ in range(200000)), 'noise': random.randbytes(700000), 'runs': b'a' * 900000 + b'bc' * 90000 + b'x',
         'skew': bytes(min(255, int(random.expovariate(.02))) for _ in range(600000)), 'one': b'q', 'none': b'', 'far': (lambda b: b + bytes(30000) + b)(random.randbytes(2000)), 'eapp': b'eapp'}
for n, data in kinds.items():
    for level in (0, 1, 6, 9):
        name = 'Executables/a.bin' if n == 'eapp' and level == 0 else f'{n}{level}.dat'
        z.writestr(name, data, compresslevel=level); open(f'{o}/{n}{level}.want', 'wb').write(data)
";
    let want = temp("deflate-want");
    let ok = std::process::Command::new("python3").args(["-I", "-c", script]).arg(&p).arg(&want).status();
    if !ok.is_ok_and(|s| s.success()) { return; }
    let b = library::prepare(&p, &temp("deflate-cache")).unwrap();
    let mut n = 0;
    for e in std::fs::read_dir(&want).unwrap().flatten() {
        let name = e.file_name().into_string().unwrap().replace(".want", ".dat");
        if name == "eapp0.dat" { continue; }
        assert!(std::fs::read(b.join(&name)).unwrap() == std::fs::read(e.path()).unwrap(), "{name}");
        n += 1;
    }
    assert_eq!(n, 31);
    // any damage is noticed, not passed on
    let good = std::fs::read(&p).unwrap();
    let mut x = 9u32;
    for round in 0..40 {
        let mut bad = good.clone();
        x ^= x << 13; x ^= x >> 17; x ^= x << 5;
        let at = 60 + x as usize % 300_000;
        bad[at] ^= 1 << (x >> 28 & 7);
        let q = d.join("Bad.ipg");
        std::fs::write(&q, bad).unwrap();
        let z = zip::Zip::open(&q).unwrap();
        for i in 0..z.entries.len() {
            if let Ok(data) = z.read(i) {
                let w = want.join(z.entries[i].name.replace(".dat", ".want"));
                if w.exists() { assert!(data == std::fs::read(w).unwrap(), "round {round}"); }
            }
        }
    }
}
#[test]
fn damaged_input_never_panics() {
    let mut x = 1u32;
    for n in 0..4000 {
        let data: Vec<u8> = (0..n % 90).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
        let mut n = 0;
        let _ = zip::inflate(&data, &mut |p| { n += p.len(); if n > 1 << 20 { Err(std::io::ErrorKind::Other.into()) } else { Ok(()) } });
    }
}
#[test]
fn the_canvas_is_turned_onto_the_panel() {
    let canvas: Vec<u32> = (0..W * H).map(|i| i as u32).collect();
    let stride = H + 16;
    let mut panel = vec![7u32; (W - 1) * stride + H];
    crate::q2::turn(&canvas, &mut panel, stride);
    for x in 0..W { for i in 0..H { assert_eq!(panel[x * stride + i], canvas[(H - 1 - i) * W + x] | 0xff00_0000); } }
    assert_eq!(panel[H], 7);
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

mod sound {
    use crate::{media, sound::{Mixer, RATE}};
    use litewheel_core::sys::eapp::*;
    use std::path::PathBuf;
    use std::process::Command;

    /// A 440 Hz tone made with ffmpeg; None where that isn't installed.
    fn tone(name: &str, args: &[&str]) -> Option<PathBuf> {
        let p = super::temp(&name.replace('.', "-")).join(name);
        Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=440:duration=2:sample_rate=32000"]).args(args).arg(&p).status().ok()?.success().then_some(p)
    }
    fn event(kind: u32, index: u32, path: Option<PathBuf>) -> EappAudioEvent { EappAudioEvent { frame: 0, resource_type: kind, resource_index: index, host_path: path, rate: 1.0, volume: 1.0, repeat: false } }
    /// (rising crossings a second, loudest sample) of the left channel
    fn measure(m: &mut Mixer, seconds: f32) -> (f32, i16) {
        let mut out = vec![0i16; (RATE as f32 * seconds) as usize / 512 * 1024];
        for part in out.chunks_exact_mut(1024) { m.render(part, 1.0, false, false); }
        let left: Vec<i16> = out.iter().step_by(2).copied().collect();
        (left.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f32 / seconds, left.iter().map(|s| s.saturating_abs()).max().unwrap())
    }

    #[test]
    fn every_kind_of_file_plays_at_its_pitch() {
        for (name, args) in [("a.wav", &["-c:a", "pcm_s16le"][..]), ("b.wav", &["-c:a", "pcm_u8"]), ("c.wav", &["-c:a", "adpcm_ima_wav"]), ("d.wav", &["-c:a", "adpcm_ima_wav", "-ac", "2"]),
            ("e.m4a", &["-c:a", "aac"]), ("f.m4a", &["-c:a", "aac", "-ac", "2", "-ar", "44100"]), ("g.aac", &["-c:a", "aac"])] {
            let Some(p) = tone(name, args) else { return };
            for kind in [AUDIO_EVENT_VOICE, AUDIO_EVENT_MUSIC] {
                let mut m = Mixer::default();
                m.event(&event(kind, 0, Some(p.clone())));
                let (hz, loud) = measure(&mut m, 1.5);
                assert!((hz - 440.0).abs() < 8.0 && loud > 1500, "{name}: {hz} Hz, {loud}");
                measure(&mut m, 1.0);
                assert_eq!(measure(&mut m, 0.2).1, 0, "{name} should have ended");
            }
        }
    }
    #[test]
    fn music_repeats_pauses_and_stops() {
        let Some(p) = tone("loop.m4a", &["-c:a", "aac"]) else { return };
        let mut m = Mixer::default();
        m.event(&event(AUDIO_EVENT_MUSIC, 1, Some(p)));
        assert!((measure(&mut m, 5.0).0 - 440.0).abs() < 12.0);
        m.event(&event(AUDIO_EVENT_MUSIC_PAUSE, 1, None));
        assert_eq!(measure(&mut m, 0.3).1, 0);
        m.event(&event(AUDIO_EVENT_MUSIC_PAUSE, 0, None));
        assert!(measure(&mut m, 0.3).1 > 1500);
        m.event(&event(AUDIO_EVENT_MUSIC_STOP, 0, None));
        assert_eq!(measure(&mut m, 0.3).1, 0);
    }
    #[test]
    fn a_voice_is_replaced_and_stopped_by_its_number() {
        let Some(p) = tone("voice.wav", &["-c:a", "pcm_s16le"]) else { return };
        let mut m = Mixer::default();
        for _ in 0..5 { m.event(&event(AUDIO_EVENT_VOICE, 7, Some(p.clone()))); }
        let one = measure(&mut m, 0.3).1;
        assert!(one < 6000, "five voices at once: {one}");
        m.event(&event(AUDIO_EVENT_VOICE_STOP, 7, None));
        assert_eq!(measure(&mut m, 0.2).1, 0);
    }
    #[test]
    fn a_repeating_voice_has_no_gap_and_stops() {
        let Some(p) = tone("siren.wav", &["-c:a", "pcm_s16le", "-t", "0.5"]) else { return };
        let mut m = Mixer::default();
        m.event(&EappAudioEvent { repeat: true, ..event(AUDIO_EVENT_VOICE, 12, Some(p)) });
        let (hz, loud) = measure(&mut m, 4.0);
        assert!((hz - 440.0).abs() < 4.0 && loud > 1500, "{hz} Hz, {loud}");
        m.event(&event(AUDIO_EVENT_VOICE_STOP, 12, None));
        assert_eq!(measure(&mut m, 0.2).1, 0);
    }
    #[test]
    fn effects_missed_while_the_output_opens_stay_silent() {
        use {crate::sound::too_late, std::time::Duration};
        let (now, late) = (Duration::from_millis(30), Duration::from_secs(2));
        let siren = EappAudioEvent { repeat: true, ..event(AUDIO_EVENT_VOICE, 1, None) };
        assert!(too_late(&event(AUDIO_EVENT_VOICE, 1, None), late) && too_late(&event(1, 1, None), late));
        assert!(!too_late(&event(AUDIO_EVENT_VOICE, 1, None), now) && !too_late(&siren, late));
        for kind in [AUDIO_EVENT_MUSIC, AUDIO_EVENT_MUSIC_STOP, AUDIO_EVENT_VOICE_STOP] { assert!(!too_late(&event(kind, 1, None), late)); }
    }
    #[test]
    fn damaged_files_are_only_silent() {
        let Some(p) = tone("bad.m4a", &["-c:a", "aac"]) else { return };
        let good = std::fs::read(&p).unwrap();
        let mut x = 7u32;
        for _ in 0..300 {
            let mut d = good.clone();
            for _ in 0..8 { x ^= x << 13; x ^= x >> 17; x ^= x << 5; let i = x as usize % d.len(); d[i] = (x >> 9) as u8; }
            d.truncate(d.len() - x as usize % 2000);
            media::wav(&d);
            if let Some(mut a) = media::Aac::open(std::sync::Arc::new(d)) { let mut out = Vec::new(); while a.more(&mut out) && out.len() < 1 << 20 {} }
        }
    }
}
