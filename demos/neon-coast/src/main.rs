//! Neon Coast — an original open-city driving game for the PlayStation,
//! written for ps1wasm as a showcase of the console's 3D hardware:
//! GTE transforms, ordering tables + linked-list DMA, textured and gouraud
//! polygons, texture windows, CLUT animation, semi-transparency (additive
//! lights, subtractive shadows, fog overlays) and dithering.
//!
//! Runs bare metal (no BIOS calls); start-up and hardware access come from
//! the shared psx-rt crate.

#![no_std]
#![no_main]
#![feature(asm_experimental_arch)]

use psx_rt::hw;

mod audio;
mod car;
mod game;
mod gfx;
mod gte;
mod math;
mod person;
mod radio;
mod save;
mod sounds {
    include!(concat!(env!("OUT_DIR"), "/sounds.rs"));
}

#[repr(C, align(4))]
struct Aligned<T: ?Sized>(T);
static SOUNDS: &Aligned<[u8; sounds::SOUNDS_LEN]> = &Aligned(*include_bytes!(concat!(env!("OUT_DIR"), "/sounds.bin")));
mod sky;
mod world;

/// Busy time of recent frames (tenths of a video frame), for profiling.
#[unsafe(no_mangle)]
pub static mut PERF: [u32; 8] = [0; 8];

#[unsafe(no_mangle)]
pub extern "C" fn rust_main() -> ! {
    hw::init();
    gte::set_screen(160, 120, world::H);
    gfx::init_textures();
    world::generate();
    psx_rt::spu::init(&SOUNDS.0);
    radio::init();
    radio::tune(0);

    let mut game = game::Game::new();
    let mut f = gfx::Frame::new();
    hw::vsync();
    let mut first = true;
    let mut flip = hw::lines();
    // game logic runs in fixed 1/30 s ticks (two video frames = 526 lines),
    // however long rendering takes
    let mut ticks = 1;
    let mut acc = 0;
    loop {
        let t0 = hw::lines();
        let pad = hw::read_pad();
        for _ in 0..ticks.clamp(1, 3) {
            game.update(&pad);
        }
        f.begin();
        game.render(&mut f);
        let cpu = (hw::lines().wrapping_sub(t0) & 0xFFFF) * 10 / 263;
        hw::draw_sync();
        gfx::upload_style_cluts(game.clut.0, game.clut.1, game.clut.2);
        // busy time of this frame in tenths of a video frame (perf HUD)
        game.perf_vbl = (hw::lines().wrapping_sub(t0) & 0xFFFF) * 10 / 263;
        unsafe {
            let p = &mut *core::ptr::addr_of_mut!(PERF);
            p[0] = game.perf_vbl;
            p[1] = p[1].max(game.perf_vbl);
            p[2] += game.perf_vbl;
            p[3] += 1;
            p[0] = cpu;
            p[4..8].copy_from_slice(&game.phase);
        }
        // 30 fps: flip on the first VBlank at least ~two frames after the last
        while hw::lines().wrapping_sub(flip) & 0xFFFF < 2 * 263 - 40 {}
        hw::vsync();
        let now = hw::lines();
        acc += now.wrapping_sub(flip) & 0xFFFF;
        flip = now;
        ticks = (acc + 60) / 526;
        acc = acc.saturating_sub(ticks * 526);
        hw::display_at((f.buf as u32 ^ 1) * 240);
        if first {
            hw::display_on(true);
            first = false;
        }
        hw::send_list(f.head());
        f.buf ^= 1;
    }
}
