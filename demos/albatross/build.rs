//! Host-side asset build: synthesises the sound effects and encodes them as
//! SPU ADPCM, draws the tileable water texture (4-bit, its colours cycled
//! at run time) and the sine table. Writes sounds.bin and assets.rs into
//! OUT_DIR.

use std::f64::consts::TAU;
use std::fmt::Write as _;

const POS: [i32; 5] = [0, 60, 115, 98, 122];
const NEG: [i32; 5] = [0, 0, -52, -55, -60];

/// SPU ADPCM: 16-byte blocks of 28 samples, best filter/shift per block.
/// `looped`: the whole sample repeats (its first block uses no prediction,
/// as it's also reached from the end); otherwise a silent looping block
/// follows so the voice rests quietly.
fn adpcm(x: &[i32], looped: bool) -> Vec<u8> {
    let n = x.len().div_ceil(28);
    let mut out = vec![];
    let (mut o, mut oo) = (0i32, 0i32);
    for k in 0..n {
        let blk: Vec<i32> = (0..28).map(|j| *x.get(k * 28 + j).unwrap_or(&0)).collect();
        let mut best: Option<(i64, u8, Vec<u8>, i32, i32)> = None;
        let filters = if looped && k == 0 { 0..1 } else { 0..5 };
        for f in filters {
            for shift in 0..=12 {
                let (mut a, mut b, mut err) = (o, oo, 0i64);
                let mut nib = vec![];
                for &s in &blk {
                    let p = (a * POS[f] + b * NEG[f] + 32) >> 6;
                    let q = 1 << (12 - shift);
                    let t = ((s - p) as f64 / q as f64).round().clamp(-8.0, 7.0) as i32;
                    let d = (t * q + p).clamp(-32768, 32767);
                    err += ((d - s) as i64).pow(2);
                    nib.push((t & 15) as u8);
                    b = a;
                    a = d;
                }
                if best.as_ref().is_none_or(|bb| err < bb.0) {
                    best = Some((err, (f as u8) << 4 | shift as u8, nib, a, b));
                }
            }
        }
        let (_, param, nib, a, b) = best.unwrap();
        (o, oo) = (a, b);
        let flags = if looped { (if k == 0 { 4 } else { 0 }) | (if k == n - 1 { 3 } else { 0 }) } else { 0 };
        out.push(param);
        out.push(flags);
        for j in 0..14 {
            out.push(nib[2 * j] | nib[2 * j + 1] << 4);
        }
    }
    if !looped {
        out.extend_from_slice(&[0, 7]);
        out.extend_from_slice(&[0; 14]);
    }
    out
}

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

const SR: f64 = 22050.0;

/// A tired diesel: thumping firing pulses over a low growl. One loop.
fn engine() -> Vec<f64> {
    let n = 11025; // 0.5 s: 6 firing cycles
    let mut r = Rng(5);
    let mut lp = 0.0;
    (0..n)
        .map(|i| {
            let t = i as f64 / SR;
            let cyc = (t * 12.0).fract();
            let thump = (-cyc * 18.0).exp() * (TAU * 52.0 * t).sin();
            lp += 0.05 * (r.f() - lp);
            thump + 0.25 * (TAU * 104.0 * t).sin() * (TAU * 12.0 * t).sin().abs() + 0.6 * lp * (-cyc * 6.0).exp()
        })
        .collect()
}

/// Sea swell: filtered noise that rises and falls. One loop.
fn sea() -> Vec<f64> {
    let n = 44100;
    let mut r = Rng(9);
    let (mut a, mut b) = (0.0, 0.0);
    let mut v = vec![0.0; n];
    for pass in 0..2 {
        for (i, s) in v.iter_mut().enumerate() {
            let x = r.f();
            a += 0.08 * (x - a);
            b += 0.01 * (x - b);
            if pass == 1 {
                let swell = 0.55 + 0.45 * (TAU * i as f64 / n as f64).sin().powi(2);
                *s = (a * 0.6 + b * 3.0) * swell;
            }
        }
    }
    v
}

/// Hull on rock: a crack and a heavy scrape.
fn crunch() -> Vec<f64> {
    let mut r = Rng(3);
    let mut lp = 0.0;
    (0..15000)
        .map(|i| {
            let t = i as f64 / SR;
            lp += 0.15 * (r.f() - lp);
            (-t * 6.0).exp() * (lp * 2.0 + 0.8 * (TAU * (70.0 - 30.0 * t) * t).sin()) + (-t * 40.0).exp() * r.f()
        })
        .collect()
}

/// A bell buoy: inharmonic partials, long decay.
fn bell() -> Vec<f64> {
    (0..44100)
        .map(|i| {
            let t = i as f64 / SR;
            [(1.0, 1.0, 1.2), (2.76, 0.5, 2.0), (5.4, 0.25, 3.5), (8.9, 0.12, 6.0)]
                .iter()
                .map(|&(h, a, d)| a * (-t * d).exp() * (TAU * 620.0 * h * t).sin())
                .sum::<f64>()
                * (t / 0.003).min(1.0)
        })
        .collect()
}

/// The ship's horn: a reedy two-tone blast.
fn horn() -> Vec<f64> {
    (0..26000)
        .map(|i| {
            let t = i as f64 / SR;
            let env = (t / 0.08).min(1.0) * ((1.15 - t) / 0.12).clamp(0.0, 1.0);
            let saw = |f: f64| 2.0 * (f * t).fract() - 1.0;
            env * (saw(110.0) + 0.7 * saw(138.6) + 0.2 * (TAU * 220.0 * t).sin())
        })
        .collect()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::env::var("OUT_DIR").unwrap();
    let mut bin = vec![];
    let mut rs = String::new();
    writeln!(rs, "// generated by build.rs").unwrap();
    let sounds: [(&str, Vec<f64>, bool, f64); 5] =
        [("ENGINE", engine(), true, 0.9), ("SEA", sea(), true, 0.8), ("CRUNCH", crunch(), false, 0.95), ("BELL", bell(), false, 0.7), ("HORN", horn(), false, 0.8)];
    for (name, v, looped, gain) in sounds {
        writeln!(rs, "pub const {}: u32 = {};", name, bin.len()).unwrap();
        bin.extend(adpcm(&pcm(&v, gain), looped));
    }
    while bin.len() % 64 != 0 {
        bin.push(0);
    }
    writeln!(rs, "pub const SOUNDS_LEN: usize = {};", bin.len()).unwrap();
    std::fs::write(format!("{}/sounds.bin", out), &bin).unwrap();

    // water: 64x64 texels, 4-bit, indices 1..15 in bands that tile
    let mut water = [0u32; 64 * 64 / 8];
    for y in 0..64 {
        for x in 0..64 {
            let (u, v) = (x as f64 / 64.0 * TAU, y as f64 / 64.0 * TAU);
            let w = (u + v * 2.0).sin() * 0.5 + (2.0 * u - v + (v * 3.0).sin()).sin() * 0.35 + (3.0 * v + u.sin() * 1.5).sin() * 0.3;
            let i = 1 + (((w + 1.2) / 2.4 * 15.0).floor() as i64).clamp(0, 14) as u32;
            let k = y * 64 + x;
            water[k / 8] |= i << ((k % 8) * 4);
        }
    }
    write!(rs, "pub static WATER: [u32; {}] = [", water.len()).unwrap();
    for w in water {
        write!(rs, "{:#x},", w).unwrap();
    }
    writeln!(rs, "];").unwrap();
    write!(rs, "/// sin(i / 256 turn) * 4096\npub static SIN: [i32; 256] = [").unwrap();
    for i in 0..256 {
        write!(rs, "{},", ((i as f64 / 256.0 * TAU).sin() * 4096.0).round() as i32).unwrap();
    }
    writeln!(rs, "];").unwrap();
    std::fs::write(format!("{}/assets.rs", out), rs).unwrap();
}
