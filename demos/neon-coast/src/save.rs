//! Progress on memory card 1 (psx_rt::memcard): the story, cash, the
//! car's upgrades and the views.

use psx_rt::memcard::{self, File};

const FILE: File = File {
    name: b"BADEMO-00042NEONCOST",
    title: b"NEON COAST  ONE LAST JOB",
    // a pink car under a palm at sunset
    icon: [
        b"1111111111111111",
        b"1111111111112211",
        b"1111111111222221",
        b"1111111111112111",
        b"1111111111121211",
        b"1111111111121111",
        b"1111111111121111",
        b"1111111111121111",
        b"1111333333121111",
        b"1113300003321111",
        b"1133333333332111",
        b"1333333333333311",
        b"1300333333300311",
        b"1100111111100111",
        b"0000000000000000",
        b"0000000000000000",
    ],
    palette: [0x2084, 0x3A7F, 0x1F44, 0x7E5F], // asphalt, sunset, palm green, pink
};

const MAGIC: &[u8; 4] = b"NCO1";

#[derive(Clone, Copy, Default)]
pub struct Save {
    pub story: u8,
    pub cash: i32,
    /// Engine, tyres, armour (0-3).
    pub up: [u8; 3],
    pub views: u32,
    pub deals: u8,
}

/// None: no usable card. Some(None): no save yet.
pub fn load() -> Option<Option<Save>> {
    let f = memcard::load(&FILE)?;
    Some(f.filter(|f| &f[..4] == MAGIC).map(|f| {
        let u = |i: usize| u32::from_le_bytes([f[i], f[i + 1], f[i + 2], f[i + 3]]);
        Save { story: f[4], cash: u(8) as i32, up: [f[5].min(3), f[6].min(3), f[7].min(3)], views: u(12), deals: f[16] }
    }))
}

pub fn store(s: &Save) -> bool {
    let mut f = [0u8; 128];
    f[..4].copy_from_slice(MAGIC);
    f[4] = s.story;
    f[5..8].copy_from_slice(&s.up);
    f[8..12].copy_from_slice(&(s.cash as u32).to_le_bytes());
    f[12..16].copy_from_slice(&s.views.to_le_bytes());
    f[16] = s.deals;
    memcard::save(&FILE, &f)
}
