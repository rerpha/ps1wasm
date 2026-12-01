//! Geometry Transformation Engine (COP2) helpers: rotation/translation set-up
//! and perspective transforms of vertex triples (RTPT).

use core::arch::asm;

// COP2 moves are emitted as raw words (LLVM's MIPS-I assembler rejects the
// mnemonics); the value always travels through $t0 ($8).
macro_rules! ctc2 {
    ($r:literal, $v:expr) => {
        unsafe { asm!(".word {w}", "nop", w = const (0x48C0_0000u32 | (8 << 16) | (($r as u32) << 11)), in("$8") $v) }
    };
}
macro_rules! mtc2 {
    ($r:literal, $v:expr) => {
        unsafe { asm!(".word {w}", w = const (0x4880_0000u32 | (8 << 16) | (($r as u32) << 11)), in("$8") $v) }
    };
}
macro_rules! mfc2 {
    ($r:literal) => {{
        let v: u32;
        unsafe { asm!(".word {w}", "nop", w = const (0x4800_0000u32 | (8 << 16) | (($r as u32) << 11)), out("$8") v) }
        v
    }};
}

/// 3x3 matrix in 4.12 fixed point (rows).
#[derive(Clone, Copy)]
pub struct Mat(pub [[i32; 3]; 3]);

impl Mat {
    pub const IDENTITY: Mat = Mat([[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]]);

    pub fn mul(&self, o: &Mat) -> Mat {
        let mut r = [[0i32; 3]; 3];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = (self.0[i][0] * o.0[0][j] + self.0[i][1] * o.0[1][j] + self.0[i][2] * o.0[2][j]) >> 12;
            }
        }
        Mat(r)
    }

    /// self * v (v in plain units), result in plain units.
    pub fn apply(&self, v: [i32; 3]) -> [i32; 3] {
        let m = &self.0;
        [
            (m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2]) >> 12,
            (m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2]) >> 12,
            (m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2]) >> 12,
        ]
    }
}

fn pk(lo: i32, hi: i32) -> u32 {
    (lo as u32 & 0xFFFF) | ((hi as u32) << 16)
}

pub fn set_rot(m: &Mat) {
    let m = &m.0;
    ctc2!(0, pk(m[0][0], m[0][1]));
    ctc2!(1, pk(m[0][2], m[1][0]));
    ctc2!(2, pk(m[1][1], m[1][2]));
    ctc2!(3, pk(m[2][0], m[2][1]));
    ctc2!(4, m[2][2] as u32);
}

pub fn set_trans(t: [i32; 3]) {
    ctc2!(5, t[0] as u32);
    ctc2!(6, t[1] as u32);
    ctc2!(7, t[2] as u32);
}

/// Screen centre and projection distance.
pub fn set_screen(cx: i32, cy: i32, h: u32) {
    ctc2!(24, (cx << 16) as u32);
    ctc2!(25, (cy << 16) as u32);
    ctc2!(26, h);
}

/// Projected vertex: packed GPU xy, depth, and whether it is usable.
#[derive(Clone, Copy, Default)]
pub struct SV {
    pub xy: u32,
    pub z: i32,
    pub ok: bool,
}

pub const NEAR: i32 = 24;

#[inline(always)]
fn sv(xy: u32, z: u32) -> SV {
    let x = xy as i16 as i32;
    let y = (xy >> 16) as i16 as i32;
    let z = z as i32;
    SV { xy, z, ok: z >= NEAR && x > -1000 && x < 1000 && y > -1000 && y < 1000 }
}

/// Packed local vertex (x, y, z as i16).
#[derive(Clone, Copy, Default)]
pub struct V3 {
    pub x: i16,
    pub y: i16,
    pub z: i16,
}

impl V3 {
    pub const fn new(x: i32, y: i32, z: i32) -> V3 {
        V3 { x: x as i16, y: y as i16, z: z as i16 }
    }
}

/// Transform and project three vertices.
#[inline(always)]
pub fn rtpt(a: V3, b: V3, c: V3) -> [SV; 3] {
    let xy = |v: V3| (v.x as u16 as u32) | ((v.y as u16 as u32) << 16);
    mtc2!(0, xy(a));
    mtc2!(1, a.z as i32 as u32);
    mtc2!(2, xy(b));
    mtc2!(3, b.z as i32 as u32);
    mtc2!(4, xy(c));
    mtc2!(5, c.z as i32 as u32);
    unsafe { asm!("nop", "nop", ".word 0x4A280030", "nop", "nop") };
    let s0 = mfc2!(12);
    let s1 = mfc2!(13);
    let s2 = mfc2!(14);
    let z1 = mfc2!(17);
    let z2 = mfc2!(18);
    let z3 = mfc2!(19);
    [sv(s0, z1), sv(s1, z2), sv(s2, z3)]
}

/// Project `n` vertices from `src` into `dst`.
pub fn project(src: &[V3], dst: &mut [SV]) {
    let n = src.len();
    let mut i = 0;
    while i + 3 <= n {
        let r = rtpt(src[i], src[i + 1], src[i + 2]);
        dst[i] = r[0];
        dst[i + 1] = r[1];
        dst[i + 2] = r[2];
        i += 3;
    }
    if i < n {
        let a = src[i];
        let b = if i + 1 < n { src[i + 1] } else { a };
        let r = rtpt(a, b, a);
        dst[i] = r[0];
        if i + 1 < n {
            dst[i + 1] = r[1];
        }
    }
}
