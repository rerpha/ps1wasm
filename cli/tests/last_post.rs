//! The Last Post demo (demos/last-post, a standalone program): a sun-lit
//! terrain under a dawn sky, and the first delivery.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::spu::Phase;
use ps1wasm_core::Psx;

const CROSS: u16 = 1 << 14;

fn boot() -> Psx {
    let exe = std::fs::read(host::repo("demos/last-post/last-post.exe")).expect("demos/last-post/last-post.exe");
    let mut p = Psx::new();
    p.load_exe_now(&exe).unwrap();
    frames(&mut p, 250); // the world is built, the titles start
    p
}

fn frames(p: &mut Psx, n: u32) {
    for _ in 0..n {
        p.run_frame();
    }
}

fn mean(p: &Psx, y0: usize, y1: usize) -> [f64; 3] {
    let mut buf = vec![];
    let (w, _) = p.render(&mut buf);
    let mut s = [0f64; 3];
    for y in y0..y1 {
        for x in 0..w as usize {
            for (c, v) in s.iter_mut().enumerate() {
                *v += buf[(y * w as usize + x) * 4 + c] as f64;
            }
        }
    }
    s.map(|v| v / ((y1 - y0) * w as usize) as f64)
}

#[test]
fn dawn_sky_over_the_sea_and_the_first_delivery() {
    let mut p = boot();
    // a warm glow along the horizon, blue sea below it
    let (sky, sea) = (mean(&p, 92, 106), mean(&p, 170, 190));
    assert!(sky[0] > sky[2], "a warm dawn sky {:?}", sky);
    assert!(sea[2] > sea[0], "blue sea {:?}", sea);
    p.set_buttons(0, CROSS);
    frames(&mut p, 4);
    p.set_buttons(0, 0);
    frames(&mut p, 10);
    // full throttle towards Gull Rock: the ring rings when flown through
    p.set_buttons(0, CROSS);
    let mut chimed = false;
    for _ in 0..60 {
        frames(&mut p, 10);
        if p.bus.spu.voices[2].phase != Phase::Off {
            chimed = true;
            break;
        }
    }
    assert!(chimed, "the delivery chime plays at Gull Rock");
}
