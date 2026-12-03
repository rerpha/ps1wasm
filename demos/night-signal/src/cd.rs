//! Bare-metal CD-ROM driver (polled, no BIOS): commands and responses, data
//! sectors by DMA, ISO 9660 file lookup, and an interleaved XA-ADPCM stream
//! whose channel can be switched on the fly.

use psx_rt::hw::{r32, r8, w32, w8};

const STAT: usize = 0x800;
const R1: usize = 0x801;
const R2: usize = 0x802;
const R3: usize = 0x803;

const SETLOC: u8 = 0x02;
const READN: u8 = 0x06;
const PAUSE: u8 = 0x09;
const INIT: u8 = 0x0A;
const DEMUTE: u8 = 0x0C;
const SETFILTER: u8 = 0x0D;
const SETMODE: u8 = 0x0E;
const READS: u8 = 0x1B;

/// Data sectors at double speed, 2048 bytes each.
const MODE_DATA: u8 = 0x80;
/// Single speed, XA-ADPCM on, only the Setfilter channel plays.
const MODE_XA: u8 = 0x40 | 0x08;

fn index(i: u8) {
    w8(STAT, i)
}

/// Interrupt waiting for acknowledgement (1..5), 0 if none.
fn pending() -> u8 {
    index(1);
    r8(R3) & 7
}

/// Drain the response FIFO and acknowledge the interrupt.
fn ack() -> [u8; 2] {
    let mut r = [0u8; 2];
    let mut n = 0;
    while r8(STAT) & 0x20 != 0 && n < 16 {
        let b = r8(R1);
        if n < 2 {
            r[n] = b;
        }
        n += 1;
    }
    index(1);
    w8(R3, 0x07);
    r
}

/// Wait for an interrupt of type `want` (or an error); data-ready (INT1)
/// interrupts arriving meanwhile are noted in `LOOP_HIT` (streaming).
fn wait(want: u8) -> bool {
    for _ in 0..4_000_000 {
        match pending() {
            0 => continue,
            1 if want != 1 => {
                ack();
                unsafe { LOOP_HIT = true };
            }
            5 => {
                ack();
                return false;
            }
            i => {
                ack();
                if i == want {
                    return true;
                }
            }
        }
    }
    false
}

fn command(cmd: u8, params: &[u8]) -> bool {
    index(0);
    for &p in params {
        w8(R2, p);
    }
    w8(R1, cmd);
    wait(3)
}

fn bcd(v: u32) -> u8 {
    (((v / 10) << 4) | (v % 10)) as u8
}

fn setloc(lba: u32) -> bool {
    let a = lba + 150;
    command(SETLOC, &[bcd(a / 4500), bcd((a / 75) % 60), bcd(a % 75)])
}

fn pause() {
    if command(PAUSE, &[]) {
        wait(2);
    }
}

/// Reset the drive and leave it ready for data reads. False if it doesn't
/// answer (e.g. no disc).
pub fn init() -> bool {
    index(1);
    w8(R3, 0x1F); // acknowledge anything left over from the BIOS
    w8(R3, 0x40); // and clear the parameter FIFO
    w8(R2, 0x1F); // all interrupt types enabled (we poll the flags)
    // DMA channel 3 (CD-ROM) on
    w32(0x0F0, r32(0x0F0) | (8 << 12));
    if !(command(INIT, &[]) && wait(2)) {
        return false;
    }
    // CD audio straight through: left to left, right to right
    index(2);
    w8(R2, 0x80);
    w8(R3, 0x00);
    index(3);
    w8(R1, 0x80);
    w8(R2, 0x00);
    w8(R3, 0x20);
    command(DEMUTE, &[]) && command(SETMODE, &[MODE_DATA])
}

/// Read `n` sectors from `lba` into `dst` (512 words per sector).
pub fn read(lba: u32, dst: &mut [u32]) -> bool {
    let n = dst.len() / 512;
    if !(setloc(lba) && command(READN, &[])) {
        return false;
    }
    for k in 0..n {
        if !wait(1) {
            pause();
            return false;
        }
        index(0);
        w8(R3, 0x80); // want data: the sector moves to the data FIFO
        let p = dst[k * 512..].as_mut_ptr() as u32;
        w32(0x0B0, p & 0x00FF_FFFF);
        w32(0x0B4, 512);
        w32(0x0B8, 0x1100_0000);
        while r32(0x0B8) & (1 << 24) != 0 {}
        index(0);
        w8(R3, 0x00);
    }
    pause();
    true
}

/// Find `name` (e.g. b"RADIO.XA;1") in the root directory: (lba, bytes).
pub fn find(name: &[u8], sector: &mut [u32; 512]) -> Option<(u32, u32)> {
    let bytes = |s: &[u32; 512], i: usize| (s[i / 4] >> ((i % 4) * 8)) as u8;
    let u32le = |s: &[u32; 512], i: usize| (0..4).fold(0u32, |v, k| v | (bytes(s, i + k) as u32) << (8 * k));
    if !read(16, sector) {
        return None;
    }
    let (root, size) = (u32le(sector, 156 + 2), u32le(sector, 156 + 10));
    for s in 0..size.div_ceil(2048) {
        if !read(root + s, sector) {
            return None;
        }
        let mut at = 0;
        while at < 2048 {
            let len = bytes(sector, at) as usize;
            if len == 0 {
                break;
            }
            let n = bytes(sector, at + 32) as usize;
            if n == name.len() && (0..n).all(|k| bytes(sector, at + 33 + k) == name[k]) {
                return Some((u32le(sector, at + 2), u32le(sector, at + 10)));
            }
            at += len;
        }
    }
    None
}

static mut LOOP_HIT: bool = false;
static mut STREAM_LBA: u32 = 0;

/// Start (or restart) the XA stream at `lba`, playing channel `chan`.
pub fn stream(lba: u32, chan: u8) {
    unsafe { STREAM_LBA = lba };
    pause();
    command(SETMODE, &[MODE_XA]);
    command(SETFILTER, &[1, chan]);
    restart();
}

/// Back to the start of the stream (it's one loop of every station).
pub fn restart() {
    setloc(unsafe { STREAM_LBA });
    command(READS, &[]);
    unsafe { LOOP_HIT = false };
}

/// Switch the station: only sectors of `chan` reach the ADPCM decoder.
pub fn channel(chan: u8) {
    command(SETFILTER, &[1, chan]);
}

/// The data sectors after the stream were reached: time to loop.
pub fn poll_end() -> bool {
    if pending() == 1 {
        ack();
        unsafe { LOOP_HIT = true };
    }
    unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(LOOP_HIT), false) }
}
