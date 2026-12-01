//! Host-side asset build: renders original procedural pictures and a short
//! looping animation, then encodes them as MDEC bitstreams (YCbCr 4:2:0,
//! 8x8 DCT, zigzag quantisation, run-length codes) column by column, so the
//! PlayStation can decode one 16-pixel strip at a time and upload it.
//! Writes data.bin and assets.rs into OUT_DIR.

use std::f64::consts::PI;
use std::fmt::Write as _;

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61,
    54, 47, 55, 62, 63,
];

type Rgb = [f64; 3];
/// A picture as a function of normalised screen position.
type Shader = fn(f64, f64) -> Rgb;

struct Img {
    w: usize,
    h: usize,
    px: Vec<Rgb>, // 0..255
}

impl Img {
    fn render(w: usize, h: usize, ss: usize, f: impl Fn(f64, f64) -> Rgb + Sync) -> Img {
        let mut px = vec![[0.0; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0; 3];
                for sy in 0..ss {
                    for sx in 0..ss {
                        let u = (x as f64 + (sx as f64 + 0.5) / ss as f64) / w as f64;
                        let v = (y as f64 + (sy as f64 + 0.5) / ss as f64) / h as f64;
                        let c = f(u, v);
                        for k in 0..3 {
                            acc[k] += c[k];
                        }
                    }
                }
                let n = (ss * ss) as f64;
                px[y * w + x] = [(acc[0] / n).clamp(0.0, 255.0), (acc[1] / n).clamp(0.0, 255.0), (acc[2] / n).clamp(0.0, 255.0)];
            }
        }
        Img { w, h, px }
    }
}

// ---------------------------------------------------------------- pictures

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn palette(t: f64, stops: &[Rgb]) -> Rgb {
    let n = stops.len();
    let t = t.rem_euclid(1.0) * n as f64;
    let i = t.floor() as usize;
    mix(stops[i % n], stops[(i + 1) % n], t - t.floor())
}

/// Mandelbrot set with smooth (continuous) colouring.
fn fractal(u: f64, v: f64) -> Rgb {
    let (cx, cy, span) = (-0.7453, 0.1127, 0.0065);
    let x0 = cx + (u - 0.5) * span;
    let y0 = cy + (v - 0.5) * span * 0.75;
    let (mut x, mut y) = (0.0f64, 0.0f64);
    let max = 700;
    let mut i = 0;
    while x * x + y * y < 256.0 && i < max {
        let t = x * x - y * y + x0;
        y = 2.0 * x * y + y0;
        x = t;
        i += 1;
    }
    if i == max {
        return [6.0, 4.0, 18.0];
    }
    let smooth = i as f64 + 1.0 - (x * x + y * y).ln().ln() / 2f64.ln();
    let stops = [[8.0, 12.0, 60.0], [20.0, 120.0, 170.0], [250.0, 230.0, 160.0], [230.0, 90.0, 40.0], [120.0, 20.0, 90.0]];
    palette(smooth / 48.0, &stops)
}

type V3 = [f64; 3];
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: V3) -> V3 {
    mul(a, 1.0 / dot(a, a).sqrt())
}

struct Ball {
    c: V3,
    r: f64,
    col: Rgb,
    refl: f64,
}

const BALLS: [Ball; 5] = [
    Ball { c: [0.0, 1.0, 0.0], r: 1.0, col: [235.0, 235.0, 245.0], refl: 0.75 },
    Ball { c: [-2.1, 0.7, 0.9], r: 0.7, col: [240.0, 80.0, 120.0], refl: 0.25 },
    Ball { c: [2.0, 0.6, 0.5], r: 0.6, col: [70.0, 200.0, 240.0], refl: 0.3 },
    Ball { c: [0.9, 0.35, -1.6], r: 0.35, col: [250.0, 200.0, 60.0], refl: 0.2 },
    Ball { c: [-1.0, 0.3, -1.9], r: 0.3, col: [120.0, 240.0, 130.0], refl: 0.2 },
];

fn hit(o: V3, d: V3) -> Option<(f64, usize)> {
    let mut best: Option<(f64, usize)> = None;
    for (i, b) in BALLS.iter().enumerate() {
        let oc = sub(o, b.c);
        let bb = dot(oc, d);
        let disc = bb * bb - dot(oc, oc) + b.r * b.r;
        if disc > 0.0 {
            let t = -bb - disc.sqrt();
            if t > 1e-4 && best.is_none_or(|(bt, _)| t < bt) {
                best = Some((t, i));
            }
        }
    }
    best
}

fn trace(o: V3, d: V3, depth: u32) -> Rgb {
    let light = norm([-0.6, 1.0, -0.5]);
    let sky = |d: V3| mix([250.0, 190.0, 160.0], [40.0, 70.0, 150.0], d[1].clamp(0.0, 1.0).powf(0.6));
    let ball = hit(o, d);
    let floor_t = if d[1] < -1e-6 { -o[1] / d[1] } else { f64::INFINITY };
    match ball {
        Some((t, i)) if t < floor_t => {
            let b = &BALLS[i];
            let p = add(o, mul(d, t));
            let n = norm(sub(p, b.c));
            let shadow = hit(p, light).is_some();
            let diff = if shadow { 0.0 } else { dot(n, light).max(0.0) };
            let r = sub(d, mul(n, 2.0 * dot(d, n)));
            let spec = if shadow { 0.0 } else { dot(r, light).max(0.0).powf(40.0) * 255.0 };
            let base = mul(b.col, 0.15 + 0.85 * diff);
            let refl = if depth > 0 { trace(p, r, depth - 1) } else { sky(r) };
            let c = mix(base, refl, b.refl);
            [c[0] + spec, c[1] + spec, c[2] + spec]
        }
        _ if floor_t.is_finite() => {
            let p = add(o, mul(d, floor_t));
            let check = ((p[0].floor() + p[2].floor()) as i64).rem_euclid(2) == 0;
            let base = if check { [230.0, 225.0, 215.0] } else { [60.0, 60.0, 80.0] };
            let shadow = hit(p, light).is_some();
            let lit = if shadow { 0.35 } else { 1.0 };
            let fade = (-floor_t / 30.0).exp();
            let refl = if depth > 0 { trace(p, [d[0], -d[1], d[2]], depth - 1) } else { sky(d) };
            let c = mix(mul(base, lit), refl, 0.15);
            mix(sky(d), c, fade)
        }
        _ => sky(d),
    }
}

fn spheres(u: f64, v: f64) -> Rgb {
    let eye = [0.0, 1.6, -5.5];
    let d = norm([(u - 0.5) * 1.6, (0.5 - v) * 1.2 - 0.12, 1.4]);
    trace(eye, d, 3)
}

fn hash(x: i64, y: i64) -> f64 {
    let mut h = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) as u64;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xFFFF) as f64 / 65535.0
}

fn noise(x: f64, y: f64) -> f64 {
    let (xi, yi) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let a = hash(xi, yi) + (hash(xi + 1, yi) - hash(xi, yi)) * s(fx);
    let b = hash(xi, yi + 1) + (hash(xi + 1, yi + 1) - hash(xi, yi + 1)) * s(fx);
    a + (b - a) * s(fy)
}

fn dune_height(x: f64, z: f64) -> f64 {
    let ridge = |x: f64, z: f64, f: f64| 1.0 - ((x * f + noise(x * 0.2, z * 0.2) * 3.0).sin()).abs();
    ridge(x + z * 0.4, z, 0.35) * 1.4 + ridge(x * 0.7 - z * 0.3, z, 0.9) * 0.35 + noise(x * 0.8, z * 0.8) * 0.3
}

fn dunes(u: f64, v: f64) -> Rgb {
    let sun = norm([0.5, 0.18, 1.0]);
    let eye = [0.0, 2.6, 0.0];
    let d = norm([(u - 0.5) * 1.6, (0.5 - v) * 1.2 - 0.05, 1.0]);
    let sky = {
        let t = d[1].clamp(0.0, 1.0);
        let base = mix([255.0, 150.0, 90.0], [50.0, 40.0, 110.0], t.powf(0.5));
        let s = dot(d, sun).max(0.0);
        let glow = s.powf(12.0) * 120.0 + s.powf(400.0) * 255.0;
        [base[0] + glow, base[1] + glow * 0.8, base[2] + glow * 0.5]
    };
    let mut t = 0.1;
    for _ in 0..240 {
        let p = add(eye, mul(d, t));
        let h = dune_height(p[0], p[2]);
        if p[1] < h {
            let e = 0.02;
            let n = norm([dune_height(p[0] - e, p[2]) - dune_height(p[0] + e, p[2]), 2.0 * e, dune_height(p[0], p[2] - e) - dune_height(p[0], p[2] + e)]);
            let diff = dot(n, sun).max(0.0);
            let sand = mix([120.0, 60.0, 50.0], [250.0, 170.0, 100.0], diff.powf(0.8));
            let haze = 1.0 - (-t / 28.0).exp();
            return mix(sand, mix([255.0, 150.0, 90.0], [200.0, 120.0, 120.0], 0.3), haze);
        }
        t += (p[1] - h).max(0.02) * 0.5 + t * 0.004;
        if t > 80.0 {
            break;
        }
    }
    sky
}

/// Tunnel flight, frame `f` of `n` (seamless loop).
fn tunnel(u: f64, v: f64, f: usize, n: usize) -> Rgb {
    let ph = f as f64 / n as f64;
    let (dx, dy) = ((u - 0.5) * 1.43, v - 0.5);
    let r = (dx * dx + dy * dy).sqrt().max(1e-3);
    let a = dy.atan2(dx) / (2.0 * PI) + ph * 0.25;
    let depth = 0.12 / r + ph;
    let s = ((a * 8.0 * 2.0 * PI).sin() * (depth * 4.0 * 2.0 * PI).sin()).abs();
    let stripe = 0.5 + 0.5 * (depth * 2.0 * PI).cos();
    let c = palette(depth + a, &[[255.0, 70.0, 160.0], [90.0, 220.0, 255.0], [255.0, 210.0, 90.0], [150.0, 90.0, 255.0]]);
    let light = (0.35 + 0.65 * s) * (0.6 + 0.4 * stripe);
    let fog = (r * 3.0).min(1.0);
    mul(c, light * fog)
}

// ---------------------------------------------------------------- MDEC encoding

fn quant_tables() -> [u8; 128] {
    let mut q = [0u8; 128];
    for k in 0..64 {
        q[k] = if k == 0 { 2 } else { (6 + k * 3 / 4).min(63) as u8 };
        q[64 + k] = if k == 0 { 2 } else { (10 + k).min(80) as u8 };
    }
    q
}

fn scale_table() -> [i16; 64] {
    let mut s = [0i16; 64];
    for u in 0..8 {
        for y in 0..8 {
            let c = if u == 0 { 1.0 / 2f64.sqrt() } else { 1.0 };
            s[u * 8 + y] = (32768.0 * c * ((2 * y + 1) as f64 * u as f64 * PI / 16.0).cos()).round().clamp(-32768.0, 32767.0) as i16;
        }
    }
    s
}

fn fdct(f: &[f64; 64]) -> [f64; 64] {
    let mut out = [0.0; 64];
    for v in 0..8 {
        for u in 0..8 {
            let cu = if u == 0 { 1.0 / 2f64.sqrt() } else { 1.0 };
            let cv = if v == 0 { 1.0 / 2f64.sqrt() } else { 1.0 };
            let mut s = 0.0;
            for y in 0..8 {
                for x in 0..8 {
                    s += f[y * 8 + x] * ((2 * x + 1) as f64 * u as f64 * PI / 16.0).cos() * ((2 * y + 1) as f64 * v as f64 * PI / 16.0).cos();
                }
            }
            out[v * 8 + u] = 0.25 * cu * cv * s;
        }
    }
    out
}

/// DCT coefficients of every block, macroblocks in column-major order.
fn transform(img: &Img) -> Vec<[[f64; 64]; 6]> {
    let mut mbs = vec![];
    for mx in 0..img.w / 16 {
        for my in 0..img.h / 16 {
            let mut y = [[0.0; 64]; 4];
            let (mut cb, mut cr) = ([0.0; 64], [0.0; 64]);
            for py in 0..16 {
                for px in 0..16 {
                    let [r, g, b] = img.px[(my * 16 + py) * img.w + mx * 16 + px];
                    let lum = 0.299 * r + 0.587 * g + 0.114 * b;
                    y[(py / 8) * 2 + px / 8][(py % 8) * 8 + px % 8] = lum - 128.0;
                    let ci = (py / 2) * 8 + px / 2;
                    cb[ci] += (b - lum) / 1.772 / 4.0;
                    cr[ci] += (r - lum) / 1.402 / 4.0;
                }
            }
            mbs.push([fdct(&cr), fdct(&cb), fdct(&y[0]), fdct(&y[1]), fdct(&y[2]), fdct(&y[3])]);
        }
    }
    mbs
}

fn encode_block(f: &[f64; 64], qt: &[u8], q: u32, out: &mut Vec<u16>) {
    let dc = (f[0] / qt[0] as f64).round().clamp(-512.0, 511.0) as i32;
    out.push(((q as u16) << 10) | (dc as u16 & 0x3FF));
    let mut run = 0u16;
    for k in 1..64 {
        let a = (f[ZIGZAG[k]] * 8.0 / (qt[k] as f64 * q as f64)).round().clamp(-512.0, 511.0) as i32;
        if a == 0 {
            run += 1;
        } else {
            out.push((run << 10) | (a as u16 & 0x3FF));
            run = 0;
        }
    }
    out.push(0xFE00);
}

/// Encode at quantiser scale `q`: one word stream per 16-pixel column, each
/// padded with end codes to whole 32-word DMA blocks.
fn encode(mbs: &[[[f64; 64]; 6]], rows: usize, q: u32, qt: &[u8; 128]) -> Vec<Vec<u32>> {
    mbs.chunks(rows)
        .map(|col| {
            let mut h = vec![];
            for mb in col {
                for (b, f) in mb.iter().enumerate() {
                    encode_block(f, if b < 2 { &qt[64..] } else { &qt[..64] }, q, &mut h);
                }
            }
            while h.len() % 64 != 0 {
                h.push(0xFE00);
            }
            h.chunks(2).map(|p| p[0] as u32 | ((p[1] as u32) << 16)).collect()
        })
        .collect()
}

/// Smallest quantiser scale whose encoding fits `budget` bytes.
fn encode_to(img: &Img, budget: usize, qt: &[u8; 128]) -> (u32, Vec<Vec<u32>>) {
    let mbs = transform(img);
    for q in 1..=63 {
        let cols = encode(&mbs, img.h / 16, q, qt);
        let size: usize = cols.iter().map(|c| c.len() * 4).sum();
        if size <= budget || q == 63 {
            return (q, cols);
        }
    }
    unreachable!()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let qt = quant_tables();
    let mut data: Vec<u32> = vec![];
    let mut rs = String::new();
    let mut cols_idx = vec![]; // (offset, len) per column, all images
    let add = |cols: Vec<Vec<u32>>, data: &mut Vec<u32>, cols_idx: &mut Vec<(usize, usize)>| -> usize {
        let first = cols_idx.len();
        for c in cols {
            cols_idx.push((data.len(), c.len()));
            data.extend(c);
        }
        first
    };

    let stills: [(&str, Shader); 3] = [("FRACTAL", fractal), ("SPHERES", spheres), ("DUNES", dunes)];
    writeln!(rs, "pub const STILLS: [Still; {}] = [", stills.len()).unwrap();
    for (name, f) in stills {
        let img = Img::render(640, 480, 2, f);
        let (q, cols) = encode_to(&img, 72 * 1024, &qt);
        let first = add(cols, &mut data, &mut cols_idx);
        writeln!(rs, "    Still {{ name: b\"{}\", q: {}, first: {} }},", name, q, first).unwrap();
    }
    writeln!(rs, "];").unwrap();

    const FRAMES: usize = 24;
    let mut frame_first = vec![];
    for fr in 0..FRAMES {
        let img = Img::render(160, 112, 2, |u, v| tunnel(u, v, fr, FRAMES));
        let (_, cols) = encode_to(&img, 4 * 1024, &qt);
        frame_first.push(add(cols, &mut data, &mut cols_idx));
    }
    writeln!(rs, "pub const FRAMES: [usize; {}] = {:?};", FRAMES, frame_first).unwrap();
    writeln!(rs, "pub const COLUMNS: [(u32, u32); {}] = [", cols_idx.len()).unwrap();
    for (o, l) in &cols_idx {
        write!(rs, "({}, {}),", o, l).unwrap();
    }
    writeln!(rs, "\n];").unwrap();
    writeln!(rs, "pub const QUANT: [u8; 128] = {:?};", qt).unwrap();
    writeln!(rs, "pub const SCALE: [i16; 64] = {:?};", scale_table()).unwrap();

    let bytes: Vec<u8> = data.iter().flat_map(|w| w.to_le_bytes()).collect();
    std::fs::write(out.join("data.bin"), bytes).unwrap();
    std::fs::write(out.join("assets.rs"), rs).unwrap();
}
