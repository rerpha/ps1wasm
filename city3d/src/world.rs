//! The city of Neon Coast: procedural blocks of pastel art-deco buildings,
//! roads, parks, beaches with palm trees, ocean, street lamps and neon.
//! Rendering of the static world and collision queries.

use crate::gfx::{self, tex, Frame, OT_DECAL, OT_GROUND, ST_ADD};
use crate::gte::{self, Mat, SV, V3};
use crate::math::{self, hash, lerp_rgb, rgb, scale_rgb};

/// City blocks per side; grid lines (roads) run at multiples of CELL.
pub const N: i32 = 10;
pub const CELL: i32 = 1024;
pub const ROAD: i32 = 128; // half road width
/// Drivable land: beach ring around the city.
pub const LAND_MIN: i32 = -CELL - ROAD + 40;
pub const LAND_MAX: i32 = N * CELL + CELL - ROAD - 40;

const TEXEL: i32 = 6; // world units per facade texel (window cell = 192)
const FLOOR: i32 = 96;

#[derive(Clone, Copy, Default)]
pub struct Bld {
    pub x0: i16,
    pub z0: i16,
    pub x1: i16,
    pub z1: i16,
    pub h: i16,
    pub style: u8,
    pub alt: u8,
    pub neon: u8, // 0 none, else colour index
}

#[derive(Clone, Copy, Default)]
pub struct Block {
    pub park: bool,
    pub nb: u8,
    pub b: [Bld; 4],
    pub np: u8,
    pub palms: [(i16, i16); 6],
}

static mut BLOCKS: [Block; (N * N) as usize] = [Block { park: false, nb: 0, b: [Bld { x0: 0, z0: 0, x1: 0, z1: 0, h: 0, style: 0, alt: 0, neon: 0 }; 4], np: 0, palms: [(0, 0); 6] }; (N * N) as usize];

pub fn block(i: i32, j: i32) -> Option<&'static Block> {
    if (0..N).contains(&i) && (0..N).contains(&j) {
        Some(unsafe { &(*core::ptr::addr_of!(BLOCKS))[(j * N + i) as usize] })
    } else {
        None
    }
}

pub fn generate() {
    let blocks = unsafe { &mut *core::ptr::addr_of_mut!(BLOCKS) };
    for j in 0..N {
        for i in 0..N {
            let h0 = hash(i, j, 77);
            let b = &mut blocks[(j * N + i) as usize];
            *b = Block::default();
            let dc = (i * 2 - N + 1).abs().max((j * 2 - N + 1).abs()); // 1..N-1, 1 = centre
            let downtown = 10 - dc; // bigger in the middle
            let roll = h0 % 100;
            if roll < 12 && dc > 2 {
                b.park = true;
                for k in 0..5 {
                    let hh = hash(i, j, 100 + k);
                    b.palms[k as usize] = ((240 + hh % 540) as i16, (240 + (hh >> 12) % 540) as i16);
                }
                b.np = 5;
                continue;
            }
            if roll < 30 && dc <= 5 {
                // single tower
                let hh = hash(i, j, 200);
                let floors = 8 + (hh % 6) as i32 + downtown;
                b.b[0] = Bld {
                    x0: (232 + hh % 40) as i16,
                    z0: (232 + (hh >> 8) % 40) as i16,
                    x1: (792 - (hh >> 16) % 40) as i16,
                    z1: (792 - (hh >> 20) % 40) as i16,
                    h: (floors.min(16) * FLOOR) as i16,
                    style: [6, 2, 6, 1, 4, 6, 0, 3][(hh >> 24) as usize % 8],
                    alt: ((hh >> 27) & 1) as u8,
                    neon: if hh % 3 == 0 { 1 + ((hh >> 5) % 3) as u8 } else { 0 },
                };
                b.nb = 1;
                continue;
            }
            let lots = [(200, 200), (544, 200), (200, 544), (544, 544)];
            for (k, &(lx, lz)) in lots.iter().enumerate() {
                let hh = hash(i, j, 300 + k as u32);
                if hh % 100 < 14 {
                    let n = b.np as usize;
                    b.palms[n] = ((lx + 140) as i16, (lz + 140) as i16);
                    b.np += 1;
                    continue;
                }
                let ins = |s: u32| (s % 28) as i32;
                let floors = 2 + (hh >> 4) as i32 % (3 + downtown / 2) + downtown / 3;
                b.b[b.nb as usize] = Bld {
                    x0: (lx + ins(hh >> 6)) as i16,
                    z0: (lz + ins(hh >> 11)) as i16,
                    x1: (lx + 280 - ins(hh >> 16)) as i16,
                    z1: (lz + 280 - ins(hh >> 21)) as i16,
                    h: (floors.clamp(2, 14) * FLOOR) as i16,
                    style: ((hh >> 26) % 8) as u8,
                    alt: ((hh >> 29) & 1) as u8,
                    neon: if (hh >> 3) % 5 == 0 { 1 + ((hh >> 9) % 3) as u8 } else { 0 },
                };
                b.nb += 1;
            }
        }
    }
}

/// Palm positions on beach cells (local coordinates).
fn beach_palms(i: i32, j: i32) -> [(i32, i32); 3] {
    let mut out = [(0, 0); 3];
    for (k, p) in out.iter_mut().enumerate() {
        let h = hash(i, j, 500 + k as u32);
        *p = (220 + (h % 560) as i32, 220 + ((h >> 12) % 560) as i32);
    }
    out
}

fn is_water(i: i32, j: i32) -> bool {
    !(-1..=N).contains(&i) || !(-1..=N).contains(&j)
}

/// Cell containing world point (cells span local -ROAD..CELL-ROAD).
pub fn cell_of(x: i32, z: i32) -> (i32, i32) {
    ((x + ROAD).div_euclid(CELL), (z + ROAD).div_euclid(CELL))
}

// ---------------------------------------------------------------- collision

/// Push a circle (x, z, r) out of buildings, palms and the shore. Returns the
/// corrected position and whether something was hit.
pub fn collide(mut x: i32, mut z: i32, r: i32) -> (i32, i32, bool) {
    let mut hit = false;
    if x < LAND_MIN { x = LAND_MIN; hit = true; }
    if x > LAND_MAX { x = LAND_MAX; hit = true; }
    if z < LAND_MIN { z = LAND_MIN; hit = true; }
    if z > LAND_MAX { z = LAND_MAX; hit = true; }
    let (i, j) = cell_of(x, z);
    let (ox, oz) = (i * CELL, j * CELL);
    let (lx, lz) = (x - ox, z - oz);
    let push_circle = |px: i32, pz: i32, pr: i32, lx: &mut i32, lz: &mut i32| -> bool {
        let (dx, dz) = (*lx - px, *lz - pz);
        let d = math::len2(dx, dz);
        let min = pr + r;
        if d < min {
            let d = d.max(1);
            *lx = px + dx * min / d;
            *lz = pz + dz * min / d;
            return true;
        }
        false
    };
    let (mut lx, mut lz) = (lx, lz);
    if let Some(b) = block(i, j) {
        for bl in &b.b[..b.nb as usize] {
            let (x0, z0, x1, z1) = (bl.x0 as i32 - r, bl.z0 as i32 - r, bl.x1 as i32 + r, bl.z1 as i32 + r);
            if lx > x0 && lx < x1 && lz > z0 && lz < z1 {
                // push out along the smallest overlap
                let d = [lx - x0, x1 - lx, lz - z0, z1 - lz];
                let m = *d.iter().min().unwrap();
                if m == d[0] { lx = x0 } else if m == d[1] { lx = x1 } else if m == d[2] { lz = z0 } else { lz = z1 }
                hit = true;
            }
        }
        for &(px, pz) in &b.palms[..b.np as usize] {
            hit |= push_circle(px as i32, pz as i32, 16, &mut lx, &mut lz);
        }
    } else if !is_water(i, j) && !((0..=N).contains(&i) && (0..=N).contains(&j) && lx < ROAD && lz < ROAD) {
        for (px, pz) in beach_palms(i, j) {
            hit |= push_circle(px, pz, 16, &mut lx, &mut lz);
        }
    }
    (lx + ox, lz + oz, hit)
}

// ---------------------------------------------------------------- view

pub struct View {
    pub pos: [i32; 3],
    pub yaw: i32,
    pub pitch: i32,
    pub m: Mat,
    pub fog: u32,
    pub amb: i32,   // 0..256 light level for untextured/ground surfaces
    pub night: i32, // 0..256
    pub t: u32,
    pub fog_near: i32,
    pub fog_far: i32,
    fog_k: i32, // 256 * 65536 / (far - near)
    pub sun: [i32; 3], // world direction towards the sun (4096 = 1)
}

pub const H: u32 = 200;
pub const RADIUS: i32 = 4; // cells

impl View {
    pub fn new() -> View {
        View { pos: [0; 3], yaw: 0, pitch: 0, m: Mat::IDENTITY, fog: 0, amb: 256, night: 0, t: 0, fog_near: 2000, fog_far: 4000, fog_k: (256 << 16) / 2000, sun: [0, -4096, 0] }
    }

    pub fn set_camera(&mut self, pos: [i32; 3], yaw: i32, pitch: i32) {
        self.pos = pos;
        self.yaw = yaw;
        self.pitch = pitch;
        let (c, s) = (math::cos(yaw), math::sin(yaw));
        let (cp, sp) = (math::cos(pitch), math::sin(pitch));
        self.m = Mat([
            [c, 0, -s],
            [(-sp * s) >> 12, cp, (-sp * c) >> 12],
            [(cp * s) >> 12, sp, (cp * c) >> 12],
        ]);
        gte::set_rot(&self.m);
    }

    /// Camera-space position of a world point.
    pub fn to_cam(&self, p: [i32; 3]) -> [i32; 3] {
        self.m.apply([p[0] - self.pos[0], p[1] - self.pos[1], p[2] - self.pos[2]])
    }

    /// Set GTE translation so local coordinates are relative to `origin`.
    pub fn origin(&self, origin: [i32; 3]) {
        gte::set_trans(self.to_cam(origin));
    }

    /// Fog factor 0..256 for a depth.
    pub fn fogf(&self, z: i32) -> i32 {
        (((z - self.fog_near).max(0) * self.fog_k) >> 16).min(256)
    }

    /// Modulation colour (light 0..256, 128 = texture as-is) and fog overlay.
    pub fn tshade(&self, light: i32, z: i32) -> (u32, u32) {
        let f = self.fogf(z);
        let l = (light * (256 - f) >> 8) as u32;
        (l | (l << 8) | (l << 16), scale_rgb(self.fog, f))
    }

    /// Untextured colour with lighting and fog.
    pub fn cshade(&self, c: u32, light: i32, z: i32) -> u32 {
        let lit = scale_rgb(c, light);
        if z <= self.fog_near { lit } else { lerp_rgb(lit, self.fog, self.fogf(z)) }
    }

    /// Rough visibility test for a world-space sphere.
    pub fn visible(&self, p: [i32; 3], r: i32) -> bool {
        let c = self.to_cam(p);
        c[2] > -r && c[2] < self.fog_far + r && c[0].abs() < c[2] * 7 / 8 + r * 3 / 2 && c[1].abs() < c[2] * 3 / 4 + r * 3 / 2
    }
}

// ---------------------------------------------------------------- surfaces

#[derive(Clone, Copy)]
pub enum Slot {
    Sorted,
    Ground,
}

#[derive(Clone, Copy)]
pub struct TexSurf {
    pub cell: u32,
    pub clut: u32,
    /// Texture coordinate at grid corner (0,0), and per-column / per-row steps.
    pub uv0: (i32, i32),
    pub du: (i32, i32),
    pub dv: (i32, i32),
    pub light: i32,
}

const MAXV: usize = 56; // grids up to 7x6 quads (8x7 vertices)

/// Scratch space for the grid builders (never re-entered), kept static so
/// it isn't zeroed on every call.
/// The vertex arrays live in the 1 KiB data scratchpad (single-cycle access).
struct Scratch {
    vs: [V3; MAXV],
    sv: [SV; MAXV],
}
struct Colours {
    col: [(u32, u32); MAXV],
    cs: [u32; MAXV],
    uv: [u32; MAXV],
}
static mut COLOURS: Colours = Colours { col: [(0, 0); MAXV], cs: [0; MAXV], uv: [0; MAXV] };
const _: () = assert!(core::mem::size_of::<Scratch>() <= 1024);

type Bufs = (&'static mut [V3; MAXV], &'static mut [SV; MAXV], &'static mut [(u32, u32); MAXV], &'static mut [u32; MAXV]);

/// (vertices, projected, shading, texel coords)
fn scratch() -> Bufs {
    unsafe {
        let s = &mut *(0x1F80_0000 as *mut Scratch);
        let c = &mut *core::ptr::addr_of_mut!(COLOURS);
        (&mut s.vs, &mut s.sv, &mut c.col, &mut c.uv)
    }
}

fn scratch_cs() -> (&'static mut [V3; MAXV], &'static mut [SV; MAXV], &'static mut [u32; MAXV]) {
    unsafe {
        let s = &mut *(0x1F80_0000 as *mut Scratch);
        let c = &mut *core::ptr::addr_of_mut!(COLOURS);
        (&mut s.vs, &mut s.sv, &mut c.cs)
    }
}

/// Draw a grid of textured quads: corner(i, j) = p0 + i*du + j*dv in the
/// current GTE frame. Columns run left to right, rows top to bottom as seen
/// from the front. Texture steps must be non-negative (the top-left corner
/// has the smallest texel coordinate of every quad). Kept compact: this is
/// the hottest code in the game and has to live in the 4 KiB I-cache.
#[allow(clippy::too_many_arguments)]
pub fn tex_grid(v: &View, f: &mut Frame, p0: [i32; 3], du: [i32; 3], dv: [i32; 3], cols: usize, rows: usize, s: &TexSurf, slot: Slot, cull: bool) {
    let (cols, rows) = (cols.clamp(1, 7), rows.clamp(1, 6));
    let w = cols + 1;
    let n = w * (rows + 1);
    let (vs, sv, col, uvs) = scratch();
    let (mut rp, mut ru, mut rv) = (p0, s.uv0.0, s.uv0.1);
    let mut k = 0;
    for _ in 0..=rows {
        let (mut p, mut u, mut t) = (rp, ru, rv);
        for _ in 0..w {
            vs[k] = V3::new(p[0], p[1], p[2]);
            uvs[k] = (u as u32 & 0xFFFF) | ((t as u32) << 16);
            p = [p[0] + du[0], p[1] + du[1], p[2] + du[2]];
            u += s.du.0;
            t += s.du.1;
            k += 1;
        }
        rp = [rp[0] + dv[0], rp[1] + dv[1], rp[2] + dv[2]];
        ru += s.dv.0;
        rv += s.dv.1;
    }
    gte::project(&vs[..n], &mut sv[..n]);
    let l = s.light as u32;
    let plain = (l | (l << 8) | (l << 16), 0);
    for k in 0..n {
        col[k] = if sv[k].z <= v.fog_near { plain } else { v.tshade(s.light, sv[k].z) };
    }
    for a in 0..n - w {
        if a % w == cols {
            continue; // last column has no quad
        }
        let (b, c, d) = (a + 1, a + w, a + w + 1);
        let (qa, qb, qc, qd) = (&sv[a], &sv[b], &sv[c], &sv[d]);
        if !(qa.ok && qb.ok && qc.ok && qd.ok) || !gfx::fits4(qa, qb, qc, qd) {
            continue;
        }
        if cull && gfx::cross(qa, qb, qc) <= 0 && gfx::cross(qb, qd, qc) <= 0 {
            continue;
        }
        let z = match slot {
            Slot::Sorted => gfx::ot_z((qa.z + qb.z + qc.z + qd.z) >> 2),
            Slot::Ground => OT_GROUND,
        };
        // rebase texel coordinates to the quad's top-left 32x32 cell
        let base = uvs[a] & 0xFFE0_FFE0;
        let t = |k: usize| {
            let r = uvs[k].wrapping_sub(base);
            (r & 0xFF) | ((r >> 8) & 0xFF00)
        };
        let fog = col[a].1 | col[b].1 | col[c].1 | col[d].1;
        f.tquad_uv(z, [qa.xy, qb.xy, qc.xy, qd.xy], [col[a].0, col[b].0, col[c].0, col[d].0], s.cell, [t(a), t(b), t(c), t(d)], s.clut, if fog != 0 { Some([col[a].1, col[b].1, col[c].1, col[d].1]) } else { None });
    }
}

/// Untextured gouraud grid; `color(world_x, world_z)` gives per-vertex base colour.
#[allow(clippy::too_many_arguments)]
pub fn color_grid(v: &View, f: &mut Frame, origin: [i32; 3], p0: [i32; 3], du: [i32; 3], dv: [i32; 3], cols: usize, rows: usize, color: &dyn Fn(i32, i32) -> u32, slot: Slot) {
    let (cols, rows) = (cols.clamp(1, 7), rows.clamp(1, 6));
    let n = (cols + 1) * (rows + 1);
    let (vs, sv, cs) = scratch_cs();
    for j in 0..=rows {
        for i in 0..=cols {
            let (ii, jj) = (i as i32, j as i32);
            let p = [p0[0] + ii * du[0] + jj * dv[0], p0[1] + ii * du[1] + jj * dv[1], p0[2] + ii * du[2] + jj * dv[2]];
            vs[j * (cols + 1) + i] = V3::new(p[0], p[1], p[2]);
            cs[j * (cols + 1) + i] = color(origin[0] + p[0], origin[2] + p[2]);
        }
    }
    gte::project(&vs[..n], &mut sv[..n]);
    for k in 0..n {
        if sv[k].z > v.fog_near {
            cs[k] = lerp_rgb(cs[k], v.fog, v.fogf(sv[k].z));
        }
    }
    for j in 0..rows {
        for i in 0..cols {
            let k = [j * (cols + 1) + i, j * (cols + 1) + i + 1, (j + 1) * (cols + 1) + i, (j + 1) * (cols + 1) + i + 1];
            let q = [&sv[k[0]], &sv[k[1]], &sv[k[2]], &sv[k[3]]];
            if !(q[0].ok && q[1].ok && q[2].ok && q[3].ok) || !gfx::fits(&q) {
                continue;
            }
            let z = match slot {
                Slot::Sorted => gfx::ot_z((q[0].z + q[1].z + q[2].z + q[3].z) >> 2),
                Slot::Ground => OT_GROUND,
            };
            f.gquad(z, [q[0].xy, q[1].xy, q[2].xy, q[3].xy], [cs[k[0]], cs[k[1]], cs[k[2]], cs[k[3]]], None);
        }
    }
}

// ---------------------------------------------------------------- the city

/// A horizontal ground rectangle (local x0..x1, z0..z1) with a texture tiled
/// every 256 units; `along_x` rotates the texture 90 degrees (roads along x).
#[allow(clippy::too_many_arguments)]
fn ground(v: &View, f: &mut Frame, x0: i32, z0: i32, x1: i32, z1: i32, cell: u32, clut: u32, along_x: bool, near: i32, light: i32) {
    let (w, d) = (x1 - x0, z1 - z0);
    let step = [1024, 256, 128][near as usize];
    let cols = ((w + step - 1) / step).max(1) as usize;
    let rows = ((d + step - 1) / step).max(1) as usize;
    let du = [w / cols as i32, 0, 0];
    let dv = [0, 0, -d / rows as i32];
    // texel = 8 units
    let (tu, tv) = (du[0] / 8, -dv[2] / 8);
    let s = if along_x {
        TexSurf { cell, clut, uv0: (0, 0), du: (0, tu), dv: (tv, 0), light }
    } else {
        TexSurf { cell, clut, uv0: (0, 0), du: (tu, 0), dv: (0, tv), light }
    };
    tex_grid(v, f, [x0, 0, z1], du, dv, cols, rows, &s, Slot::Ground, false);
}

/// Draw everything static in the cell (i, j).
pub fn draw_cell(v: &View, f: &mut Frame, i: i32, j: i32) {
    let origin = [i * CELL, 0, j * CELL];
    let centre = [origin[0] + 384, 0, origin[2] + 384];
    if !v.visible(centre, 780) {
        return;
    }
    v.origin(origin);
    let cc = v.to_cam(centre);
    let dist = math::len2(cc[0], cc[2]);
    // ground subdivision: 2 = the camera's own cell, 1 = close, 0 = far
    let near = if dist < 800 { 2 } else if dist < 1700 { 1 } else { 0 };
    let gl = v.amb * 128 >> 8;

    if is_water(i, j) {
        draw_water(v, f, origin, near > 0);
        return;
    }
    let grid = |a: i32| (0..=N).contains(&a);
    let city = |a: i32| (0..N).contains(&a);
    // intersection
    if grid(i) && grid(j) {
        ground(v, f, -ROAD, -ROAD, ROAD, ROAD, tex::CROSSING, gfx::CLUT_ROAD, false, near, gl);
        draw_lamp(v, f, origin, 172, 172, dist);
    } else {
        ground(v, f, -ROAD, -ROAD, ROAD, ROAD, tex::SAND, gfx::CLUT_SAND, false, near, gl);
    }
    // road along x
    if city(i) && grid(j) {
        ground(v, f, ROAD, -ROAD, CELL - ROAD, ROAD, tex::ROAD, gfx::CLUT_ROAD, true, near, gl);
    } else {
        ground(v, f, ROAD, -ROAD, CELL - ROAD, ROAD, tex::SAND, gfx::CLUT_SAND, false, near, gl);
    }
    // road along z
    if city(j) && grid(i) {
        ground(v, f, -ROAD, ROAD, ROAD, CELL - ROAD, tex::ROAD, gfx::CLUT_ROAD, false, near, gl);
    } else {
        ground(v, f, -ROAD, ROAD, ROAD, CELL - ROAD, tex::SAND, gfx::CLUT_SAND, false, near, gl);
    }
    // interior
    match block(i, j) {
        Some(b) => {
            if b.park {
                ground(v, f, 192, 192, CELL - 192, CELL - 192, tex::GRASS, gfx::CLUT_GRASS, false, near, gl);
            }
            ground(v, f, ROAD, ROAD, CELL - ROAD, CELL - ROAD, tex::SIDEWALK, gfx::CLUT_SIDEWALK, false, near, gl);
            for bl in &b.b[..b.nb as usize] {
                draw_building(v, f, origin, bl);
            }
            for &(px, pz) in &b.palms[..b.np as usize] {
                draw_palm(v, f, origin, px as i32, pz as i32, dist);
            }
        }
        None => {
            ground(v, f, ROAD, ROAD, CELL - ROAD, CELL - ROAD, tex::SAND, gfx::CLUT_SAND, false, near, gl);
            for (px, pz) in beach_palms(i, j) {
                draw_palm(v, f, origin, px, pz, dist);
            }
        }
    }
}

fn draw_water(v: &View, f: &mut Frame, origin: [i32; 3], near: bool) {
    let n = if near { 6 } else { 2 };
    let step = CELL / n as i32;
    let t = v.t as i32;
    let amb = v.amb;
    let night = v.night;
    let color = move |x: i32, z: i32| {
        let w = math::sin(x * 3 + t * 40) + math::sin(z * 2 - t * 30 + x) + math::sin((x + z) + t * 25);
        let k = (w >> 6).clamp(-128, 128); // -128..128
        let base = lerp_rgb(rgb(20, 120, 170), rgb(90, 210, 220), 128 + k);
        let base = scale_rgb(base, amb);
        // moonlight / city glow sparkle at night
        if k > 90 { lerp_rgb(base, rgb(255, 230, 200), (k - 90) * night >> 6) } else { base }
    };
    v.origin(origin);
    color_grid(v, f, origin, [-ROAD, 6, CELL - ROAD], [step, 0, 0], [0, 0, -step], n, n, &color, Slot::Ground);
}

fn draw_building(v: &View, f: &mut Frame, origin: [i32; 3], b: &Bld) {
    let (x0, z0, x1, z1, h) = (b.x0 as i32, b.z0 as i32, b.x1 as i32, b.z1 as i32, b.h as i32);
    let mid = [origin[0] + (x0 + x1) / 2, -h / 2, origin[2] + (z0 + z1) / 2];
    if !v.visible(mid, h.max(x1 - x0)) {
        return;
    }
    let cc = v.to_cam(mid);
    let near = cc[2].abs() + cc[0].abs() / 2 < 1000 + h / 3;
    let cam = [v.pos[0] - origin[0], v.pos[2] - origin[2]];
    let cell = if b.alt != 0 { tex::FACADE2 } else { tex::FACADE };
    let clut = gfx::clut_id(b.style as u32);
    // faces: (visible?, p0 bottom-left (x,z), p1 bottom-right, light)
    let faces = [
        (cam[0] > x1, (x1, z0), (x1, z1), 150),
        (cam[1] > z1, (x1, z1), (x0, z1), 112),
        (cam[0] < x0, (x0, z1), (x0, z0), 84),
        (cam[1] < z0, (x0, z0), (x1, z0), 128),
    ];
    let hv = h / TEXEL; // texels tall
    let v_top = (32 - hv % 32) % 32; // align windows with the ground floor
    for &(vis, a, bb, light) in &faces {
        if !vis {
            continue;
        }
        let w = (bb.0 - a.0).abs() + (bb.1 - a.1).abs();
        let wt = w / TEXEL;
        let (cols, rows) = if near { ((w / 384).max(1), (h / 384).max(1)) } else { (1 + wt / 224, 1 + hv / 224) };
        let dx = (bb.0 - a.0) / cols;
        let dz = (bb.1 - a.1) / cols;
        let dy = h / rows;
        let s = TexSurf { cell, clut, uv0: (0, v_top), du: (wt / cols, 0), dv: (0, hv / rows), light };
        // grids are limited to 7x6; split tall/wide faces into several grids
        let mut r0 = 0;
        while r0 < rows {
            let rn = (rows - r0).min(6);
            let mut c0 = 0;
            while c0 < cols {
                let cn = (cols - c0).min(7);
                let p0 = [a.0 + dx * c0, -h + dy * r0, a.1 + dz * c0];
                let s2 = TexSurf { uv0: (s.du.0 * c0, v_top + s.dv.1 * r0), ..s };
                tex_grid(v, f, p0, [dx, 0, dz], [0, dy, 0], cn as usize, rn as usize, &s2, Slot::Sorted, true);
                c0 += cn;
            }
            r0 += rn;
        }
        // neon band near the top
        if b.neon != 0 && v.night > 0 {
            let nc = [rgb(255, 40, 160), rgb(40, 230, 255), rgb(190, 60, 255)][b.neon as usize - 1];
            let pulse = 200 + (math::sin(v.t as i32 * 60 + x0 * 7) >> 6);
            let c = scale_rgb(nc, v.night * pulse >> 8);
            let (nx, nz) = match light { 150 => (4, 0), 112 => (0, 4), 84 => (-4, 0), _ => (0, -4) };
            let y0 = -h + 30;
            let vs = [V3::new(a.0 + nx, y0, a.1 + nz), V3::new(bb.0 + nx, y0, bb.1 + nz), V3::new(a.0 + nx, y0 + 24, a.1 + nz), V3::new(bb.0 + nx, y0 + 24, bb.1 + nz)];
            let mut sv = [SV::default(); 4];
            gte::project(&vs, &mut sv);
            if sv.iter().all(|p| p.ok) && gfx::fits(&[&sv[0], &sv[1], &sv[2], &sv[3]]) {
                let z = gfx::ot_z(((sv[0].z + sv[1].z + sv[2].z + sv[3].z) >> 2) - 8);
                let fc = scale_rgb(c, 256 - v.fogf(sv[0].z));
                f.gquad(z, [sv[0].xy, sv[1].xy, sv[2].xy, sv[3].xy], [fc, fc, scale_rgb(fc, 128), scale_rgb(fc, 128)], Some(ST_ADD));
            }
        }
    }
    // roof
    if v.pos[1] < -h {
        let s = TexSurf { cell: tex::ROOF, clut: gfx::CLUT_ROOF, uv0: (0, 0), du: (31, 0), dv: (0, 31), light: v.amb * 128 >> 8 };
        tex_grid(v, f, [x0, -h, z1], [x1 - x0, 0, 0], [0, 0, z0 - z1], 1, 1, &s, Slot::Sorted, false);
    }
}

fn draw_palm(v: &View, f: &mut Frame, origin: [i32; 3], px: i32, pz: i32, cell_dist: i32) {
    if cell_dist > 2400 {
        return;
    }
    let wp = [origin[0] + px, -250, origin[2] + pz];
    if !v.visible(wp, 400) {
        return;
    }
    let h = hash(px + origin[0], pz + origin[2], 9);
    let height = 380 + (h % 140) as i32;
    let lean = (h >> 8) as i32 % 4096;
    let (lx, lz) = (math::sin(lean) * 60 >> 12, math::cos(lean) * 60 >> 12);
    // trunk: 2 segments of 4 sides, gently curving
    let mut vs = [V3::default(); 12];
    for k in 0..3 {
        let t = k as i32;
        let y = -height * t / 2;
        let off = t * t * 2; // curve
        let r = 14 - t * 3;
        let (cx, cz) = (px + lx * off / 9, pz + lz * off / 9);
        vs[k * 4] = V3::new(cx - r, y, cz - r);
        vs[k * 4 + 1] = V3::new(cx + r, y, cz - r);
        vs[k * 4 + 2] = V3::new(cx + r, y, cz + r);
        vs[k * 4 + 3] = V3::new(cx - r, y, cz + r);
    }
    let mut sv = [SV::default(); 12];
    gte::project(&vs, &mut sv);
    if sv.iter().any(|p| p.z < 120) {
        return;
    }
    let bark = [rgb(140, 100, 64), rgb(110, 76, 48)];
    for k in 0..2 {
        for s in 0..4 {
            let a = k * 4 + s;
            let b = k * 4 + (s + 1) % 4;
            let q = [&sv[a + 4], &sv[b + 4], &sv[a], &sv[b]];
            if !(q.iter().all(|p| p.ok)) || gfx::cross(q[0], q[1], q[2]) > 0 {
                continue;
            }
            let lt = [200, 150, 110, 170][s];
            let z = gfx::ot_z((q[0].z + q[3].z) >> 1);
            let c0 = v.cshade(bark[k & 1], lt * v.amb >> 8, q[0].z);
            let c1 = v.cshade(bark[(k + 1) & 1], lt * v.amb >> 8, q[2].z);
            f.gquad(z, [q[0].xy, q[1].xy, q[2].xy, q[3].xy], [c0, c0, c1, c1], None);
        }
    }
    // fronds
    let top = vs[8];
    let (tx, ty, tz) = (top.x as i32, top.y as i32, top.z as i32);
    let mut fv = [V3::default(); 18];
    let nf = 6;
    for k in 0..nf {
        let a = (h as i32 >> 3) + k as i32 * 4096 / nf as i32;
        let (s, c) = (math::sin(a), math::cos(a));
        let (ps, pc) = (math::sin(a + 1024), math::cos(a + 1024));
        let m = |d: i32| (tx + (s * d >> 12), tz + (c * d >> 12));
        let (mx, mz) = m(110);
        let (ex, ez) = m(200);
        fv[k * 3] = V3::new(tx, ty, tz);
        fv[k * 3 + 1] = V3::new(mx + (ps * 34 >> 12), ty - 30, mz + (pc * 34 >> 12));
        fv[k * 3 + 2] = V3::new(ex, ty + 70, ez);
    }
    let mut fs = [SV::default(); 18];
    gte::project(&fv[..nf * 3], &mut fs[..nf * 3]);
    let g0 = rgb(40, 150, 60);
    let g1 = rgb(110, 200, 70);
    for k in 0..nf {
        // two triangles per frond: centre spine to the side and to the tip
        let a = &fs[k * 3];
        let b = &fs[k * 3 + 1];
        let c = &fs[k * 3 + 2];
        if !(a.ok && b.ok && c.ok) {
            continue;
        }
        let z = gfx::ot_z(((a.z + c.z) >> 1) - 16);
        let lt = v.amb * (180 + (k as i32 * 13) % 60) >> 8;
        f.gtri(z, [a.xy, b.xy, c.xy], [v.cshade(g0, lt, a.z), v.cshade(g1, lt, b.z), v.cshade(g0, lt * 3 / 4, c.z)], None);
        // mirrored half (other side of the spine)
        let a2 = (k + 1) % nf;
        let b2 = &fs[a2 * 3 + 1];
        if b2.ok {
            f.gtri(z, [a.xy, c.xy, b2.xy], [v.cshade(g0, lt * 3 / 4, a.z), v.cshade(g0, lt / 2, c.z), v.cshade(g1, lt * 3 / 4, b2.z)], None);
        }
    }
    // soft blob shadow
    if v.amb > 120 {
        let k = (v.amb - 120) / 2;
        let sc = rgb(k as u32, k as u32, k as u32);
        let r = 90;
        let (sx, sz) = (tx - (v.sun[0] * 40 >> 12), tz - (v.sun[2] * 40 >> 12));
        let sq = [V3::new(sx - r, -1, sz + r), V3::new(sx + r, -1, sz + r), V3::new(sx - r, -1, sz - r), V3::new(sx + r, -1, sz - r)];
        let mut ss = [SV::default(); 4];
        gte::project(&sq, &mut ss);
        if ss.iter().all(|p| p.ok) && gfx::fits(&[&ss[0], &ss[1], &ss[2], &ss[3]]) {
            f.gquad(OT_DECAL, [ss[0].xy, ss[1].xy, ss[2].xy, ss[3].xy], [sc, sc, sc, sc], Some(gfx::ST_SUB));
        }
    }
}

/// Street lamp: a pole with a glowing head; at night it lights a pool of the road.
fn draw_lamp(v: &View, f: &mut Frame, _origin: [i32; 3], lx: i32, lz: i32, cell_dist: i32) {
    if cell_dist > 3800 {
        return;
    }
    let pole = [V3::new(lx - 4, 0, lz), V3::new(lx + 4, 0, lz), V3::new(lx - 4, -300, lz), V3::new(lx + 4, -300, lz), V3::new(lx - 70, -300, lz - 70), V3::new(lx - 70, -290, lz - 70)];
    let mut sv = [SV::default(); 6];
    gte::project(&pole, &mut sv);
    // small props right next to the near plane project to slivers: skip
    if sv.iter().any(|p| p.z < 120) {
        return;
    }
    let pc = v.cshade(rgb(70, 74, 80), v.amb, sv[0].z);
    if sv[..4].iter().all(|p| p.ok) {
        let z = gfx::ot_z(sv[0].z);
        f.gquad(z, [sv[2].xy, sv[3].xy, sv[0].xy, sv[1].xy], [pc, pc, pc, pc], None);
    }
    if sv[2].ok && sv[3].ok && sv[4].ok {
        f.gtri(gfx::ot_z(sv[2].z), [sv[2].xy, sv[3].xy, sv[4].xy], [pc, pc, pc], None);
    }
    if v.night < 32 {
        return;
    }
    let warm = scale_rgb(rgb(255, 200, 110), v.night * (256 - v.fogf(sv[0].z).min(255)) >> 8);
    // bulb glow (screen-space diamond)
    let hsv = &sv[4];
    if hsv.ok {
        let (bx, by) = (gfx::sx(hsv), gfx::sy(hsv) + 6);
        let r = (4000 / hsv.z.max(1)).clamp(2, 40);
        let z = gfx::ot_z(hsv.z - 20);
        f.gtri(z, [gfx::xy(bx, by - r), gfx::xy(bx + r, by), gfx::xy(bx, by)], [0, 0, warm], Some(ST_ADD));
        f.gtri(z, [gfx::xy(bx + r, by), gfx::xy(bx, by + r), gfx::xy(bx, by)], [0, 0, warm], Some(ST_ADD));
        f.gtri(z, [gfx::xy(bx, by + r), gfx::xy(bx - r, by), gfx::xy(bx, by)], [0, 0, warm], Some(ST_ADD));
        f.gtri(z, [gfx::xy(bx - r, by), gfx::xy(bx, by - r), gfx::xy(bx, by)], [0, 0, warm], Some(ST_ADD));
    }
    // pool of light on the ground: fan of 8 triangles
    let (cx, cz) = (lx - 70, lz - 70);
    let mut ring = [V3::default(); 9];
    ring[0] = V3::new(cx, -1, cz);
    for k in 0..8 {
        let a = k as i32 * 512;
        ring[k + 1] = V3::new(cx + (math::sin(a) * 220 >> 12), -1, cz + (math::cos(a) * 220 >> 12));
    }
    let mut rs = [SV::default(); 9];
    gte::project(&ring, &mut rs);
    let pool = scale_rgb(warm, 150);
    for k in 0..8 {
        let (a, b) = (&rs[k + 1], &rs[(k + 1) % 8 + 1]);
        if rs[0].ok && a.ok && b.ok {
            f.gtri(OT_DECAL, [rs[0].xy, a.xy, b.xy], [pool, 0, 0], Some(ST_ADD));
        }
    }
}

/// Draw the whole visible city around the camera.
pub fn draw(v: &View, f: &mut Frame) {
    let (ci, cj) = cell_of(v.pos[0], v.pos[2]);
    for dj in -RADIUS..=RADIUS {
        for di in -RADIUS..=RADIUS {
            if di * di + dj * dj > RADIUS * RADIUS + 2 {
                continue;
            }
            if f.full() {
                return;
            }
            draw_cell(v, f, ci + di, cj + dj);
        }
    }
}
