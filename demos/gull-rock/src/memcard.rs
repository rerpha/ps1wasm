//! The chapter save on memory card 1 (psx_rt::memcard).

use psx_rt::memcard::{self, File};

const FILE: File = File {
    name: b"BADEMO-00042GULLROCK",
    title: b"GULL ROCK  CHAPTER SAVE",
    // a lighthouse with its beam, on its rock
    icon: [
        b"1111111111111111",
        b"2211111331111111",
        b"1122213333111111",
        b"1111123223222211",
        b"1111113333111122",
        b"1111112222111111",
        b"1111113333111111",
        b"1111112222111111",
        b"1111133333311111",
        b"1111122222211111",
        b"1111133333311111",
        b"1111222222221111",
        b"1112222222222111",
        b"1122222222222211",
        b"1111111111111111",
        b"1111111111111111",
    ],
    palette: [0x0000, 0x2884, 0x7FFF, 0x0C9F], // clear, night blue, white, red
};

const MAGIC: &[u8; 4] = b"GRK1";

/// What the game keeps on the card: the furthest chapter reached.
#[derive(Clone, Copy, Default)]
pub struct Log {
    pub chapter: u32,
}

/// Read the log; None if there's no usable card.
pub fn load() -> Option<Log> {
    let f = memcard::load(&FILE)?;
    Some(match f {
        Some(f) if &f[..4] == MAGIC => Log { chapter: u32::from_le_bytes([f[4], f[5], f[6], f[7]]) },
        _ => Log::default(),
    })
}

/// Write the log. False if there's no formatted card or it's full.
pub fn save(log: &Log) -> bool {
    let mut f = [0u8; 128];
    f[..4].copy_from_slice(MAGIC);
    f[4..8].copy_from_slice(&log.chapter.to_le_bytes());
    memcard::save(&FILE, &f)
}
