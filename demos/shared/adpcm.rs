// SPU ADPCM encoder shared by the demos' build scripts (host side):
//   include!("../shared/adpcm.rs");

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
