//! PBP eboots made from PlayStation discs (popstation-style "PSISOIMG";
//! psx-spx "PBP"): the disc image in blocks of 16 sectors, each raw-deflate
//! compressed (or stored), a sector list, and a TOC in subchannel-Q form.
//! Multi-disc eboots ("PSTITLEIMG") list each disc's PSISOIMG. Retail PSN
//! eboots are encrypted ("PGD") and aren't supported.

use std::io::Read;
use std::rc::Rc;

use ps1wasm_core::disc::{from_bcd, CueSheet, Disc, SectorReader, LEAD_IN};

const BLOCK: usize = 16 * 2352;

fn u32le(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// Offsets of each disc's PSISOIMG in the file.
fn discs(d: &[u8]) -> Result<Vec<usize>, String> {
    if d.len() < 0x28 || &d[..4] != b"\0PBP" {
        return Err("not a PBP file".into());
    }
    let psar = u32le(d, 0x24).ok_or("PBP: truncated")? as usize;
    let head = d.get(psar..psar + 16).ok_or("PBP: truncated")?;
    if head.starts_with(b"PSISOIMG0000") {
        return Ok(vec![psar]);
    }
    if head.starts_with(b"PSTITLEIMG000000") {
        let mut out = vec![];
        for k in 0..5 {
            let off = u32le(d, psar + 0x200 + 4 * k).ok_or("PBP: truncated")? as usize;
            if off == 0 {
                break;
            }
            if d.get(psar + off..psar + off + 12) != Some(b"PSISOIMG0000") {
                return Err("PBP: bad disc table".into());
            }
            out.push(psar + off);
        }
        return if out.is_empty() { Err("PBP: no discs".into()) } else { Ok(out) };
    }
    Err("PBP: no PlayStation disc image inside (encrypted retail eboots aren't supported)".into())
}

/// Number of discs in a PBP.
pub fn pbp_disc_count(data: &[u8]) -> Result<usize, String> {
    Ok(discs(data)?.len())
}

struct PbpReader {
    data: Rc<Vec<u8>>,
    /// (file offset, compressed size) of each 16-sector block.
    blocks: Vec<(usize, usize)>,
    cache: Vec<u8>,
    cached: Option<usize>,
}

impl SectorReader for PbpReader {
    fn read(&mut self, _file: usize, offset: u64, buf: &mut [u8]) -> bool {
        let b = offset as usize / BLOCK;
        let Some(&(at, size)) = self.blocks.get(b) else { return false };
        if self.cached != Some(b) {
            let Some(src) = self.data.get(at..at + size) else { return false };
            if size == BLOCK {
                self.cache.copy_from_slice(src); // stored as-is
            } else {
                let mut z = flate2::read::DeflateDecoder::new(src);
                let mut out = vec![];
                if z.read_to_end(&mut out).is_err() || out.len() < BLOCK {
                    return false;
                }
                self.cache.copy_from_slice(&out[..BLOCK]);
            }
            self.cached = Some(b);
        }
        let within = offset as usize % BLOCK;
        let Some(src) = self.cache.get(within..within + buf.len()) else { return false };
        buf.copy_from_slice(src);
        true
    }
}

/// Open disc `index` (0-based) of a PBP.
pub fn open_pbp(data: Rc<Vec<u8>>, index: usize) -> Result<Disc, String> {
    let all = discs(&data)?;
    let base = *all.get(index).ok_or("PBP: no such disc")?;
    let d = &data[..];
    // sector list: 32-byte entries (offset from base + 100000h, size)
    let mut blocks = vec![];
    for k in 0.. {
        let e = base + 0x4000 + k * 0x20;
        if e + 8 > base + 0x100000 {
            break;
        }
        let off = u32le(d, e).ok_or("PBP: truncated")? as usize;
        let size = u16::from_le_bytes([d[e + 4], d[e + 5]]) as usize;
        if size == 0 {
            break;
        }
        let at = base + 0x100000 + off;
        if at + size > d.len() {
            return Err("PBP: truncated disc image".into());
        }
        blocks.push((at, size));
    }
    if blocks.is_empty() {
        return Err("PBP: empty disc image".into());
    }
    // TOC: 10-byte subchannel-Q entries; tracks are points 01h-99h. The MSF
    // is in bytes 7-9, or in some eboots bytes 3-5 (psx-spx).
    let mut tracks: Vec<(u32, bool, u32)> = vec![];
    for k in 0..0xA00 / 10 {
        let e = &d[base + 0x800 + 10 * k..base + 0x800 + 10 * k + 10];
        let point = e[2];
        if !(0x01..=0x99).contains(&point) || point & 0x0F > 9 {
            continue;
        }
        let msf = if e[7..10] != [0, 0, 0] { &e[7..10] } else { &e[3..6] };
        let abs = from_bcd(msf[0]) * 4500 + from_bcd(msf[1]) * 75 + from_bcd(msf[2]);
        let (num, data_track) = (from_bcd(point), e[0] & 0x40 != 0);
        match tracks.iter_mut().find(|t| t.0 == num) {
            // listed twice: the data entry wins
            Some(t) => {
                if data_track {
                    *t = (num, true, abs);
                }
            }
            None => tracks.push((num, data_track, abs)),
        }
    }
    tracks.sort_unstable();
    if tracks.is_empty() || tracks[0].2 < LEAD_IN {
        tracks = vec![(1, true, LEAD_IN)];
    }
    let mut cue = String::from("FILE \"disc\" BINARY\n");
    for (num, data_track, abs) in &tracks {
        let kind = if *data_track { "MODE2/2352" } else { "AUDIO" };
        cue += &format!("  TRACK {:02} {}\n    INDEX 01 {}\n", num, kind, crate::msf(abs.saturating_sub(LEAD_IN)));
    }
    let sheet = CueSheet::parse(&cue)?;
    let size = (blocks.len() * BLOCK) as u64;
    Disc::from_cue(&sheet, &[size], Box::new(PbpReader { data, blocks, cache: vec![0; BLOCK], cached: None }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_and_multi_disc_eboots() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mastered.bin");
        let bin = std::fs::read(path).expect("tests/fixtures/mastered.bin");
        let a = &bin[..BLOCK * 4];
        let b: Vec<u8> = a.iter().map(|x| x ^ 0x5A).collect(); // a different disc
        let b = &b[..];
        let one = Rc::new(crate::make::pbp(&[a]));
        assert_eq!(pbp_disc_count(&one), Ok(1));
        let mut disc = open_pbp(one, 0).unwrap();
        let mut s = [0u8; 2352];
        for k in [0u32, 16, 20, 63] {
            assert!(disc.read_sector(150 + k, &mut s), "sector {}", k);
            assert!(s[..] == a[k as usize * 2352..(k as usize + 1) * 2352], "sector {}", k);
        }
        let two = Rc::new(crate::make::pbp(&[a, b]));
        assert_eq!(pbp_disc_count(&two), Ok(2));
        let mut disc2 = open_pbp(two.clone(), 1).unwrap();
        assert!(disc2.read_sector(150 + 3, &mut s));
        assert!(s[..] == b[3 * 2352..4 * 2352]);
        assert!(open_pbp(two, 2).is_err());
        assert!(pbp_disc_count(b"\0PBPnothing").is_err());
    }
}
