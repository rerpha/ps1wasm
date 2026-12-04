//! Host-side asset build for Keeper's Dream: synthesised instruments (SPU
//! ADPCM), two 640x480 paintings MDEC-encoded for 24-bit display, and
//! textures at all three depths (4-bit water, 8-bit moon, 15-bit glass).
//! Writes data.bin and assets.rs into OUT_DIR.

use std::f64::consts::{PI, TAU};
use std::fmt::Write as _;

include!("../shared/adpcm.rs");
include!("../shared/mdec.rs");

const SR: f64 = 22050.0;
/// Looped instruments repeat every 84 samples at their base pitch: 262.5 Hz.
const BASE_HZ: f64 = 262.5;

struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

fn pcm(v: &[f64], gain: f64) -> Vec<i32> {
    let peak = v.iter().fold(1e-9f64, |m, s| m.max(s.abs()));
    v.iter().map(|s| (s / peak * gain * 32767.0) as i32).collect()
}

/// Band-limited sawtooth with exactly `cycles` periods in `n` samples.
fn saw_loop(n: usize, cycles: usize) -> Vec<f64> {
    let harmonics = (SR / 2.0 / (cycles as f64 * SR / n as f64)) as usize;
    (0..n)
        .map(|i| {
            let ph = TAU * cycles as f64 * i as f64 / n as f64;
            (1..=harmonics.min(40)).map(|k| (ph * k as f64).sin() / k as f64).sum::<f64>()
        })
        .collect()
}

/// Strings: three detuned saws (111/112/113 cycles in 9408 samples), soft.
fn pad() -> Vec<f64> {
    let n = 9408;
    let (a, b, c) = (saw_loop(n, 112), saw_loop(n, 113), saw_loop(n, 111));
    (0..n).map(|i| a[i] + 0.8 * b[i] + 0.8 * c[i]).collect()
}

/// Bass at 65.625 Hz (28 cycles in 9408 samples): saw and sine.
fn bass() -> Vec<f64> {
    let n = 9408;
    let s = saw_loop(n, 28);
    (0..n).map(|i| 0.4 * s[i] + (TAU * 28.0 * i as f64 / n as f64).sin()).collect()
}

/// Lead: a hollow square-ish wave (odd harmonics), 28 cycles in 2352.
fn lead() -> Vec<f64> {
    let n = 2352;
    (0..n)
        .map(|i| {
            let ph = TAU * 28.0 * i as f64 / n as f64;
            [1.0, 3.0, 5.0, 7.0, 9.0].iter().map(|&k| (ph * k).sin() / k).sum::<f64>()
        })
        .collect()
}

/// The vibrato source: one sine over the loop, quiet (it only modulates).
fn lfo() -> Vec<f64> {
    (0..2352).map(|i| (TAU * i as f64 / 2352.0).sin()).collect()
}

fn piano() -> Vec<f64> {
    (0..33075)
        .map(|i| {
            let t = i as f64 / SR;
            let f = BASE_HZ;
            let env = (t / 0.003).min(1.0) * (-t * 2.2).exp();
            env * ((TAU * f * t + 1.4 * (-t * 4.0).exp() * (TAU * f * t).sin()).sin() + 0.3 * (TAU * 2.0 * f * t).sin() * (-t * 3.0).exp())
        })
        .collect()
}

fn bell() -> Vec<f64> {
    (0..33075)
        .map(|i| {
            let t = i as f64 / SR;
            let f = BASE_HZ * 2.0;
            (t / 0.002).min(1.0) * [(1.0, 1.0, 1.6), (2.76, 0.45, 3.0), (5.4, 0.2, 6.0)].iter().map(|&(h, a, d)| a * (-t * d).exp() * (TAU * f * h * t).sin()).sum::<f64>()
        })
        .collect()
}

fn kick() -> Vec<f64> {
    (0..8000).map(|i| {
        let t = i as f64 / SR;
        (-t * 12.0).exp() * (TAU * (48.0 * t + 90.0 * (1.0 - (-t * 30.0).exp()) / 30.0)).sin()
    }).collect()
}

fn snare() -> Vec<f64> {
    let mut r = Rng(77);
    (0..7000).map(|i| {
        let t = i as f64 / SR;
        (-t * 18.0).exp() * (0.7 * r.f() + 0.4 * (TAU * 190.0 * t).sin())
    }).collect()
}

fn hat() -> Vec<f64> {
    let mut r = Rng(31);
    let mut lp = 0.0;
    (0..2500).map(|i| {
        let t = i as f64 / SR;
        let n = r.f();
        lp += 0.6 * (n - lp);
        (-t * 70.0).exp() * (n - lp)
    }).collect()
}

/// Pitch register values for MIDI notes (base note 60 = BASE_HZ at 22.05 kHz).
fn pitches() -> Vec<u16> {
    (0..128)
        .map(|n| {
            let hz = 440.0 * 2f64.powf((n as f64 - 69.0) / 12.0);
            (0x0800 as f64 * hz / BASE_HZ).round().min(0x3FFF as f64) as u16
        })
        .collect()
}

// ------------------------------------------------------------------ paintings

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn hashf(x: i64, y: i64) -> f64 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 31;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    (h >> 11) as f64 / (1u64 << 53) as f64
}

fn vnoise(x: f64, y: f64) -> f64 {
    let (xi, yi) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (a, b, c, d) = (hashf(xi, yi), hashf(xi + 1, yi), hashf(xi, yi + 1), hashf(xi + 1, yi + 1));
    let (sx, sy) = (s(fx), s(fy));
    a + (b - a) * sx + (c - a) * sy + (a - b - c + d) * sx * sy
}

fn fbm(x: f64, y: f64) -> f64 {
    (0..5).map(|o| vnoise(x * 2f64.powi(o), y * 2f64.powi(o)) * 0.5f64.powi(o + 1)).sum()
}

/// Golden hour at Gull Rock: the light from the sea, the sun going down.
fn golden(u: f64, v: f64) -> Rgb {
    let horizon = 0.62;
    let sun = (0.30, 0.55);
    if v < horizon {
        let t = v / horizon;
        let mut c = mix([70.0, 60.0, 130.0], [255.0, 150.0, 70.0], t.powf(1.6));
        let d = ((u - sun.0).powi(2) * 1.8 + (v - sun.1).powi(2)).sqrt();
        c = mix(c, [255.0, 230.0, 160.0], (0.06 / d.max(0.001)).powf(1.5).min(1.0));
        if d < 0.045 {
            c = [255.0, 244.0, 200.0];
        }
        let cl = fbm(u * 5.0, v * 14.0);
        c = mix(c, mix([120.0, 70.0, 90.0], [255.0, 190.0, 120.0], 1.0 - t), ((cl - 0.55) * 4.0).clamp(0.0, 0.7));
        // the lighthouse on its rock
        let (lx, lw) = (0.72, 0.022 + (v - 0.30) * 0.04);
        if v > 0.30 && (u - lx).abs() < lw {
            let band = ((v - 0.30) * 18.0) as i32 % 2 == 1;
            let shade = 0.25 + 0.4 * (1.0 - (u - lx + lw) / (2.0 * lw));
            c = if band { [120.0 * shade, 30.0 * shade, 30.0 * shade] } else { [210.0 * shade, 170.0 * shade, 150.0 * shade] };
        }
        if v > 0.26 && v < 0.30 && (u - lx).abs() < 0.03 {
            c = [40.0, 30.0, 34.0];
            if v > 0.27 && v < 0.29 && (u - lx).abs() < 0.02 {
                c = [255.0, 220.0, 140.0]; // the lamp, already lit
            }
        }
        let rock = horizon - 0.06 * (1.0 - ((u - lx) / 0.12).powi(2)).max(0.0) - 0.01 * fbm(u * 30.0, 1.0);
        if v > rock && (u - lx).abs() < 0.13 {
            c = [36.0, 28.0, 30.0];
        }
        // gulls
        for k in 0..5 {
            let (gx, gy) = (0.18 + k as f64 * 0.07, 0.25 + (k as f64 * 1.7).sin() * 0.05);
            let dx = (u - gx) * 60.0;
            let dy = (v - gy) * 60.0;
            if dx.abs() < 1.0 && (dy - (dx.abs() * 2.8).sin() * 0.25).abs() < 0.06 {
                c = [40.0, 30.0, 40.0];
            }
        }
        c
    } else {
        let t = (v - horizon) / (1.0 - horizon);
        let base = mix([200.0, 110.0, 70.0], [30.0, 30.0, 60.0], t.powf(0.6));
        let wave = vnoise(u * 40.0 / (0.2 + t), v * 300.0);
        let glitter = (-(u - sun.0).powi(2) / (0.002 + 0.02 * t)).exp() * ((wave - 0.6) * 5.0).clamp(0.0, 1.0);
        mix(base, [255.0, 235.0, 190.0], glitter) .map(|x| x * (0.9 + 0.2 * wave))
    }
}

/// The Albatross in Kettle Harbour at night, lanterns lit.
fn harbour(u: f64, v: f64) -> Rgb {
    let horizon = 0.58;
    let mut c = if v < horizon {
        let t = v / horizon;
        let mut c = mix([6.0, 8.0, 28.0], [40.0, 40.0, 80.0], t);
        if hashf((u * 640.0) as i64, (v * 480.0) as i64) > 0.996 - 0.002 * (1.0 - t) {
            c = [230.0, 230.0, 255.0];
        }
        let moon = ((u - 0.8).powi(2) + (v - 0.18).powi(2)).sqrt();
        c = mix(c, [220.0, 220.0, 230.0], (0.035 / moon).powi(3).min(1.0));
        // the harbour town on the hill
        let hill = horizon - 0.12 - 0.05 * (u * 7.0).sin() - 0.03 * fbm(u * 8.0, 2.0);
        if v > hill {
            c = [18.0, 18.0, 26.0];
            let (cx, cy) = ((u * 48.0) as i64, (v * 90.0) as i64);
            if hashf(cx, cy) > 0.86 && (u * 48.0).fract() > 0.3 && (v * 90.0).fract() > 0.4 {
                c = [255.0, 200.0, 110.0];
            }
        }
        c
    } else {
        let t = (v - horizon) / (1.0 - horizon);
        let w = vnoise(u * 50.0, v * 260.0);
        let mut c = mix([20.0, 24.0, 50.0], [4.0, 6.0, 16.0], t);
        // reflections of the town and the lanterns
        let refl = hashf((u * 48.0) as i64, 7) > 0.8;
        if refl && w > 0.5 {
            c = mix(c, [160.0, 110.0, 60.0], (1.0 - t) * 0.6);
        }
        c
    };
    // the trawler: hull, wheelhouse, mast, lanterns
    let (bx, by) = (0.42, 0.66);
    let hx = (u - bx) / 0.22;
    let hull_top = by - 0.035;
    if hx.abs() < 1.0 && v > hull_top && v < by + 0.04 - 0.03 * hx * hx {
        c = [40.0, 16.0, 14.0];
        if v < hull_top + 0.008 {
            c = [200.0, 190.0, 170.0];
        }
    }
    if u > bx - 0.08 && u < bx + 0.02 && v > hull_top - 0.07 && v < hull_top {
        c = [190.0, 180.0, 160.0];
        if v > hull_top - 0.05 && v < hull_top - 0.03 && ((u - bx + 0.08) * 60.0).fract() < 0.5 {
            c = [255.0, 210.0, 120.0];
        }
    }
    if (u - (bx + 0.08)).abs() < 0.002 && v > hull_top - 0.25 && v < hull_top {
        c = [60.0, 50.0, 40.0];
    }
    for (lx, ly) in [(bx + 0.08, hull_top - 0.25), (bx - 0.2, hull_top - 0.01), (bx + 0.21, hull_top - 0.01)] {
        let d = ((u - lx).powi(2) + (v - ly).powi(2)).sqrt();
        c = mix(c, [255.0, 220.0, 150.0], (0.008 / d).powi(2).min(1.0));
    }
    c
}

/// 4-bit water: indices 1..15 in tiling bands (colours cycle at run time).
fn water_tex() -> Vec<u32> {
    let mut w = vec![0u32; 64 * 64 / 8];
    for y in 0..64 {
        for x in 0..64 {
            let (u, v) = (x as f64 / 64.0 * TAU, y as f64 / 64.0 * TAU);
            let s = (u + v * 2.0).sin() * 0.5 + (2.0 * u - v + (v * 3.0).sin()).sin() * 0.35 + (3.0 * v + u.sin() * 1.5).sin() * 0.3;
            let i = 1 + (((s + 1.2) / 2.4 * 15.0).floor() as i64).clamp(0, 14) as u32;
            let k = y * 64 + x;
            w[k / 8] |= i << ((k % 8) * 4);
        }
    }
    w
}

/// 8-bit moon: a cratered disc in 255 greys (index 0 = transparent).
fn moon_tex() -> (Vec<u32>, Vec<u32>) {
    let mut t = vec![0u8; 64 * 64];
    for y in 0..64 {
        for x in 0..64 {
            let (dx, dy) = ((x as f64 - 31.5) / 30.0, (y as f64 - 31.5) / 30.0);
            let d = (dx * dx + dy * dy).sqrt();
            if d < 1.0 {
                let shade = 0.55 + 0.45 * (1.0 - d * d).sqrt() * (0.7 - 0.3 * dx - 0.2 * dy).clamp(0.0, 1.0);
                let crater = fbm(x as f64 / 9.0 + 3.0, y as f64 / 9.0);
                t[y * 64 + x] = (1.0 + 254.0 * (shade * (0.8 + 0.3 * crater)).clamp(0.0, 1.0)) as u8;
            }
        }
    }
    let words = t.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let clut: Vec<u32> = (0..128)
        .map(|k| {
            let px = |i: u32| -> u32 {
                if i == 0 { 0 } else {
                    let g = i * 31 / 255;
                    g | ((g * 30 / 31) << 5) | ((g * 26 / 31) << 10)
                }
            };
            px(2 * k) | (px(2 * k + 1) << 16)
        })
        .collect();
    (words, clut)
}

/// 15-bit glass: a 32x32 stained-glass lens pattern (colours direct).
fn glass_tex() -> Vec<u32> {
    let mut px = vec![0u16; 32 * 32];
    for y in 0..32 {
        for x in 0..32 {
            let (dx, dy) = (x as f64 - 15.5, y as f64 - 15.5);
            let r = (dx * dx + dy * dy).sqrt();
            let a = dy.atan2(dx);
            let ring = (r / 4.0) as i32;
            let seg = ((a + PI) / (TAU / 8.0)) as i32;
            let lead = (r % 4.0) < 0.7 || ((a + PI) % (TAU / 8.0)) < 0.09;
            let (rr, gg, bb) = if lead {
                (2, 2, 3)
            } else {
                match (ring + seg) % 4 {
                    0 => (28, 22, 8),
                    1 => (8, 18, 28),
                    2 => (26, 10, 8),
                    _ => (12, 26, 14),
                }
            };
            // bit 15 set: drawn semi-transparent where the primitive asks
            px[y * 32 + x] = rr | (gg << 5) | (bb << 10) | 0x8000;
        }
    }
    px.chunks(2).map(|p| p[0] as u32 | ((p[1] as u32) << 16)).collect()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../shared/adpcm.rs");
    println!("cargo:rerun-if-changed=../shared/mdec.rs");
    let out = std::env::var("OUT_DIR").unwrap();
    let mut data: Vec<u8> = vec![];
    let mut rs = String::from("// generated by build.rs\n");
    let mut put = |rs: &mut String, name: &str, bytes: &[u8]| {
        while data.len() % 64 != 0 {
            data.push(0);
        }
        writeln!(rs, "pub const {}: (usize, usize) = ({}, {});", name, data.len(), bytes.len()).unwrap();
        data.extend_from_slice(bytes);
    };

    // instruments, all in one SPU upload
    let mut spu = vec![];
    let instruments: [(&str, Vec<f64>, bool, f64); 10] = [
        ("PAD", pad(), true, 0.8),
        ("BASS", bass(), true, 0.85),
        ("LEAD", lead(), true, 0.75),
        ("LFO", lfo(), true, 0.012),
        ("PIANO", piano(), false, 0.85),
        ("BELL", bell(), false, 0.8),
        ("KICK", kick(), false, 0.95),
        ("SNARE", snare(), false, 0.85),
        ("HAT", hat(), false, 0.6),
        ("SILENCE", vec![0.0; 28], true, 0.0),
    ];
    for (name, v, looped, gain) in instruments {
        writeln!(rs, "pub const I_{}: u32 = {};", name, spu.len()).unwrap();
        spu.extend(adpcm(&pcm(&v, if gain == 0.0 { 0.0 } else { gain }), looped));
    }
    while spu.len() % 64 != 0 {
        spu.push(0);
    }
    put(&mut rs, "SPU", &spu);
    writeln!(rs, "pub static PITCH: [u16; 128] = {:?};", pitches()).unwrap();

    // textures
    let words = |v: &[u32]| v.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    put(&mut rs, "WATER", &words(&water_tex()));
    let (moon, moon_clut) = moon_tex();
    put(&mut rs, "MOON", &words(&moon));
    put(&mut rs, "MOON_CLUT", &words(&moon_clut));
    put(&mut rs, "GLASS", &words(&glass_tex()));

    // paintings: 40 columns each, MDEC streams for 24-bit decoding
    let qt = quant_tables();
    writeln!(rs, "pub const QUANT: [u8; 128] = {:?};", qt).unwrap();
    writeln!(rs, "pub const SCALE: [i16; 64] = {:?};", scale_table()).unwrap();
    for (name, f) in [("GOLDEN", golden as fn(f64, f64) -> Rgb), ("HARBOUR", harbour)] {
        let img = Img::render(640, 480, 2, f);
        let (q, cols) = encode_to(&img, 96 * 1024, &qt);
        let mut offs = vec![];
        let mut bytes = vec![];
        for c in &cols {
            offs.push(((bytes.len() / 4) as u32, c.len() as u32));
            bytes.extend(words(c));
        }
        put(&mut rs, name, &bytes);
        writeln!(rs, "pub const {}_COLS: [(u32, u32); 40] = {:?}; // q = {}", name, offs, q).unwrap();
    }
    std::fs::write(format!("{}/data.bin", out), &data).unwrap();
    std::fs::write(format!("{}/assets.rs", out), rs).unwrap();
}
