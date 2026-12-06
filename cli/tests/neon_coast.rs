//! The Neon Coast demo (demos/neon-coast, a standalone program) boots
//! bare-metal, draws a detailed 3D scene and responds to the pad.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::Psx;
use std::collections::HashSet;

const START: u16 = 1 << 3;
const CROSS: u16 = 1 << 14;

fn boot() -> Psx {
    let exe = std::fs::read(host::repo("demos/neon-coast/neon-coast.exe")).expect("demos/neon-coast/neon-coast.exe");
    let mut p = Psx::new();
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
