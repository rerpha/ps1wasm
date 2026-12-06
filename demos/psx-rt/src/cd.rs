//! Bare-metal CD-ROM driver (polled, no BIOS): commands and responses, data
//! sectors by DMA, ISO 9660 file lookup, XA-ADPCM streaming with channel
//! switching, and CD-DA play with the table of contents, position and the
//! audio volume matrix (psx-spx "CDROM").

use crate::hw::{r32, r8, w32, w8};

const STAT: usize = 0x800;
const R1: usize = 0x801;
const R2: usize = 0x802;
const R3: usize = 0x803;

const SETLOC: u8 = 0x02;
const PLAY: u8 = 0x03;
const READN: u8 = 0x06;
const STOP: u8 = 0x08;
const PAUSE: u8 = 0x09;
const INIT: u8 = 0x0A;
const DEMUTE: u8 = 0x0C;
const SETFILTER: u8 = 0x0D;
const SETMODE: u8 = 0x0E;
const GETLOCP: u8 = 0x11;
const GETTN: u8 = 0x13;
const GETTD: u8 = 0x14;
const READS: u8 = 0x1B;

/// Data sectors at double speed, 2048 bytes each.
pub const MODE_DATA: u8 = 0x80;
/// Single speed, XA-ADPCM on, only the Setfilter channel plays.
pub const MODE_XA: u8 = 0x40 | 0x08;
/// CD-DA play that pauses at the end of each track (INT4).
pub const MODE_AUDIO: u8 = 0x02;

fn index(i: u8) {
    w8(STAT, i)
}

/// Interrupt waiting for acknowledgement (1..5), 0 if none.
fn pending() -> u8 {
    index(1);
    r8(R3) & 7
}

/// A command's response bytes.
#[derive(Clone, Copy, Default)]
pub struct Resp {
    pub b: [u8; 8],
    pub n: usize,
}

/// Drain the response FIFO and acknowledge the interrupt.
fn ack() -> Resp {
    let mut r = Resp::default();
    let mut guard = 0;
    while r8(STAT) & 0x20 != 0 && guard < 16 {
        let v = r8(R1);
        if r.n < 8 {
            r.b[r.n] = v;
            r.n += 1;
        }
        guard += 1;
    }
    index(1);
    w8(R3, 0x07);
    r
}

static mut LOOP_HIT: bool = false;
static mut TRACK_END: bool = false;

fn note(i: u8) {
    unsafe {
        match i {
            1 => LOOP_HIT = true,
            4 => TRACK_END = true,
            _ => {}
        }
    }
}

/// Wait for an interrupt of type `want` (or an error); data-ready (INT1) and
/// data-end (INT4) interrupts arriving meanwhile are noted.
fn wait(want: u8) -> Option<Resp> {
    for _ in 0..4_000_000 {
        match pending() {
            0 => continue,
            5 => {
                ack();
                return None;
            }
            i if i == want => return Some(ack()),
            i => {
                ack();
                note(i);
            }
        }
    }
    None
}

fn command(cmd: u8, params: &[u8]) -> Option<Resp> {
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
pub fn from_bcd(v: u8) -> u32 {
    (v >> 4) as u32 * 10 + (v & 15) as u32
}

fn setloc(lba: u32) -> bool {
    let a = lba + 150;
    command(SETLOC, &[bcd(a / 4500), bcd((a / 75) % 60), bcd(a % 75)]).is_some()
}

pub fn pause() {
    if command(PAUSE, &[]).is_some() {
        wait(2);
    }
}

pub fn stop() {
    if command(STOP, &[]).is_some() {
        wait(2);
    }
}

pub fn set_mode(mode: u8) -> bool {
    command(SETMODE, &[mode]).is_some()
}

/// Reset the drive, set CD audio straight through (left to left, right to
/// right) and leave it ready for data reads. False if it doesn't answer.
pub fn init() -> bool {
    index(1);
    w8(R3, 0x1F); // acknowledge anything left over from the BIOS
    w8(R3, 0x40); // and clear the parameter FIFO
    w8(R2, 0x1F); // all interrupt types enabled (we poll the flags)
    w32(0x0F0, r32(0x0F0) | (8 << 12)); // DMA channel 3 (CD-ROM) on
    if !(command(INIT, &[]).is_some() && wait(2).is_some()) {
        return false;
    }
    volume(0x80, 0x00, 0x80, 0x00);
    command(DEMUTE, &[]).is_some() && set_mode(MODE_DATA)
}

/// The CD audio volume matrix: left to left/right, right to right/left
/// (0x80 = full), applied at once.
pub fn volume(ll: u8, lr: u8, rr: u8, rl: u8) {
    index(2);
    w8(R2, ll);
    w8(R3, lr);
    index(3);
    w8(R1, rr);
    w8(R2, rl);
    w8(R3, 0x20);
}

/// Read sectors from `lba` into `dst` (512 words per sector).
pub fn read(lba: u32, dst: &mut [u32]) -> bool {
    let n = dst.len() / 512;
    if !(setloc(lba) && command(READN, &[]).is_some()) {
        return false;
    }
    for k in 0..n {
        if wait(1).is_none() {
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
    let byte = |s: &[u32; 512], i: usize| (s[i / 4] >> ((i % 4) * 8)) as u8;
    let u32le = |s: &[u32; 512], i: usize| (0..4).fold(0u32, |v, k| v | (byte(s, i + k) as u32) << (8 * k));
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
            let len = byte(sector, at) as usize;
            if len == 0 {
                break;
            }
            let n = byte(sector, at + 32) as usize;
            if n == name.len() && (0..n).all(|k| byte(sector, at + 33 + k) == name[k]) {
                return Some((u32le(sector, at + 2), u32le(sector, at + 10)));
            }
            at += len;
        }
    }
    None
}

// ------------------------------------------------------------------ XA

static mut STREAM_LBA: u32 = 0;

/// Start (or restart) an XA stream at `lba`, playing channel `chan`.
pub fn stream(lba: u32, chan: u8) {
    unsafe { STREAM_LBA = lba };
    pause();
    set_mode(MODE_XA);
    command(SETFILTER, &[1, chan]);
    restart();
}

/// Back to the start of the stream.
pub fn restart() {
    setloc(unsafe { STREAM_LBA });
    command(READS, &[]);
    unsafe { LOOP_HIT = false };
}

/// Switch the XA channel: only its sectors reach the ADPCM decoder.
pub fn channel(chan: u8) {
    command(SETFILTER, &[1, chan]);
}

/// Data sectors after the stream were reached (time to loop).
pub fn poll_end() -> bool {
    if pending() == 1 {
        ack();
        unsafe { LOOP_HIT = true };
    }
    unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(LOOP_HIT), false) }
}

// ------------------------------------------------------------------ CD-DA

/// First and last track numbers.
pub fn track_count() -> Option<(u8, u8)> {
    let r = command(GETTN, &[])?;
    Some((from_bcd(r.b[1]) as u8, from_bcd(r.b[2]) as u8))
}

/// Start of track `t` (0 = the lead-out) in seconds.
pub fn track_start(t: u8) -> Option<u32> {
    let r = command(GETTD, &[bcd(t as u32)])?;
    Some(from_bcd(r.b[1]) * 60 + from_bcd(r.b[2]))
}

/// Play track `t` from its start (mode `MODE_AUDIO`: pause at its end).
pub fn play(t: u8) -> bool {
    unsafe { TRACK_END = false };
    set_mode(MODE_AUDIO) && command(PLAY, &[bcd(t as u32)]).is_some()
}

/// Play from an absolute position in sectors (e.g. to seek in a track).
pub fn play_from(lba: u32) -> bool {
    unsafe { TRACK_END = false };
    set_mode(MODE_AUDIO) && setloc(lba) && command(PLAY, &[]).is_some()
}

/// Where the head is: (track, seconds into it, absolute sector).
pub fn position() -> Option<(u8, u32, u32)> {
    let r = command(GETLOCP, &[])?;
    let rel = from_bcd(r.b[2]) * 60 + from_bcd(r.b[3]);
    let abs = (from_bcd(r.b[5]) * 60 + from_bcd(r.b[6])) * 75 + from_bcd(r.b[7]);
    Some((from_bcd(r.b[0]) as u8, rel, abs.saturating_sub(150)))
}

/// A track finished (autopause): returns true once.
pub fn track_ended() -> bool {
    let i = pending();
    if i != 0 {
        ack();
        note(i);
    }
    unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(TRACK_END), false) }
}
