//! Bare-metal PlayStation hardware access: GPU ports, DMA, controller (SIO0),
//! VBlank polling and COP0/COP2 setup. No BIOS calls are used at all.

use core::ptr::{read_volatile, write_volatile};

const IO: usize = 0x1F80_1000;

#[inline(always)]
pub fn w32(off: usize, v: u32) {
    unsafe { write_volatile((IO + off) as *mut u32, v) }
}
#[inline(always)]
pub fn r32(off: usize) -> u32 {
    unsafe { read_volatile((IO + off) as *const u32) }
}
#[inline(always)]
pub fn w16(off: usize, v: u16) {
    unsafe { write_volatile((IO + off) as *mut u16, v) }
}
#[inline(always)]
pub fn r16(off: usize) -> u16 {
    unsafe { read_volatile((IO + off) as *const u16) }
}
#[inline(always)]
pub fn w8(off: usize, v: u8) {
    unsafe { write_volatile((IO + off) as *mut u8, v) }
}
#[inline(always)]
pub fn r8(off: usize) -> u8 {
    unsafe { read_volatile((IO + off) as *const u8) }
}

const GP0: usize = 0x810;
const GP1: usize = 0x814;
const I_STAT: usize = 0x070;
const I_MASK: usize = 0x074;
const DPCR: usize = 0x0F0;
const DICR: usize = 0x0F4;
const D2_MADR: usize = 0x0A0;
const D2_BCR: usize = 0x0A4;
const D2_CHCR: usize = 0x0A8;
const D6_MADR: usize = 0x0E0;
const D6_BCR: usize = 0x0E4;
const D6_CHCR: usize = 0x0E8;

/// Busy-wait for roughly `n` loop iterations (not optimised away).
#[inline(never)]
pub fn delay(n: u32) {
    for _ in 0..n {
        unsafe { core::arch::asm!("nop") }
    }
}

pub fn gpu_stat() -> u32 {
    r32(GP1)
}

pub fn gp1(v: u32) {
    w32(GP1, v)
}

/// Write a GP0 command word once the GPU can take it.
pub fn gp0(v: u32) {
    while gpu_stat() & (1 << 26) == 0 {}
    w32(GP0, v)
}

/// Raw GP0 write (no handshake), for the parameter words of a command
/// already started (the GPU isn't "ready for a command" until they arrive).
pub fn gp0_raw(v: u32) {
    w32(GP0, v)
}

/// A whole GP0 command: wait until the GPU takes commands, then send the
/// command word and its parameters.
pub fn gp0_cmd(words: &[u32]) {
    while gpu_stat() & (1 << 26) == 0 {}
    for &w in words {
        w32(GP0, w);
    }
}

/// Wait until the GPU has finished everything (DMA list done, idle).
pub fn draw_sync() {
    while r32(D2_CHCR) & (1 << 24) != 0 {}
    while gpu_stat() & ((1 << 26) | (1 << 28)) != ((1 << 26) | (1 << 28)) {}
}

pub fn init() {
    unsafe {
        // Interrupts off at the CPU (we poll), COP2 (GTE) usable.
        let mut sr: u32;
        core::arch::asm!("mfc0 $8, $12", "nop", out("$8") sr);
        sr = (sr & !0x0000_FF01) | (1 << 30);
        core::arch::asm!("mtc0 $8, $12", "nop", "nop", in("$8") sr);
    }
    w32(I_MASK, 0);
    w32(I_STAT, 0);
    w32(DPCR, r32(DPCR) | (8 << 8) | (8 << 24)); // enable GPU (2) and OTC (6)
    w32(DICR, 0);

    gp1(0x0000_0000); // reset
    gp1(0x0800_0001); // 320x240, NTSC, 15-bit, non-interlaced
    gp1(0x0600_0000 | 0x260 | (0xC60 << 12)); // horizontal range
    gp1(0x0700_0000 | 0x10 | (0x100 << 10)); // vertical range
    gp1(0x0500_0000); // display start (0,0)
    gp1(0x0400_0002); // DMA direction CPU -> GP0

    pad_init();
    w32(0x114, 0x0100); // timer 1 counts hblanks (frame timing)
}

pub fn display_on(on: bool) {
    gp1(0x0300_0000 | if on { 0 } else { 1 });
}

pub fn display_at(y: u32) {
    gp1(0x0500_0000 | (y << 10));
}

/// Upload `data` (15-bit pixels packed two per word) to VRAM at (x, y), w x h
/// halfwords. `data.len()` must equal w*h/2 and be a multiple of 16.
pub fn upload(x: u32, y: u32, w: u32, h: u32, data: &[u32]) {
    draw_sync();
    gp0(0x0100_0000); // clear texture cache
    gp0(0xA000_0000);
    gp0_raw((y << 16) | x);
    gp0_raw((h << 16) | w);
    let n = data.len() as u32;
    if n % 16 == 0 {
        w32(D2_MADR, data.as_ptr() as u32 & 0x00FF_FFFF);
        w32(D2_BCR, ((n / 16) << 16) | 16);
        w32(D2_CHCR, 0x0100_0201);
        draw_sync();
    } else {
        for &d in data {
            while gpu_stat() & (1 << 28) == 0 {}
            gp0_raw(d);
        }
    }
}

/// Clear an ordering table with DMA channel 6 (entries point backwards,
/// `ot[0]` is the terminator).
pub fn clear_ot(ot: &mut [u32]) {
    let n = ot.len() as u32;
    let last = unsafe { ot.as_mut_ptr().add(ot.len() - 1) } as u32;
    w32(D6_MADR, last & 0x00FF_FFFF);
    w32(D6_BCR, n);
    w32(D6_CHCR, 0x1100_0002);
    while r32(D6_CHCR) & (1 << 24) != 0 {}
}

/// Kick the GPU linked-list DMA starting at `head`.
pub fn send_list(head: *const u32) {
    while gpu_stat() & (1 << 26) == 0 {}
    gp1(0x0400_0002);
    w32(D2_MADR, head as u32 & 0x00FF_FFFF);
    w32(D2_BCR, 0);
    w32(D2_CHCR, 0x0100_0401);
}

/// Wait for the next VBlank (polled; interrupts are masked).
pub fn vsync() {
    w32(I_STAT, !1);
    while r32(I_STAT) & 1 == 0 {}
    w32(I_STAT, !1);
}

// ---------------------------------------------------------------- controller

fn pad_init() {
    w16(0x04A, 0x0040); // JOY_CTRL reset
    w16(0x048, 0x000D); // 8-bit, x1
    w16(0x04E, 0x0088); // baud
}

/// Exchange one byte with the selected controller or memory card.
pub fn xfer(b: u8) -> u8 {
    w8(0x040, b);
    let mut guard = 0u32;
    while r16(0x044) & 2 == 0 {
        guard += 1;
        if guard > 20000 {
            return 0xFF;
        }
    }
    let v = r8(0x040);
    delay(60);
    v
}

/// Controller state on port 1.
#[derive(Clone, Copy, Default)]
pub struct Pad {
    /// Buttons, 1 = pressed (standard digital-pad bit layout).
    pub buttons: u16,
    /// Left stick, centred around 0 (-128..127), 0 when not analog.
    pub lx: i32,
    pub ly: i32,
    /// Right stick, likewise.
    pub rx: i32,
    pub ry: i32,
    /// Controller is in analog mode (sticks reported).
    pub analog: bool,
}

#[allow(dead_code)]
pub mod btn {
    pub const SELECT: u16 = 1 << 0;
    pub const START: u16 = 1 << 3;
    pub const UP: u16 = 1 << 4;
    pub const RIGHT: u16 = 1 << 5;
    pub const DOWN: u16 = 1 << 6;
    pub const LEFT: u16 = 1 << 7;
    pub const L2: u16 = 1 << 8;
    pub const R2: u16 = 1 << 9;
    pub const L1: u16 = 1 << 10;
    pub const R1: u16 = 1 << 11;
    pub const TRIANGLE: u16 = 1 << 12;
    pub const CIRCLE: u16 = 1 << 13;
    pub const CROSS: u16 = 1 << 14;
    pub const SQUARE: u16 = 1 << 15;
}

pub fn read_pad() -> Pad {
    w16(0x04A, 0x1003); // select port 1, TX/RX enable, ACK IRQ enable
    delay(150);
    xfer(0x01);
    let id = xfer(0x42);
    xfer(0x00);
    let lo = xfer(0x00);
    let hi = xfer(0x00);
    let mut pad = Pad { buttons: !(u16::from(lo) | (u16::from(hi) << 8)), ..Pad::default() };
    if id == 0x73 {
        let rx = xfer(0);
        let ry = xfer(0);
        let lx = xfer(0);
        let ly = xfer(0);
        let dz = |v: u8| {
            let c = i32::from(v) - 128;
            if c.abs() < 24 { 0 } else { c }
        };
        pad.lx = dz(lx);
        pad.ly = dz(ly);
        pad.rx = dz(rx);
        pad.ry = dz(ry);
        pad.analog = true;
    }
    w16(0x04A, 0);
    if id & 0xF0 != 0x40 && id & 0xF0 != 0x70 {
        pad.buttons = 0;
    }
    pad
}

/// Scanlines elapsed (timer 1, hblank clock), wraps at 0x10000.
pub fn lines() -> u32 {
    r32(0x110) & 0xFFFF
}
