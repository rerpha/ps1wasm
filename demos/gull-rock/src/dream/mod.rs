//! Chapter V, The Keeper's Dream — a megademo epilogue.
//! After the long night and the morning's work, Ada the lighthouse keeper sleeps
//! at last, and the light turns on in her dream: six scenes, each pushing a
//! different part of the machine, to a score on all 24 SPU voices.
//!
//!  I   The Lens    GTE: a 1000-quad knot, three coloured lights (NCDS),
//!                  depth cueing, NCLIP, AVSZ4
//!  II  The Tide    GPU textures at 4, 8 and 15 bits, CLUT animation,
//!                  texture windows, all four semi-transparency modes
//!  III The Swarm   2000 particles through RTPT, drawn as sprites by DMA
//!  IV  The Storm   640x480 interlaced, the mask bit, additive lightning
//!  V   The Memory  MDEC decoding paintings into 24-bit colour
//!  VI  Dawn        all of it at once, and the credits
//!
//! The music runs from a timer interrupt (a bare-metal exception handler);
//! the scenes follow its position. No BIOS calls.


mod music;

use psx_rt::draw::{self, rgb, xy};
use psx_rt::gte::{self, cos, sin, Mat, SV, V3};
use psx_rt::hw::{self, btn, gp1};
use psx_rt::ot::{self, Frame, ST_ADD, ST_HALF, ST_QUARTER, ST_SUB};
use psx_rt::{irq, mdec, spu};

mod assets {
    include!(concat!(env!("OUT_DIR"), "/dream_assets.rs"));
}
use assets::*;

/// The dream's data file (DREAM.DAT), loaded when it starts.
static mut DATA: (*const u8, usize) = (core::ptr::null(), 0);

fn bytes(a: (usize, usize)) -> &'static [u8] {
    let (p, n) = unsafe { DATA };
    let d = unsafe { core::slice::from_raw_parts(p, n) };
    &d[a.0..a.0 + a.1]
}
fn words(a: (usize, usize)) -> &'static [u32] {
    let b = bytes(a);
    unsafe { core::slice::from_raw_parts(b.as_ptr() as *const u32, b.len() / 4) }
}

// ------------------------------------------------------------------ VRAM
// Frame buffers at (0,0) and (0,240); the font at (640,0), 4-bit water at
// (704,0), 8-bit moon at (768,0), 15-bit glass at (832,0); CLUTs on rows
// 480 (font), 481 (water), 482 (moon).

const TP_WATER: u32 = 11; // 4-bit
const TP_MOON: u32 = 12 | (1 << 7); // 8-bit
const TP_GLASS: u32 = 13 | (2 << 7); // 15-bit
const CLUT_WATER: u32 = 481 << 6;
const CLUT_MOON: u32 = 482 << 6;

fn upload_textures() {
    draw::init(640, 480);
    hw::upload(704, 0, 16, 64, words(WATER));
    hw::upload(768, 0, 32, 64, words(MOON));
    hw::upload(0, 482, 256, 1, words(MOON_CLUT));
    hw::upload(832, 0, 32, 32, words(GLASS));
}

/// Water colours rotated by `phase`, tinted by `warm` (0 night .. 256 dawn).
fn water_clut(phase: u32, warm: u32) {
    const C: [(u32, u32, u32); 15] = [
        (2, 4, 10), (3, 5, 12), (4, 7, 14), (5, 9, 16), (6, 11, 18), (8, 13, 21), (10, 16, 24), (13, 19, 26),
        (17, 23, 28), (13, 19, 26), (10, 16, 24), (8, 13, 21), (6, 11, 18), (4, 7, 14), (3, 5, 12),
    ];
    let px = |i: usize| -> u32 {
        if i == 0 {
            return 0x0421;
        }
        let (r, g, b) = C[(i - 1 + phase as usize) % 15];
        let r = (r + (r * 2 + 6) * warm / 256).min(31);
        let g = (g + g * warm / 512).min(31);
        r | (g << 5) | (b << 10)
    };
    let clut: [u32; 8] = core::array::from_fn(|k| px(2 * k) | px(2 * k + 1) << 16);
    hw::upload(0, 481, 16, 1, &clut);
}

// ------------------------------------------------------------------ helpers

fn fits(v: &[&SV]) -> bool {
    let (mut x0, mut x1, mut y0, mut y1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for s in v {
        if !s.ok() {
            return false;
        }
        x0 = x0.min(s.x());
        x1 = x1.max(s.x());
        y0 = y0.min(s.y());
        y1 = y1.max(s.y());
    }
    x1 - x0 < 1000 && y1 - y0 < 500 && x1 >= 0 && x0 < 640 && y1 >= 0 && y0 < 480
}

fn zslot(z: i32) -> usize {
    ((z >> 2).max(0) as usize + 2).min(ot::OT_DEPTH)
}

fn hash(a: i32, b: i32) -> i32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as i32
}

fn lerp(a: u32, b: u32, k: u32) -> u32 {
    let ch = |s: u32| ((((a >> s) & 0xFF) * (256 - k) + ((b >> s) & 0xFF) * k) / 256) << s;
    ch(0) | ch(8) | ch(16)
}

/// Vertical gradient behind everything.
fn backdrop(f: &mut Frame, w: i32, h: i32, top: u32, bottom: u32) {
    f.quad(ot::OT_BACK, [xy(0, 0), xy(w, 0), xy(0, h), xy(w, h)], [top, top, bottom, bottom], None);
}

// ------------------------------------------------------------------ I: lens

const SEG: usize = 100;
const SIDES: usize = 10;
static mut KNOT: [V3; SEG * SIDES] = [V3::new(0, 0, 0); SEG * SIDES];
static mut KNOT_N: [V3; SEG * SIDES] = [V3::new(0, 0, 0); SEG * SIDES];
static mut SVS: [SV; SEG * SIDES] = [SV { xy: 0, z: 0 }; SEG * SIDES];
static mut COLS: [u32; SEG * SIDES] = [0; SEG * SIDES];

/// A trefoil knot's centre line (4096 = one turn), scaled.
fn knot_point(a: i32) -> [i32; 3] {
    let r = cos(3 * a) + 2 * 4096;
    [r * cos(2 * a) / 4096 * 52 / 4096, r * sin(2 * a) / 4096 * 52 / 4096, -sin(3 * a) * 52 / 4096]
}

fn build_knot() {
    let v = unsafe { &mut *core::ptr::addr_of_mut!(KNOT) };
    let n = unsafe { &mut *core::ptr::addr_of_mut!(KNOT_N) };
    for i in 0..SEG {
        let a = (i * 4096 / SEG) as i32;
        let p = knot_point(a);
        let (p0, p1) = (knot_point(a - 8), knot_point(a + 8));
        let t = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let nn = gte::normalize([t[1], -t[0], 0]);
        let tn = gte::normalize(t);
        let (nx, ny, nz) = (nn.x as i32, nn.y as i32, nn.z as i32);
        let (tx, ty, tz) = (tn.x as i32, tn.y as i32, tn.z as i32);
        let b = [(ty * nz - tz * ny) >> 12, (tz * nx - tx * nz) >> 12, (tx * ny - ty * nx) >> 12];
        for j in 0..SIDES {
            let th = (j * 4096 / SIDES) as i32;
            let (c, s) = (cos(th), sin(th));
            let d = [(c * nx + s * b[0]) >> 12, (c * ny + s * b[1]) >> 12, (c * nz + s * b[2]) >> 12];
            v[i * SIDES + j] = V3::new(p[0] + d[0] * 24 / 4096, p[1] + d[1] * 24 / 4096, p[2] + d[2] * 24 / 4096);
            n[i * SIDES + j] = V3::new(d[0], d[1], d[2]);
        }
    }
}

fn lens(f: &mut Frame, t: i32, hud: &Hud) {
    backdrop(f, 320, 240, rgb(4, 4, 14), rgb(16, 10, 26));
    f.glow(ot::OT_BACK - 1, 160, 120, 140, rgb(24, 20, 40));
    let m = Mat::rot_y(t * 5).mul(&Mat::rot_x(t * 3)).mul(&Mat::rot_z(t * 2));
    gte::set_rot(&m);
    gte::set_trans([0, 0, 470]);
    // three coloured lights circling, in model space
    let lights: [[i32; 3]; 3] = core::array::from_fn(|k| {
        let a = t * 9 + k as i32 * 1365;
        [cos(a), sin(a * 2) / 3, sin(a)]
    });
    let mt = m.transpose();
    gte::set_light_dirs(&Mat([mt.apply(lights[0]), mt.apply(lights[1]), mt.apply(lights[2])]));
    gte::set_light_colors(&Mat([[4600, 300, 900], [700, 4200, 900], [500, 900, 4800]]));
    gte::set_ambient(10, 10, 18);
    gte::set_far_color(8, 6, 20);
    let v = unsafe { &*core::ptr::addr_of!(KNOT) };
    let n = unsafe { &*core::ptr::addr_of!(KNOT_N) };
    let s = unsafe { &mut *core::ptr::addr_of_mut!(SVS) };
    let c = unsafe { &mut *core::ptr::addr_of_mut!(COLS) };
    let mut i = 0;
    while i < v.len() {
        let last = v.len() - 1;
        let r = gte::rtpt(v[i], v[(i + 1).min(last)], v[(i + 2).min(last)]);
        for k in 0..3 {
            if i + k < v.len() {
                s[i + k] = r[k];
            }
        }
        i += 3;
    }
    for k in 0..v.len() {
        c[k] = gte::light(n[k], rgb(220, 220, 220), gte::fog(s[k].z, 420, 620));
    }
    for i in 0..SEG {
        let i2 = (i + 1) % SEG;
        for j in 0..SIDES {
            let j2 = (j + 1) % SIDES;
            let (a, b, cc, d) = (i * SIDES + j, i * SIDES + j2, i2 * SIDES + j, i2 * SIDES + j2);
            let (sa, sb, sc, sd) = (&s[a], &s[b], &s[cc], &s[d]);
            if !fits(&[sa, sb, sc, sd]) || gte::nclip(sa, sb, sc) >= 0 {
                continue;
            }
            f.quad(zslot(gte::avsz4(sa, sb, sc, sd)), [sa.xy, sb.xy, sc.xy, sd.xy], [c[a], c[b], c[cc], c[d]], None);
        }
    }
    // the lights themselves
    gte::set_rot(&Mat::IDENTITY);
    for (k, l) in lights.iter().enumerate() {
        let p = gte::rtps(V3::new(l[0] * 210 / 4096, l[1] * 210 / 4096, l[2] * 210 / 4096));
        if p.ok() {
            let col = [rgb(255, 60, 40), rgb(60, 255, 90), rgb(70, 110, 255)][k];
            f.glow(zslot(p.z), p.x(), p.y(), 4000 / p.z.max(1), col);
        }
    }
    hud.stats(f, b"QUADS/S");
}

// ------------------------------------------------------------------ II: tide

/// A view looking out over the sea from just above it.
fn sea_view(pitch: i32) -> Mat {
    Mat::rot_x(-pitch)
}

/// Texture-mapped sea: a 12x10 grid of quads under the camera, the 64x64
/// texture repeated by the texture window, its colours cycling; nearer is
/// brighter (texture modulation).
fn sea(f: &mut Frame, t: i32, view: &Mat, warm: u32) {
    gte::set_rot(view);
    gte::set_trans([0, 0, 0]);
    let mut row_prev = [SV::default(); 13];
    let mut row = [SV::default(); 13];
    let scroll = (t / 2) as u32 & 63;
    f.words(ot::OT_DEPTH, &[0xE200_0000 | 24 | (24 << 5)]); // texture window: 64x64 repeats
    for r in 0..11 {
        let z = 160 + r * 220;
        let mut k = 0;
        while k < 13 {
            let x = |c: i32| V3::new(-1320 + c.min(12) * 220, 140, z);
            let p = gte::rtpt(x(k), x(k + 1), x(k + 2));
            for m in 0..3 {
                if (k + m) < 13 {
                    row[(k + m) as usize] = p[m as usize];
                }
            }
            k += 3;
        }
        if r > 0 {
            for c in 0..12usize {
                let (a, b, cc, d) = (&row_prev[c], &row_prev[c + 1], &row[c], &row[c + 1]);
                if !fits(&[a, b, cc, d]) {
                    continue;
                }
                let shade = |s: &SV| {
                    let k = (4096 - gte::fog(s.z, 300, 2400)) as u32;
                    lerp(rgb(18, 18, 30), rgb(150 + warm / 3, 150, 160), k / 16)
                };
                let (u0, v0) = ((c as u32 * 55 + scroll) & 63, ((r as u32 - 1) * 55 + scroll / 2) & 63);
                let uv = [(u0, v0 + 55), (u0 + 55, v0 + 55), (u0, v0), (u0 + 55, v0)];
                // far row first in the quad (rows advance away from us)
                f.tquad(zslot(gte::avsz4(a, b, cc, d)), [a.xy, b.xy, cc.xy, d.xy], [shade(a), shade(b), shade(cc), shade(d)], uv, CLUT_WATER, TP_WATER, false);
            }
        }
        row_prev = row;
    }
    // undo the texture window for everything drawn nearer (runs after the sea)
    f.words(2, &[0xE200_0000]);
}

/// The 8-bit moon as a textured sprite, its streak on the water additive.
fn moon(f: &mut Frame, x: i32, y: i32, horizon: i32) {
    let m = f.mode(TP_MOON, 0);
    f.words(ot::OT_BACK - 2, &[m, 0x6480_8080, xy(x - 32, y - 32), (CLUT_MOON << 16), xy(64, 64)]);
    let g = rgb(40, 40, 50);
    f.quad(ot::OT_DEPTH - 2, [xy(x - 6, horizon), xy(x + 6, horizon), xy(x - 50, 240), xy(x + 50, 240)], [g, g, 0, 0], Some(ST_ADD));
    f.glow(ot::OT_BACK - 3, x, y, 70, rgb(30, 30, 40));
}

fn tide(f: &mut Frame, t: i32, hud: &Hud) {
    water_clut((t as u32 / 5) % 15, 0);
    backdrop(f, 320, 240, rgb(4, 6, 20), rgb(24, 30, 56));
    let horizon = 104;
    for k in 0..60 {
        let (x, y) = (hash(k, 1) % 320, hash(k, 2) % horizon);
        let tw = (hash(k, 3) + t * 40) % 4096;
        let b = (60 + sin(tw) / 64).max(0) as u32;
        f.rect(ot::OT_BACK - 1, x, y, 1, 1, rgb(b + 60, b + 60, b + 80), None);
    }
    moon(f, 236, 46, horizon);
    let view = sea_view(150);
    sea(f, t, &view, 0);
    // four lanterns of stained glass (15-bit texture), one per blend mode
    let labels: [&[u8]; 4] = [b"B/2+F/2", b"B+F", b"B-F", b"B+F/4"];
    for k in 0..4 {
        let x = -330 + k as i32 * 220;
        let bob = sin(t * 30 + k as i32 * 900) / 200;
        gte::set_rot(&view.mul(&Mat::rot_y(sin(t * 12 + k as i32 * 700) / 8)));
        gte::set_trans(view.apply([x, 40 + bob, 720]));
        let s = gte::rtpt(V3::new(-64, -128, 0), V3::new(64, -128, 0), V3::new(-64, 0, 0));
        let s3 = gte::rtps(V3::new(64, 0, 0));
        if fits(&[&s[0], &s[1], &s[2], &s3]) {
            let tpage = TP_GLASS | ([ST_HALF, ST_ADD, ST_SUB, ST_QUARTER][k] << 5);
            let z = zslot(gte::avsz4(&s[0], &s[1], &s[2], &s3)) - 20;
            f.tquad(z, [s[0].xy, s[1].xy, s[2].xy, s3.xy], [0x80_8080; 4], [(0, 0), (31, 0), (0, 31), (31, 31)], 0, tpage, true);
            let lx = (s[0].x() + s3.x()) / 2 - 4 * labels[k].len() as i32;
            f.text(lx, s3.y() + 6, labels[k], rgb(220, 220, 255));
        }
    }
    hud.stats(f, b"QUADS/S");
}

// ------------------------------------------------------------------ III: swarm

const DOTS: usize = 2000;
static mut DOT_POS: [V3; DOTS] = [V3::new(0, 0, 0); DOTS];
static mut DOT_COL: [u32; DOTS] = [0; DOTS];
/// Every shape worked out once at start-up (points and colours).
static mut SHAPES: [[V3; DOTS]; 5] = [[V3::new(0, 0, 0); DOTS]; 5];
static mut SHAPE_COL: [[u32; DOTS]; 5] = [[0; DOTS]; 5];

fn build_shapes() {
    let (sh, sc) = unsafe { (&mut *core::ptr::addr_of_mut!(SHAPES), &mut *core::ptr::addr_of_mut!(SHAPE_COL)) };
    for k in 0..5 {
        for i in 0..DOTS {
            let (p, c) = shape(k as u32, i, 0);
            sh[k][i] = V3::new(p[0], p[1], p[2]);
            sc[k][i] = c;
        }
    }
}

/// Shape `k` point `i` now: the gull beats its wings.
fn shape_now(k: u32, i: usize, flap: i32) -> (V3, u32) {
    let (sh, sc) = unsafe { (&*core::ptr::addr_of!(SHAPES), &*core::ptr::addr_of!(SHAPE_COL)) };
    let k = (k % 5) as usize;
    let mut p = sh[k][i];
    if k == 2 {
        let span = (p.x as i32).abs();
        p.y = (p.y as i32 + flap * span / 220 / 64) as i16;
    }
    (p, sc[k][i])
}

/// Shape `k` for particle `i`: a point on it (and its colour).
fn shape(k: u32, i: usize, t: i32) -> ([i32; 3], u32) {
    let fi = i as i32;
    match k % 5 {
        0 => {
            // a sphere (golden-angle spiral)
            let y = 4096 - (2 * fi + 1) * 4096 / DOTS as i32;
            let r = gte::isqrt((4096 * 4096 - (y as i64 * y as i64).min(4096 * 4096)) as u64) as i32;
            let a = fi * 1500;
            ([cos(a) * r / 4096 * 170 / 4096, y * 170 / 4096, sin(a) * r / 4096 * 170 / 4096], rgb(120, 180, 255))
        }
        1 => {
            // the lighthouse: a tapered banded tower and its lamp
            if i < DOTS * 8 / 10 {
                let h = fi * 4096 / (DOTS as i32 * 8 / 10);
                let r = 60 - h * 26 / 4096;
                let a = fi * 2399;
                let band = (h / 680) % 2 == 1;
                ([cos(a) * r / 4096, 150 - h * 280 / 4096, sin(a) * r / 4096], if band { rgb(255, 70, 60) } else { rgb(240, 240, 240) })
            } else {
                let a = fi * 911 + t * 40;
                ([cos(a) * 48 / 4096, -150 + (fi % 9) - 4, sin(a) * 48 / 4096], rgb(255, 220, 120))
            }
        }
        2 => {
            // a gull: V-shaped wings with some width to them, a body and head
            if i < DOTS * 85 / 100 {
                let u = fi * 8192 / (DOTS as i32 * 85 / 100) - 4096; // tip to tip
                let span = u.abs();
                let chord = (4096 - span) * 46 / 4096 + 6;
                let across = (hash(fi, 7) % 4096) * chord / 4096 - chord / 2;
                let lift = span * 70 / 4096 + if span > 2600 { (span - 2600) * 40 / 1496 } else { 0 };
                ([u * 230 / 4096, -lift, across], rgb(240, 244, 250))
            } else {
                let a = fi * 1999;
                let r = 12 + (fi % 5) * 2;
                let along = (hash(fi, 8) % 120) - 50;
                ([cos(a) * r / 4096 / 2, sin(a) * r / 4096 / 2 + 4, along], if along > 50 { rgb(255, 200, 80) } else { rgb(220, 224, 232) })
            }
        }
        3 => {
            // ADA, in the font's letters
            let glyphs = [psx_rt::font::glyph(b'A'), psx_rt::font::glyph(b'D'), psx_rt::font::glyph(b'A')];
            let cell = fi as usize % (3 * 35);
            let (g, px) = (cell / 35, cell % 35);
            let (cx, cy) = (px % 5, px / 5);
            let lit = psx_rt::font::FONT[(glyphs[g] - 1) as usize][cy] & (0x10 >> cx) != 0;
            let jitter = |s: i32| hash(fi, s) % 9 - 4;
            if lit {
                ([(g as i32 - 1) * 130 + (cx as i32 - 2) * 22 + jitter(1), (cy as i32 - 3) * 22 + jitter(2), jitter(3) * 3], rgb(255, 200, 120))
            } else {
                // unlit cells: a faint halo around the letters
                let a = fi * 1777;
                ([cos(a) * 260 / 4096, sin(a) * 120 / 4096, jitter(4) * 10], rgb(40, 30, 60))
            }
        }
        _ => {
            // a ring, like the lens
            let a = fi * 4096 / DOTS as i32 * 3;
            let b = fi * 97;
            let r = 150 + cos(b) * 26 / 4096;
            ([cos(a) * r / 4096, sin(b) * 26 / 4096, sin(a) * r / 4096], rgb(180, 120, 255))
        }
    }
}

fn swarm(f: &mut Frame, t: i32, ticks: u32, hud: &Hud) {
    backdrop(f, 320, 240, rgb(2, 2, 8), rgb(10, 6, 20));
    // a new shape every two bars (4.8 s), morphing over the first second
    let which = ticks / (240 * 48 / 10);
    let into = ticks % (240 * 48 / 10);
    let k = (into * 4096 / 240).min(4096) as i32;
    let ease = k * k / 4096 * (3 * 4096 - 2 * k) / 4096; // smoothstep, 0..4096
    let pos = unsafe { &mut *core::ptr::addr_of_mut!(DOT_POS) };
    let col = unsafe { &mut *core::ptr::addr_of_mut!(DOT_COL) };
    let flap = sin(t * 60);
    let swirl = sin(ease / 2) * 12 / 4096; // apart half way through the change
    let e = ease as u32 / 16;
    for (i, p) in pos.iter_mut().enumerate() {
        let (a, ca) = shape_now(which + 4, i, flap);
        let (b, cb) = shape_now(which, i, flap);
        let w = swirl * ((i as i32 % 7) - 3);
        let (ax, ay, az) = (a.x as i32, a.y as i32, a.z as i32);
        *p = V3::new(ax + (b.x as i32 - ax) * ease / 4096 + w, ay + (b.y as i32 - ay) * ease / 4096, az + (b.z as i32 - az) * ease / 4096 - w);
        col[i] = if e == 0 { ca } else if e >= 256 { cb } else { lerp(ca, cb, e) };
    }
    // spinning, except that the lettering turns to face us
    let spin = if which % 5 == 3 { sin(t * 10) / 14 * (4096 - ease) / 4096 + (t * 6 % 4096) * (4096 - ease) / 4096 } else { t * 6 };
    gte::set_rot(&Mat::rot_y(spin).mul(&Mat::rot_x(sin(t * 4) / 10)));
    gte::set_trans([0, 0, 480]);
    let mut i = 0;
    while i + 3 <= DOTS {
        let r = gte::rtpt(pos[i], pos[i + 1], pos[i + 2]);
        for (m, s) in r.iter().enumerate() {
            if s.ok() && s.x() >= 0 && s.x() < 320 && s.y() >= 0 && s.y() < 240 {
                let c = col[i + m];
                let near = s.z < 440;
                let k = (4096 - gte::fog(s.z, 380, 700)) as u32 / 16;
                f.rect(zslot(s.z), s.x(), s.y(), 1 + near as i32, 1 + near as i32, draw::scale(c, k), Some(ST_ADD));
            }
        }
        i += 3;
    }
    hud.stats(f, b"DOTS/S ");
}

// ------------------------------------------------------------------ IV: storm

/// One field of the 640x480 interlaced storm (drawn every 60th of a second
/// into the lines of the field not being shown).
fn storm(f: &mut Frame, t: i32, flash: i32) {
    let sky_top = lerp(rgb(10, 12, 24), rgb(150, 150, 190), flash as u32);
    backdrop(f, 640, 480, sky_top, lerp(rgb(30, 34, 52), rgb(120, 120, 150), flash as u32));
    // the sea: heaving bands
    for k in 0..24 {
        let y = 300 + k * 8 + sin(t * 20 + k * 300) / 1024;
        let c = rgb(14 + k as u32, 20 + k as u32, 36 + k as u32);
        f.quad(ot::OT_DEPTH - 1 - k as usize, [xy(0, y), xy(640, y + sin(t * 9 + k * 50) / 512), xy(0, 480), xy(640, 480)], [c, c, c, c], None);
    }
    // the lighthouse marks the mask bit as it's drawn; the rain checks it
    let (lx, base, top) = (430, 330, 120);
    let tower = rgb(30, 30, 40);
    f.quad(40, [xy(lx - 18, top), xy(lx + 18, top), xy(lx - 30, base), xy(lx + 30, base)], [tower; 4], None);
    f.quad(40, [xy(lx - 26, top - 10), xy(lx + 26, top - 10), xy(lx - 26, top), xy(lx + 26, top)], [rgb(20, 20, 26); 4], None);
    f.quad(40, [xy(lx - 70, base), xy(lx + 90, base), xy(lx - 110, base + 30), xy(lx + 130, base + 30)], [rgb(16, 16, 20); 4], None);
    f.words(40, &[0xE600_0001]); // linked last: runs first in the slot
    // the beam, turning (additive)
    let a = t * 24;
    let dx = cos(a) / 16;
    let lamp = xy(lx, top - 18);
    let bright = if sin(a) > 0 { 90 } else { 40 };
    let beam = rgb(bright, bright, bright * 8 / 10);
    f.tri(35, [lamp, xy(lx + dx * 3, top - 18 - 40), xy(lx + dx * 3, top - 18 + 40)], [beam, 0, 0], Some(ST_ADD));
    f.glow(34, lx, top - 18, 22, rgb(255, 240, 180));
    // rain: 700 streaks, kept off the tower by the mask
    let fall = t * 23;
    for k in 0..700 {
        let x = (hash(k, 5) + fall / 3) % 680 - 20;
        let y = (hash(k, 6) + fall * (3 + k % 3)) % 520 - 20;
        let c = rgb(60, 66, 80);
        f.tri(20, [xy(x, y), xy(x + 1, y), xy(x - 6, y + 22)], [c, c, rgb(10, 12, 16)], Some(ST_ADD));
    }
    f.words(20, &[0xE600_0002]);
    f.words(19, &[0xE600_0000]); // runs after the rain (lower slot)
    // lightning: a branching bolt while the flash lasts
    if flash > 64 {
        let seed = t / 30;
        let (mut x, mut y) = (120 + hash(seed, 1) % 260, 0);
        let c = rgb(flash as u32, flash as u32, 255);
        while y < 300 {
            let (nx, ny) = (x + hash(seed, y) % 60 - 30, y + 18 + hash(seed, y + 1) % 20);
            f.quad(10, [xy(x - 2, y), xy(x + 2, y), xy(nx - 2, ny), xy(nx + 2, ny)], [c; 4], Some(ST_ADD));
            if hash(seed, y + 2) % 5 == 0 {
                let (bx, by) = (nx + hash(seed, y + 3) % 90 - 45, ny + 40);
                f.quad(10, [xy(nx - 1, ny), xy(nx + 1, ny), xy(bx - 1, by), xy(bx + 1, by)], [draw::scale(c, 140); 4], Some(ST_ADD));
            }
            x = nx;
            y = ny;
        }
    }
}

// ------------------------------------------------------------------ V: memory

static mut COLUMN: [u32; 5760] = [0; 5760]; // 16x480 at 24 bits

/// Decode column `c` of a painting (MDEC, 24-bit) into VRAM.
fn decode_column(pic: (usize, usize), cols: &[(u32, u32); 40], c: usize) {
    let buf = unsafe { &mut *core::ptr::addr_of_mut!(COLUMN) };
    let (off, len) = cols[c];
    let w = words(pic);
    mdec::decode(&w[off as usize..(off + len) as usize], true, &mut buf[..]);
    hw::upload(c as u32 * 24, 0, 24, 480, &buf[..]);
}

// ------------------------------------------------------------------ VI: dawn

fn lighthouse(f: &mut Frame, view: &Mat, at: [i32; 3], sun: [i32; 3], lamp: u32) {
    // an octagonal tower in banded segments, the gallery and the lamp room
    let sides = 8;
    let mut ring = |y0: i32, y1: i32, r0: i32, r1: i32, col: u32| {
        let mt = Mat::IDENTITY;
        gte::set_rot(view);
        gte::set_trans(view.apply(at));
        gte::set_light_dirs(&Mat([mt.apply(sun), [0, -4096, 0], [0, 0, 0]]));
        for k in 0..sides {
            let (a0, a1) = (k * 4096 / sides, (k + 1) * 4096 / sides);
            let p = |a: i32, r: i32, y: i32| V3::new(cos(a) * r / 4096, y, sin(a) * r / 4096);
            let s = gte::rtpt(p(a0, r0, y0), p(a1, r0, y0), p(a0, r1, y1));
            let s3 = gte::rtps(p(a1, r1, y1));
            if !fits(&[&s[0], &s[1], &s[2], &s3]) || gte::nclip(&s[0], &s[1], &s[2]) <= 0 {
                continue;
            }
            let am = (a0 + a1) / 2;
            let n = V3::new(cos(am), 0, sin(am));
            let lit = |v: &SV| gte::light(n, col, gte::fog(v.z, 600, 2600));
            f.quad(zslot(gte::avsz4(&s[0], &s[1], &s[2], &s3)), [s[0].xy, s[1].xy, s[2].xy, s3.xy], [lit(&s[0]), lit(&s[1]), lit(&s[2]), lit(&s3)], None);
        }
    };
    let white = rgb(230, 226, 214);
    let red = rgb(190, 40, 34);
    for k in 0..5 {
        let (y0, y1) = (-k * 50, -(k + 1) * 50);
        ring(y0, y1, 34 - k * 3, 34 - (k + 1) * 3, if k % 2 == 1 { red } else { white });
    }
    ring(-250, -258, 26, 26, rgb(50, 50, 56));
    ring(-258, -290, 16, 16, lerp(rgb(40, 40, 46), rgb(255, 230, 160), lamp));
    ring(-290, -310, 18, 2, rgb(60, 50, 50));
}

fn dawn(f: &mut Frame, t: i32, ticks: u32, hud: &Hud) {
    // the sky brightens over the section
    let k = (ticks * 256 / (music::STEPS_PER_SECTION * 36)).min(256);
    let top = lerp(rgb(10, 14, 40), rgb(80, 120, 200), k);
    let mid = lerp(rgb(60, 40, 70), rgb(255, 170, 110), k);
    let horizon = 112;
    f.quad(ot::OT_BACK, [xy(0, 0), xy(320, 0), xy(0, horizon), xy(320, horizon)], [top, top, mid, mid], None);
    f.quad(ot::OT_BACK, [xy(0, horizon), xy(320, horizon), xy(0, 240), xy(320, 240)], [mid, mid, mid, mid], None);
    let sun_y = horizon + 30 - (k as i32 * 80 / 256);
    f.glow(ot::OT_BACK - 1, 90, sun_y, 110, lerp(rgb(80, 30, 20), rgb(140, 90, 40), k));
    f.glow(ot::OT_BACK - 1, 90, sun_y, 22, rgb(255, 230, 170));
    water_clut((t as u32 / 6) % 15, k);
    let view = sea_view(120);
    sea(f, t, &view, k);
    // sun on the water
    let g = lerp(rgb(30, 14, 6), rgb(80, 60, 30), k);
    f.quad(ot::OT_DEPTH - 2, [xy(84, horizon), xy(96, horizon), xy(40, 240), xy(140, 240)], [g, g, 0, 0], Some(ST_ADD));
    // the lighthouse, lit by the low sun from the left
    gte::set_light_colors(&Mat([[lerp(0x200, 0x1000, k) as i32, 600, 0], [lerp(0x100, 0x0C00, k) as i32, 800, 0], [0x0300, 1100, 0]]));
    gte::set_ambient(30, 30, 50);
    gte::set_far_color(((mid & 0xFF)) as i32, ((mid >> 8) & 0xFF) as i32, (mid >> 16) as i32);
    let sun_dir = [-3600, -1400, 1200];
    lighthouse(f, &view, [180, 120, 900], sun_dir, 256 - k);
    // gulls
    for b in 0..9 {
        let x = (hash(b, 1) % 320 + t * (2 + b % 3) / 2) % 360 - 20;
        let y = 40 + hash(b, 2) % 50 + sin(t * 8 + b * 400) / 400;
        let flap = sin(t * 50 + b * 900) / 512;
        let c = rgb(30, 24, 30);
        f.quad(5, [xy(x - 7, y - flap), xy(x, y), xy(x - 7, y - flap + 1), xy(x, y + 1)], [c; 4], None);
        f.quad(5, [xy(x, y), xy(x + 7, y - flap), xy(x, y + 1), xy(x + 7, y - flap + 1)], [c; 4], None);
    }
    // credits rise from the bottom
    const CREDITS: [&[u8]; 9] = [
        b"KEEPER'S DREAM", b"", b"A DEMO MADE FOR PS1WASM", b"", b"EVERY PIXEL, NOTE AND POLYGON",
        b"MADE FOR THIS PROJECT", b"", b"WAKE UP, KEEPER.", b"THE SUN IS UP.",
    ];
    let scroll = (ticks / 4) as i32;
    for (i, l) in CREDITS.iter().enumerate() {
        let y = 250 + i as i32 * 14 - scroll;
        if (8..230).contains(&y) {
            let c = if i == 0 { rgb(255, 220, 150) } else { rgb(255, 250, 235) };
            f.text_c(y, l, c);
        }
    }
    hud.stats(f, b"QUADS/S");
}

// ------------------------------------------------------------------ main

/// Frame statistics shown in the corner.
struct Hud {
    show: bool,
    per_sec: u32,
}

impl Hud {
    fn stats(&self, f: &mut Frame, label: &[u8; 7]) {
        if !self.show {
            return;
        }
        let mut l = *b"QUADS/S 000000";
        l[..7].copy_from_slice(label);
        let mut v = self.per_sec;
        for i in (8..14).rev() {
            l[i] = if v > 0 || i == 13 { b'0' + (v % 10) as u8 } else { b' ' };
            v /= 10;
        }
        f.text(6, 226, &l, rgb(150, 200, 255));
        f.text(320 - 6 - 8 * 10, 226, b"24 VOICES", rgb(150, 200, 255));
    }
}

const TITLES: [[&[u8]; 2]; 6] = [
    [b"I. THE LENS", b"A THOUSAND QUADS, THREE LIGHTS: THE GTE"],
    [b"II. THE TIDE", b"TEXTURES AT 4, 8 AND 15 BITS, FOUR BLENDS"],
    [b"III. THE SWARM", b"TWO THOUSAND POINTS THROUGH THE GTE"],
    [b"IV. THE STORM", b"640x480 INTERLACED, THE MASK BIT"],
    [b"V. THE MEMORY", b"THE MDEC, IN 24-BIT COLOUR"],
    [b"VI. DAWN", b"ALL OF IT, AT ONCE"],
];

fn title(f: &mut Frame, sec: u32, ticks: u32, w: i32) {
    if ticks > 240 * 3 {
        return;
    }
    let a = if ticks < 60 { ticks * 4 } else if ticks > 600 { (720 - ticks) * 2 } else { 240 } as u32;
    let [l1, l2] = TITLES[sec as usize];
    let cx = w / 2;
    f.text(cx - 4 * l1.len() as i32, 20, l1, rgb(a, a * 85 / 100, a * 6 / 10));
    f.text(cx - 4 * l2.len() as i32, 34, l2, rgb(a * 8 / 10, a * 8 / 10, a));
}

fn display_mode(sec: u32) {
    match sec {
        3 => gp1(0x0800_0027), // 640x480 interlaced, 15-bit
        4 => gp1(0x0800_0037), // 640x480 interlaced, 24-bit
        _ => gp1(0x0800_0001), // 320x240, 15-bit
    }
}

/// Play the dream through once (X skips a scene); returns at the end.
pub fn run() {
    let d = crate::disc::load(b"DREAM.DAT;1");
    unsafe { DATA = (d.as_ptr(), d.len()) };
    hw::init();
    upload_textures();
    gte::set_screen(160, 120, 240);
    build_knot();
    build_shapes();
    spu::init(bytes(SPU));
    music::init();
    irq::install(music::irq);
    irq::timer2(music::TICK_HZ);
    irq::enable(true);
    mdec::init(&QUANT, &SCALE);

    let mut frame = Frame::new(10);
    let mut hud = Hud { show: true, per_sec: 0 };
    let mut buf = 0;
    let mut first = true;
    let mut cur = u32::MAX;
    let mut prev_pad = 0u16;
    let mut t = 0i32;
    let mut flip = hw::lines();
    let mut flash = 0i32;
    let mut decoded = 0usize;
    let mut painting = 0usize;
    loop {
        let pad = hw::read_pad();
        let press = pad.buttons & !prev_pad;
        prev_pad = pad.buttons;
        let sec = music::section();
        if music::step() >= music::SECTIONS * music::STEPS_PER_SECTION || press & (btn::CROSS | btn::START) != 0 && sec == music::SECTIONS - 1 {
            break; // the dream is over
        }
        if press & (btn::CROSS | btn::START) != 0 {
            music::skip_to(sec + 1);
        }
        if press & btn::TRIANGLE != 0 {
            hud.show = !hud.show;
        }
        if sec != cur {
            // entering a scene: its display mode; after the memory, the
            // textures it overwrote come back
            hw::draw_sync();
            if cur == 4 {
                upload_textures();
            }
            display_mode(sec);
            hw::display_at(0);
            cur = sec;
            decoded = 0;
            painting = 0;
            if sec == 4 {
                // clear the 24-bit frame buffer (640 pixels = 960 halfwords)
                draw::fill(0, 0, 960, 480, 0);
            }
        }
        let ticks = music::section_ticks();
        t += 1;
        match sec {
            3 => {
                // every field: the lines not on show are redrawn
                if t % 97 == 0 || (t % 97 == 9 && hash(t, 1) % 2 == 0) {
                    flash = 255;
                    spu::play(21, I_KICK, 0x0300, 0x3FFF, 12); // thunder
                }
                flash = (flash - 18).max(0);
                frame.begin_area(0, 0, 0, 640, 480, false);
                storm(&mut frame, t, flash);
                title(&mut frame, sec, ticks, 640);
                hw::draw_sync();
                hw::vsync();
                if first {
                    hw::display_on(true);
                    first = false;
                }
                frame.send();
            }
            4 => {
                // reveal the paintings column by column (the MDEC at work):
                // one for the first four bars, the other for the last four
                let want = (ticks >= 4 * 16 * 36) as usize;
                if want != painting {
                    painting = want;
                    decoded = 0;
                }
                let (pic, cols) = if painting == 1 { (HARBOUR, &HARBOUR_COLS) } else { (GOLDEN, &GOLDEN_COLS) };
                for _ in 0..2 {
                    if decoded < 40 {
                        decode_column(pic, cols, decoded);
                        decoded += 1;
                    }
                }
                hw::vsync();
                if first {
                    hw::display_on(true);
                    first = false;
                }
            }
            _ => {
                frame.begin(buf);
                match sec {
                    0 => lens(&mut frame, t, &hud),
                    1 => tide(&mut frame, t, &hud),
                    2 => swarm(&mut frame, t, ticks, &hud),
                    _ => dawn(&mut frame, t, ticks, &hud),
                }
                title(&mut frame, sec, ticks, 320);
                let drawn = frame.polys;
                hw::draw_sync();
                // 30 fps: flip on the first vblank two frames after the last
                while hw::lines().wrapping_sub(flip) & 0xFFFF < 2 * 263 - 40 {}
                hw::vsync();
                let now = hw::lines();
                let lines = now.wrapping_sub(flip) & 0xFFFF;
                flip = now;
                // primitives per second at this frame rate (swarm: its dots)
                let n = if sec == 2 { DOTS as u32 } else { drawn };
                hud.per_sec = n * 15734 / lines.max(1);
                hw::display_at((buf as u32 ^ 1) * 240);
                if first {
                    hw::display_on(true);
                    first = false;
                }
                frame.send();
                buf ^= 1;
            }
        }
    }
    irq::enable(false);
    spu::reverb(0, 0);
    for v in 0..24 {
        spu::key_off(v);
    }
}
