//! MDEC (motion decoder): quantisation and IDCT tables, and decoding a
//! stream by DMA (channel 0 in, channel 1 out).

use crate::hw::{r32, w32};

const MDEC0: usize = 0x820; // command/data
const MDEC1: usize = 0x824; // control/status

/// Reset the MDEC, enable both DMA channels and load the tables: `quant`
/// (64 luma + 64 chroma bytes, zigzag order) and `scale` (the IDCT matrix).
pub fn init(quant: &[u8; 128], scale: &[i16; 64]) {
    w32(MDEC1, 0x8000_0000); // reset
    w32(MDEC1, 0x6000_0000); // DMA in and out enabled
    w32(0x0F0, r32(0x0F0) | 0x88); // DMA0, DMA1 on
    w32(MDEC0, 0x4000_0001); // quant tables (luma + chroma)
    for q in quant.chunks(4) {
        w32(MDEC0, u32::from_le_bytes([q[0], q[1], q[2], q[3]]));
    }
    w32(MDEC0, 0x6000_0000); // IDCT scale table
    for s in scale.chunks(2) {
        w32(MDEC0, (s[0] as u16 as u32) | ((s[1] as u16 as u32) << 16));
    }
}

/// Decode one stream (a whole number of 32-word blocks) into `out`, as
/// 24-bit or 15-bit pixels: output DMA first, then input, as the hardware's
/// small FIFOs require.
pub fn decode(input: &[u32], depth24: bool, out: &mut [u32]) {
    let depth = if depth24 { 2 << 27 } else { 3 << 27 };
    w32(MDEC0, 0x2000_0000 | depth | input.len() as u32);
    w32(0x090, out.as_mut_ptr() as u32 & 0x00FF_FFFF);
    w32(0x094, (((out.len() / 32) as u32) << 16) | 32);
    w32(0x098, 0x0100_0200);
    w32(0x080, input.as_ptr() as u32 & 0x00FF_FFFF);
    w32(0x084, (((input.len() / 32) as u32) << 16) | 32);
    w32(0x088, 0x0100_0201);
    while r32(0x098) & (1 << 24) != 0 {}
}
