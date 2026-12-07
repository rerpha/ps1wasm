//! Fixed-point maths: angles are 0..4096 for a full turn, 4096 = 1.0.

const fn make_sin() -> [i16; 1025] {
    let mut t = [0i16; 1025];
    let mut i = 0;
    while i <= 1024 {
        let x = (i as f64) * core::f64::consts::FRAC_PI_2 / 1024.0;
        // Taylor series to x^13: plenty for 12-bit output
        let x2 = x * x;
        let mut term = x;
        let mut sum = x;
        let mut k = 1;
        while k < 7 {
            term = -term * x2 / (((2 * k) * (2 * k + 1)) as f64);
            sum += term;
            k += 1;
        }
        let v = sum * 4096.0 + 0.5;
        t[i] = if v > 4096.0 { 4096 } else { v as i16 };
        i += 1;
    }
    t
}

static SIN: [i16; 1025] = make_sin();

pub fn sin(a: i32) -> i32 {
    let a = (a & 4095) as usize;
    match a >> 10 {
        0 => SIN[a] as i32,
        1 => SIN[2048 - a] as i32,
        2 => -(SIN[a - 2048] as i32),
        _ => -(SIN[4096 - a] as i32),
    }
}

pub fn cos(a: i32) -> i32 {
    sin(a + 1024)
}

pub fn isqrt(v: u32) -> u32 {
    // bit by bit: shifts and adds only (a division costs ~36 cycles on
    // the R3000, and Newton's method needs one per step)
    let (mut rem, mut root) = (v, 0u32);
    let mut bit = 1u32 << 30;
    while bit > rem {
        bit >>= 2;
    }
    while bit != 0 {
        if rem >= root + bit {
            rem -= root + bit;
            root = (root >> 1) + bit;
        } else {
            root >>= 1;
        }
        bit >>= 2;
    }
    root
}

/// Length of a 2D vector (any i32 inputs; exact below 32768 per axis).
pub fn len2(dx: i32, dz: i32) -> i32 {
    let (ax, az) = (dx.unsigned_abs(), dz.unsigned_abs());
    if ax.max(az) >= 32768 {
        return len2((ax >> 4) as i32, (az >> 4) as i32) << 4;
    }
    isqrt(ax * ax + az * az) as i32
}

/// Shortest signed difference between two angles (-2048..2047).
pub fn angle_diff(a: i32, b: i32) -> i32 {
    ((a - b + 2048) & 4095) - 2048
}

/// Angle (0..4096) of the vector (dx, dz) where 0 points to +z and 1024 to +x.
pub fn atan2(dx: i32, dz: i32) -> i32 {
    if dx == 0 && dz == 0 {
        return 0;
    }
    let (ax, az) = (dx.abs(), dz.abs());
    // atan(t) for t in 0..1 ~ t*(512 + 141*(1-t)) in 4096 units (error ~1
    // degree); kept within i32 (t*653 at most)
    let (num, den, swap) = if ax <= az { (ax, az, false) } else { (az, ax, true) };
    let t = (num.min(0x7FFFF) << 12) / den.max(1); // 0..4096
    let mut a = (t * (512 + ((141 * (4096 - t)) >> 12))) >> 12;
    if swap {
        a = 1024 - a;
    }
    match (dx >= 0, dz >= 0) {
        (true, true) => a,
        (true, false) => 2048 - a,
        (false, false) => 2048 + a,
        (false, true) => (4096 - a) & 4095,
    }
}

pub struct Rng(pub u32);

impl Rng {
    pub fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    pub fn range(&mut self, n: u32) -> u32 {
        (self.next() >> 8) % n
    }
}

/// Deterministic hash for procedural content.
pub fn hash(a: i32, b: i32, c: u32) -> u32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77) ^ c.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h
}

/// 0xBBGGRR colour helpers (GPU byte order is R in the low byte).
pub const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

pub fn lerp_rgb(a: u32, b: u32, t: i32) -> u32 {
    // t in 0..256
    let ch = |s: u32| {
        let x = ((a >> s) & 0xFF) as i32;
        let y = ((b >> s) & 0xFF) as i32;
        ((x + (((y - x) * t) >> 8)) as u32 & 0xFF) << s
    };
    ch(0) | ch(8) | ch(16)
}

pub fn scale_rgb(c: u32, k: i32) -> u32 {
    // k in 0..256 (256 = 1.0), clamps at 255
    let ch = |s: u32| {
        let v = (((c >> s) & 0xFF) as i32 * k) >> 8;
        (v.clamp(0, 255) as u32) << s
    };
    ch(0) | ch(8) | ch(16)
}
