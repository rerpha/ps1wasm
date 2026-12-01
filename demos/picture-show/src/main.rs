//! Picture Show — original procedural pictures and a looping animation,
//! compressed at build time (build.rs) and decoded on the PlayStation by the
//! MDEC: the motion decoder behind every FMV. Shows what the other demos
//! don't: MDEC decoding with DMA in/out (output started first, as on
//! hardware), 24-bit true-colour display, 640x480 interlaced hi-res, and
//! decoded video used as a 15-bit texture.
//!
//! Bare metal: start-up and hardware access come from the psx-rt crate.

#![no_std]
#![no_main]

use psx_rt::draw::{self, rgb};
use psx_rt::hw::{self, btn, gp1, r32, w32};

pub struct Still {
    pub name: &'static [u8],
    pub q: u32,
    pub first: usize,
}

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

#[repr(C, align(4))]
struct Aligned<T: ?Sized>(T);
static DATA: &Aligned<[u8]> = &Aligned(*include_bytes!(concat!(env!("OUT_DIR"), "/data.bin")));

fn column(i: usize) -> &'static [u32] {
    let (off, len) = COLUMNS[i];
    let words = unsafe { core::slice::from_raw_parts(DATA.0.as_ptr() as *const u32, DATA.0.len() / 4) };
    &words[off as usize..(off + len) as usize]
}

// ---------------------------------------------------------------- MDEC

const MDEC0: usize = 0x820; // command/data
const MDEC1: usize = 0x824; // control/status

fn mdec_init() {
    w32(MDEC1, 0x8000_0000); // reset
    w32(MDEC1, 0x6000_0000); // DMA in and out enabled
    w32(0x0F0, r32(0x0F0) | 0x88); // DMA0, DMA1 on
    w32(MDEC0, 0x4000_0001); // quant tables (luma + chroma, zigzag order)
    for q in QUANT.chunks(4) {
        w32(MDEC0, u32::from_le_bytes([q[0], q[1], q[2], q[3]]));
    }
    w32(MDEC0, 0x6000_0000); // IDCT scale table
    for s in SCALE.chunks(2) {
        w32(MDEC0, (s[0] as u16 as u32) | ((s[1] as u16 as u32) << 16));
    }
}

/// Decode one stream into `out` (`out_words` words): output DMA first, then
/// input, as the hardware's small FIFOs require.
fn mdec_decode(input: &[u32], depth24: bool, out: &mut [u32]) {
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

static mut BUF: [u32; 5760] = [0; 5760]; // one 16x480 column at 24 bits

/// Decode a 640x480 still into VRAM (0,0); returns the time in scanlines.
fn show_still(s: &Still, depth24: bool) -> u32 {
    let buf = unsafe { &mut *core::ptr::addr_of_mut!(BUF) };
    let t0 = hw::lines();
    for c in 0..40 {
        let words = if depth24 { 30 * 192 } else { 30 * 128 };
        mdec_decode(column(s.first + c), depth24, &mut buf[..words]);
        let (x, w) = if depth24 { (c as u32 * 24, 24) } else { (c as u32 * 16, 16) };
        hw::upload(x, 0, w, 480, &buf[..words]);
    }
    hw::lines().wrapping_sub(t0) & 0xFFFF
}

const TEX_X: u32 = 640; // decoded video frames (15-bit texture)

fn decode_frame(f: usize) -> u32 {
    let buf = unsafe { &mut *core::ptr::addr_of_mut!(BUF) };
    let t0 = hw::lines();
    for c in 0..10 {
        mdec_decode(column(FRAMES[f] + c), false, &mut buf[..7 * 128]);
        hw::upload(TEX_X + c as u32 * 16, 0, 16, 112, &buf[..7 * 128]);
    }
    hw::lines().wrapping_sub(t0) & 0xFFFF
}

// ---------------------------------------------------------------- display

fn mode_cinema() {
    gp1(0x0800_0001); // 320x240, 15-bit
}

fn mode_gallery(depth24: bool) {
    gp1(0x0800_0000 | 3 | 4 | 0x20 | if depth24 { 0x10 } else { 0 }); // 640x480 interlaced
    hw::display_at(0);
}

fn sin(a: i32) -> i32 {
    let p = a & 4095;
    let x = p & 2047;
    let y = 4 * x * (2048 - x) / 1024;
    if p < 2048 { y } else { -y }
}

/// "12.3" from tenths.
fn tenths(out: &mut [u8], v: u32) -> usize {
    let mut d = [0u8; 8];
    let mut n = 0;
    let mut x = v / 10;
    loop {
        d[n] = b'0' + (x % 10) as u8;
        x /= 10;
        n += 1;
        if x == 0 {
            break;
        }
    }
    let mut k = 0;
    for i in (0..n).rev() {
        out[k] = d[i];
        k += 1;
    }
    out[k] = b'.';
    out[k + 1] = b'0' + (v % 10) as u8;
    k + 2
}

fn ms_tenths(lines: u32) -> u32 {
    // 263 lines per 1/59.29 s
    lines * 10_000 / (263 * 5929 / 100)
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_main() -> ! {
    hw::init();
    draw::init(960, 480);
    mdec_init();

    let mut cinema = true;
    let mut still = 0usize;
    let mut depth24 = true;
    let mut info_lines = 0;
    let mut frame = 0usize;
    let mut tick = 0u32;
    let mut speed = 2u32; // display frames per video frame
    let mut crt = true;
    let mut warp = true;
    let mut paused = false;
    let mut buf = 0u32;
    let mut prev = 0u16;
    mode_cinema();
    hw::vsync();
    hw::display_on(true);
    loop {
        let pad = hw::read_pad();
        let pressed = pad.buttons & !prev;
        prev = pad.buttons;
        tick += 1;

        if pressed & btn::CROSS != 0 {
            cinema = !cinema;
            if cinema {
                mode_cinema();
            } else {
                mode_gallery(depth24);
                info_lines = show_still(&STILLS[still], depth24);
            }
        }
        if cinema {
            if pressed & btn::TRIANGLE != 0 {
                crt = !crt;
            }
            if pressed & btn::CIRCLE != 0 {
                warp = !warp;
            }
            if pressed & btn::START != 0 {
                paused = !paused;
            }
            if pressed & btn::LEFT != 0 {
                speed = (speed + 1).min(6);
            }
            if pressed & btn::RIGHT != 0 {
                speed = (speed - 1).max(1);
            }
            if !paused && tick.is_multiple_of(speed) {
                frame = (frame + 1) % FRAMES.len();
            }
            let decode_lines = decode_frame(frame);
            cinema_frame(buf, frame, tick, crt, warp, paused, speed, decode_lines);
            hw::draw_sync();
            hw::vsync();
            hw::display_at(buf * 240);
            buf ^= 1;
            continue;
        }

        // gallery
        let mut redraw = false;
        if pressed & btn::RIGHT != 0 {
            still = (still + 1) % STILLS.len();
            redraw = true;
        }
        if pressed & btn::LEFT != 0 {
            still = (still + STILLS.len() - 1) % STILLS.len();
            redraw = true;
        }
        if pressed & btn::SQUARE != 0 {
            depth24 = !depth24;
            mode_gallery(depth24);
            redraw = true;
        }
        if redraw {
            info_lines = show_still(&STILLS[still], depth24);
        }
        if !depth24 && (redraw || pressed & btn::CROSS != 0) {
            // 15-bit: the GPU can draw an info strip (it can't in 24-bit)
            draw::area(0, 0, 640, 480);
            draw::rect_st(0, 444, 640, 36, rgb(0, 0, 0), draw::ST_HALF);
            let s = &STILLS[still];
            let mut t = [b' '; 64];
            let mut n = 0;
            for part in [s.name, b"  15-BIT MDEC OUTPUT  Q=".as_slice()] {
                t[n..n + part.len()].copy_from_slice(part);
                n += part.len();
            }
            t[n] = b'0' + (s.q / 10) as u8;
            t[n + 1] = b'0' + (s.q % 10) as u8;
            n += 2;
            let p = b"  DECODED IN ";
            t[n..n + p.len()].copy_from_slice(p);
            n += p.len();
            n += tenths(&mut t[n..], ms_tenths(info_lines));
            t[n..n + 3].copy_from_slice(b" MS");
            draw::text(12, 450, &t[..n + 3], rgb(255, 255, 255));
            draw::text(12, 464, b"[] 24-BIT   LEFT/RIGHT PICTURE   X VIDEO", rgb(180, 200, 255));
            hw::draw_sync();
        }
        hw::vsync();
    }
}

#[allow(clippy::too_many_arguments)]
fn cinema_frame(buf: u32, frame: usize, tick: u32, crt: bool, warp: bool, paused: bool, speed: u32, lines: u32) {
    draw::fill(0, buf * 240, 320, 240, 0);
    draw::begin(buf);
    // backdrop
    draw::gquad_add([(0, 0), (320, 0), (0, 240), (320, 240)], [rgb(30, 10, 50), rgb(10, 20, 60), rgb(6, 4, 12), rgb(4, 6, 16)]);

    // the video: a 10x7 grid of textured quads (bulged and gently waving)
    let (cx, cy) = (160, 118);
    let (hw_, hh) = (144, 96);
    let t = tick as i32;
    let pt = |i: i32, j: i32| {
        let (u, v) = (i * 2 - 10, j * 2 - 7); // -10..10, -7..7
        let (mut x, mut y) = (u * hw_ / 10, v * hh / 7);
        if warp {
            let r2 = u * u + v * v; // bulge like a CRT tube
            x += x * (50 - r2) / 900;
            y += y * (50 - r2) / 900;
            y += sin(t * 40 + u * 200) * 3 / 4096;
            x += sin(t * 31 + v * 260) * 2 / 4096;
        }
        (cx + x, cy + y)
    };
    for j in 0..7 {
        for i in 0..10 {
            let uv = |a: i32, b: i32| ((a * 16).min(159) as u32, (b * 16).min(111) as u32);
            draw::tquad15([pt(i, j), pt(i + 1, j), pt(i, j + 1), pt(i + 1, j + 1)], [uv(i, j), uv(i + 1, j), uv(i, j + 1), uv(i + 1, j + 1)], TEX_X / 64, 0x80_8080);
        }
    }
    if crt {
        for y in (cy - hh - 8..cy + hh + 8).step_by(2) {
            draw::rect_st(cx - hw_ - 8, y, 2 * hw_ + 16, 1, rgb(28, 28, 28), draw::ST_SUB);
        }
    }

    draw::text(8, 4, b"PICTURE SHOW", rgb(255, 150, 220));
    draw::text(120, 4, b"MDEC VIDEO 160X112 15-BIT", rgb(170, 190, 255));
    let mut s = [b' '; 40];
    let p = b"FRAME ";
    s[..p.len()].copy_from_slice(p);
    let mut n = p.len();
    s[n] = b'0' + ((frame + 1) / 10) as u8;
    s[n + 1] = b'0' + ((frame + 1) % 10) as u8;
    n += 2;
    let p = b"/24  DECODE ";
    s[n..n + p.len()].copy_from_slice(p);
    n += p.len();
    n += tenths(&mut s[n..], ms_tenths(lines));
    s[n..n + 3].copy_from_slice(b" MS");
    n += 3;
    draw::text(8, 220, &s[..n], rgb(230, 230, 240));
    let fps = 60 / speed;
    let mut f = *b"   FPS";
    f[0] = if fps >= 10 { b'0' + (fps / 10) as u8 } else { b' ' };
    f[1] = b'0' + (fps % 10) as u8;
    draw::text(264, 220, if paused { b"PAUSED" } else { &f }, rgb(230, 230, 240));
    draw::text(8, 230, b"X GALLERY  ^ CRT  O WARP  </> SPEED", rgb(140, 130, 190));
}
