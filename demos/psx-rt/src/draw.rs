//! Immediate-mode GPU drawing (GP0 writes): fills, VRAM-to-VRAM copies,
//! lines and polylines, gouraud/semi-transparent/textured shapes and sprite
//! text with the shared pixel font.

use crate::hw::{self, gp0, gp0_cmd, gp0_raw};

static mut FONT_TPAGE: u32 = 10;
static mut FONT_CLUT: u32 = 480 << 6;

fn font_tpage() -> u32 {
    unsafe { FONT_TPAGE }
}
fn font_clut() -> u32 {
    unsafe { FONT_CLUT }
}

/// The font's texture page and CLUT id (for drawing text in a packet list).
pub fn font_ids() -> (u32, u32) {
    (font_tpage(), font_clut())
}

pub const ST_HALF: u32 = 0;
pub const ST_ADD: u32 = 1;
pub const ST_SUB: u32 = 2;

pub fn xy(x: i32, y: i32) -> u32 {
    (x as u32 & 0xFFFF) | ((y as u32) << 16)
}

/// Upload the font (4-bit, 16 glyphs per row) at VRAM (`x`, 0) (x a
/// multiple of 64) and its CLUT at (0, `clut_y`).
pub fn init(x: u32, clut_y: u32) {
    unsafe {
        FONT_TPAGE = x / 64;
        FONT_CLUT = clut_y << 6;
    }
    static mut TEX: [u32; 512] = [0; 512];
    let tex = unsafe { &mut *core::ptr::addr_of_mut!(TEX) };
    for (g, rows) in crate::font::FONT.iter().enumerate() {
        let (u0, v0) = ((g % 16) * 8, (g / 16) * 8);
        for (r, bits) in rows.iter().enumerate() {
            for c in 0..5 {
                if bits & (0x10 >> c) != 0 {
                    let (u, v) = (u0 + 1 + c, v0 + r);
                    let i = v * 128 + u;
                    tex[i / 8] |= 1 << ((i % 8) * 4);
                }
            }
        }
    }
    hw::upload(x, 0, 32, 32, tex);
    let clut = [0x8000_0000u32 | 0x7FFF << 16, 0, 0, 0, 0, 0, 0, 0];
    hw::upload(0, clut_y, 16, 1, &clut);
}

/// Start drawing into buffer `buf` (y = 240 * buf).
pub fn begin(buf: u32) {
    area(0, buf * 240, 320, 240);
}

/// Draw into the VRAM rectangle (x, y, w, h); coordinates become relative to it.
pub fn area(x: u32, y: u32, w: u32, h: u32) {
    gp0(0xE100_0000 | font_tpage() | (1 << 9) | (1 << 10));
    gp0(0xE200_0000);
    gp0(0xE300_0000 | x | (y << 10));
    gp0(0xE400_0000 | (x + w - 1) | ((y + h - 1) << 10));
    gp0(0xE500_0000 | x | (y << 11));
    gp0(0xE600_0000);
}

/// Fill a rectangle in absolute VRAM coordinates (x, w multiples of 16).
pub fn fill(x: u32, y: u32, w: u32, h: u32, c: u32) {
    gp0_cmd(&[0x0200_0000 | c, (y << 16) | x, (h << 16) | w]);
}

/// Copy a VRAM rectangle (absolute coordinates).
pub fn copy(sx: u32, sy: u32, dx: u32, dy: u32, w: u32, h: u32) {
    gp0_cmd(&[0x8000_0000, (sy << 16) | sx, (dy << 16) | dx, (h << 16) | w]);
}

pub fn rect(x: i32, y: i32, w: i32, h: i32, c: u32) {
    gp0_cmd(&[0x6000_0000 | c, xy(x, y), xy(w, h)]);
}

pub fn rect_st(x: i32, y: i32, w: i32, h: i32, c: u32, mode: u32) {
    gp0(0xE100_0000 | font_tpage() | (1 << 9) | (1 << 10) | (mode << 5));
    gp0_cmd(&[0x6200_0000 | c, xy(x, y), xy(w, h)]);
}

pub fn line(x0: i32, y0: i32, x1: i32, y1: i32, c: u32) {
    gp0_cmd(&[0x4000_0000 | c, xy(x0, y0), xy(x1, y1)]);
}

/// Mono polyline through `pts` (terminated with the 0x5555_5555 marker); a
/// single point is drawn as a dot.
pub fn polyline(mut pts: impl Iterator<Item = (i32, i32)>, c: u32) {
    let Some((x0, y0)) = pts.next() else { return };
    gp0_cmd(&[0x4800_0000 | c, xy(x0, y0)]);
    let mut n = 1;
    for (x, y) in pts {
        gp0_raw(xy(x, y));
        n += 1;
    }
    if n == 1 {
        gp0_raw(xy(x0, y0)); // a polyline needs two vertices
    }
    gp0_raw(0x5555_5555);
}

/// Additive gouraud quad (corners 0 1 / 2 3).
pub fn gquad_add(v: [(i32, i32); 4], c: [u32; 4]) {
    gp0(0xE100_0000 | font_tpage() | (1 << 9) | (1 << 10) | (ST_ADD << 5));
    gp0_cmd(&[0x3A00_0000 | c[0], xy(v[0].0, v[0].1), c[1], xy(v[1].0, v[1].1), c[2], xy(v[2].0, v[2].1), c[3], xy(v[3].0, v[3].1)]);
}

/// Textured quad (corners 0 1 / 2 3) from a 15-bit texture page at VRAM
/// x = `tpage` * 64; `uv` per corner. `c` modulates (0x808080 = as-is).
pub fn tquad15(v: [(i32, i32); 4], uv: [(u32, u32); 4], tpage: u32, c: u32) {
    let t = |k: usize| uv[k].0 | (uv[k].1 << 8);
    gp0_cmd(&[
        0x2C00_0000 | c,
        xy(v[0].0, v[0].1),
        t(0),
        xy(v[1].0, v[1].1),
        ((tpage | (2 << 7)) << 16) | t(1),
        xy(v[2].0, v[2].1),
        t(2),
        xy(v[3].0, v[3].1),
        t(3),
    ]);
}

/// Semi-transparency mode (ST_*) for following untextured primitives.
pub fn blend(mode: u32) {
    gp0(0xE100_0000 | font_tpage() | (1 << 9) | (1 << 10) | (mode << 5));
}

/// Mask bit: `set` marks every pixel drawn from now on; `check` stops
/// drawing over marked pixels.
pub fn mask(set: bool, check: bool) {
    gp0(0xE600_0000 | set as u32 | (check as u32) << 1);
}

/// Gouraud triangle, semi-transparent in `mode`.
pub fn tri_st(v: [(i32, i32); 3], c: [u32; 3], mode: u32) {
    blend(mode);
    gp0_cmd(&[0x3200_0000 | c[0], xy(v[0].0, v[0].1), c[1], xy(v[1].0, v[1].1), c[2], xy(v[2].0, v[2].1)]);
}

/// Opaque gouraud triangle.
pub fn tri(v: [(i32, i32); 3], c: [u32; 3]) {
    gp0_cmd(&[0x3000_0000 | c[0], xy(v[0].0, v[0].1), c[1], xy(v[1].0, v[1].1), c[2], xy(v[2].0, v[2].1)]);
}

/// Gouraud quad (corners 0 1 / 2 3), semi-transparent in `mode`.
pub fn quad_st(v: [(i32, i32); 4], c: [u32; 4], mode: u32) {
    blend(mode);
    gp0_cmd(&[
        0x3A00_0000 | c[0], xy(v[0].0, v[0].1), c[1], xy(v[1].0, v[1].1),
        c[2], xy(v[2].0, v[2].1), c[3], xy(v[3].0, v[3].1),
    ]);
}

/// Gouraud line, semi-transparent in `mode`.
pub fn line_st(a: (i32, i32), b: (i32, i32), ca: u32, cb: u32, mode: u32) {
    blend(mode);
    gp0_cmd(&[0x5200_0000 | ca, xy(a.0, a.1), cb, xy(b.0, b.1)]);
}

/// A soft additive glow: a diamond of radius `r` fading out from `c`.
pub fn glow(x: i32, y: i32, r: i32, c: u32) {
    for (a, b) in [((x - r, y), (x, y - r)), ((x, y - r), (x + r, y)), ((x + r, y), (x, y + r)), ((x, y + r), (x - r, y))] {
        tri_st([(x, y), a, b], [c, 0, 0], ST_ADD);
    }
}

/// Text (8x8 glyphs) with a drop shadow. Colours are 0xBBGGRR.
pub fn text(x: i32, y: i32, s: &[u8], c: u32) {
    gp0(0xE100_0000 | font_tpage() | (1 << 9) | (1 << 10));
    let c = (c >> 1) & 0x7F_7F7F; // texture modulation: 0x80 = as-is
    let mut cx = x;
    for &ch in s {
        let g = crate::font::glyph(ch);
        if g != 0 {
            let i = g - 1;
            let (u, v) = ((i % 16) * 8, (i / 16) * 8);
            for (d, col) in [(1, 0x08_0808u32), (0, c)] {
                gp0_cmd(&[0x7400_0000 | col, xy(cx + d, y + d), (font_clut() << 16) | u | (v << 8)]);
            }
        }
        cx += 8;
    }
}

pub const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

pub fn scale(c: u32, k: u32) -> u32 {
    // k in 0..256
    let ch = |s: u32| ((((c >> s) & 0xFF) * k / 256).min(255)) << s;
    ch(0) | ch(8) | ch(16)
}
