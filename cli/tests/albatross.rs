//! The Albatross demo (demos/albatross, a standalone program): darkness made
//! with the GPU mask bit, and a log kept on memory card 1.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::Psx;

const START: u16 = 1 << 3;
const CROSS: u16 = 1 << 14;

fn boot(card: Option<Vec<u8>>, none: bool) -> Psx {
    let exe = std::fs::read(host::repo("demos/albatross/albatross.exe")).expect("demos/albatross/albatross.exe");
    let mut p = Psx::new();
    if let Some(c) = card {
        p.set_memcard(0, c);
    }
    if none {
        p.bus.sio.ports[0].card = None;
    }
    p.load_exe_now(&exe).unwrap();
    frames(&mut p, 60);
    p
}

fn frames(p: &mut Psx, n: u32) {
    for _ in 0..n {
        p.run_frame();
    }
}

fn press(p: &mut Psx, mask: u16) {
    p.set_buttons(0, mask);
    frames(p, 4);
    p.set_buttons(0, 0);
    frames(p, 30);
}

fn screen(p: &Psx) -> Vec<[u8; 3]> {
    let mut buf = vec![];
    p.render(&mut buf);
    buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect()
}

fn count(px: &[[u8; 3]], rgb: [u8; 3]) -> usize {
    px.iter().filter(|c| (0..3).all(|k| c[k].abs_diff(rgb[k]) < 12)).count()
}

fn luma(px: &[[u8; 3]], x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
    let mut s = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            s += px[y * 320 + x].iter().map(|&v| v as u64).sum::<u64>();
        }
    }
    s as f64 / ((x1 - x0) * (y1 - y0) * 3) as f64
}

#[test]
fn the_dark_sea_is_lit_only_round_the_boat() {
    let mut p = boot(None, false);
    press(&mut p, START);
    press(&mut p, CROSS);
    frames(&mut p, 250);
    press(&mut p, CROSS); // to sea
    frames(&mut p, 40);
    let px = screen(&p);
    // the boat starts in the channel at x ~226, y ~150 on screen
    let lantern = luma(&px, 206, 130, 246, 170);
    let dark = luma(&px, 20, 40, 120, 120);
    assert!(lantern > dark * 3.0 && dark < 16.0, "lantern {} vs dark {}", lantern, dark);
}

/// A formatted card holding our save with `crossings` logged.
fn card_with_log(crossings: u32) -> Vec<u8> {
    let mut d = vec![0u8; 128 * 1024];
    let fix = |d: &mut [u8], f: usize| d[f * 128 + 127] = d[f * 128..f * 128 + 127].iter().fold(0, |a, &b| a ^ b);
    d[0] = b'M';
    d[1] = b'C';
    fix(&mut d, 0);
    for k in 1..16 {
        d[k * 128] = 0xA0;
        d[k * 128 + 8] = 0xFF;
        d[k * 128 + 9] = 0xFF;
        fix(&mut d, k);
    }
    let e = 128;
    d[e] = 0x51;
    d[e + 4..e + 8].copy_from_slice(&0x2000u32.to_le_bytes());
    d[e + 10..e + 30].copy_from_slice(b"BADEMO-00042ALBATROS");
    fix(&mut d, 1);
    let f = 64 * 128 + 2 * 128; // block 1, frame 2
    d[f..f + 4].copy_from_slice(b"ALB1");
    d[f + 4..f + 8].copy_from_slice(&crossings.to_le_bytes());
    d[f + 8..f + 12].copy_from_slice(&3600u32.to_le_bytes());
    d
}

#[test]
fn the_title_reads_the_log_from_the_memory_card() {
    let blue = [148, 189, 255];
    let warn = [255, 148, 123];
    let p = boot(Some(card_with_log(4)), false);
    assert!(count(&screen(&p), blue) > 50, "the card's log is shown");
    let p = boot(None, false);
    assert!(count(&screen(&p), blue) < 10, "a fresh card has no log");
    assert!(count(&screen(&p), warn) < 10);
    let p = boot(None, true);
    assert!(count(&screen(&p), warn) > 50, "no card: a warning");
}
