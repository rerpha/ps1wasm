//! CD-ROM sector EDC (CRC-32, polynomial 0x8001801B reflected) and ECC
//! (Reed-Solomon P/Q parity over GF(2^8), generator 0x11D), for rebuilding
//! the parts of a sector that ECM leaves out.

const fn edc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut e = i as u32;
        let mut j = 0;
        while j < 8 {
            e = (e >> 1) ^ if e & 1 != 0 { 0xD801_8001 } else { 0 };
            j += 1;
        }
        t[i] = e;
        i += 1;
    }
    t
}
const EDC: [u32; 256] = edc_table();

pub fn edc(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |e, &b| (e >> 8) ^ EDC[((e ^ b as u32) & 0xFF) as usize])
}

const fn ecc_tables() -> ([u8; 256], [u8; 256]) {
    let (mut f, mut b) = ([0u8; 256], [0u8; 256]);
    let mut i = 0;
    while i < 256 {
        let j = ((i << 1) ^ if i & 0x80 != 0 { 0x11D } else { 0 }) & 0xFF;
        f[i] = j as u8;
        b[i ^ j] = i as u8;
        i += 1;
    }
    (f, b)
}
const ECC: ([u8; 256], [u8; 256]) = ecc_tables();

fn ecc_block(s: &mut [u8; 2352], major_count: usize, minor_count: usize, major_mult: usize, minor_inc: usize, dest: usize) {
    let (f, b) = (&ECC.0, &ECC.1);
    let size = major_count * minor_count;
    for major in 0..major_count {
        let mut index = (major >> 1) * major_mult + (major & 1);
        let (mut ea, mut eb) = (0u8, 0u8);
        for _ in 0..minor_count {
            let t = s[0xC + index];
            index += minor_inc;
            if index >= size {
                index -= size;
            }
            ea ^= t;
            eb ^= t;
            ea = f[ea as usize];
        }
        ea = b[(f[ea as usize] ^ eb) as usize];
        s[dest + major] = ea;
        s[dest + major + major_count] = ea ^ eb;
    }
}

/// P and Q parity (bytes 0x81C..0x930) of a Mode 1 or Mode 2 Form 1 sector;
/// Mode 2 computes it with the header (bytes 0x0C..0x10) taken as zero.
pub fn ecc(s: &mut [u8; 2352], zero_header: bool) {
    let header: [u8; 4] = s[12..16].try_into().unwrap();
    if zero_header {
        s[12..16].fill(0);
    }
    ecc_block(s, 86, 24, 2, 86, 0x81C);
    ecc_block(s, 52, 43, 86, 88, 0x8C8);
    s[12..16].copy_from_slice(&header);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Night Signal disc was mastered by demos/night-signal/master.mjs,
    /// a separate implementation: its Form 1 sectors must check out.
    #[test]
    fn matches_the_demo_discs_sectors() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../demos/night-signal/night-signal.bin");
        let bin = std::fs::read(path).expect("night-signal.bin");
        for lba in [16usize, 20, 21, 40, 100] {
            let mut s: [u8; 2352] = bin[lba * 2352..(lba + 1) * 2352].try_into().unwrap();
            assert_eq!(s[18] & 0x20, 0, "Form 1");
            let want = s;
            assert_eq!(edc(&s[16..2072]), u32::from_le_bytes(s[2072..2076].try_into().unwrap()), "EDC of LBA {}", lba);
            s[0x81C..].fill(0);
            ecc(&mut s, true);
            assert!(s == want, "ECC of LBA {}", lba);
        }
    }
}
