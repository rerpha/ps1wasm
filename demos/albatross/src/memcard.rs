//! Memory card in slot 1, bare metal over SIO0: 128-byte frame reads and
//! writes, and a save file in the standard format (directory entry, title
//! frame with a Shift-JIS name and an icon) so the BIOS card manager lists
//! it like any game's save.

use psx_rt::hw::{delay, w16, xfer};

const NAME: &[u8] = b"BADEMO-00042ALBATROS";

fn select() {
    w16(0x04A, 0x1003); // port 1, TX/RX on
    delay(150);
}

fn deselect() {
    w16(0x04A, 0);
    delay(300);
}

pub fn read(frame: u16, out: &mut [u8; 128]) -> bool {
    select();
    let ok = (|| {
        xfer(0x81);
        xfer(b'R');
        if xfer(0) != 0x5A || xfer(0) != 0x5D {
            return false;
        }
        xfer((frame >> 8) as u8);
        xfer(frame as u8);
        if xfer(0) != 0x5C || xfer(0) != 0x5D {
            return false;
        }
        let mut sum = xfer(0) ^ xfer(0);
        for b in out.iter_mut() {
            *b = xfer(0);
            sum ^= *b;
        }
        xfer(0) == sum && xfer(0) == b'G'
    })();
    deselect();
    ok
}

pub fn write(frame: u16, data: &[u8; 128]) -> bool {
    select();
    let ok = (|| {
        xfer(0x81);
        xfer(b'W');
        if xfer(0) != 0x5A || xfer(0) != 0x5D {
            return false;
        }
        let (hi, lo) = ((frame >> 8) as u8, frame as u8);
        xfer(hi);
        xfer(lo);
        let mut sum = hi ^ lo;
        for &b in data {
            xfer(b);
            sum ^= b;
        }
        xfer(sum);
        xfer(0) == 0x5C && xfer(0) == 0x5D && xfer(0) == b'G'
    })();
    deselect();
    ok
}

/// What the game keeps on the card.
#[derive(Clone, Copy, Default)]
pub struct Log {
    pub crossings: u32,
    /// Best crossing: frames taken and scrapes (0 = none yet).
    pub best_frames: u32,
    pub best_scrapes: u32,
    /// Fish landed in all, and how many of them were wrong.
    pub fish: u32,
    pub wrong: u32,
}

const MAGIC: &[u8; 4] = b"ALB1";

fn checksum(f: &mut [u8; 128]) {
    f[127] = f[..127].iter().fold(0, |a, &b| a ^ b);
}

/// Our directory entry: Some(block) if the save exists. None if the card
/// is missing or unformatted.
fn find(buf: &mut [u8; 128]) -> Option<Option<usize>> {
    if !read(0, buf) || &buf[..2] != b"MC" {
        return None;
    }
    for b in 1..16 {
        if !read(b as u16, buf) {
            return None;
        }
        if buf[0] == 0x51 && &buf[10..10 + NAME.len()] == NAME && buf[10 + NAME.len()] == 0 {
            return Some(Some(b));
        }
    }
    Some(None)
}

/// Read the log; None if there's no usable card.
pub fn load() -> Option<Log> {
    let mut f = [0u8; 128];
    let block = find(&mut f)?;
    let Some(b) = block else { return Some(Log::default()) };
    if !read((b * 64 + 2) as u16, &mut f) || &f[..4] != MAGIC {
        return Some(Log::default());
    }
    let u = |i: usize| u32::from_le_bytes([f[i], f[i + 1], f[i + 2], f[i + 3]]);
    Some(Log { crossings: u(4), best_frames: u(8), best_scrapes: u(12), fish: u(16), wrong: u(20) })
}

/// Write the log, creating the save (one block) if needed. False if there's
/// no formatted card or it's full.
pub fn save(log: &Log) -> bool {
    let mut f = [0u8; 128];
    let Some(found) = find(&mut f) else { return false };
    let b = match found {
        Some(b) => b,
        None => {
            // claim the first free block
            let mut free = None;
            for b in 1..16 {
                if !read(b as u16, &mut f) {
                    return false;
                }
                if f[0] == 0xA0 {
                    free = Some(b);
                    break;
                }
            }
            let Some(b) = free else { return false };
            if !(write((b * 64) as u16, &title_frame()) && write((b * 64 + 1) as u16, &icon_frame())) {
                return false;
            }
            f = [0; 128];
            f[0] = 0x51;
            f[4..8].copy_from_slice(&0x2000u32.to_le_bytes());
            f[8] = 0xFF;
            f[9] = 0xFF;
            f[10..10 + NAME.len()].copy_from_slice(NAME);
            checksum(&mut f);
            if !write(b as u16, &f) {
                return false;
            }
            b
        }
    };
    f = [0; 128];
    f[..4].copy_from_slice(MAGIC);
    f[4..8].copy_from_slice(&log.crossings.to_le_bytes());
    f[8..12].copy_from_slice(&log.best_frames.to_le_bytes());
    f[12..16].copy_from_slice(&log.best_scrapes.to_le_bytes());
    f[16..20].copy_from_slice(&log.fish.to_le_bytes());
    f[20..24].copy_from_slice(&log.wrong.to_le_bytes());
    write((b * 64 + 2) as u16, &f)
}

/// "SC" header, a one-frame icon, one block, the title in full-width
/// Shift-JIS, and the icon's 16 colours.
fn title_frame() -> [u8; 128] {
    let mut f = [0u8; 128];
    f[0] = b'S';
    f[1] = b'C';
    f[2] = 0x11;
    f[3] = 1;
    for (i, &c) in b"ALBATROSS  THE LAST MILE".iter().enumerate() {
        let sj: u16 = match c {
            b'A'..=b'Z' => 0x8260 + u16::from(c - b'A'),
            b'0'..=b'9' => 0x824F + u16::from(c - b'0'),
            _ => 0x8140,
        };
        f[4 + 2 * i] = (sj >> 8) as u8;
        f[5 + 2 * i] = sj as u8;
    }
    let pal: [u16; 4] = [0x0000, 0x4C63, 0x7FFF, 0x0C9F]; // clear, sea blue, white, red
    for (i, &c) in pal.iter().enumerate() {
        f[0x60 + 2 * i..0x62 + 2 * i].copy_from_slice(&c.to_le_bytes());
    }
    f
}

/// 16x16 icon, 4-bit: a little red-hulled boat on blue water.
fn icon_frame() -> [u8; 128] {
    const ART: [&[u8; 16]; 16] = [
        b"1111111111111111",
        b"1111111211111111",
        b"1111111221111111",
        b"1111111222111111",
        b"1111111222211111",
        b"1111111222221111",
        b"1111111211111111",
        b"1133333333333311",
        b"1113333333333111",
        b"1111333333331111",
        b"1111111111111111",
        b"1211111121111112",
        b"1111111111111111",
        b"1111211111112111",
        b"1111111111111111",
        b"1111111111111111",
    ];
    let mut f = [0u8; 128];
    for (y, row) in ART.iter().enumerate() {
        for (x, &c) in row.iter().enumerate() {
            f[y * 8 + x / 2] |= (c - b'0') << ((x & 1) * 4);
        }
    }
    f
}
