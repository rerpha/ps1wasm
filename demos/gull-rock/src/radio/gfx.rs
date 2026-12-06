//! GPU drawing on top of the painted room: gouraud and semi-transparent
//! primitives, clipping to the window glass, and the radio's dial.

use psx_rt::draw::{self, rgb, ST_ADD, ST_SUB};
use psx_rt::hw::gp0;

/// Shared with master.mjs (LAYOUT): the window glass, the lighthouse lamp,
/// the dial window and the magic-eye tube.
pub const GLASS: (i32, i32, i32, i32) = (48, 14, 272, 118);
pub const LAMP: (i32, i32) = (229, 29);
pub const HORIZON: i32 = 80;
pub const DIAL: (i32, i32, i32, i32) = (46, 142, 226, 170);
pub const EYE: (i32, i32) = (252, 156);

/// Dial scale (kHz) and where it sits.
pub const KHZ_MIN: i32 = 530;
pub const KHZ_MAX: i32 = 1610;
const SCALE_X0: i32 = DIAL.0 + 8;
const SCALE_X1: i32 = DIAL.2 - 8;

pub fn dial_x(khz: i32) -> i32 {
    SCALE_X0 + (khz - KHZ_MIN) * (SCALE_X1 - SCALE_X0) / (KHZ_MAX - KHZ_MIN)
}

static mut BUF: u32 = 0;

/// Start a frame in buffer `buf`: the room comes from VRAM (320, 0).
pub fn begin(buf: u32) {
    unsafe { BUF = buf };
    draw::begin(buf);
    draw::copy(320, 0, 0, buf * 240, 320, 240);
}

/// Limit drawing to a screen rectangle (exclusive x1/y1).
pub fn clip(x0: i32, y0: i32, x1: i32, y1: i32) {
    let oy = unsafe { BUF } * 240;
    gp0(0xE300_0000 | x0 as u32 | ((y0 as u32 + oy) << 10));
    gp0(0xE400_0000 | (x1 - 1) as u32 | ((y1 as u32 - 1 + oy) << 10));
}

pub fn unclip() {
    clip(0, 0, 320, 240);
}

pub use draw::{glow, line_st as line, quad_st as quad, tri_st as tri};

pub fn rect(x: i32, y: i32, w: i32, h: i32, c: u32) {
    draw::rect(x, y, w, h, c);
}

pub fn rect_blend(x: i32, y: i32, w: i32, h: i32, c: u32, mode: u32) {
    draw::rect_st(x, y, w, h, c, mode);
}

/// Darken everything by `k` (0 none .. 255 black).
pub fn fade(k: u32) {
    if k > 0 {
        rect_blend(0, 0, 320, 240, rgb(k, k, k), ST_SUB);
    }
}

pub fn text(x: i32, y: i32, s: &[u8], c: u32) {
    draw::text(x, y, s, c);
}

/// Text centred on the screen.
pub fn text_c(y: i32, s: &[u8], c: u32) {
    text(160 - 4 * s.len() as i32, y, s, c);
}

/// The magic-eye tuning tube: a green fan whose dark wedge closes as the
/// signal gets stronger (`s` 0..256).
pub fn magic_eye(s: i32, flicker: i32) {
    let (cx, cy) = EYE;
    // shadow half-angle in 1/64 turns: 10 (open) .. 1 (tuned)
    let shadow = 1 + (9 * (256 - s)) / 256;
    const SIN: [i32; 16] = [0, 25, 49, 71, 90, 106, 118, 125, 128, 125, 118, 106, 90, 71, 49, 25];
    let pt = |a: i32| {
        let a = a.rem_euclid(64);
        let s = if a < 32 { SIN[(a / 2) as usize] } else { -SIN[((a - 32) / 2) as usize] };
        let ca = (a + 16).rem_euclid(64);
        let c = if ca < 32 { SIN[(ca / 2) as usize] } else { -SIN[((ca - 32) / 2) as usize] };
        (cx + (c * 10) / 128, cy - (s * 10) / 128)
    };
    let g = (90 + flicker) as u32;
    let (core, edge) = (rgb(g / 3, g + 40, g / 2), rgb(10, 60, 24));
    // the fan from just past the shadow, all the way round (in steps of 2)
    let mut a = 16 + shadow;
    while a < 16 + 64 - shadow {
        let b = (a + 2).min(16 + 64 - shadow);
        tri([(cx, cy), pt(a), pt(b)], [core, edge, edge], ST_ADD);
        a = b;
    }
    rect(cx - 2, cy - 2, 4, 4, rgb(20, 30, 20));
}

/// The dial: backlight, scale, station marks, needle and readout.
pub fn dial(khz: i32, stations: &[i32], name: &[u8], light: u32) {
    let (x0, y0, x1, y1) = DIAL;
    let xm = (x0 + x1) / 2;
    let l = |k: u32| draw::scale(rgb(150, 92, 26), light * k / 256);
    quad([(x0, y0), (xm, y0), (x0, y1), (xm, y1)], [l(80), l(200), l(110), l(256)], ST_ADD);
    quad([(xm, y0), (x1, y0), (xm, y1), (x1, y1)], [l(200), l(80), l(256), l(110)], ST_ADD);
    let ink = rgb(52, 28, 8);
    let mut k = 550;
    while k <= 1600 {
        let x = dial_x(k);
        let h = if k % 100 == 0 { 5 } else { 2 };
        rect(x, y1 - 4 - h, 1, h, ink);
        k += 50;
    }
    for (k, s) in [(600, &b"60"[..]), (800, b"80"), (1000, b"100"), (1200, b"120"), (1400, b"140"), (1600, b"160")] {
        text(dial_x(k) - 4 * s.len() as i32 + 1, y1 - 18, s, ink);
    }
    for &s in stations {
        rect(dial_x(s) - 1, y1 - 3, 3, 2, rgb(150, 50, 10));
    }
    text(x0 + 4, y0 + 3, name, rgb(255, 214, 140));
    let mut f = [b' '; 7];
    let mut v = khz;
    for i in (0..4).rev() {
        f[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    f[4..].copy_from_slice(b"KHZ");
    text(x1 - 4 - 8 * 7, y0 + 3, &f, rgb(255, 214, 140));
    let x = dial_x(khz);
    rect(x, y0 + 11, 2, y1 - y0 - 12, rgb(210, 36, 18));
    rect(x + 2, y0 + 12, 1, y1 - y0 - 12, rgb(40, 10, 4));
}
