//! The Sound Lab demo (demos/sound-lab, a standalone program) boots
//! bare-metal, draws its UI and plays music through the SPU; the analog
//! sticks and buttons change what is heard.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::Psx;
use std::collections::HashSet;

const CROSS: u16 = 1 << 14;
const CIRCLE: u16 = 1 << 13;
const SQUARE: u16 = 1 << 15;
const TRIANGLE: u16 = 1 << 12;
const R1: u16 = 1 << 11;

fn boot(analog: bool) -> Psx {
    let exe = std::fs::read(host::repo("demos/sound-lab/sound-lab.exe")).expect("demos/sound-lab/sound-lab.exe");
    let mut p = Psx::new();
    p.load_exe_now(&exe).unwrap();
    p.bus.sio.ports[0].pad.analog = analog;
    frames(&mut p, 60);
    p
}

fn frames(p: &mut Psx, n: u32) {
    for _ in 0..n {
        p.run_frame();
    }
}

/// Mean absolute level of each channel over `n` frames.
fn levels(p: &mut Psx, n: u32) -> (f64, f64) {
    let mut a = vec![];
    p.take_audio(&mut a);
    a.clear();
    frames(p, n);
    p.take_audio(&mut a);
    let (mut l, mut r) = (0f64, 0f64);
    for s in a.chunks(2) {
        l += (s[0] as f64).abs();
        r += (s[1] as f64).abs();
    }
    let k = (a.len() / 2).max(1) as f64;
    (l / k, r / k)
}

fn press(p: &mut Psx, mask: u16) {
    p.set_buttons(0, mask);
    frames(p, 4);
    p.set_buttons(0, 0);
    frames(p, 4);
}

#[test]
fn draws_its_ui() {
    let p = boot(false);
    let mut buf = vec![];
    p.render(&mut buf);
    let colours: HashSet<_> = buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect();
    assert!(colours.len() > 200, "{} colours", colours.len());
}

#[test]
fn plays_music_in_stereo() {
    let mut p = boot(false);
    let (l, r) = levels(&mut p, 240);
    assert!(l > 300.0 && r > 300.0, "levels {:.0} / {:.0}", l, r);
}

#[test]
fn right_stick_pans() {
    let mut p = boot(true);
    // drums and bass stay centred: listen to the panned parts only
    press(&mut p, CROSS);
    press(&mut p, CIRCLE);
    let ratio = |p: &mut Psx, rx: u8| {
        p.bus.sio.ports[0].pad.sticks[0] = rx;
        frames(p, 30);
        let (l, r) = levels(p, 240);
        l / r
    };
    let left = ratio(&mut p, 0x00);
    let right = ratio(&mut p, 0xFF);
    assert!(left / right > 1.5, "pan barely changes the balance: {:.3} vs {:.3}", left, right);
}

#[test]
fn muting_every_track_goes_quiet() {
    let mut p = boot(false);
    let (l0, _) = levels(&mut p, 120);
    for b in [CROSS, CIRCLE, SQUARE, TRIANGLE, R1] {
        press(&mut p, b);
    }
    frames(&mut p, 240); // release tails and reverb fade out
    let (l1, _) = levels(&mut p, 120);
    assert!(l1 < l0 / 10.0, "still {:.0} after muting (was {:.0})", l1, l0);
}
