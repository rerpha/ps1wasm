//! Host-side asset build for Neon Coast: the radio's instruments and the
//! game's sound effects, synthesised here and encoded as SPU ADPCM.
//! Writes sounds.bin and sounds.rs into OUT_DIR.

use std::f64::consts::TAU;
use std::fmt::Write as _;

include!("../shared/adpcm.rs");

const SR: f64 = 22050.0;
/// Looped instruments repeat every 84 samples at their base pitch: 262.5 Hz
/// (MIDI 60 plays at pitch 0x0800... near enough: see `pitches`).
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

/// Synth pad: three detuned saws (111/112/113 cycles in 9408 samples).
fn pad() -> Vec<f64> {
    let n = 9408;
    let (a, b, c) = (saw_loop(n, 112), saw_loop(n, 113), saw_loop(n, 111));
    (0..n).map(|i| a[i] + 0.8 * b[i] + 0.8 * c[i]).collect()
}

/// Bass two octaves down (28 cycles in 9408): saw and sine.
fn bass() -> Vec<f64> {
    let n = 9408;
    let s = saw_loop(n, 28);
    (0..n).map(|i| 0.45 * s[i] + (TAU * 28.0 * i as f64 / n as f64).sin()).collect()
}

/// Lead: odd harmonics, a hollow square.
fn lead() -> Vec<f64> {
    let n = 2352;
    (0..n)
        .map(|i| {
            let ph = TAU * 28.0 * i as f64 / n as f64;
            [1.0, 3.0, 5.0, 7.0, 9.0, 11.0].iter().map(|&k| (ph * k).sin() / k).sum::<f64>()
        })
        .collect()
}

/// Marimba: a sine with a woody overtone, quick decay.
fn marimba() -> Vec<f64> {
    (0..14000)
        .map(|i| {
            let t = i as f64 / SR;
            let f = BASE_HZ;
            (t / 0.002).min(1.0) * ((TAU * f * t).sin() * (-t * 6.0).exp() + 0.35 * (TAU * f * 3.93 * t).sin() * (-t * 22.0).exp())
        })
        .collect()
}

/// A plucked steel string (Karplus-Strong with a bright pick).
fn guitar() -> Vec<f64> {
    let period = (SR / BASE_HZ).round() as usize;
    let mut r = Rng(5);
    let mut buf: Vec<f64> = (0..period).map(|_| r.f()).collect();
    let mut out = Vec::with_capacity(30000);
    let mut k = 0;
    for _ in 0..30000 {
        let a = buf[k];
        let b = buf[(k + 1) % period];
        let v = 0.4985 * (a + b);
        out.push(a);
        buf[k] = v;
        k = (k + 1) % period;
    }
    out
}

/// Brass stab: saws with a filter that opens and closes.
fn brass() -> Vec<f64> {
    let n = 9000;
    let mut lp = 0.0;
    (0..n)
        .map(|i| {
            let t = i as f64 / SR;
            let ph = BASE_HZ * t;
            let s = 2.0 * (ph - ph.floor()) - 1.0 + 0.6 * (2.0 * (ph * 1.005 - (ph * 1.005).floor()) - 1.0);
            let cut = 0.05 + 0.5 * (t / 0.03).min(1.0) * (-t * 5.0).exp();
            lp += cut * (s - lp);
            lp * (t / 0.01).min(1.0) * (-t * 3.0).exp()
        })
        .collect()
}

fn kick() -> Vec<f64> {
    (0..8000)
        .map(|i| {
            let t = i as f64 / SR;
            (-t * 11.0).exp() * (TAU * (45.0 * t + 110.0 * (1.0 - (-t * 30.0).exp()) / 30.0)).sin()
        })
        .collect()
}

fn snare() -> Vec<f64> {
    let mut r = Rng(77);
    (0..7000)
        .map(|i| {
            let t = i as f64 / SR;
            (-t * 16.0).exp() * (0.75 * r.f() + 0.4 * (TAU * 185.0 * t).sin())
        })
        .collect()
}

/// Clap: three quick noise bursts, then a tail.
fn clap() -> Vec<f64> {
    let mut r = Rng(91);
    (0..6000)
        .map(|i| {
            let t = i as f64 / SR;
            let burst = [0.0, 0.010, 0.020].iter().map(|&s| if t >= s { (-(t - s) * 180.0).exp() } else { 0.0 }).sum::<f64>();
            r.f() * (burst + 0.6 * (-(t - 0.02).max(0.0) * 25.0).exp() * (t >= 0.02) as u8 as f64)
        })
        .collect()
}

fn hat() -> Vec<f64> {
    let mut r = Rng(31);
    let mut lp = 0.0;
    (0..2500)
        .map(|i| {
            let t = i as f64 / SR;
            let n = r.f();
            lp += 0.6 * (n - lp);
            (-t * 70.0).exp() * (n - lp)
        })
        .collect()
}

/// Rimshot / clave: a short knock.
fn rim() -> Vec<f64> {
    (0..2000)
        .map(|i| {
            let t = i as f64 / SR;
            (-t * 90.0).exp() * ((TAU * 1700.0 * t).sin() + 0.5 * (TAU * 820.0 * t).sin())
        })
        .collect()
}

// ------------------------------------------------------------------ effects

/// Engine: a buzzy loop (pulses with a rough edge), pitched by the revs.
fn engine() -> Vec<f64> {
    let n = 1176; // 14 cycles
    (0..n)
        .map(|i| {
            let ph = (14.0 * i as f64 / n as f64).fract();
            let pulse = if ph < 0.3 { 1.0 } else { -0.4 };
            let ph2 = (28.0 * i as f64 / n as f64).fract();
            pulse + 0.5 * (TAU * ph2).sin() + 0.25 * (TAU * 3.0 * ph2).sin()
        })
        .collect()
}

/// Tyre squeal: a whistle that wobbles, over hiss.
fn skid() -> Vec<f64> {
    let n = 9408;
    let mut r = Rng(13);
    let mut lp = 0.0;
    (0..n)
        .map(|i| {
            let ph = TAU * 168.0 * i as f64 / n as f64; // 1050 Hz at base pitch
            let noise = r.f();
            lp += 0.3 * (noise - lp);
            0.7 * (ph + 0.6 * (TAU * 4.0 * i as f64 / n as f64).sin()).sin() + 0.5 * lp
        })
        .collect()
}

/// Siren: a pure-ish tone; the game sweeps its pitch for the wail.
fn siren() -> Vec<f64> {
    let n = 2352;
    (0..n)
        .map(|i| {
            let ph = TAU * 28.0 * i as f64 / n as f64;
            ph.sin() + 0.25 * (3.0 * ph).sin()
        })
        .collect()
}

/// Car horn: two square tones a third apart (B and D#), looped.
fn horn() -> Vec<f64> {
    let n = 9408;
    (0..n)
        .map(|i| {
            let a = (112.0 * i as f64 / n as f64).fract();
            let b = (141.0 * i as f64 / n as f64).fract();
            (if a < 0.5 { 1.0 } else { -1.0 }) + (if b < 0.5 { 0.8 } else { -0.8 })
        })
        .collect()
}

/// Crash: crunching noise with a low thump.
fn crash() -> Vec<f64> {
    let mut r = Rng(3);
    let mut lp = 0.0;
    (0..12000)
        .map(|i| {
            let t = i as f64 / SR;
            let n = r.f();
            lp += 0.15 * (n - lp);
            (-t * 9.0).exp() * (0.8 * lp + 0.6 * n * (-t * 30.0).exp()) + (-t * 20.0).exp() * (TAU * 60.0 * t).sin()
        })
        .collect()
}

/// Cash: two bright bell notes.
fn chime() -> Vec<f64> {
    (0..16000)
        .map(|i| {
            let t = i as f64 / SR;
            let note = |f: f64, s: f64| if t >= s { (-(t - s) * 5.0).exp() * ((TAU * f * (t - s)).sin() + 0.3 * (TAU * f * 2.76 * (t - s)).sin()) } else { 0.0 };
            note(1318.5, 0.0) + note(1975.5, 0.09)
        })
        .collect()
}

/// Pitch register values for MIDI notes (note 60 at BASE_HZ).
fn pitches() -> Vec<u16> {
    (0..128)
        .map(|n| {
            let hz = 440.0 * 2f64.powf((n as f64 - 69.0) / 12.0);
            (0x0800 as f64 * hz / BASE_HZ).round().min(0x3FFF as f64) as u16
        })
        .collect()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../shared/adpcm.rs");
    let out = std::env::var("OUT_DIR").unwrap();
    let mut rs = String::from("// generated by build.rs\n");
    let mut spu = vec![];
    let sounds: [(&str, Vec<f64>, bool, f64); 17] = [
        ("PAD", pad(), true, 0.8),
        ("BASS", bass(), true, 0.85),
        ("LEAD", lead(), true, 0.75),
        ("MARIMBA", marimba(), false, 0.85),
        ("GUITAR", guitar(), false, 0.85),
        ("BRASS", brass(), false, 0.85),
        ("KICK", kick(), false, 0.95),
        ("SNARE", snare(), false, 0.85),
        ("CLAP", clap(), false, 0.8),
        ("HAT", hat(), false, 0.6),
        ("RIM", rim(), false, 0.7),
        ("ENGINE", engine(), true, 0.7),
        ("SKID", skid(), true, 0.6),
        ("SIREN", siren(), true, 0.7),
        ("HORN", horn(), true, 0.6),
        ("CRASH", crash(), false, 0.9),
        ("CHIME", chime(), false, 0.8),
    ];
    for (name, v, looped, gain) in sounds {
        writeln!(rs, "pub const I_{}: u32 = {};", name, spu.len()).unwrap();
        spu.extend(adpcm(&pcm(&v, gain), looped));
    }
    while spu.len() % 64 != 0 {
        spu.push(0);
    }
    writeln!(rs, "pub const SOUNDS_LEN: usize = {};", spu.len()).unwrap();
    writeln!(rs, "pub static PITCH: [u16; 128] = {:?};", pitches()).unwrap();
    std::fs::write(format!("{}/sounds.bin", out), &spu).unwrap();
    std::fs::write(format!("{}/sounds.rs", out), rs).unwrap();
}
