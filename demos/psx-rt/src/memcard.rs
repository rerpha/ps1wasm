//! Memory card in slot 1, bare metal over SIO0: 128-byte frame reads and
//! writes, and a one-block save file in the standard format (directory
//! entry, title frame with a Shift-JIS name and an icon) so the BIOS card
//! manager lists it like any game's save. The game's data is one frame.

use crate::hw::{delay, w16, xfer};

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

/// A game's save file: its directory name (20 bytes, region + product
/// code + name), the title the card manager shows, a 16x16 icon in four
/// colours ('0'..'3' per pixel) and those colours (15-bit).
pub struct File {
    pub name: &'static [u8; 20],
    pub title: &'static [u8],
    pub icon: [&'static [u8; 16]; 16],
    pub palette: [u16; 4],
}

fn checksum(f: &mut [u8; 128]) {
    f[127] = f[..127].iter().fold(0, |a, &b| a ^ b);
}

/// Our directory entry: Some(block) if the save exists. None if the card
/// is missing or unformatted.
fn find(file: &File, buf: &mut [u8; 128]) -> Option<Option<usize>> {
    if !read(0, buf) || &buf[..2] != b"MC" {
        return None;
    }
    for b in 1..16 {
        if !read(b as u16, buf) {
            return None;
        }
        if buf[0] == 0x51 && &buf[10..30] == file.name && buf[30] == 0 {
            return Some(Some(b));
        }
    }
    Some(None)
}

/// The save's data frame: None without a usable card, Some(None) if the
/// card has no save of ours.
pub fn load(file: &File) -> Option<Option<[u8; 128]>> {
    let mut f = [0u8; 128];
    let Some(b) = find(file, &mut f)? else { return Some(None) };
    Some(read((b * 64 + 2) as u16, &mut f).then_some(f))
}

/// Write the data frame, creating the save (one block) if needed. False if
/// there's no formatted card or it's full.
pub fn save(file: &File, data: &[u8; 128]) -> bool {
    let mut f = [0u8; 128];
    let Some(found) = find(file, &mut f) else { return false };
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
            if !(write((b * 64) as u16, &title_frame(file)) && write((b * 64 + 1) as u16, &icon_frame(file))) {
                return false;
            }
            f = [0; 128];
            f[0] = 0x51;
            f[4..8].copy_from_slice(&0x2000u32.to_le_bytes());
            f[8] = 0xFF;
            f[9] = 0xFF;
            f[10..30].copy_from_slice(file.name);
            checksum(&mut f);
            if !write(b as u16, &f) {
                return false;
            }
            b
        }
    };
    write((b * 64 + 2) as u16, data)
}

/// "SC" header, a one-frame icon, one block, the title in full-width
/// Shift-JIS, and the icon's colours.
fn title_frame(file: &File) -> [u8; 128] {
    let mut f = [0u8; 128];
    f[0] = b'S';
    f[1] = b'C';
    f[2] = 0x11;
    f[3] = 1;
    for (i, &c) in file.title.iter().take(32).enumerate() {
        let sj: u16 = match c {
            b'A'..=b'Z' => 0x8260 + u16::from(c - b'A'),
            b'0'..=b'9' => 0x824F + u16::from(c - b'0'),
            _ => 0x8140,
        };
        f[4 + 2 * i] = (sj >> 8) as u8;
        f[5 + 2 * i] = sj as u8;
    }
    for (i, &c) in file.palette.iter().enumerate() {
        f[0x60 + 2 * i..0x62 + 2 * i].copy_from_slice(&c.to_le_bytes());
    }
    f
}

fn icon_frame(file: &File) -> [u8; 128] {
    let mut f = [0u8; 128];
    for (y, row) in file.icon.iter().enumerate() {
        for (x, &c) in row.iter().enumerate() {
            f[y * 8 + x / 2] |= (c - b'0') << ((x & 1) * 4);
        }
    }
    f
}
