//! The Keeper's Dream megademo (demos/keepers-dream): six scenes in their
//! video modes, a score on the SPU driven by a timer interrupt.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::spu::Phase;
use ps1wasm_core::Psx;
use std::collections::HashSet;

const CROSS: u16 = 1 << 14;

fn boot() -> Psx {
    let exe = std::fs::read(host::repo("demos/keepers-dream/keepers-dream.exe")).expect("demos/keepers-dream/keepers-dream.exe");
    let mut p = Psx::new();
    p.load_exe_now(&exe).unwrap();
    frames(&mut p, 200);
    p
}

fn frames(p: &mut Psx, n: u32) {
    for _ in 0..n {
        p.run_frame();
    }
}

fn next_scene(p: &mut Psx) {
    p.set_buttons(0, CROSS);
    frames(p, 4);
    p.set_buttons(0, 0);
    frames(p, 60); // the change happens on the next 16th note
}

fn colours(p: &Psx) -> usize {
    let mut buf = vec![];
    p.render(&mut buf);
    buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect::<HashSet<_>>().len()
}

fn voices_on(p: &Psx) -> usize {
    p.bus.spu.voices.iter().filter(|v| v.phase != Phase::Off).count()
}

#[test]
fn six_scenes_in_their_video_modes() {
    let mut p = boot();
    let mut seen = vec![];
    for scene in 0..6 {
        if scene > 0 {
            next_scene(&mut p);
        }
        frames(&mut p, 90);
        let g = &p.bus.gpu;
        seen.push((g.interlace, g.depth24, colours(&p)));
    }
    // I-III and VI: 320x240, 15-bit
    for s in [0, 1, 2, 5] {
        assert_eq!((seen[s].0, seen[s].1), (false, false), "scene {}", s + 1);
        assert!(seen[s].2 > 40, "scene {} draws ({} colours)", s + 1, seen[s].2);
    }
    assert_eq!((seen[3].0, seen[3].1), (true, false), "the storm: 480 lines interlaced");
    assert_eq!((seen[4].0, seen[4].1), (true, true), "the memory: 24-bit");
    assert!(seen[4].2 > 1000, "an MDEC-decoded painting ({} colours)", seen[4].2);
    assert_eq!(p.bus.unhandled_io, 0);
}

#[test]
fn the_score_plays_from_the_timer_interrupt() {
    let mut p = boot();
    next_scene(&mut p); // the tide
    next_scene(&mut p); // the swarm: drums, bass, bells, lead
    let mut most = 0;
    for _ in 0..40 {
        frames(&mut p, 6);
        most = most.max(voices_on(&p));
    }
    assert!(most >= 12, "{} voices at once", most);
    // the lead is pitch-modulated by voice 22 (vibrato)
    assert_ne!(p.bus.spu.voices[22].phase, Phase::Off, "the vibrato oscillator runs");
    // time keeps going with the main loop busy: interrupts drive the music
    let before: Vec<u16> = p.bus.spu.voices.iter().map(|v| v.pitch).collect();
    frames(&mut p, 120);
    let after: Vec<u16> = p.bus.spu.voices.iter().map(|v| v.pitch).collect();
    assert_ne!(before, after, "notes change");
}
