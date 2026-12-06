//! CHD (MAME compressed hunks) CD images. Per MAME's conventions: every
//! frame is 2352 sector bytes + 96 subchannel bytes, tracks follow each
//! other padded to a multiple of 4 frames, track layout is in CHT2 (or the
//! older CHTR) metadata, and audio samples are stored big-endian.

use std::io::Cursor;

use chd::metadata::KnownMetadata;
use chd::Chd;
use ps1wasm_core::disc::{CueSheet, Disc, SectorReader};

const FRAME: usize = 2352 + 96;
const TRACK_PADDING: u32 = 4;

struct ChdTrack {
    /// First frame of the track in the CHD.
    chd_frame: u32,
    sector_size: usize,
    audio: bool,
}

struct ChdReader {
    chd: Chd<Cursor<Vec<u8>>>,
    tracks: Vec<ChdTrack>,
    frames_per_hunk: usize,
    hunk: Vec<u8>,
    hunk_num: Option<u32>,
    cmp: Vec<u8>,
}

impl SectorReader for ChdReader {
    fn read(&mut self, file: usize, offset: u64, buf: &mut [u8]) -> bool {
        let Some(t) = self.tracks.get(file) else { return false };
        let (ss, audio) = (t.sector_size, t.audio);
        let frame = t.chd_frame as usize + (offset / ss as u64) as usize;
        let within = (offset % ss as u64) as usize;
        let hunk = (frame / self.frames_per_hunk) as u32;
        if self.hunk_num != Some(hunk) {
            let Ok(mut h) = self.chd.hunk(hunk) else { return false };
            if h.read_hunk_in(&mut self.cmp, &mut self.hunk).is_err() {
                self.hunk_num = None;
                return false;
            }
            self.hunk_num = Some(hunk);
        }
        let at = (frame % self.frames_per_hunk) * FRAME + within;
        let Some(src) = self.hunk.get(at..at + buf.len()) else { return false };
        buf.copy_from_slice(src);
        if audio {
            // CD audio is stored big-endian in CHDs
            for pair in buf.as_chunks_mut::<2>().0 {
                pair.swap(0, 1);
            }
        }
        true
    }
}

/// Values of a "KEY:value KEY:value" metadata string.
fn field<'a>(meta: &'a str, key: &str) -> Option<&'a str> {
    meta.split_whitespace().find_map(|kv| kv.strip_prefix(key)?.strip_prefix(':'))
}

/// Open a CD CHD (the whole file in memory). Parent (diff) CHDs aren't
/// supported.
pub fn open_chd(data: Vec<u8>) -> Result<Disc, String> {
    let mut chd = Chd::open(Cursor::new(data), None).map_err(|e| format!("CHD: {}", e))?;
    let hunk_bytes = chd.header().hunk_size() as usize;
    if chd.header().unit_bytes() as usize != FRAME || !hunk_bytes.is_multiple_of(FRAME) {
        return Err("CHD: not a CD image".into());
    }
    if chd.header().has_parent() {
        return Err("CHD: needs a parent CHD (diff images aren't supported)".into());
    }
    let refs: Vec<_> = chd.metadata_refs().collect::<Result<_, _>>().map_err(|e| format!("CHD metadata: {}", e))?;
    let mut metas = vec![];
    for r in refs {
        use chd::metadata::MetadataTag;
        let tag = r.metatag();
        if tag == KnownMetadata::CdRomTrack2 as u32 || tag == KnownMetadata::CdRomTrack as u32 {
            let m = r.read(chd.inner()).map_err(|e| format!("CHD metadata: {}", e))?;
            let text = String::from_utf8_lossy(&m.value).trim_end_matches('\0').to_string();
            metas.push(text);
        }
    }
    if metas.is_empty() {
        return Err("CHD: no CD track metadata (not a CD image?)".into());
    }
    metas.sort_by_key(|m| field(m, "TRACK").and_then(|t| t.parse::<u32>().ok()).unwrap_or(0));

    let mut cue = String::new();
    let mut sizes = vec![];
    let mut tracks = vec![];
    let mut chd_frame = 0u32;
    for (i, m) in metas.iter().enumerate() {
        let num: u32 = field(m, "TRACK").and_then(|t| t.parse().ok()).ok_or("CHD: bad track metadata")?;
        let kind = field(m, "TYPE").ok_or("CHD: track without TYPE")?;
        let frames: u32 = field(m, "FRAMES").and_then(|t| t.parse().ok()).ok_or("CHD: track without FRAMES")?;
        let pregap: u32 = field(m, "PREGAP").and_then(|t| t.parse().ok()).unwrap_or(0);
        // the pregap's frames are in the image only if PGTYPE starts with V
        let pregap_stored = field(m, "PGTYPE").is_some_and(|t| t.starts_with('V'));
        let (cue_type, sector_size, audio) = match kind {
            "MODE2_RAW" => ("MODE2/2352", 2352, false),
            "MODE1_RAW" => ("MODE1/2352", 2352, false),
            "AUDIO" => ("AUDIO", 2352, true),
            "MODE1" | "MODE1/2048" => ("MODE1/2048", 2048, false),
            "MODE2_FORM1" => ("MODE2/2048", 2048, false),
            other => return Err(format!("CHD: track type {} isn't supported", other)),
        };
        cue += &format!("FILE \"track{}\" BINARY\n  TRACK {:02} {}\n", i, num, cue_type);
        if pregap_stored && pregap > 0 {
            cue += &format!("    INDEX 00 00:00:00\n    INDEX 01 {}\n", crate::msf(pregap));
        } else {
            // track 1's two-second pregap is the lead-in the core adds anyway
            if pregap > 0 && i > 0 {
                cue += &format!("    PREGAP {}\n", crate::msf(pregap));
            }
            cue += "    INDEX 01 00:00:00\n";
        }
        sizes.push(frames as u64 * sector_size as u64);
        tracks.push(ChdTrack { chd_frame, sector_size, audio });
        chd_frame += frames.div_ceil(TRACK_PADDING) * TRACK_PADDING;
    }
    let sheet = CueSheet::parse(&cue)?;
    let reader = ChdReader {
        frames_per_hunk: hunk_bytes / FRAME,
        hunk: vec![0; hunk_bytes],
        hunk_num: None,
        cmp: vec![],
        chd,
        tracks,
    };
    Disc::from_cue(&sheet, &sizes, Box::new(reader))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_data_and_audio_tracks() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mastered.bin");
        let bin = std::fs::read(path).expect("tests/fixtures/mastered.bin");
        let data = &bin[..37 * 2352];
        // audio with its 2 s pregap stored at the start (PGTYPE V...)
        let audio: Vec<u8> = (0..300 * 2352u32).map(|i| ((i * 7 + i / 2352) & 0xFF) as u8).collect();
        let mut disc = open_chd(crate::make::chd(&[(data, false, 0), (&audio, true, 150)])).unwrap();
        assert_eq!(disc.tracks.len(), 2);
        let (t1, t2) = (disc.tracks[0].start, disc.tracks[1].start);
        assert_eq!(t1, 150);
        assert_eq!(disc.tracks[1].pregap_start, 150 + 37);
        assert_eq!(t2, 150 + 37 + 150);
        assert!(disc.tracks[1].audio);
        let mut s = [0u8; 2352];
        for k in [0usize, 16, 36] {
            assert!(disc.read_sector(150 + k as u32, &mut s));
            assert!(s[..] == data[k * 2352..(k + 1) * 2352], "data sector {}", k);
        }
        assert!(disc.read_sector(t2 + 5, &mut s));
        let k = 150 + 5;
        assert!(s[..] == audio[k * 2352..(k + 1) * 2352], "audio, byte order restored");
        assert!(open_chd(b"not a chd".to_vec()).is_err());
    }
}
