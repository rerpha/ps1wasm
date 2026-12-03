//! Sound: samples moved into SPU RAM by DMA, the hardware noise generator for
//! radio static, and the CD audio input (the XA stream) mixed in by the SPU.

use psx_rt::hw::{r16, r32, w16, w32};

const SPU: usize = 0xC00;
/// Samples live from here in SPU RAM (after the capture buffers).
pub const BASE: u32 = 0x1010;

pub const RAIN: usize = 0;
pub const STATIC: usize = 1;
pub const THUNDER: usize = 2;

fn reg(off: usize, v: u16) {
    w16(SPU + off, v)
}

/// SPUCNT: enabled, unmuted, CD audio in, noise clock (shift 14, step 3).
const CNT: u16 = 0xC000 | (0xE << 10) | (3 << 8) | 0x0001;

fn set_cnt(v: u16) {
    reg(0x1AA, v);
    for _ in 0..100_000 {
        if r16(SPU + 0x1AE) & 0x3F == v & 0x3F {
            break;
        }
    }
}

pub fn init() {
    set_cnt(0);
    reg(0x180, 0x3FFF);
    reg(0x182, 0x3FFF);
    reg(0x184, 0);
    reg(0x186, 0);
    reg(0x18C, 0xFFFF); // all voices off
    reg(0x18E, 0x00FF);
    for r in [0x190, 0x192, 0x194, 0x196, 0x198, 0x19A] {
        reg(r, 0); // no pitch modulation, noise or reverb yet
    }
    reg(0x1B0, 0);
    reg(0x1B2, 0);
    reg(0x1AC, 0x0004);
    set_cnt(CNT);
    // DMA channel 4 (SPU) on
    w32(0x0F0, r32(0x0F0) | (8 << 16));
}

/// Copy `data` into SPU RAM at `addr` with DMA (16-word blocks).
pub fn upload(addr: u32, data: &[u32]) {
    reg(0x1A6, (addr / 8) as u16);
    set_cnt(CNT | (2 << 4)); // DMA write
    let blocks = data.len().div_ceil(16) as u32;
    w32(0x0C0, data.as_ptr() as u32 & 0x00FF_FFFF);
    w32(0x0C4, (blocks << 16) | 16);
    w32(0x0C8, 0x0100_0201);
    while r32(0x0C8) & (1 << 24) != 0 {}
    set_cnt(CNT);
}

/// Set a voice up: sample address, pitch (0x1000 = 44.1 kHz), instant
/// attack, held at full level, release `rel` (0..31) after key-off.
pub fn voice(v: usize, addr: u32, pitch: u16, rel: u16) {
    let r = v * 16;
    reg(r, 0);
    reg(r + 2, 0);
    reg(r + 4, pitch);
    reg(r + 6, (addr / 8) as u16);
    reg(r + 8, 0x000F);
    reg(r + 10, (0x7F << 6) | rel);
}

pub fn volume(v: usize, l: u16, r: u16) {
    reg(v * 16, l.min(0x3FFF));
    reg(v * 16 + 2, r.min(0x3FFF));
}

pub fn key_on(v: usize) {
    reg(0x188, 1 << v);
}

/// Voice `v` plays the noise generator instead of its sample.
pub fn noise_voice(v: usize) {
    reg(0x194, 1 << v);
}

/// How loud the CD input (the XA stream) is mixed in, 0..0x7FFF.
pub fn cd_volume(v: u16) {
    reg(0x1B0, v);
    reg(0x1B2, v);
}
