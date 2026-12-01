//! Neon Coast (web/static/demos/neon-coast.exe, built from city3d/) boots
//! bare-metal, draws a detailed 3D scene and responds to the pad.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::Psx;
use std::collections::HashSet;

const START: u16 = 1 << 3;
const CROSS: u16 = 1 << 14;

fn boot() -> Psx {
    let exe = std::fs::read(host::repo("web/static/demos/neon-coast.exe")).expect("neon-coast.exe (node tools/build-city.mjs)");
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
