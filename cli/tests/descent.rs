//! The Descent demo (demos/descent, a standalone program): GTE-lit 3D under
//! water, and its story from the surface to the end card.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::Psx;

const CROSS: u16 = 1 << 14;
const CIRCLE: u16 = 1 << 13;
const LEFT: u16 = 1 << 7;

fn boot() -> Psx {
    let exe = std::fs::read(host::repo("demos/descent/descent.exe")).expect("demos/descent/descent.exe");
    let mut p = Psx::new();
    p.load_exe_now(&exe).unwrap();
    // the world is built before the first picture (a second or two)
    for _ in 0..600 {
        frames(&mut p, 10);
        if luma(&p, 40, 30, 280, 200) > 5.0 {
            break;
        }
    }
    frames(&mut p, 30);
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

/// Mean brightness of a screen rectangle.
fn luma(p: &Psx, x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
    let mut buf = vec![];
    let (w, _) = p.render(&mut buf);
    let mut s = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * w as usize + x) * 4;
            s += buf[i] as u64 + buf[i + 1] as u64 + buf[i + 2] as u64;
        }
    }
    s as f64 / ((x1 - x0) * (y1 - y0) * 3) as f64
}

#[test]
fn the_searchlight_lights_the_cliff() {
    let mut p = boot();
    hold(&mut p, CROSS, 4); // skip the introduction
    frames(&mut p, 10);
    hold(&mut p, CROSS, 300); // down into the dark (~300 m)
    hold(&mut p, LEFT, 40); // face the cliff
    frames(&mut p, 10);
    let lit = luma(&p, 120, 80, 200, 150);
    hold(&mut p, CIRCLE, 4); // lamp off
    frames(&mut p, 10);
    let dark = luma(&p, 120, 80, 200, 150);
    assert!(lit > dark * 3.0 && lit > 30.0, "lamp on {} vs off {}", lit, dark);
}

#[test]
fn the_dive_ends_with_the_surfacing() {
    let mut p = boot();
    hold(&mut p, CROSS, 4);
    frames(&mut p, 10);
    hold(&mut p, CROSS, 700); // to the floor
    // the creature comes, the dive ends (after ~25 s of it) and the Petrel
    // surfaces: the end card is text on black
    let mut ended = false;
    for _ in 0..300 {
        frames(&mut p, 30);
        if luma(&p, 0, 0, 320, 240) < 6.0 && luma(&p, 40, 86, 280, 112) > 8.0 {
            ended = true;
            break;
        }
    }
    assert!(ended, "the end card shows");
}
