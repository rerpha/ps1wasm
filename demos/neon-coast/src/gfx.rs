//! Rendering back end: double-buffered ordering tables and primitive buffers,
//! procedurally generated 4-bit textures and CLUTs, primitive emitters and a
//! bitmap font.

use crate::gte::SV;
use crate::hw;
use crate::math::rgb;

// ---------------------------------------------------------------- OT layout

/// Object slots are 1..=OT_OBJ (z-sorted), 0 is the HUD.
pub const OT_OBJ: usize = 2047;
pub const OT_DECAL: usize = OT_OBJ + 1; // shadows, markers on the ground
pub const OT_GROUND: usize = OT_OBJ + 2;
pub const OT_SKY2: usize = OT_OBJ + 3; // sun, moon, stars
pub const OT_SKY: usize = OT_OBJ + 4;
pub const OT_ENV: usize = OT_OBJ + 5; // draw environment, runs first
pub const OT_LEN: usize = OT_OBJ + 6;
const PRIM_WORDS: usize = 40_000;

static mut OT: [[u32; OT_LEN]; 2] = [[0; OT_LEN]; 2];
static mut PRIMS: [[u32; PRIM_WORDS]; 2] = [[0; PRIM_WORDS]; 2];

pub struct Frame {
    pub buf: usize,
    pos: usize,
    pub polys: u32,
}

/// Texture page with all textures (4-bit, VRAM x=512, y=0).
pub const TPAGE: u32 = 8;
pub const DITHER: u32 = 1 << 9;
pub const DRAW_DISPLAY: u32 = 1 << 10;

/// Semi-transparency modes.
pub const ST_HALF: u32 = 0;
pub const ST_ADD: u32 = 1;
pub const ST_SUB: u32 = 2;

impl Frame {
    pub fn new() -> Frame {
        Frame { buf: 0, pos: 0, polys: 0 }
    }

    fn ot(&mut self) -> &mut [u32; OT_LEN] {
        unsafe { &mut (*core::ptr::addr_of_mut!(OT))[self.buf] }
    }

    pub fn begin(&mut self) {
        self.pos = 0;
        self.polys = 0;
        let ot = self.ot();
        hw::clear_ot(ot);
    }

    pub fn full(&self) -> bool {
        self.pos + 64 > PRIM_WORDS
    }

    /// Reserve a packet of `n` words at OT slot `z`; returns the payload.
    pub fn alloc(&mut self, z: usize, n: usize) -> &mut [u32] {
        if self.pos + n + 1 > PRIM_WORDS {
            // out of space: hand back a scratch packet that is never linked
            static mut SCRATCH: [u32; 64] = [0; 64];
            return unsafe { &mut (&mut *core::ptr::addr_of_mut!(SCRATCH))[..n] };
        }
        let base = self.pos;
        self.pos += n + 1;
        let prims = unsafe { &mut (*core::ptr::addr_of_mut!(PRIMS))[self.buf] };
        let addr = unsafe { prims.as_mut_ptr().add(base) } as u32;
        let ot = unsafe { &mut (*core::ptr::addr_of_mut!(OT))[self.buf] };
        prims[base] = ((n as u32) << 24) | (ot[z] & 0x00FF_FFFF);
        ot[z] = addr & 0x00FF_FFFF;
        &mut prims[base + 1..base + 1 + n]
    }

    /// Draw environment for the back buffer + texpage defaults; placed so it
    /// is executed first.
    pub fn env(&mut self) {
        let y = (self.buf as u32) * 240;
        let p = self.alloc(OT_ENV, 5);
        p[0] = 0xE100_0000 | TPAGE | DITHER | DRAW_DISPLAY;
        p[1] = 0xE300_0000 | (y << 10);
        p[2] = 0xE400_0000 | 319 | ((y + 239) << 10);
        p[3] = 0xE500_0000 | (y << 11);
        p[4] = 0xE600_0000;
    }

    pub fn head(&mut self) -> *const u32 {
        let ot = self.ot();
        &ot[OT_LEN - 1] as *const u32
    }

    // ------------------------------------------------------------ primitives

    /// Flat-colour sprite/rectangle in screen space.
    pub fn rect(&mut self, z: usize, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let p = self.alloc(z, 3);
        p[0] = 0x6000_0000 | c;
        p[1] = xy(x, y);
        p[2] = xy(w, h);
    }

    /// Semi-transparent rectangle (mode set with an E1 word in the packet).
    pub fn rect_st(&mut self, z: usize, x: i32, y: i32, w: i32, h: i32, c: u32, mode: u32) {
        let p = self.alloc(z, 4);
        p[0] = 0xE100_0000 | TPAGE | DITHER | DRAW_DISPLAY | (mode << 5);
        p[1] = 0x6200_0000 | c;
        p[2] = xy(x, y);
        p[3] = xy(w, h);
    }

    /// Gouraud quad (corners in Z order: 0 1 / 2 3), optionally semi-transparent.
    pub fn gquad(&mut self, z: usize, v: [u32; 4], c: [u32; 4], st: Option<u32>) {
        self.polys += 1;
        let (n, o) = if st.is_some() { (9, 1) } else { (8, 0) };
        let p = self.alloc(z, n);
        if let Some(m) = st {
            p[0] = 0xE100_0000 | TPAGE | DITHER | DRAW_DISPLAY | (m << 5);
        }
        let cmd = if st.is_some() { 0x3A00_0000 } else { 0x3800_0000 };
        p[o] = cmd | c[0];
        p[o + 1] = v[0];
        p[o + 2] = c[1];
        p[o + 3] = v[1];
        p[o + 4] = c[2];
        p[o + 5] = v[2];
        p[o + 6] = c[3];
        p[o + 7] = v[3];
    }

    pub fn gtri(&mut self, z: usize, v: [u32; 3], c: [u32; 3], st: Option<u32>) {
        self.polys += 1;
        let (n, o) = if st.is_some() { (7, 1) } else { (6, 0) };
        let p = self.alloc(z, n);
        if let Some(m) = st {
            p[0] = 0xE100_0000 | TPAGE | DITHER | DRAW_DISPLAY | (m << 5);
        }
        let cmd = if st.is_some() { 0x3200_0000 } else { 0x3000_0000 };
        p[o] = cmd | c[0];
        p[o + 1] = v[0];
        p[o + 2] = c[1];
        p[o + 3] = v[1];
        p[o + 4] = c[2];
        p[o + 5] = v[2];
    }

    /// Textured gouraud quad with explicit per-corner texel coordinates
    /// (relative to the repeating 32x32 cell, 0..255).
    #[allow(clippy::too_many_arguments)]
    pub fn tquad_uv(&mut self, z: usize, v: [u32; 4], c: [u32; 4], cell: u32, uv: [u32; 4], clut: u32, fog: Option<[u32; 4]>) {
        self.polys += 1;
        let n = if fog.is_some() { 22 } else { 13 };
        let p = self.alloc(z, n);
        let (u0, v0) = (cell * 32, 0);
        p[0] = 0xE200_0000 | 0x1C | (0x1C << 5) | ((u0 >> 3) << 10) | ((v0 >> 3) << 15);
        let t = |k: usize| uv[k];
        p[1] = 0x3C00_0000 | c[0];
        p[2] = v[0];
        p[3] = (clut << 16) | t(0);
        p[4] = c[1];
        p[5] = v[1];
        p[6] = (TPAGE << 16) | t(1);
        p[7] = c[2];
        p[8] = v[2];
        p[9] = t(2);
        p[10] = c[3];
        p[11] = v[3];
        p[12] = t(3);
        if let Some(f) = fog {
            p[13] = 0xE100_0000 | TPAGE | DITHER | DRAW_DISPLAY | (ST_ADD << 5);
            p[14] = 0x3A00_0000 | f[0];
            p[15] = v[0];
            p[16] = f[1];
            p[17] = v[1];
            p[18] = f[2];
            p[19] = v[2];
            p[20] = f[3];
            p[21] = v[3];
        }
    }

    // ------------------------------------------------------------ text

    /// Draw text with 8x8 glyphs at scale 1 (sprites) with a drop shadow.
    pub fn text(&mut self, x: i32, y: i32, s: &[u8], c: u32) {
        let c = half(c);
        let mut cx = x;
        for &ch in s {
            let g = glyph(ch);
            if g != 0 {
                let (u, v) = glyph_uv(g);
                for (dx, col) in [(0, c), (1, 0x10_1010)] {
                    let p = self.alloc(0, 3);
                    p[0] = 0x7400_0000 | col;
                    p[1] = xy(cx + dx, y + dx);
                    p[2] = (CLUT_FONT << 16) | u | (v << 8);
                }
            }
            cx += 8;
        }
    }

    /// Text scaled to `s` pixels per glyph with a vertical colour gradient.
    pub fn big_text(&mut self, x: i32, y: i32, s: i32, txt: &[u8], top: u32, bot: u32) {
        let (top, bot) = (half(top), half(bot));
        let mut cx = x;
        for &ch in txt {
            let g = glyph(ch);
            if g != 0 {
                let (u, v) = glyph_uv(g);
                for (d, ct, cb) in [(0, top, bot), (s / 8, 0x10_0818, 0x10_0818)] {
                    let p = self.alloc(0, 12);
                    p[0] = 0x3C00_0000 | ct;
                    p[1] = xy(cx + d, y + d);
                    p[2] = (CLUT_FONT << 16) | u | (v << 8);
                    p[3] = ct;
                    p[4] = xy(cx + s + d, y + d);
                    p[5] = (TPAGE << 16) | (u + 8) | (v << 8);
                    p[6] = cb;
                    p[7] = xy(cx + d, y + s + d);
                    p[8] = u | ((v + 8) << 8);
                    p[9] = cb;
                    p[10] = xy(cx + s + d, y + s + d);
                    p[11] = (u + 8) | ((v + 8) << 8);
                }
            }
            cx += s;
        }
    }

    /// The text-drawing texture state; must be queued after all HUD text so it
    /// runs before it.
    pub fn hud_state(&mut self) {
        let p = self.alloc(0, 2);
        p[0] = 0xE100_0000 | TPAGE | DITHER | DRAW_DISPLAY;
        p[1] = 0xE200_0000;
    }
}

/// Texture modulation: 0x80 = texel as-is, so full-range colours are halved
/// (the font texel is white).
fn half(c: u32) -> u32 {
    (c >> 1) & 0x7F_7F7F
}

pub fn xy(x: i32, y: i32) -> u32 {
    (x as u32 & 0xFFFF) | ((y as u32) << 16)
}

pub fn sx(v: &SV) -> i32 {
    v.xy as i16 as i32
}
pub fn sy(v: &SV) -> i32 {
    (v.xy >> 16) as i16 as i32
}

/// Screen-space signed area (positive = clockwise on screen = front face).
pub fn cross(a: &SV, b: &SV, c: &SV) -> i32 {
    (sx(b) - sx(a)) * (sy(c) - sy(a)) - (sy(b) - sy(a)) * (sx(c) - sx(a))
}

/// `fits` for four vertices, without iterators.
pub fn fits4(a: &SV, b: &SV, c: &SV, d: &SV) -> bool {
    let (ax, bx, cx, dx) = (sx(a), sx(b), sx(c), sx(d));
    let (ay, by, cy, dy) = (sy(a), sy(b), sy(c), sy(d));
    let x0 = ax.min(bx).min(cx.min(dx));
    let x1 = ax.max(bx).max(cx.max(dx));
    let y0 = ay.min(by).min(cy.min(dy));
    let y1 = ay.max(by).max(cy.max(dy));
    x1 - x0 < 1000 && y1 - y0 < 500 && x1 >= 0 && x0 < 320 && y1 >= 0 && y0 < 240
}

/// True if the quad's screen bounding box is small enough for the GPU.
pub fn fits(v: &[&SV]) -> bool {
    let (mut x0, mut x1, mut y0, mut y1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for p in v {
        let (x, y) = (sx(p), sy(p));
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    x1 - x0 < 1000 && y1 - y0 < 500 && x1 >= 0 && x0 < 320 && y1 >= 0 && y0 < 240
}

pub fn ot_z(z: i32) -> usize {
    ((z >> 2) as usize).clamp(1, OT_OBJ)
}

// ---------------------------------------------------------------- textures

/// Texture cells on row 0 of the page (32x32 texels each).
pub mod tex {
    pub const FACADE: u32 = 0;
    pub const ROAD: u32 = 1;
    pub const CROSSING: u32 = 2;
    pub const SIDEWALK: u32 = 3;
    pub const GRASS: u32 = 4;
    pub const SAND: u32 = 5;
    pub const ROOF: u32 = 6;
    pub const FACADE2: u32 = 7;
}

/// CLUT ids: VRAM (0, 480 + n) for n in 0..16.
pub fn clut_id(n: u32) -> u32 {
    (480 + n) << 6
}
pub const CLUT_ROAD: u32 = (480 + 8) << 6;
pub const CLUT_SIDEWALK: u32 = (480 + 9) << 6;
pub const CLUT_GRASS: u32 = (480 + 10) << 6;
pub const CLUT_SAND: u32 = (480 + 11) << 6;
pub const CLUT_ROOF: u32 = (480 + 12) << 6;
pub const CLUT_FONT: u32 = (480 + 13) << 6;

/// 15-bit colour from 8-bit components (bit 15 set so black isn't transparent).
pub const fn c15(r: u32, g: u32, b: u32) -> u16 {
    ((r >> 3) | ((g >> 3) << 5) | ((b >> 3) << 10) | 0x8000) as u16
}

const PAGE_W: usize = 256; // texels
const PAGE_H: usize = 256;
static mut PAGE: [u32; PAGE_W * PAGE_H / 8] = [0; PAGE_W * PAGE_H / 8];

fn put(u: usize, v: usize, idx: u32) {
    let i = v * PAGE_W + u;
    unsafe {
        let p = &mut (*core::ptr::addr_of_mut!(PAGE))[i / 8];
        let sh = (i % 8) * 4;
        *p = (*p & !(0xF << sh)) | ((idx & 0xF) << sh);
    }
}

fn noise(u: usize, v: usize, s: u32) -> u32 {
    crate::math::hash(u as i32, v as i32, s) >> 24
}

fn gen_cell(cell: u32, f: impl Fn(usize, usize) -> u32) {
    let u0 = (cell * 32) as usize;
    for v in 0..32 {
        for u in 0..32 {
            put(u0 + u, v, f(u, v));
        }
    }
}

/// Build every texture and the static CLUTs, upload them to VRAM.
pub fn init_textures() {
    // Facade: 2x2 windows per cell. 1 wall, 2 wall shade, 3 frame, 4..7 glass
    // variants, 8 glass highlight, 9 balcony/ledge
    let facade = |u: usize, v: usize, alt: bool| -> u32 {
        let (wu, wv) = (u % 16, v % 16);
        let glass = [4u32, 5, 6, 7][(u / 16) + 2 * (v / 16)];
        if wv >= 14 {
            return 9; // floor ledge
        }
        if alt {
            // tall art-deco windows
            if (3..13).contains(&wu) && (2..14).contains(&wv) {
                if wu == 3 || wu == 12 || wv == 2 { return 3; }
                if wu == 8 { return 3; }
                return if wu + wv < 9 { 8 } else { glass };
            }
        } else if (2..14).contains(&wu) && (3..12).contains(&wv) {
            if wu == 2 || wu == 13 || wv == 3 || wv == 11 { return 3; }
            return if wu < 5 && wv < 6 { 8 } else { glass };
        }
        if noise(u, v, 1) < 30 { 2 } else { 1 }
    };
    gen_cell(tex::FACADE, |u, v| facade(u, v, false));
    gen_cell(tex::FACADE2, |u, v| facade(u, v, true));
    // Road (runs along v): asphalt, dashed centre line, edge lines
    gen_cell(tex::ROAD, |u, v| {
        if (15..17).contains(&u) && v < 16 { return 4; }
        if u == 1 || u == 30 { return 5; }
        let n = noise(u, v, 2);
        if n < 40 { 2 } else if n > 220 { 3 } else { 1 }
    });
    // Intersection with zebra crossings around the edge
    gen_cell(tex::CROSSING, |u, v| {
        let edge = u < 5 || u > 26 || v < 5 || v > 26;
        let corner = (u < 5 || u > 26) && (v < 5 || v > 26);
        if edge && !corner {
            let along = if u < 5 || u > 26 { v } else { u };
            if along % 4 < 2 { return 5; }
        }
        let n = noise(u, v, 3);
        if n < 40 { 2 } else if n > 220 { 3 } else { 1 }
    });
    gen_cell(tex::SIDEWALK, |u, v| {
        if u % 16 == 0 || v % 16 == 0 { return 2; }
        if noise(u, v, 4) < 50 { 3 } else { 1 }
    });
    gen_cell(tex::GRASS, |u, v| {
        let n = noise(u, v, 5);
        if n < 60 { 2 } else if n > 200 { 3 } else { 1 }
    });
    gen_cell(tex::SAND, |u, v| {
        let n = noise(u, v, 6);
        if n < 50 { 2 } else if n > 230 { 3 } else { 1 }
    });
    gen_cell(tex::ROOF, |u, v| {
        if u == 0 || v == 0 { return 3; }
        if (20..27).contains(&u) && (6..13).contains(&v) { return if u == 20 || v == 6 { 3 } else { 4 }; }
        if noise(u, v, 7) < 70 { 2 } else { 1 }
    });
    // Font on rows 128.. (16 glyphs per row, 8x8)
    for (g, rows) in FONT.iter().enumerate() {
        let (u0, v0) = glyph_uv(g as u32 + 1);
        for (r, bits) in rows.iter().enumerate() {
            for c in 0..5 {
                if bits & (0x10 >> c) != 0 {
                    put(u0 as usize + 1 + c, v0 as usize + r, 1);
                }
            }
        }
    }
    hw::upload(512, 0, 64, 256, unsafe { &*core::ptr::addr_of!(PAGE) });

    // static CLUTs (rows 8..16)
    let mut cl = [0u32; 8 * 8];
    let mut set = |row: usize, cols: &[u16]| {
        for (i, &c) in cols.iter().enumerate() {
            let w = &mut cl[row * 8 + i / 2];
            if i % 2 == 0 { *w = (*w & 0xFFFF_0000) | c as u32 } else { *w = (*w & 0xFFFF) | ((c as u32) << 16) }
        }
    };
    set(0, &[0, c15(70, 70, 78), c15(58, 58, 66), c15(84, 84, 92), c15(240, 200, 40), c15(220, 220, 220)]);
    set(1, &[0, c15(196, 188, 176), c15(150, 144, 136), c15(180, 172, 160)]);
    set(2, &[0, c15(60, 150, 60), c15(44, 120, 48), c15(90, 176, 70)]);
    set(3, &[0, c15(232, 212, 160), c15(214, 190, 136), c15(250, 236, 196)]);
    set(4, &[0, c15(120, 116, 112), c15(100, 96, 94), c15(60, 58, 58), c15(150, 150, 156)]);
    set(5, &[0, c15(255, 255, 255)]);
    hw::upload(0, 488, 16, 8, &cl);
}

/// Building CLUT for a style, updated every frame for the time of day.
/// `amb` 0..256 darkens walls, `night` 0..256 lights windows.
pub fn upload_style_cluts(amb: i32, night: i32, sky: u32) {
    let mut cl = [0u32; 8 * 8];
    for (s, wall) in STYLES.iter().enumerate() {
        let shade = |c: u32, k: i32| {
            let c = crate::math::scale_rgb(c, k * amb >> 8);
            c15(c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF)
        };
        let warm = rgb(255, 214, 120);
        let glass_day = crate::math::lerp_rgb(rgb(70, 110, 150), sky, 96);
        let lit = |on: bool| {
            let day = crate::math::scale_rgb(glass_day, amb);
            let c = if on { crate::math::lerp_rgb(day, warm, night) } else { crate::math::lerp_rgb(day, rgb(16, 20, 40), night) };
            c15(c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF)
        };
        // which glass variants are lit at night depends on the style
        let pat = [0b1001u32, 0b0110, 0b1011, 0b0101, 0b1101, 0b0011, 0b1110, 0b1010][s];
        let cols = [
            0,
            shade(wall.0, 256),
            shade(wall.0, 200),
            shade(wall.1, 256),
            lit(pat & 1 != 0),
            lit(pat & 2 != 0),
            lit(pat & 4 != 0),
            lit(pat & 8 != 0),
            {
                let c = crate::math::lerp_rgb(crate::math::scale_rgb(rgb(200, 220, 240), amb), warm, night / 2);
                c15(c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF)
            },
            shade(wall.1, 220),
        ];
        for (i, &c) in cols.iter().enumerate() {
            let w = &mut cl[s * 8 + i / 2];
            if i % 2 == 0 { *w = (*w & 0xFFFF_0000) | c as u32 } else { *w = (*w & 0xFFFF) | ((c as u32) << 16) }
        }
    }
    hw::upload(0, 480, 16, 8, &cl);
}

/// Building styles: (wall, trim) — pastel coastal art-deco palette.
pub const STYLES: [(u32, u32); 8] = [
    (rgb(244, 170, 190), rgb(255, 240, 245)), // flamingo pink
    (rgb(120, 214, 206), rgb(240, 255, 250)), // aqua
    (rgb(240, 236, 224), rgb(120, 200, 220)), // white + teal
    (rgb(236, 204, 150), rgb(190, 120, 90)),  // sand
    (rgb(190, 170, 230), rgb(250, 240, 255)), // lavender
    (rgb(170, 226, 170), rgb(250, 255, 240)), // mint
    (rgb(150, 160, 176), rgb(70, 80, 96)),    // glass-tower grey
    (rgb(250, 190, 140), rgb(255, 250, 230)), // peach
];

// ---------------------------------------------------------------- font

fn glyph(ch: u8) -> u32 {
    let ch = ch.to_ascii_uppercase();
    if (33..=95).contains(&ch) { (ch - 32) as u32 } else { 0 }
}

fn glyph_uv(g: u32) -> (u32, u32) {
    let i = g - 1;
    ((i % 16) * 8, 128 + (i / 16) * 8)
}

/// 5x7 glyphs for ASCII 33..95 (original pixel font).
static FONT: [[u8; 7]; 63] = [
    [4, 4, 4, 4, 4, 0, 4],             // !
    [10, 10, 0, 0, 0, 0, 0],           // "
    [10, 31, 10, 10, 31, 10, 0],       // #
    [4, 15, 20, 14, 5, 30, 4],         // $
    [25, 26, 2, 4, 8, 11, 19],         // %
    [12, 18, 12, 13, 18, 18, 13],      // &
    [4, 4, 0, 0, 0, 0, 0],             // '
    [2, 4, 8, 8, 8, 4, 2],             // (
    [8, 4, 2, 2, 2, 4, 8],             // )
    [0, 21, 14, 31, 14, 21, 0],        // *
    [0, 4, 4, 31, 4, 4, 0],            // +
    [0, 0, 0, 0, 6, 2, 4],             // ,
    [0, 0, 0, 31, 0, 0, 0],            // -
    [0, 0, 0, 0, 0, 6, 6],             // .
    [1, 1, 2, 4, 8, 16, 16],           // /
    [14, 17, 19, 21, 25, 17, 14],      // 0
    [4, 12, 4, 4, 4, 4, 14],           // 1
    [14, 17, 1, 6, 8, 16, 31],         // 2
    [30, 1, 1, 14, 1, 1, 30],          // 3
    [2, 6, 10, 18, 31, 2, 2],          // 4
    [31, 16, 30, 1, 1, 17, 14],        // 5
    [6, 8, 16, 30, 17, 17, 14],        // 6
    [31, 1, 2, 4, 8, 8, 8],            // 7
    [14, 17, 17, 14, 17, 17, 14],      // 8
    [14, 17, 17, 15, 1, 2, 12],        // 9
    [0, 6, 6, 0, 6, 6, 0],             // :
    [0, 6, 6, 0, 6, 2, 4],             // ;
    [2, 4, 8, 16, 8, 4, 2],            // <
    [0, 0, 31, 0, 31, 0, 0],           // =
    [8, 4, 2, 1, 2, 4, 8],             // >
    [14, 17, 1, 2, 4, 0, 4],           // ?
    [14, 17, 23, 21, 23, 16, 14],      // @
    [14, 17, 17, 31, 17, 17, 17],      // A
    [30, 17, 17, 30, 17, 17, 30],      // B
    [14, 17, 16, 16, 16, 17, 14],      // C
    [28, 18, 17, 17, 17, 18, 28],      // D
    [31, 16, 16, 30, 16, 16, 31],      // E
    [31, 16, 16, 30, 16, 16, 16],      // F
    [14, 17, 16, 23, 17, 17, 15],      // G
    [17, 17, 17, 31, 17, 17, 17],      // H
    [14, 4, 4, 4, 4, 4, 14],           // I
    [7, 2, 2, 2, 2, 18, 12],           // J
    [17, 18, 20, 24, 20, 18, 17],      // K
    [16, 16, 16, 16, 16, 16, 31],      // L
    [17, 27, 21, 21, 17, 17, 17],      // M
    [17, 17, 25, 21, 19, 17, 17],      // N
    [14, 17, 17, 17, 17, 17, 14],      // O
    [30, 17, 17, 30, 16, 16, 16],      // P
    [14, 17, 17, 17, 21, 18, 13],      // Q
    [30, 17, 17, 30, 20, 18, 17],      // R
    [15, 16, 16, 14, 1, 1, 30],        // S
    [31, 4, 4, 4, 4, 4, 4],            // T
    [17, 17, 17, 17, 17, 17, 14],      // U
    [17, 17, 17, 17, 17, 10, 4],       // V
    [17, 17, 17, 21, 21, 21, 10],      // W
    [17, 17, 10, 4, 10, 17, 17],       // X
    [17, 17, 10, 4, 4, 4, 4],          // Y
    [31, 1, 2, 4, 8, 16, 31],          // Z
    [14, 8, 8, 8, 8, 8, 14],           // [
    [16, 16, 8, 4, 2, 1, 1],           // backslash
    [14, 2, 2, 2, 2, 2, 14],           // ]
    [4, 10, 17, 0, 0, 0, 0],           // ^
    [0, 0, 0, 0, 0, 0, 31],            // _
];
