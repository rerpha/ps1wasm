//! The Night Signal demo (demos/night-signal, a standalone program on its own
//! CD image) boots through OpenBIOS from ISO 9660, loads its files, streams
//! interleaved XA-ADPCM and plays its story out as the dial is turned.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::bus::Size;
use ps1wasm_core::disc::{CueSheet, Disc, MemReader};
use ps1wasm_core::Psx;
use std::collections::HashSet;

const CROSS: u16 = 1 << 14;
const LEFT: u16 = 1 << 7;
const TRIANGLE: u16 = 1 << 12;

fn boot() -> Psx {
    let dir = host::repo("demos/night-signal");
    let sheet = CueSheet::parse(&std::fs::read_to_string(dir.join("night-signal.cue")).unwrap()).unwrap();
    let bin = std::fs::read(dir.join("night-signal.bin")).expect("demos/night-signal/night-signal.bin");
    let n = bin.len() as u64;
    let mut p = Psx::new();
    p.load_bios(&host::openbios()).unwrap();
    p.insert_disc(Disc::from_cue(&sheet, &[n], Box::new(MemReader(vec![bin]))).unwrap());
    // OpenBIOS boots the disc, then the program loads its files
    for _ in 0..1200 {
        p.run_frame();
        if p.tty.contains("Execute !") && colours(&screen(&p)) > 400 {
            break;
        }
    }
    p
}

fn frames(p: &mut Psx, n: u32) {
    for _ in 0..n {
        p.run_frame();
    }
}

fn hold(p: &mut Psx, mask: u16, n: u32) {
    p.set_buttons(0, mask);
    frames(p, n);
    p.set_buttons(0, 0);
}

fn screen(p: &Psx) -> Vec<[u8; 3]> {
    let mut buf = vec![];
    p.render(&mut buf);
    buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect()
}

fn colours(px: &[[u8; 3]]) -> usize {
    px.iter().collect::<HashSet<_>>().len()
}

/// Mean brightness of a screen rectangle.
fn brightness(px: &[[u8; 3]], x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
    let mut s = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            s += px[y * 320 + x].iter().map(|&v| v as u64).sum::<u64>();
        }
    }
    s as f64 / ((x1 - x0) * (y1 - y0) * 3) as f64
}

/// Caption-box pixels in a colour close to `rgb`.
fn caption_pixels(px: &[[u8; 3]], rgb: [u8; 3]) -> usize {
    px[212 * 320..].iter().filter(|c| (0..3).all(|k| c[k].abs_diff(rgb[k]) < 12)).count()
}

fn cd_volume(p: &mut Psx) -> u32 {
    p.bus.read(0x1F80_1DB0, Size::Half)
}

#[test]
fn boots_from_its_disc_and_tunes_the_xa_stream() {
    let mut p = boot();
    assert!(p.tty.contains("BOOT =\tcdrom:\\PSX.EXE;1"), "SYSTEM.CNF read: {}", p.tty);
    assert!(colours(&screen(&p)) > 400, "the painted room, loaded from ROOM.IMG");
    hold(&mut p, CROSS, 4); // skip the introduction
    frames(&mut p, 30);
    // 1300 kHz is between stations: static, CD audio turned down
    assert!(p.bus.cdrom.is_reading(), "the XA stream is playing");
    assert!(cd_volume(&mut p) < 0x100, "no station at 1300 kHz");
    assert!(p.bus.cdrom.audio_queued() > 0, "XA-ADPCM sectors are being decoded");
    // to 1180 kHz: the hymn
    hold(&mut p, LEFT, 57);
    frames(&mut p, 60);
    assert!(cd_volume(&mut p) > 0x4000, "tuned in: the CD audio is mixed in");
    // the keeper's log lists it
    hold(&mut p, TRIANGLE, 4);
    frames(&mut p, 4);
    let log = screen(&p);
    hold(&mut p, TRIANGLE, 4);
    frames(&mut p, 4);
    assert!(brightness(&log, 16, 16, 304, 200) < brightness(&screen(&p), 16, 16, 304, 200), "the log darkens the room");
}

#[test]
fn the_story_plays_out() {
    let mut p = boot();
    hold(&mut p, CROSS, 4);
    frames(&mut p, 20);
    hold(&mut p, LEFT, 150); // to the Morse at 810 kHz
    // copy the whole message: up to two passes of the 16 s loop
    let copied = [160, 255, 170];
    let mut done = false;
    for _ in 0..2200 / 20 {
        frames(&mut p, 20);
        if caption_pixels(&screen(&p), [255, 236, 180]) > 200 && caption_pixels(&screen(&p), copied) == 0 {
            done = true; // the "light the lamp" prompt
            break;
        }
    }
    assert!(done, "the distress call gets copied and the lamp prompt shows");
    let before = brightness(&screen(&p), 200, 14, 260, 50);
    hold(&mut p, CROSS, 4);
    frames(&mut p, 200);
    assert!(brightness(&screen(&p), 0, 0, 320, 240) < 20.0, "climbing the tower in the dark");
    frames(&mut p, 700);
    let mut lit = 0f64;
    for _ in 0..12 {
        frames(&mut p, 15);
        lit = lit.max(brightness(&screen(&p), 200, 14, 260, 50));
    }
    assert!(lit > before + 15.0, "the lamp burns and its beam sweeps round ({} -> {})", before, lit);
    // the trawler's answer on the same frequency, copied (shown in green
    // once the closing message has gone)
    let mut answered = false;
    for _ in 0..3600 / 20 {
        frames(&mut p, 20);
        if caption_pixels(&screen(&p), copied) > 100 {
            answered = true;
            break;
        }
    }
    assert!(answered, "the Albatross answers once the light is lit");
}
