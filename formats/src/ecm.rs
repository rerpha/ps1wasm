//! ECM (Error Code Modeler) decoding, per psx-spx "ECM": records of a
//! type and a count; sectors are stored without the bytes that can be
//! recomputed (sync, mode, subheader copy, EDC, ECC).

use crate::ecc::{ecc, edc};

/// Decode an .ecm file back to the image it was made from (usually a .bin).
pub fn unecm(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 4 || &data[..4] != b"ECM\0" {
        return Err("not an ECM file".into());
    }
    let mut at = 4;
    let byte = |at: &mut usize| -> Result<u8, String> {
        let b = *data.get(*at).ok_or("ECM file is truncated")?;
        *at += 1;
        Ok(b)
    };
    let mut out = Vec::with_capacity(data.len() * 5 / 4);
    loop {
        // type (2 bits) and count (up to 32 bits) in 1..5 bytes
        let b = byte(&mut at)?;
        let kind = b & 3;
        let mut count = ((b >> 2) & 0x1F) as u64;
        let mut more = b & 0x80 != 0;
        let mut shift = 5;
        while more {
            if shift > 26 {
                return Err("ECM: bad record length".into()); // at most 5 bytes
            }
            let b = byte(&mut at)?;
            count |= ((b & 0x7F) as u64) << shift;
            more = b & 0x80 != 0;
            shift += 7;
        }
        if count == 0xFFFF_FFFF {
            break; // end code
        }
        let n = count as usize + 1;
        let take = |at: &mut usize, len: usize| -> Result<&[u8], String> {
            let s = data.get(*at..*at + len).ok_or("ECM file is truncated")?;
            *at += len;
            Ok(s)
        };
        if kind == 0 {
            out.extend_from_slice(take(&mut at, n)?);
            continue;
        }
        for _ in 0..n {
            let d = take(&mut at, [0, 0x803, 0x804, 0x918][kind as usize])?;
            out.extend_from_slice(&rebuild(kind, d));
        }
    }
    let stored = data.get(at..at + 4).ok_or("ECM file is truncated")?;
    if u32::from_le_bytes(stored.try_into().unwrap()) != edc(&out) {
        return Err("ECM: checksum mismatch (damaged file)".into());
    }
    Ok(out)
}

/// Rebuild a sector from an ECM record of type 1 (whole 930h-byte Mode 1
/// sector), 2 or 3 (920h bytes of a Mode 2 Form 1 / Form 2 sector, from the
/// subheader on).
pub(crate) fn rebuild(kind: u8, d: &[u8]) -> Vec<u8> {
    let mut s = [0u8; 2352];
    match kind {
        1 => {
            // address + 2048 data bytes
            s[1..11].fill(0xFF);
            s[0x0C..0x0F].copy_from_slice(&d[..3]);
            s[0x0F] = 1;
            s[0x10..0x810].copy_from_slice(&d[3..0x803]);
            let e = edc(&s[..0x810]);
            s[0x810..0x814].copy_from_slice(&e.to_le_bytes());
            ecc(&mut s, false);
            s.to_vec()
        }
        2 => {
            // subheader + 2048 data bytes
            s[0x14..0x818].copy_from_slice(&d[..0x804]);
            s.copy_within(0x14..0x18, 0x10);
            let e = edc(&s[0x10..0x818]);
            s[0x818..0x81C].copy_from_slice(&e.to_le_bytes());
            ecc(&mut s, true);
            s[0x10..].to_vec()
        }
        _ => {
            // subheader + 2324 data bytes
            s[0x14..0x92C].copy_from_slice(&d[..0x918]);
            s.copy_within(0x14..0x18, 0x10);
            let e = edc(&s[0x10..0x92C]);
            s[0x92C..0x930].copy_from_slice(&e.to_le_bytes());
            s[0x10..].to_vec()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_of_the_demo_disc() {
        // Form 1 data and Form 2 XA audio sectors, mastered elsewhere
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../demos/night-signal/night-signal.bin");
        let bin = std::fs::read(path).expect("night-signal.bin");
        let part = &bin[..2352 * 200];
        let e = crate::make::ecm(part);
        assert!(e.len() < part.len());
        assert_eq!(unecm(&e).unwrap(), part);
        let mut bad = e.clone();
        bad[100] ^= 1;
        assert!(unecm(&bad).is_err(), "a damaged file is caught by the checksum");
        assert!(unecm(b"nope").is_err());
    }
}
