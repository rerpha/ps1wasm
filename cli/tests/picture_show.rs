//! The Picture Show demo (demos/picture-show, a standalone program) decodes
//! MDEC video into a texture and MDEC stills into a 640x480 24-bit display.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::Psx;
use std::collections::HashSet;

const CROSS: u16 = 1 << 14;
const SQUARE: u16 = 1 << 15;
const RIGHT: u16 = 1 << 5;

fn boot() -> Psx {
    let exe = std::fs::read(host::repo("demos/picture-show/picture-show.exe")).expect("demos/picture-show/picture-show.exe");
    let mut p = Psx::new();
    p.load_exe_now(&exe).unwrap();
    frames(&mut p, 30);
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
    frames(p, 20);
}

fn screen(p: &Psx) -> (u32, u32, Vec<[u8; 3]>) {
    let mut buf = vec![];
    let (w, h) = p.render(&mut buf);
    (w, h, buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect())
}

fn colours(px: &[[u8; 3]]) -> usize {
    px.iter().collect::<HashSet<_>>().len()
}

#[test]
fn video_plays_as_a_texture() {
    let mut p = boot();
    let (w, h, a) = screen(&p);
    assert_eq!((w, h), (320, 240));
    assert!(colours(&a) > 1000, "{} colours", colours(&a));
    frames(&mut p, 10);
    let (_, _, b) = screen(&p);
    let changed = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    assert!(changed > a.len() / 4, "the video moves ({} pixels changed)", changed);
}

#[test]
fn gallery_shows_true_colour_hi_res_stills() {
    let mut p = boot();
    press(&mut p, CROSS);
    assert!(p.bus.gpu.depth24, "24-bit display");
    let (w, h, px) = screen(&p);
    assert_eq!((w, h), (640, 480), "640x480 interlaced");
    let n24 = colours(&px);
    assert!(n24 > 20_000, "true colour: {} colours", n24);

    // next picture: a different image
    press(&mut p, RIGHT);
    let (_, _, px2) = screen(&p);
    let changed = px.iter().zip(&px2).filter(|(a, b)| a != b).count();
    assert!(changed > px.len() / 2, "new picture ({} pixels changed)", changed);

    // Square: the same picture decoded to 15 bits (fewer colours, still detailed)
    let n24b = colours(&px2);
    press(&mut p, SQUARE);
    assert!(!p.bus.gpu.depth24, "15-bit display");
    let (_, _, px3) = screen(&p);
    let n15 = colours(&px3);
    assert!(n15 > 2000 && n15 < n24b, "15-bit: {} colours (24-bit had {})", n15, n24b);
}
