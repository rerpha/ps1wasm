// MDEC encoding for the demos' build scripts (host side): pictures as
// float RGB, YCbCr 4:2:0 macroblocks, 8x8 forward DCT, zigzag quantisation
// and run-length codes, packed into DMA-sized word streams per column.
//   include!("../shared/mdec.rs");   (needs std::f64::consts::PI in scope)

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61,
    54, 47, 55, 62, 63,
];

type Rgb = [f64; 3];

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
