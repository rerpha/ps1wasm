//! Geometry Transformation Engine (COP2): rotation/translation, the light
//! direction and colour matrices, background and far (fog) colour,
//! perspective transforms (RTPS/RTPT), normal clipping (NCLIP), average Z
//! (AVSZ3/4) and lighting with depth cueing (NCDS). Fixed point: matrices
//! and normals 4.12; the GTE does the multiplies.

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
macro_rules! cop2 {
    ($w:literal) => {
        unsafe { asm!("nop", "nop", concat!(".word ", stringify!($w)), "nop", "nop") }
    };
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

    /// self * v (v in plain units).
    pub fn apply(&self, v: [i32; 3]) -> [i32; 3] {
        let m = &self.0;
        [
            (m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2]) >> 12,
            (m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2]) >> 12,
            (m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2]) >> 12,
        ]
    }

    pub fn transpose(&self) -> Mat {
        let m = &self.0;
        Mat([[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]])
    }

    /// Rotation about Y (yaw), X (pitch), Z (roll); angles 0..4096 a turn.
    pub fn rot_y(a: i32) -> Mat {
        let (s, c) = (sin(a), cos(a));
        Mat([[c, 0, s], [0, 4096, 0], [-s, 0, c]])
    }
    pub fn rot_x(a: i32) -> Mat {
        let (s, c) = (sin(a), cos(a));
        Mat([[4096, 0, 0], [0, c, -s], [0, s, c]])
    }
    pub fn rot_z(a: i32) -> Mat {
        let (s, c) = (sin(a), cos(a));
        Mat([[c, -s, 0], [s, c, 0], [0, 0, 4096]])
    }
}

const fn sin_table() -> [i16; 1025] {
    // quarter wave, 1024 steps: Bhaskara-free polynomial refined per entry
    // (a 7th-order Taylor series is exact to the last bit at this scale)
    let mut t = [0i16; 1025];
    let mut i = 0;
    while i <= 1024 {
        // x in radians * 2^20
        let x = (i as i64 * 1_647_099) >> 10; // pi/2 * 2^20 / 1024 * i
        let x2 = (x * x) >> 20;
        let x3 = (x2 * x) >> 20;
        let x5 = (x3 * x2) >> 20;
        let x7 = (x5 * x2) >> 20;
        let s = x - x3 / 6 + x5 / 120 - x7 / 5040; // * 2^20
        t[i] = ((s * 4096 + (1 << 19)) >> 20) as i16;
        i += 1;
    }
    t
}
static SIN: [i16; 1025] = sin_table();

/// sin(a) * 4096, a in 1/4096 turns.
pub fn sin(a: i32) -> i32 {
    let a = a & 4095;
    match a >> 10 {
        0 => SIN[a as usize] as i32,
        1 => SIN[(2048 - a) as usize] as i32,
        2 => -(SIN[(a - 2048) as usize] as i32),
        _ => -(SIN[(4096 - a) as usize] as i32),
    }
}
pub fn cos(a: i32) -> i32 {
    sin(a + 1024)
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

/// Light directions (rows, 4.12): up to three lights, in model space.
pub fn set_light_dirs(m: &Mat) {
    let m = &m.0;
    ctc2!(8, pk(m[0][0], m[0][1]));
    ctc2!(9, pk(m[0][2], m[1][0]));
    ctc2!(10, pk(m[1][1], m[1][2]));
    ctc2!(11, pk(m[2][0], m[2][1]));
    ctc2!(12, m[2][2] as u32);
}

/// Light colours: column k is light k's (r, g, b), 4.12 (4096 = full).
pub fn set_light_colors(m: &Mat) {
    let m = &m.0;
    ctc2!(16, pk(m[0][0], m[0][1]));
    ctc2!(17, pk(m[0][2], m[1][0]));
    ctc2!(18, pk(m[1][1], m[1][2]));
    ctc2!(19, pk(m[2][0], m[2][1]));
    ctc2!(20, m[2][2] as u32);
}

/// Ambient (background) colour, 0..255 per channel.
pub fn set_ambient(r: i32, g: i32, b: i32) {
    ctc2!(13, (r << 4) as u32);
    ctc2!(14, (g << 4) as u32);
    ctc2!(15, (b << 4) as u32);
}

/// Far colour that depth cueing blends towards, 0..255 per channel.
pub fn set_far_color(r: i32, g: i32, b: i32) {
    ctc2!(21, (r << 4) as u32);
    ctc2!(22, (g << 4) as u32);
    ctc2!(23, (b << 4) as u32);
}

/// Screen centre and projection distance; Z scale for AVSZ3/4 so the
/// average lands in 0..`ot_len`·4 for depths up to `max_z`.
pub fn set_screen(cx: i32, cy: i32, h: u32) {
    ctc2!(24, (cx << 16) as u32);
    ctc2!(25, (cy << 16) as u32);
    ctc2!(26, h);
    // AVSZ3 = ZSF3 * (SZ1+SZ2+SZ3) >> 12: averages exactly; same for AVSZ4
    ctc2!(29, 4096 / 3);
    ctc2!(30, 4096 / 4);
}

/// Projected vertex: packed GPU xy and depth.
#[derive(Clone, Copy, Default)]
pub struct SV {
    pub xy: u32,
    pub z: i32,
}

impl SV {
    pub fn x(&self) -> i32 {
        self.xy as i16 as i32
    }
    pub fn y(&self) -> i32 {
        (self.xy >> 16) as i16 as i32
    }
    /// In front of the near plane and inside the GPU's coordinate range.
    pub fn ok(&self) -> bool {
        self.z >= NEAR && self.x().abs() < 1000 && self.y().abs() < 1000
    }
}

pub const NEAR: i32 = 16;

/// Packed vertex or normal (x, y, z as i16).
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

fn xy16(v: V3) -> u32 {
    (v.x as u16 as u32) | ((v.y as u16 as u32) << 16)
}

/// Transform and project three vertices (RTPT).
#[inline(always)]
pub fn rtpt(a: V3, b: V3, c: V3) -> [SV; 3] {
    mtc2!(0, xy16(a));
    mtc2!(1, a.z as i32 as u32);
    mtc2!(2, xy16(b));
    mtc2!(3, b.z as i32 as u32);
    mtc2!(4, xy16(c));
    mtc2!(5, c.z as i32 as u32);
    cop2!(0x4A280030);
    let (s0, s1, s2) = (mfc2!(12), mfc2!(13), mfc2!(14));
    let (z1, z2, z3) = (mfc2!(17), mfc2!(18), mfc2!(19));
    [SV { xy: s0, z: z1 as i32 }, SV { xy: s1, z: z2 as i32 }, SV { xy: s2, z: z3 as i32 }]
}

/// Transform and project one vertex (RTPS).
#[inline(always)]
pub fn rtps(a: V3) -> SV {
    mtc2!(0, xy16(a));
    mtc2!(1, a.z as i32 as u32);
    cop2!(0x4A180001);
    SV { xy: mfc2!(14), z: mfc2!(19) as i32 }
}

/// Signed screen area of the last three projected vertices (NCLIP):
/// positive for clockwise (front-facing) triangles.
#[inline(always)]
pub fn nclip(a: &SV, b: &SV, c: &SV) -> i32 {
    mtc2!(12, a.xy);
    mtc2!(13, b.xy);
    mtc2!(14, c.xy);
    cop2!(0x4B400006);
    mfc2!(24) as i32
}

/// Average depth of three / four vertices (AVSZ3 / AVSZ4).
#[inline(always)]
pub fn avsz3(a: &SV, b: &SV, c: &SV) -> i32 {
    mtc2!(17, a.z as u32);
    mtc2!(18, b.z as u32);
    mtc2!(19, c.z as u32);
    cop2!(0x4B58002D);
    mfc2!(7) as i32
}
#[inline(always)]
pub fn avsz4(a: &SV, b: &SV, c: &SV, d: &SV) -> i32 {
    mtc2!(16, a.z as u32);
    mtc2!(17, b.z as u32);
    mtc2!(18, c.z as u32);
    mtc2!(19, d.z as u32);
    cop2!(0x4B68002E);
    mfc2!(7) as i32
}

/// Light a vertex (NCDS): `normal` (model space, 4.12) through the light
/// matrices plus ambient, times `color` (0xBBGGRR), then blended towards the
/// far colour by `fog` (0 = none, 4096 = all far colour). Returns 0xBBGGRR.
#[inline(always)]
pub fn light(normal: V3, color: u32, fog: i32) -> u32 {
    mtc2!(0, xy16(normal));
    mtc2!(1, normal.z as i32 as u32);
    mtc2!(6, color & 0x00FF_FFFF);
    mtc2!(8, fog.clamp(0, 4096) as u32);
    cop2!(0x4AE80413);
    mfc2!(22) & 0x00FF_FFFF
}

/// Fog factor for a depth: 0 before `near`, rising to 4096 at `far`.
pub fn fog(z: i32, near: i32, far: i32) -> i32 {
    ((z - near) * 4096 / (far - near).max(1)).clamp(0, 4096)
}

/// Normalise a vector to length 4096 (4.12), for normals and directions.
pub fn normalize(v: [i32; 3]) -> V3 {
    let l2 = (v[0] as i64).pow(2) + (v[1] as i64).pow(2) + (v[2] as i64).pow(2);
    let l = isqrt(l2 as u64).max(1) as i64;
    V3::new((v[0] as i64 * 4096 / l) as i32, (v[1] as i64 * 4096 / l) as i32, (v[2] as i64 * 4096 / l) as i32)
}

pub fn isqrt(v: u64) -> u64 {
    if v < 2 {
        return v;
    }
    let mut x = v;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + v / x) / 2;
    }
    x
}
