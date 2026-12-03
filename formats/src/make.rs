//! Writers for the containers (tests and test-content tools only):
//! enough of each format to exercise the readers.

use chd::metadata::KnownMetadata;
use chd::write::{ChdWriteOptions, ChdWriter};
use std::io::{Cursor, Write};

const FRAME: usize = 2352 + 96;
const BLOCK: usize = 16 * 2352;

/// A compressed CD CHD, as chdman writes one: `tracks` of raw 2352-byte
/// sectors, each (sectors, audio, stored pregap frames at its start).
/// Audio samples are stored byte-swapped and tracks padded to 4 frames.
pub fn chd(tracks: &[(&[u8], bool, u32)]) -> Vec<u8> {
    let mut w = ChdWriter::new(Cursor::new(vec![]), ChdWriteOptions::cd()).unwrap();
    let mut frames: Vec<[u8; FRAME]> = vec![];
    for (i, &(sectors, audio, pregap)) in tracks.iter().enumerate() {
        let n = sectors.len() / 2352;
        let kind = if audio { "AUDIO" } else { "MODE2_RAW" };
        // a pregap stored in the image is marked by a V in front of its type
        let pgtype = if pregap > 0 { format!("V{}", kind) } else { kind.to_string() };
        let meta = format!("TRACK:{} TYPE:{} SUBTYPE:NONE FRAMES:{} PREGAP:{} PGTYPE:{} PGSUB:NONE POSTGAP:0\0", i + 1, kind, n, pregap, pgtype);
        w.add_metadata(KnownMetadata::CdRomTrack2, meta.as_bytes(), true).unwrap();
        for s in sectors.chunks(2352) {
            let mut f = [0u8; FRAME];
            f[..2352].copy_from_slice(s);
            if audio {
                for p in f[..2352].as_chunks_mut::<2>().0 {
                    p.swap(0, 1);
                }
            }
            frames.push(f);
        }
        frames.resize(frames.len().div_ceil(4) * 4, [0; FRAME]);
    }
    frames.resize(frames.len().div_ceil(8) * 8, [0; FRAME]);
    for hunk in frames.chunks(8) {
        let bytes: Vec<u8> = hunk.iter().flatten().copied().collect();
        w.write_hunk(&bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// A popstation-style eboot (data track at 00:02:00) of one or more discs;
/// the second block of each disc is stored rather than deflated.
pub fn pbp(bins: &[&[u8]]) -> Vec<u8> {
    use flate2::write::DeflateEncoder;
    let disc = |bin: &[u8]| {
        let mut img = vec![0u8; 0x100000];
        img[..12].copy_from_slice(b"PSISOIMG0000");
        img[0x800..0x80A].copy_from_slice(&[0x41, 0, 0x01, 0, 0, 0, 0, 0x00, 0x02, 0x00]);
        let mut data = vec![];
        for (k, chunk) in bin.chunks(BLOCK).enumerate() {
            let mut blk = chunk.to_vec();
            blk.resize(BLOCK, 0);
            let body = if k == 1 {
                blk
            } else {
                let mut e = DeflateEncoder::new(vec![], flate2::Compression::default());
                e.write_all(&blk).unwrap();
                e.finish().unwrap()
            };
            let ent = 0x4000 + k * 0x20;
            img[ent..ent + 4].copy_from_slice(&(data.len() as u32).to_le_bytes());
            img[ent + 4..ent + 6].copy_from_slice(&(body.len() as u16).to_le_bytes());
            data.extend(body);
        }
        img.extend(data);
        img
    };
    let mut f = vec![0u8; 0x10000];
    f[..4].copy_from_slice(b"\0PBP");
    f[0x24..0x28].copy_from_slice(&0x10000u32.to_le_bytes());
    if bins.len() == 1 {
        f.extend(disc(bins[0]));
    } else {
        let mut title = vec![0u8; 0x8000];
        title[..16].copy_from_slice(b"PSTITLEIMG000000");
        let mut images = vec![];
        for (k, b) in bins.iter().enumerate() {
            let off = (title.len() + images.len()) as u32;
            title[0x200 + 4 * k..0x204 + 4 * k].copy_from_slice(&off.to_le_bytes());
            images.extend(disc(b));
        }
        f.extend(title);
        f.extend(images);
    }
    f
}

/// ECM of a raw image of Mode 2 sectors: each sector's 16 header bytes as
/// type 0, then type 2 (Form 1) or 3 (Form 2).
pub fn ecm(bin: &[u8]) -> Vec<u8> {
    let mut out = b"ECM\0".to_vec();
    let rec = |out: &mut Vec<u8>, kind: u8, n: usize| {
        let c = (n - 1) as u32;
        out.push(kind | ((c & 0x1F) << 2) as u8 | if c > 0x1F { 0x80 } else { 0 });
        let mut rest = c >> 5;
        while rest > 0 {
            out.push((rest & 0x7F) as u8 | if rest > 0x7F { 0x80 } else { 0 });
            rest >>= 7;
        }
    };
    for s in bin.chunks(2352) {
        // only sectors whose EDC/ECC rebuild exactly lose them; others
        // (bad or missing EDC, audio) are kept whole, as ECM does
        let (kind, payload) = if s[18] & 0x20 == 0 { (2, &s[0x14..0x818]) } else { (3, &s[0x14..0x92C]) };
        if s.len() == 2352 && crate::ecm::rebuild(kind, payload) == s[0x10..] {
            rec(&mut out, 0, 16);
            out.extend_from_slice(&s[..16]);
            rec(&mut out, kind, 1);
            out.extend_from_slice(payload);
        } else {
            rec(&mut out, 0, s.len());
            out.extend_from_slice(s);
        }
    }
    out.extend_from_slice(&[0xFC, 0xFF, 0xFF, 0xFF, 0x3F]);
    out.extend_from_slice(&crate::ecc::edc(bin).to_le_bytes());
    out
}
