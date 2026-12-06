//! Double-buffered ordering tables and primitive buffers for 3D: primitives
//! are linked into the slot for their depth and the whole list goes to the
//! GPU by linked-list DMA, far to near.

use crate::draw::xy;
use crate::hw;

/// Depth slots 1..=OT_DEPTH (far = high), 0 = in front of everything (HUD).
pub const OT_DEPTH: usize = 1023;
/// Behind all depth slots (backgrounds), then the draw environment.
pub const OT_BACK: usize = OT_DEPTH + 1;
const OT_ENV: usize = OT_DEPTH + 2;
const OT_LEN: usize = OT_DEPTH + 3;
const PRIM_WORDS: usize = 24_000;

static mut OT: [[u32; OT_LEN]; 2] = [[0; OT_LEN]; 2];
static mut PRIMS: [[u32; PRIM_WORDS]; 2] = [[0; PRIM_WORDS]; 2];
static mut SCRATCH: [u32; 16] = [0; 16];

pub const ST_HALF: u32 = 0;
pub const ST_ADD: u32 = 1;
pub const ST_SUB: u32 = 2;
pub const ST_QUARTER: u32 = 3;

pub struct Frame {
    pub buf: usize,
    pos: usize,
    to_display: bool,
    /// Texture page in draw-mode words (the font's, for text).
    pub tpage: u32,
    pub polys: u32,
}

impl Frame {
    pub const fn new(tpage: u32) -> Frame {
        Frame { buf: 0, pos: 0, to_display: true, tpage, polys: 0 }
    }

    /// Clear this buffer's ordering table and set the draw environment for
    /// the buffer at VRAM y = 240 * `buf`.
    pub fn begin(&mut self, buf: usize) {
        self.begin_area(buf, 0, buf as u32 * 240, 320, 240, true);
    }

    /// Like `begin`, drawing into the VRAM rectangle (x, y, w, h) with
    /// coordinates relative to it. `to_display: false` keeps the GPU off the
    /// lines of the field being shown (480-line interlaced drawing).
    pub fn begin_area(&mut self, buf: usize, x: u32, y: u32, w: u32, h: u32, to_display: bool) {
        self.buf = buf;
        self.pos = 0;
        self.polys = 0;
        self.to_display = to_display;
        hw::clear_ot(unsafe { &mut (*core::ptr::addr_of_mut!(OT))[buf] });
        let m = self.mode(self.tpage, 0);
        let p = self.alloc(OT_ENV, 6);
        p[0] = m;
        p[1] = 0xE200_0000;
        p[2] = 0xE300_0000 | x | (y << 10);
        p[3] = 0xE400_0000 | (x + w - 1) | ((y + h - 1) << 10);
        p[4] = 0xE500_0000 | x | (y << 11);
        p[5] = 0xE600_0000;
    }

    /// Draw mode word for texture page `tpage` and semi-transparency `st`.
    pub fn mode(&self, tpage: u32, st: u32) -> u32 {
        0xE100_0000 | tpage | (1 << 9) | ((self.to_display as u32) << 10) | (st << 5)
    }

    /// A raw packet of GP0 words at slot `z` (e.g. mask-bit settings).
    pub fn words(&mut self, z: usize, w: &[u32]) {
        let p = self.alloc(z, w.len());
        p.copy_from_slice(w);
    }

    /// Gouraud-shaded textured quad: `uv` per corner, `clut` and `tpage`
    /// ids (tpage includes depth bits 7-8 and the semi mode in bits 5-6);
    /// colours modulate (0x808080 = as is).
    #[allow(clippy::too_many_arguments)]
    pub fn tquad(&mut self, z: usize, v: [u32; 4], c: [u32; 4], uv: [(u32, u32); 4], clut: u32, tpage: u32, semi: bool) {
        self.polys += 1;
        let t = |k: usize| uv[k].0 | (uv[k].1 << 8);
        let p = self.alloc(z, 12);
        p[0] = if semi { 0x3E00_0000 } else { 0x3C00_0000 } | c[0];
        p[1] = v[0];
        p[2] = (clut << 16) | t(0);
        p[3] = c[1];
        p[4] = v[1];
        p[5] = (tpage << 16) | t(1);
        p[6] = c[2];
        p[7] = v[2];
        p[8] = t(2);
        p[9] = c[3];
        p[10] = v[3];
        p[11] = t(3);
    }

    /// Reserve a packet of `n` words at slot `z`; returns its payload.
    pub fn alloc(&mut self, z: usize, n: usize) -> &mut [u32] {
        if self.pos + n + 1 > PRIM_WORDS {
            // out of room: a scratch packet that is never linked
            return unsafe { &mut (&mut *core::ptr::addr_of_mut!(SCRATCH))[..n] };
        }
        let base = self.pos;
        self.pos += n + 1;
        let prims = unsafe { &mut (*core::ptr::addr_of_mut!(PRIMS))[self.buf] };
        let ot = unsafe { &mut (*core::ptr::addr_of_mut!(OT))[self.buf] };
        let addr = unsafe { prims.as_mut_ptr().add(base) } as u32;
        prims[base] = ((n as u32) << 24) | (ot[z] & 0x00FF_FFFF);
        ot[z] = addr & 0x00FF_FFFF;
        &mut prims[base + 1..base + 1 + n]
    }

    /// Room left for about `n` more primitives.
    pub fn room(&self, n: usize) -> bool {
        self.pos + n * 10 < PRIM_WORDS
    }

    /// Send the finished list (call after the previous one has drawn).
    pub fn send(&self) {
        let ot = unsafe { &(*core::ptr::addr_of!(OT))[self.buf] };
        hw::send_list(&ot[OT_LEN - 1] as *const u32);
    }

    /// Gouraud triangle; `st` = semi-transparency mode.
    pub fn tri(&mut self, z: usize, v: [u32; 3], c: [u32; 3], st: Option<u32>) {
        self.polys += 1;
        let mw = st.map(|m| self.mode(self.tpage, m));
        let o = st.is_some() as usize;
        let p = self.alloc(z, 6 + o);
        if let Some(m) = mw {
            p[0] = m;
        }
        p[o] = if st.is_some() { 0x3200_0000 } else { 0x3000_0000 } | c[0];
        p[o + 1] = v[0];
        p[o + 2] = c[1];
        p[o + 3] = v[1];
        p[o + 4] = c[2];
        p[o + 5] = v[2];
    }

    /// Gouraud quad (corners 0 1 / 2 3).
    pub fn quad(&mut self, z: usize, v: [u32; 4], c: [u32; 4], st: Option<u32>) {
        self.polys += 1;
        let mw = st.map(|m| self.mode(self.tpage, m));
        let o = st.is_some() as usize;
        let p = self.alloc(z, 8 + o);
        if let Some(m) = mw {
            p[0] = m;
        }
        p[o] = if st.is_some() { 0x3A00_0000 } else { 0x3800_0000 } | c[0];
        for k in 0..3 {
            p[o + 1 + 2 * k] = v[k];
            p[o + 2 + 2 * k] = c[k + 1];
        }
        p[o + 7] = v[3];
    }

    /// Rectangle in screen space.
    #[allow(clippy::too_many_arguments)]
    pub fn rect(&mut self, z: usize, x: i32, y: i32, w: i32, h: i32, c: u32, st: Option<u32>) {
        let mw = st.map(|m| self.mode(self.tpage, m));
        let o = st.is_some() as usize;
        let p = self.alloc(z, 3 + o);
        if let Some(m) = mw {
            p[0] = m;
        }
        p[o] = if st.is_some() { 0x6200_0000 } else { 0x6000_0000 } | c;
        p[o + 1] = xy(x, y);
        p[o + 2] = xy(w, h);
    }

    /// A soft additive glow: a diamond of radius `r` fading out from `c`.
    pub fn glow(&mut self, z: usize, x: i32, y: i32, r: i32, c: u32) {
        let o = xy(x, y);
        let pts = [xy(x - r, y), xy(x, y - r), xy(x + r, y), xy(x, y + r)];
        for k in 0..4 {
            self.tri(z, [o, pts[k], pts[(k + 1) % 4]], [c, 0, 0], Some(ST_ADD));
        }
    }

    /// Text in front of everything, with the shared font (8x8 glyphs).
    pub fn text(&mut self, x: i32, y: i32, s: &[u8], c: u32) {
        let (tpage, clut) = crate::draw::font_ids();
        let m = (c >> 1) & 0x7F_7F7F;
        // a slot's packets run last-linked first: glyphs before the mode
        // word, shadows after their glyphs
        let mut cx = x;
        for &ch in s {
            let g = crate::font::glyph(ch);
            if g != 0 {
                let i = g - 1;
                let (u, v) = ((i % 16) * 8, (i / 16) * 8);
                for (d, col) in [(0, m), (1, 0x04_0404)] {
                    let p = self.alloc(0, 3);
                    p[0] = 0x7400_0000 | col;
                    p[1] = xy(cx + d, y + d);
                    p[2] = (clut << 16) | u | (v << 8);
                }
            }
            cx += 8;
        }
        let m = self.mode(tpage, 0);
        let p = self.alloc(0, 1);
        p[0] = m;
    }

    /// Text scaled up `k` times with a shadow, for titles.
    pub fn big_text(&mut self, x: i32, y: i32, s: &[u8], c: u32, k: i32) {
        let (tpage, clut) = crate::draw::font_ids();
        let m = (c >> 1) & 0x7F_7F7F;
        let mut cx = x;
        for &ch in s {
            let g = crate::font::glyph(ch);
            if g != 0 {
                let i = g - 1;
                let (u, v) = ((i % 16) * 8, (i / 16) * 8);
                let uv = [(u, v), (u + 8, v), (u, v + 8), (u + 8, v + 8)];
                // linked glyph first, so the shadow is drawn under it
                for (d, col) in [(0, m), (k, 0x04_0404)] {
                    let (x0, y0, w) = (cx + d, y + d, 8 * k);
                    self.tquad(0, [xy(x0, y0), xy(x0 + w, y0), xy(x0, y0 + w), xy(x0 + w, y0 + w)], [col; 4], uv, clut, tpage, false);
                }
            }
            cx += 8 * k;
        }
    }

    /// Text centred on the screen.
    pub fn text_c(&mut self, y: i32, s: &[u8], c: u32) {
        self.text(160 - 4 * s.len() as i32, y, s, c);
    }
}

/// Depth (GTE units) to an ordering-table slot.
pub fn slot(z: i32, shift: u32) -> usize {
    ((z >> shift) as usize).clamp(1, OT_DEPTH)
}
