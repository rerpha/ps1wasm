//! The Neon Coast demo (demos/neon-coast, a standalone program) boots
//! bare-metal, draws a detailed 3D scene and responds to the pad.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::Psx;
use std::collections::HashSet;

const START: u16 = 1 << 3;
const CROSS: u16 = 1 << 14;

fn boot() -> Psx {
    boot_with(None)
}

fn boot_with(card: Option<Vec<u8>>) -> Psx {
    let exe = std::fs::read(host::repo("demos/neon-coast/neon-coast.exe")).expect("demos/neon-coast/neon-coast.exe");
    let mut p = Psx::new();
    if let Some(c) = card {
        p.set_memcard(0, c);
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

fn screen(p: &Psx) -> (usize, Vec<[u8; 3]>) {
    let mut buf = vec![];
    let (w, _) = p.render(&mut buf);
    (w as usize, buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect())
}

fn colours(px: &[[u8; 3]]) -> usize {
    px.iter().collect::<HashSet<_>>().len()
}

/// Pixels in the HUD's cash area that are clearly green (the "$" counter).
fn green_hud(p: &Psx) -> usize {
    let (w, px) = screen(p);
    (8..20).flat_map(|y| (8..80).map(move |x| (x, y))).filter(|&(x, y)| {
        let [r, g, b] = px[y * w + x];
        g as i32 > r as i32 + 60 && g as i32 > b as i32 + 40
    }).count()
}

#[test]
fn title_screen_shows_a_textured_city() {
    let p = boot();
    let (_, px) = screen(&p);
    assert!(colours(&px) > 300, "3D city with textures and shading, got {} colours", colours(&px));
    assert_eq!(green_hud(&p), 0, "no HUD on the title screen");
}

#[test]
fn start_begins_the_game_with_a_hud() {
    let mut p = boot();
    p.set_buttons(0, START);
    frames(&mut p, 6);
    p.set_buttons(0, 0);
    frames(&mut p, 30);
    assert!(green_hud(&p) > 10, "cash counter drawn");
}

#[test]
fn holding_cross_drives_the_car() {
    let mut p = boot();
    p.set_buttons(0, START);
    frames(&mut p, 6);
    p.set_buttons(0, 0);
    frames(&mut p, 30);
    let (_, before) = screen(&p);
    frames(&mut p, 10);
    let (_, idle) = screen(&p);
    p.set_buttons(0, CROSS);
    frames(&mut p, 90);
    let (_, after) = screen(&p);
    let diff = |a: &[[u8; 3]], b: &[[u8; 3]]| a.iter().zip(b).filter(|(x, y)| x != y).count();
    assert!(diff(&before, &after) > 3 * diff(&before, &idle).max(2000), "the view moves when accelerating");
}

#[test]
fn the_story_begins_at_the_county_lockup() {
    let mut p = boot();
    p.set_buttons(0, START);
    frames(&mut p, 6);
    p.set_buttons(0, 0);
    frames(&mut p, 30);
    // the mission title in big orange letters, and the place's name (gold)
    // above the distance
    let (w, px) = screen(&p);
    let near = |c: [u8; 3], t: [u8; 3]| (0..3).all(|k| c[k].abs_diff(t[k]) < 24);
    let place = (36..50).flat_map(|y| (40..280).map(move |x| (x, y))).filter(|&(x, y)| near(px[y * w + x], [255, 222, 148])).count();
    assert!(place > 40, "the destination's name: {} pixels", place);
    let title = (90..130).flat_map(|y| (60..260).map(move |x| (x, y))).filter(|&(x, y)| {
        let [r, g, b] = px[y * w + x];
        r > 200 && g > 120 && g < 210 && b < 90
    }).count();
    assert!(title > 150, "\"1. OUT\": {} pixels", title);
}

const DOWN: u16 = 1 << 6;
const LEFT: u16 = 1 << 7;

/// A formatted card with a save at story mission `story` (0-based).
fn card_with_save(story: u8) -> Vec<u8> {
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
    d[128] = 0x51;
    d[128 + 4..128 + 8].copy_from_slice(&0x2000u32.to_le_bytes());
    d[128 + 10..128 + 30].copy_from_slice(b"BADEMO-00042NEONCOST");
    fix(&mut d, 1);
    let f = 64 * 128 + 2 * 128; // block 1, frame 2
    d[f..f + 4].copy_from_slice(b"NCO1");
    d[f + 4] = story;
    d[f + 5] = 2; // engine II
    d[f + 8..f + 12].copy_from_slice(&12_345u32.to_le_bytes());
    d
}

/// Width in pixels of the destination's name (gold, above the distance).
fn place_width(p: &Psx) -> usize {
    let (w, px) = screen(p);
    let near = |c: [u8; 3]| c[0].abs_diff(255) < 24 && c[1].abs_diff(222) < 24 && c[2].abs_diff(148) < 24;
    let xs: Vec<usize> = (36..50).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| near(px[y * w + x])).map(|(x, _)| x).collect();
    xs.iter().max().map_or(0, |m| m - xs.iter().min().unwrap())
}

fn start(p: &mut Psx, mask: u16) {
    p.set_buttons(0, mask);
    frames(p, 6);
    p.set_buttons(0, 0);
    frames(p, 30);
}

#[test]
fn a_saved_game_continues_from_the_memory_card() {
    // CONTINUE: mission 3, at Coral Bank
    let mut p = boot_with(Some(card_with_save(2)));
    start(&mut p, START);
    let coral = place_width(&p);
    // NEW GAME: mission 1, at the county lockup
    let mut p = boot_with(Some(card_with_save(2)));
    start(&mut p, DOWN);
    start(&mut p, START);
    let lockup = place_width(&p);
    assert!(coral > 60 && lockup > coral + 16, "CORAL BANK {} px vs COUNTY LOCKUP {} px", coral, lockup);
}

/// Lit pixels of the car's condition bar (under the heat stars).
fn condition(p: &Psx) -> usize {
    let (w, px) = screen(p);
    (11..62).filter(|&x| px[35 * w + x].iter().any(|&v| v > 120)).count()
}

#[test]
fn crashing_damages_the_car() {
    let mut p = boot();
    start(&mut p, START);
    let fresh = condition(&p);
    // flat out, swerving left every so often, until something is hit
    for _ in 0..8 {
        p.set_buttons(0, CROSS);
        frames(&mut p, 80);
        p.set_buttons(0, CROSS | LEFT);
        frames(&mut p, 20);
        if condition(&p) < fresh {
            break;
        }
    }
    p.set_buttons(0, 0);
    frames(&mut p, 4);
    let after = condition(&p);
    assert!(fresh >= 45 && after < fresh, "condition {} -> {}", fresh, after);
}

const L1: u16 = 1 << 10;

fn voices_on(p: &Psx, range: std::ops::Range<usize>) -> usize {
    p.bus.spu.voices[range].iter().filter(|v| v.phase != ps1wasm_core::spu::Phase::Off && v.vol_l.raw != 0).count()
}

#[test]
fn the_radio_plays_and_retunes() {
    let mut p = boot();
    // the title plays NEON 99.1: chords, bass and drums from the timer IRQ
    let mut most = 0;
    for _ in 0..30 {
        frames(&mut p, 4);
        most = most.max(voices_on(&p, 0..16));
    }
    assert!(most >= 5, "{} radio voices at once", most);
    start(&mut p, START);
    // L1 from NEON: off (the radio's voices fall silent)
    start(&mut p, L1);
    frames(&mut p, 60);
    assert_eq!(voices_on(&p, 0..16), 0, "radio off");
    // L1 again: GATOR COUNTRY
    start(&mut p, L1);
    let mut most = 0;
    for _ in 0..30 {
        frames(&mut p, 4);
        most = most.max(voices_on(&p, 0..16));
    }
    assert!(most >= 4, "{} voices on the country station", most);
    // the engine runs while driving
    p.set_buttons(0, CROSS);
    frames(&mut p, 60);
    assert_ne!(p.bus.spu.voices[16].phase, ps1wasm_core::spu::Phase::Off, "the engine sound");
    assert!(p.bus.spu.voices[16].vol_l.raw > 0, "and it is audible");
}

const TRIANGLE: u16 = 1 << 12;

#[test]
fn milo_gets_out_and_back_in() {
    let mut p = boot();
    start(&mut p, START);
    frames(&mut p, 30);
    let engine = |p: &Psx| p.bus.spu.voices[16].vol_l.raw;
    assert!(engine(&p) > 0, "the engine idles");
    start(&mut p, TRIANGLE); // out
    assert_eq!(engine(&p), 0, "on foot: no engine");
    start(&mut p, TRIANGLE); // back in (the car is beside him)
    assert!(engine(&p) > 0, "driving again");
}

/// Random play for a few minutes of game time: the game must keep running
/// (a panic in the bare-metal program would freeze the picture).
#[test]
fn survives_random_play() {
    let mut p = boot();
    let mut seed = 0x1234_5678u32;
    let mut last = screen(&p).1;
    let mut still = 0;
    for step in 0..400 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        // mostly driving forwards, with everything else mixed in
        let mut mask = (seed & 0xFFFF) as u16 & !(1 << 3); // no pause
        if step % 3 != 0 {
            mask |= CROSS;
        }
        p.set_buttons(0, mask);
        frames(&mut p, 12);
        let now = screen(&p).1;
        if now == last {
            still += 1;
        } else {
            still = 0;
        }
        assert!(still < 30, "the picture froze at step {}", step);
        last = now;
    }
}
