//! The Spindle demo (demos/spindle): a CD player booting from a mixed-mode
//! disc, playing its CD-DA tracks with a spectrum from the SPU's capture
//! buffers.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::disc::{CueSheet, Disc, MemReader};
use ps1wasm_core::Psx;
use std::collections::HashSet;

const R1: u16 = 1 << 11;
const TRIANGLE: u16 = 1 << 12;

fn boot() -> Psx {
    let cue = host::disc("spindle").expect("the demo discs (needs Node.js)");
    let sheet = CueSheet::parse(&std::fs::read_to_string(&cue).unwrap()).unwrap();
    let bin = std::fs::read(cue.with_extension("bin")).unwrap();
    let n = bin.len() as u64;
    let mut p = Psx::new();
    p.load_bios(&host::openbios()).unwrap();
    p.insert_disc(Disc::from_cue(&sheet, &[n], Box::new(MemReader(vec![bin]))).unwrap());
    for _ in 0..1500 {
        p.run_frame();
        if p.tty.contains("Execute !") && p.bus.cdrom.is_reading() {
            break;
        }
    }
    frames(&mut p, 120);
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
    frames(p, 40);
}

fn screen(p: &Psx) -> Vec<[u8; 3]> {
    let mut buf = vec![];
    p.render(&mut buf);
    buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect()
}

/// Mean loudness of the audio over `n` frames.
fn loudness(p: &mut Psx, n: u32) -> f64 {
    let mut a = vec![];
    p.take_audio(&mut a);
    a.clear();
    frames(p, n);
    p.take_audio(&mut a);
    a.iter().map(|&s| (s as f64).abs()).sum::<f64>() / a.len().max(1) as f64
}

#[test]
fn plays_the_audio_tracks_with_a_live_spectrum() {
    let mut p = boot();
    assert!(p.bus.cdrom.is_reading(), "CD-DA is playing");
    assert!(loudness(&mut p, 30) > 300.0, "the music reaches the SPU's output");
    // spectrum bars: green and red in the display's lower half
    let px = screen(&p);
    let bars = (52..84).flat_map(|y| (12..120).map(move |x| (x, y))).filter(|&(x, y)| {
        let [r, g, b] = px[y * 320 + x];
        (g > 150 && r < 120 && b < 120) || (r > 150 && g < 120)
    });
    assert!(bars.count() > 60, "the spectrum analyser shows the music");
    // R1: the next track (its playlist line lights up)
    press(&mut p, R1);
    let px = screen(&p);
    let row = |k: usize| px[(126 + 20 + k * 12 + 2) * 320 + 200];
    assert!(row(1)[2] > row(0)[2] + 40, "track 2 selected: {:?} vs {:?}", row(1), row(0));
    assert!(p.bus.cdrom.is_reading());
}

#[test]
fn the_full_screen_visualiser_draws() {
    let mut p = boot();
    press(&mut p, TRIANGLE);
    press(&mut p, TRIANGLE);
    frames(&mut p, 60);
    let colours: HashSet<_> = screen(&p).into_iter().collect();
    assert!(colours.len() > 800, "{} colours", colours.len());
}
