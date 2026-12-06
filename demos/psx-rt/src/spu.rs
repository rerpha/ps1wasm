//! A small SPU driver: samples moved into SPU RAM by DMA, voices keyed on
//! at a pitch and volume, and the reverb unit (psx-spx "SPU").

use crate::hw::{r16, r32, w16, w32};

const SPU: usize = 0xC00;
/// Samples are uploaded from here (after the capture buffers).
pub const BASE: u32 = 0x1010;

fn reg(off: usize, v: u16) {
    w16(SPU + off, v)
}

fn cnt(v: u16) {
    reg(0x1AA, v);
    for _ in 0..100_000 {
        if r16(SPU + 0x1AE) & 0x3F == v & 0x3F {
            break;
        }
    }
}

static mut CNT: u16 = 0xC000;

/// Reset the SPU and upload `data` (ADPCM, a multiple of 64 bytes) to BASE.
pub fn init(data: &[u8]) {
    cnt(0);
    reg(0x180, 0x3FFF);
    reg(0x182, 0x3FFF);
    reg(0x18C, 0xFFFF);
    reg(0x18E, 0x00FF);
    for r in [0x184, 0x186, 0x190, 0x192, 0x194, 0x196, 0x198, 0x19A, 0x1B0, 0x1B2] {
        reg(r, 0);
    }
    reg(0x1AC, 0x0004);
    cnt(0xC000);
    w32(0x0F0, r32(0x0F0) | (8 << 16));
    reg(0x1A6, (BASE / 8) as u16);
    cnt(0xC000 | (2 << 4));
    // whole 64-byte blocks only: a count of 0 would mean 65536 blocks to
    // the DMA, flooding SPU RAM with whatever follows `data`
    let blocks = (data.len() / 64) as u32;
    if blocks > 0 {
        w32(0x0C0, data.as_ptr() as u32 & 0x00FF_FFFF);
        w32(0x0C4, (blocks << 16) | 16);
        w32(0x0C8, 0x0100_0201);
        while r32(0x0C8) & (1 << 24) != 0 {}
    }
    cnt(0xC000);
}

/// Key voice `v` on: the sample at `off` (from BASE), `pitch` (0x1000 =
/// 44.1 kHz), volume, release rate (0..31).
pub fn play(v: usize, off: u32, pitch: u16, vol: u16, release: u16) {
    let r = v * 16;
    reg(r, vol);
    reg(r + 2, vol);
    reg(r + 4, pitch);
    reg(r + 6, ((BASE + off) / 8) as u16);
    reg(r + 8, 0x000F);
    reg(r + 10, (0x7F << 6) | release);
    if v < 16 {
        reg(0x188, 1 << v);
    } else {
        reg(0x18A, 1 << (v - 16));
    }
}

pub fn key_off(v: usize) {
    if v < 16 {
        reg(0x18C, 1 << v);
    } else {
        reg(0x18E, 1 << (v - 16));
    }
}

/// Like `play`, with the envelope registers given (ADSR1, ADSR2) and
/// separate left/right volumes.
#[allow(clippy::too_many_arguments)]
pub fn play_env(v: usize, off: u32, pitch: u16, l: u16, r: u16, adsr1: u16, adsr2: u16) {
    let o = v * 16;
    reg(o, l);
    reg(o + 2, r);
    reg(o + 4, pitch);
    reg(o + 6, ((BASE + off) / 8) as u16);
    reg(o + 8, adsr1);
    reg(o + 10, adsr2);
    if v < 16 {
        reg(0x188, 1 << v);
    } else {
        reg(0x18A, 1 << (v - 16));
    }
}

/// Voices that play the noise generator / are pitch-modulated by the voice
/// below them (bit masks).
pub fn noise_and_pmod(noise: u32, pmod: u32) {
    reg(0x194, noise as u16);
    reg(0x196, (noise >> 16) as u16);
    reg(0x190, pmod as u16);
    reg(0x192, (pmod >> 16) as u16);
}

/// Noise generator clock (6 bits: shift and step).
pub fn noise_clock(n: u16) {
    unsafe { CNT = (CNT & !0x3F00) | ((n & 0x3F) << 8) };
    cnt(unsafe { CNT });
}

/// CD audio into the mix (SPUCNT bit 0), optionally through the reverb
/// (bit 2).
pub fn cd_audio(on: bool, reverb: bool) {
    unsafe { CNT = (CNT & !0x05) | on as u16 | (reverb as u16) << 2 };
    cnt(unsafe { CNT });
}

/// How loud CD audio is mixed in, left and right (0..0x7FFF).
pub fn cd_volume(l: u16, r: u16) {
    reg(0x1B0, l);
    reg(0x1B2, r);
}

/// Copy SPU RAM from `addr` into `out` by DMA (multiples of 16 words).
pub fn read(addr: u32, out: &mut [u32]) {
    reg(0x1A6, (addr / 8) as u16);
    cnt(unsafe { CNT } | (3 << 4)); // DMA read
    w32(0x0C0, out.as_mut_ptr() as u32 & 0x00FF_FFFF);
    w32(0x0C4, (((out.len() / 16) as u32) << 16) | 16);
    w32(0x0C8, 0x0100_0200);
    while r32(0x0C8) & (1 << 24) != 0 {}
    cnt(unsafe { CNT });
}

/// Which half of the capture buffers the SPU is writing (0 or 1). The
/// buffers (CD left at 0x000, right at 0x400, 512 samples each) hold the
/// last ~11.6 ms of CD audio.
pub fn capture_half() -> u32 {
    (r16(SPU + 0x1AE) >> 11) as u32 & 1
}

/// Volume (left, right) and pitch of a playing voice.
pub fn set(v: usize, pitch: u16, l: u16, r: u16) {
    reg(v * 16, l.min(0x3FFF));
    reg(v * 16 + 2, r.min(0x3FFF));
    reg(v * 16 + 4, pitch);
}

/// Reverb for the voices in `mask`, at `depth` (0..0x7FFF). The work area
/// is the top 0x6000 bytes of SPU RAM; the settings are Sound Lab's (this
/// project's own, for the psx-spx reverb model).
pub fn reverb(mask: u32, depth: u16) {
    let base = 0x8_0000 - 0x6000;
    reg(0x1A2, (base / 8) as u16);
    let r: [u16; 32] = [
        0x0080, 0x0060, // dAPF1, dAPF2
        0x7000, 0x5000, 0xC000, 0x3800, 0xD000, // vIIR, vCOMB1..4
        0x4000, 0x6000, 0x5800, // vWALL, vAPF1, vAPF2
        0x0BE0, 0x0B40, 0x0AA0, 0x0A00, 0x0960, 0x08C0, // mL/RSAME, mL/RCOMB1, mL/RCOMB2
        0x0B00, 0x0A60, // dL/RSAME
        0x0820, 0x0780, 0x06E0, 0x0640, 0x05A0, 0x0500, // mL/RDIFF, mL/RCOMB3, mL/RCOMB4
        0x0440, 0x03A0, // dL/RDIFF
        0x0300, 0x0260, 0x01C0, 0x0120, // mL/RAPF1, mL/RAPF2
        0x6000, 0x6000, // vL/RIN
    ];
    for (i, &v) in r.iter().enumerate() {
        reg(0x1C0 + 2 * i, v);
    }
    reg(0x184, depth);
    reg(0x186, depth);
    reg(0x198, mask as u16);
    reg(0x19A, (mask >> 16) as u16);
    unsafe { CNT |= 0x80 };
    cnt(unsafe { CNT });
}
