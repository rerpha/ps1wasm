//! Albatross: The Last Mile — a short night-fishing game for the PlayStation,
//! made for ps1wasm. The trawler from Night Signal must thread the reef to
//! Kettle Harbour in the dark, fishing what it can on the way; only the
//! sweeping beam of Gull Rock light, the ship's lantern and the breakers
//! show where the rocks are. Out of the light, panic rises — and the dark
//! water starts looking back.
//!
//! Shows off the GPU's mask bit (the light shapes mark pixels, then a
//! darkness pass skips them), CLUT cycling on a texture-windowed water
//! sprite, gouraud/semi-transparent primitives, SPU samples with pitch
//! control, and a save file on the memory card. Bare metal, no BIOS calls.

#![no_std]
#![no_main]

mod memcard;

use psx_rt::draw::{self, rgb, xy, ST_ADD, ST_HALF, ST_SUB};
use psx_rt::hw::{self, btn, gp0, gp0_cmd};

mod assets {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));
}
use assets::SIN;

#[repr(C, align(4))]
struct Aligned<T: ?Sized>(T);
static SOUNDS: &Aligned<[u8; assets::SOUNDS_LEN]> = &Aligned(*include_bytes!(concat!(env!("OUT_DIR"), "/sounds.bin")));

// ------------------------------------------------------------------ world

const WORLD_H: i32 = 2000;
const LIGHT: (i32, i32) = (262, 1150);
const GAP: (i32, i32) = (128, 192); // harbour mouth
const SHORE: i32 = 96;
const BUOY: (i32, i32) = (150, 640);
const MAX_ROCKS: usize = 96;
const SPOTS: [(i32, i32); 7] = [(120, 1820), (210, 1560), (90, 1330), (200, 980), (120, 820), (230, 520), (110, 330)];
const HOLD: usize = 6;
/// Half-width of the reel's green arc (1/256 turns).
const REEL_ARC: i32 = 24;
const PANIC_MAX: i32 = 1000;

/// Fish: name, and whether it's one of the wrong ones.
const FISH: [(&[u8], bool); 7] = [
    (b"COD", false), (b"MACKEREL", false), (b"HADDOCK", false), (b"CONGER EEL", false),
    (b"PALE COD", true), (b"EYELESS EEL", true), (b"GRINNING HADDOCK", true),
];
const WRONG: [&[u8]; 3] = [b"IT HAS TOO MANY TEETH.", b"IT IS STILL BREATHING.", b"ITS EYES FOLLOW YOU."];

/// The reel minigame: a needle sweeps round, stop it in the arc.
#[derive(Clone, Copy)]
struct Reel {
    spot: usize,
    needle: i32,
    arc: i32,
    hits: u32,
    misses: u32,
}

#[derive(Clone, Copy, Default)]
struct Rock {
    x: i32,
    y: i32,
    r: i32,
    shape: [i8; 9],
}

fn sin(a: i32) -> i32 {
    SIN[(a & 255) as usize]
}
fn cos(a: i32) -> i32 {
    SIN[((a + 64) & 255) as usize]
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn below(&mut self, n: u32) -> i32 {
        (self.next() % n) as i32
    }
}

/// Centre of the safe channel at world height `y`.
fn channel(y: i32) -> i32 {
    160 + 80 * sin(y * 256 / 900) / 4096
}

fn make_reef(rocks: &mut [Rock; MAX_ROCKS]) -> usize {
    let mut rng = Rng(0xA1BA_7055);
    let mut n = 0;
    let mut add = |x: i32, y: i32, r: i32, rng: &mut Rng| {
        if n < MAX_ROCKS {
            let shape = core::array::from_fn(|_| rng.below(9) as i8 - 4);
            rocks[n] = Rock { x, y, r, shape };
            n += 1;
        }
    };
    // Gull Rock itself
    add(LIGHT.0, LIGHT.1, 26, &mut rng);
    let mut y = 300;
    while y < WORLD_H - 160 {
        let c = channel(y);
        let half = 44 - (y - 300) * 10 / (WORLD_H - 460); // narrower further on
        for _ in 0..3 {
            let r = 9 + rng.below(12);
            let x = rng.below(320);
            if (x - c).abs() > half + r && (x - LIGHT.0).abs() + (y - LIGHT.1).abs() > 50 {
                add(x, y + rng.below(30), r, &mut rng);
            }
        }
        // the channel's edges
        add(c - half - 14 - rng.below(10), y + 20, 10 + rng.below(6), &mut rng);
        add(c + half + 14 + rng.below(10), y + 40, 10 + rng.below(6), &mut rng);
        y += 64;
    }
    n
}

// ------------------------------------------------------------------ sound

mod spu {
    use psx_rt::hw::{r16, r32, w16, w32};
    const SPU: usize = 0xC00;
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
        w32(0x0C0, data.as_ptr() as u32 & 0x00FF_FFFF);
        w32(0x0C4, (((data.len() / 64) as u32) << 16) | 16);
        w32(0x0C8, 0x0100_0201);
        while r32(0x0C8) & (1 << 24) != 0 {}
        cnt(0xC000);
    }
    /// Voice `v` on the sample at `off`, at 22.05 kHz times `pitch`/0x800.
    pub fn play(v: usize, off: u32, pitch: u16, vol: u16) {
        let r = v * 16;
        reg(r, vol);
        reg(r + 2, vol);
        reg(r + 4, pitch);
        reg(r + 6, ((BASE + off) / 8) as u16);
        reg(r + 8, 0x000F);
        reg(r + 10, (0x7F << 6) | 12);
        reg(0x188, 1 << v);
    }
    pub fn set(v: usize, pitch: u16, l: u16, r: u16) {
        reg(v * 16, l.min(0x3FFF));
        reg(v * 16 + 2, r.min(0x3FFF));
        reg(v * 16 + 4, pitch);
    }
}

const V_ENGINE: usize = 0;
const V_SEA: usize = 1;
const V_CRUNCH: usize = 2;
const V_BELL: usize = 3;
const V_HORN: usize = 4;

// ------------------------------------------------------------------ game

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Title,
    Story,
    Sail,
    Sunk,
    Home,
}

const STORY: [[&[u8]; 3]; 2] = [
    [b"THE ALBATROSS LIMPS FOR HOME WITH", b"AN EMPTY HOLD AND DEBTS ASHORE.", b"FISH WHAT YOU CAN ON THE WAY."],
    [b"STAY NEAR THE LIGHT FROM GULL ROCK.", b"THINGS SWIM IN THE DARK WATER", b"THAT SHOULDN'T."],
];

struct Game {
    phase: Phase,
    t: u32,
    rocks: [Rock; MAX_ROCKS],
    n: usize,
    // ship, positions in 1/256 px
    x: i32,
    y: i32,
    heading: i32, // 0..255, 0 = north
    speed: i32,
    scrapes: u32,
    /// Frames the current crossing has taken.
    t_sail: u32,
    hit_cool: u32,
    shake: i32,
    beam: i32,
    flash: i32,
    next_flash: i32,
    bell_t: u32,
    wake: [(i32, i32); 24],
    wake_i: usize,
    prev: u16,
    rng: Rng,
    card: Option<memcard::Log>,
    saved: Option<bool>,
    spot_used: [bool; SPOTS.len()],
    hold: [u8; HOLD],
    n_hold: usize,
    reel: Option<Reel>,
    /// What the last catch was, and frames to show it.
    caught: (u8, u32),
    panic: i32,
    lit: bool,
    phantoms: [(i32, i32, u32); 4],
    groan_t: u32,
    /// Angle of the thing circling the boat.
    stalker: i32,
}

impl Game {
    fn new() -> Game {
        let mut rocks = [Rock::default(); MAX_ROCKS];
        let n = make_reef(&mut rocks);
        let mut g = Game {
            phase: Phase::Title,
            t: 0,
            rocks,
            n,
            x: 0,
            y: 0,
            heading: 0,
            speed: 0,
            scrapes: 0,
            t_sail: 0,
            hit_cool: 0,
            shake: 0,
            beam: 0,
            flash: 0,
            next_flash: 600,
            bell_t: 0,
            wake: [(0, -9999); 24],
            wake_i: 0,
            prev: 0,
            rng: Rng(0x1234_5679),
            card: memcard::load(),
            saved: None,
            spot_used: [false; SPOTS.len()],
            hold: [0; HOLD],
            n_hold: 0,
            reel: None,
            caught: (0, 0),
            panic: 0,
            lit: false,
            phantoms: [(0, 0, 0); 4],
            groan_t: 0,
            stalker: 0,
        };
        g.reset();
        g
    }

    fn reset(&mut self) {
        self.x = channel(WORLD_H - 60) << 8;
        self.y = (WORLD_H - 60) << 8;
        self.heading = 0;
        self.speed = 0;
        self.scrapes = 0;
        self.hit_cool = 0;
        self.wake = [(0, -9999); 24];
        self.spot_used = [false; SPOTS.len()];
        self.n_hold = 0;
        self.reel = None;
        self.caught.1 = 0;
        self.panic = 0;
        self.phantoms = [(0, 0, 0); 4];
    }

    fn cam(&self) -> i32 {
        ((self.y >> 8) - 150).clamp(0, WORLD_H - 240)
    }

    fn go(&mut self, p: Phase) {
        self.phase = p;
        self.t = 0;
    }

    fn update(&mut self, pad: &hw::Pad) {
        let press = pad.buttons & !self.prev;
        self.prev = pad.buttons;
        self.t += 1;
        self.beam = (self.beam + 1) & 255;
        self.weather();
        let go = press & (btn::CROSS | btn::START) != 0 && self.t > 20;
        match self.phase {
            Phase::Title => {
                if go {
                    self.go(Phase::Story);
                }
            }
            Phase::Story => {
                if go && self.t > 60 {
                    if self.t >= 240 {
                        self.reset();
                        self.go(Phase::Sail);
                    } else {
                        self.t = 240;
                    }
                }
            }
            Phase::Sail => self.sail(pad, press),
            Phase::Sunk => {
                self.speed = self.speed * 15 / 16;
                if go && self.t > 90 {
                    self.reset();
                    self.go(Phase::Sail);
                }
            }
            Phase::Home => {
                self.speed = self.speed * 31 / 32;
                if self.t == 2 {
                    self.log_crossing();
                }
                if go && self.t > 120 {
                    self.go(Phase::Title);
                }
            }
        }
        self.sound();
    }

    fn log_crossing(&mut self) {
        let Some(mut log) = self.card else {
            self.saved = Some(false);
            return;
        };
        log.crossings += 1;
        log.fish += self.n_hold as u32;
        log.wrong += self.hold[..self.n_hold].iter().filter(|&&f| FISH[f as usize].1).count() as u32;
        let frames = self.t_sail;
        if log.best_frames == 0 || frames < log.best_frames {
            log.best_frames = frames;
            log.best_scrapes = self.scrapes;
        }
        let ok = memcard::save(&log);
        if ok {
            self.card = Some(log);
        }
        self.saved = Some(ok);
    }

    fn sail(&mut self, pad: &hw::Pad, press: u16) {
        self.t_sail = self.t;
        self.caught.1 = self.caught.1.saturating_sub(1);
        self.fear();
        if self.reel.is_some() {
            self.speed = self.speed * 7 / 8;
            self.fish(press);
            return;
        }
        if press & btn::TRIANGLE != 0 {
            if let Some(i) = self.spot_near() {
                if self.n_hold < HOLD {
                    self.reel = Some(Reel { spot: i, needle: 0, arc: 96 + self.rng.below(128), hits: 0, misses: 0 });
                }
            }
        }
        let turn = (pad.buttons & btn::RIGHT != 0) as i32 - (pad.buttons & btn::LEFT != 0) as i32 + pad.lx / 64;
        if self.t % 2 == 0 {
            self.heading = (self.heading + turn * (1 + self.speed.abs() / 160)) & 255;
        }
        let throttle = pad.buttons & (btn::CROSS | btn::UP | btn::R2) != 0 || pad.ly < -64;
        let astern = pad.buttons & (btn::SQUARE | btn::DOWN | btn::L2) != 0 || pad.ly > 64;
        let target = if throttle { 300 } else if astern { -90 } else { 0 };
        self.speed += (target - self.speed).signum() * if target == 0 { 2 } else { 4 };
        if press & btn::CIRCLE != 0 {
            spu::play(V_HORN, assets::HORN, 0x0800, 0x2800);
        }
        // the set across the reef pushes sideways
        let drift = 40 * sin((self.y >> 8) * 256 / 700) / 4096;
        self.x += self.speed * sin(self.heading) / 4096 + drift;
        self.y -= self.speed * cos(self.heading) / 4096;
        self.x = self.x.clamp(8 << 8, 312 << 8);
        self.y = self.y.min((WORLD_H - 20) << 8);
        if self.t % 6 == 0 && self.speed.abs() > 40 {
            self.wake[self.wake_i] = (self.x >> 8, self.y >> 8);
            self.wake_i = (self.wake_i + 1) % self.wake.len();
        }
        self.hit_cool = self.hit_cool.saturating_sub(1);
        self.shake = (self.shake - 1).max(0);
        self.collide();
        let (sx, sy) = (self.x >> 8, self.y >> 8);
        if sy < SHORE + 10 {
            if sx > GAP.0 + 6 && sx < GAP.1 - 6 {
                if sy < SHORE - 30 {
                    self.go(Phase::Home);
                }
            } else {
                self.hit(sx, SHORE + 30);
            }
        }
        if (sx - BUOY.0).abs() < 110 && (sy - BUOY.1).abs() < 110 && self.t >= self.bell_t {
            spu::play(V_BELL, assets::BELL, 0x0800, 0x1800);
            self.bell_t = self.t + 150;
        }
    }

    /// A fishing spot within reach of a slow boat.
    fn spot_near(&self) -> Option<usize> {
        let (sx, sy) = (self.x >> 8, self.y >> 8);
        if self.speed.abs() > 80 {
            return None;
        }
        (0..SPOTS.len()).find(|&i| !self.spot_used[i] && (SPOTS[i].0 - sx).abs() + (SPOTS[i].1 - sy).abs() < 36)
    }

    fn fish(&mut self, press: u16) {
        let Some(mut r) = self.reel else { return };
        r.needle = (r.needle + 2 + r.hits as i32) & 255;
        if press & btn::TRIANGLE != 0 {
            let d = ((r.needle - r.arc + 128) & 255) - 128;
            // a little beyond the drawn arc still counts
            if d.abs() <= REEL_ARC + 4 {
                r.hits += 1;
                r.arc = (r.arc + 70 + self.rng.below(100)) & 255;
                spu::play(V_BELL, assets::BELL, 0x1400, 0x1000);
            } else {
                r.misses += 1;
                self.panic = (self.panic + 40).min(PANIC_MAX);
                spu::play(V_CRUNCH, assets::CRUNCH, 0x1000, 0x1400);
            }
        }
        if r.hits >= 3 {
            // the darker it is in your head, the stranger the catch
            let wrong = self.panic > 550 && self.rng.below(1000) < self.panic as u32 as i32 - 300;
            let f = if wrong { 4 + self.rng.below(3) } else { self.rng.below(4) } as u8;
            self.hold[self.n_hold] = f;
            self.n_hold += 1;
            self.caught = (f, 180);
            self.spot_used[r.spot] = true;
            self.reel = None;
        } else if r.misses >= 3 {
            self.spot_used[r.spot] = true;
            self.caught = (255, 120);
            self.reel = None;
        } else {
            self.reel = Some(r);
        }
    }

    /// Is the boat in the beam, by the lighthouse or near the harbour?
    fn in_light(&self) -> bool {
        let (sx, sy) = (self.x >> 8, self.y >> 8);
        let (dx, dy) = (sx - LIGHT.0, sy - (LIGHT.1 - 22));
        if dx.abs() + dy.abs() < 90 || sy < SHORE + 140 {
            return true;
        }
        let along = (dx * cos(self.beam) + dy * sin(self.beam)) / 4096;
        let across = (dx * sin(self.beam) - dy * cos(self.beam)) / 4096;
        along > 0 && along < 360 && across.abs() < along / 5 + 6
    }

    /// Panic: grows in the dark, fades in the light; at its height the
    /// sea plays tricks, and at the top something hits the hull.
    fn fear(&mut self) {
        self.lit = self.in_light();
        if self.lit {
            self.panic = (self.panic - 8).max(0);
        } else if self.t % 2 == 0 || self.reel.is_some() {
            self.panic = (self.panic + 1).min(PANIC_MAX);
        }
        self.stalker = (self.stalker + 1) & 255;
        let (sx, sy) = (self.x >> 8, self.y >> 8);
        if self.panic > 650 && self.t % 90 == 0 {
            // a rock that isn't there, just ahead
            let k = (self.t / 90) as usize % self.phantoms.len();
            let a = self.heading + self.rng.below(40) - 20;
            self.phantoms[k] = (sx + 50 * sin(a) / 4096, sy - 50 * cos(a) / 4096, 150);
        }
        for p in self.phantoms.iter_mut() {
            p.2 = p.2.saturating_sub(1);
        }
        if self.panic > 600 && self.t >= self.groan_t {
            spu::play(V_HORN, assets::HORN, 0x0280, 0x1800);
            self.groan_t = self.t + 300 + self.rng.below(300) as u32;
        }
        if self.panic >= PANIC_MAX {
            self.panic = 600;
            let a = self.stalker;
            self.hit(sx + 20 * cos(a) / 4096, sy + 20 * sin(a) / 4096);
        }
    }

    /// Bow and stern corners against every rock; push out and bounce.
    fn collide(&mut self) {
        let (s, c) = (sin(self.heading), cos(self.heading));
        for (px, py) in [(0, -12), (-5, 9), (5, 9), (-5, -3), (5, -3)] {
            let wx = (self.x >> 8) + (px * c - py * s) / 4096;
            let wy = (self.y >> 8) + (px * s + py * c) / 4096;
            for i in 0..self.n {
                let r = self.rocks[i];
                let (dx, dy) = (wx - r.x, wy - r.y);
                let d2 = dx * dx + dy * dy;
                if d2 < r.r * r.r {
                    self.hit(r.x, r.y);
                    return;
                }
            }
        }
    }

    fn hit(&mut self, rx: i32, ry: i32) {
        let (dx, dy) = ((self.x >> 8) - rx, (self.y >> 8) - ry);
        let len = (dx.abs() + dy.abs()).max(1);
        self.x += dx * 512 / len;
        self.y += dy * 512 / len;
        self.speed = -self.speed / 3;
        if self.hit_cool == 0 {
            self.hit_cool = 50;
            self.shake = 12;
            self.scrapes += 1;
            spu::play(V_CRUNCH, assets::CRUNCH, 0x0800, 0x3FFF);
            if self.scrapes >= 3 {
                self.go(Phase::Sunk);
            }
        }
    }

    fn weather(&mut self) {
        self.flash = (self.flash - 20).max(0);
        self.next_flash -= 1;
        if self.next_flash <= 0 {
            self.flash = 255;
            self.next_flash = 500 + self.rng.below(700);
        }
    }

    fn sound(&self) {
        let sailing = matches!(self.phase, Phase::Sail | Phase::Home | Phase::Sunk);
        let s = self.speed.unsigned_abs() as u16;
        let engine = if sailing && self.phase != Phase::Sunk { 0x0C00 + s * 12 } else { 0 };
        spu::set(V_ENGINE, 0x0600 + s * 3, engine, engine);
        // the sea pans with the ship's position
        let x = (self.x >> 8).clamp(0, 320) as u16;
        spu::set(V_SEA, 0x0800, 0x1000 + (320 - x) * 16, 0x1000 + x * 16);
    }

    // -------------------------------------------------------------- drawing

    fn draw(&self, buf: u32, water_phase: u32) {
        let cam = self.cam();
        let (ox, oy) = if self.shake > 0 { ((self.rng.0 % 5) as i32 - 2, (self.rng.0 / 7 % 5) as i32 - 2) } else { (0, 0) };
        draw::area(0, buf * 240, 320, 240);
        gp0(0xE500_0000 | (ox as u32 & 0x7FF) | (((buf * 240) as i32 + oy) as u32 & 0x7FF) << 11);

        // water: one 320x240 sprite, the 64x64 texture repeated by the
        // texture window; its colours cycle (see main)
        gp0(0xE100_0000 | 11 | (1 << 9) | (1 << 10));
        gp0(0xE200_0000 | 24 | (24 << 5));
        let u = (water_phase / 3) & 63;
        let v = (cam as u32) & 63;
        gp0_cmd(&[0x6400_0000 | 0x80_8080, xy(-4, -4), (481 << 22) | u | (v << 8), xy(328, 248)]);
        gp0(0xE200_0000);

        self.draw_shore(cam);
        for (k, &(wx, wy)) in self.wake.iter().enumerate() {
            let age = (self.wake_i + self.wake.len() - k) % self.wake.len();
            let a = 60 - age as u32 * 2;
            if wy > -999 {
                draw::glow(wx, wy - cam, 3 + age as i32 / 3, rgb(a / 2, a / 2, a));
            }
        }
        for i in 0..self.n {
            self.draw_rock(&self.rocks[i], cam);
        }
        for &(x, y, t) in &self.phantoms {
            if t > 0 && t % 7 != 0 {
                self.draw_rock(&Rock { x, y, r: 12, shape: [2, -1, 3, 0, -2, 1, 3, -3, 0] }, cam);
            }
        }
        self.draw_light_tower(cam);
        self.draw_buoy(cam);
        if self.phase != Phase::Title && self.phase != Phase::Story {
            self.draw_ship(cam);
        }

        // darkness: mark the lit shapes, then dim everything unmarked
        if self.flash < 120 {
            draw::mask(true, false);
            self.light_shapes(cam);
            draw::mask(false, true);
            draw::rect_st(-8, -8, 336, 256, rgb(60, 56, 50), ST_SUB);
            draw::rect_st(-8, -8, 336, 256, 0, ST_HALF);
            draw::mask(false, false);
        }
        self.light_glows(cam);
        self.uncanny(cam);
        if self.panic > 650 && self.phase == Phase::Sail {
            // the edges close in, with your heartbeat
            let beat = if self.t % 50 < 8 { 40 } else { 0 };
            let k = ((self.panic - 650) / 4) as u32 + beat;
            let c = rgb(k, k, k);
            draw::quad_st([(-8, -8), (328, -8), (-8, 40), (328, 40)], [c, c, 0, 0], ST_SUB);
            draw::quad_st([(-8, 200), (328, 200), (-8, 248), (328, 248)], [0, 0, c, c], ST_SUB);
        }
        if self.flash > 0 {
            let f = self.flash as u32 / 3;
            draw::rect_st(-8, -8, 336, 256, rgb(f, f, f + 10), ST_ADD);
        }
        gp0(0xE500_0000 | ((buf * 240) << 11));
        self.draw_text();
    }

    /// Shapes that are lit: drawn additively in black with the mask bit
    /// set, so the colour stays and the pixel is marked.
    fn light_shapes(&self, cam: i32) {
        let k = [0u32; 4];
        if let Some(cone) = self.beam_cone(cam) {
            for q in cone {
                draw::quad_st(q, k, ST_ADD);
            }
        }
        if matches!(self.phase, Phase::Sail | Phase::Home | Phase::Sunk) {
            let (sx, sy) = (self.x >> 8, (self.y >> 8) - cam);
            disc(sx, sy, 34);
        }
        disc(LIGHT.0, LIGHT.1 - cam, 30);
        for gx in [GAP.0, GAP.1] {
            disc(gx, SHORE - cam, 16);
        }
    }

    /// Drawn over the darkness: fishing spots, and what panic shows you.
    fn uncanny(&self, cam: i32) {
        for (i, &(x, y)) in SPOTS.iter().enumerate() {
            let y = y - cam;
            if self.spot_used[i] || !(-30..270).contains(&y) {
                continue;
            }
            for k in 0..3 {
                let r = ((self.t as i32 / 2 + k * 8) % 24) + 2;
                let a = (24 - r) as u32 * 3;
                for j in 0..8 {
                    let (p, q) = (j * 32, j * 32 + 20);
                    draw::line_st((x + r * cos(p) / 4096, y + r * sin(p) / 4096), (x + r * cos(q) / 4096, y + r * sin(q) / 4096), rgb(a, a + 10, a + 20), rgb(a, a + 10, a + 20), ST_ADD);
                }
            }
        }
        if !matches!(self.phase, Phase::Sail) {
            return;
        }
        let (sx, sy) = (self.x >> 8, (self.y >> 8) - cam);
        if self.panic > 400 {
            // eyes in the dark, blinking
            let n = ((self.panic - 400) / 120 + 1) as i32;
            for k in 0..n {
                let a = k * 71 + (self.t as i32 / 200) * 37;
                let d = 64 + (k * 23) % 40;
                let (ex, ey) = (sx + d * cos(a) / 4096, sy + d * sin(a) / 4096);
                if (self.t as i32 + k * 40) % 160 > 12 {
                    let c = rgb(200, 30 + (k as u32 * 20) % 60, 10);
                    draw::rect(ex - 3, ey, 2, 1, c);
                    draw::rect(ex + 2, ey, 2, 1, c);
                }
            }
        }
        if self.panic > 850 {
            // something big, circling under the boat
            let a = self.stalker;
            let (cx, cy) = (sx + 40 * cos(a) / 4096, sy + 40 * sin(a) / 4096);
            let (tx, ty) = (sx + 40 * cos(a - 20) / 4096, sy + 40 * sin(a - 20) / 4096);
            draw::quad_st([(cx - 6, cy - 6), (cx + 6, cy - 6), (tx - 2, ty), (tx + 2, ty)], [rgb(30, 30, 30); 4], ST_SUB);
        }
    }

    fn light_glows(&self, cam: i32) {
        if let Some(cone) = self.beam_cone(cam) {
            let warm = rgb(70, 62, 40);
            let dim = rgb(24, 20, 12);
            draw::quad_st(cone[0], [warm, dim, warm, dim], ST_ADD);
            draw::quad_st(cone[1], [dim, 0, dim, 0], ST_ADD);
        }
        draw::glow(LIGHT.0, LIGHT.1 - cam - 22, 22, rgb(180, 170, 120));
        let blink = self.t / 30 % 2 == 0;
        draw::glow(GAP.0, SHORE - cam - 6, 10, if blink { rgb(220, 30, 20) } else { rgb(80, 10, 8) });
        draw::glow(GAP.1, SHORE - cam - 6, 10, if blink { rgb(20, 200, 40) } else { rgb(8, 70, 14) });
        if matches!(self.phase, Phase::Sail | Phase::Home | Phase::Sunk) {
            let (sx, sy) = (self.x >> 8, (self.y >> 8) - cam);
            draw::glow(sx, sy, 22, rgb(60, 50, 26));
        }
    }

    /// The beam as two quads (near and far half, to stay inside the GPU's
    /// polygon size limits), or None when it's off screen.
    fn beam_cone(&self, cam: i32) -> Option<[[(i32, i32); 4]; 2]> {
        let (lx, ly) = (LIGHT.0, LIGHT.1 - 22 - cam);
        if !(-500..740).contains(&ly) {
            return None;
        }
        let a = self.beam;
        let pt = |ang: i32, len: i32| (lx + len * cos(ang) / 4096, ly + len * sin(ang) / 4096);
        let (a0, a1) = (a - 6, a + 6);
        let (n0, n1) = (pt(a0, 180), pt(a1, 180));
        let (f0, f1) = (pt(a0, 360), pt(a1, 360));
        Some([[(lx, ly - 2), n0, (lx, ly + 2), n1], [n0, f0, n1, f1]])
    }

    fn draw_rock(&self, r: &Rock, cam: i32) {
        let sy = r.y - cam;
        if sy < -40 || sy > 280 {
            return;
        }
        let pt = |k: usize| {
            let a = k as i32 * 256 / 9;
            let rr = r.r + r.shape[k] as i32;
            (r.x + rr * cos(a) / 4096, sy + rr * sin(a) / 4096)
        };
        let (centre, edge) = (rgb(92, 88, 80), rgb(34, 32, 30));
        for k in 0..9 {
            draw::tri([(r.x - r.r / 4, sy - r.r / 4), pt(k), pt((k + 1) % 9)], [centre, edge, edge]);
        }
        // breakers: foam that comes and goes round the rock
        for k in 0..6 {
            let a = (k * 43 + (self.t as i32) / 2 + r.x) & 255;
            let fr = r.r + 3 + ((self.t as i32 / 4 + k * 5 + r.y) % 4);
            let (fx, fy) = (r.x + fr * cos(a) / 4096, sy + fr * sin(a) / 4096);
            let (gx, gy) = (r.x + fr * cos(a + 14) / 4096, sy + fr * sin(a + 14) / 4096);
            draw::line_st((fx, fy), (gx, gy), rgb(150, 160, 170), rgb(40, 44, 50), ST_ADD);
        }
    }

    fn draw_light_tower(&self, cam: i32) {
        let (x, y) = (LIGHT.0, LIGHT.1 - cam);
        if !(-60..300).contains(&y) {
            return;
        }
        // seen from above: the round tower, its gallery and the lamp room
        disc_fill(x, y - 10, 11, rgb(200, 196, 186), rgb(120, 116, 110));
        disc_fill(x, y - 16, 8, rgb(150, 40, 36), rgb(90, 20, 18));
        disc_fill(x, y - 22, 5, rgb(255, 250, 210), rgb(200, 180, 120));
    }

    fn draw_buoy(&self, cam: i32) {
        let (x, y) = (BUOY.0, BUOY.1 - cam);
        if !(-20..260).contains(&y) {
            return;
        }
        let bob = sin(self.t as i32 * 3) / 1600;
        disc_fill(x, y + bob, 4, rgb(220, 60, 40), rgb(120, 20, 10));
        if self.t % 120 < 10 {
            draw::glow(x, y + bob - 3, 8, rgb(200, 180, 120));
        }
    }

    fn draw_shore(&self, cam: i32) {
        let y = SHORE - cam;
        if y < -10 {
            return;
        }
        let (land, edge) = (rgb(30, 40, 26), rgb(60, 70, 48));
        draw::quad_st([(-8, -8), (GAP.0, -8), (-8, y), (GAP.0, y)], [land, land, edge, edge], 0);
        draw::quad_st([(GAP.1, -8), (328, -8), (GAP.1, y), (328, y)], [land, land, edge, edge], 0);
        // breakwater arms and the quay beyond
        draw::rect(GAP.0 - 6, y - 40, 6, 46, rgb(110, 106, 96));
        draw::rect(GAP.1, y - 40, 6, 46, rgb(110, 106, 96));
        draw::rect(GAP.0, y - 72, GAP.1 - GAP.0, 8, rgb(90, 80, 64));
        // houses with lit windows
        for k in 0..6 {
            let hx = [12, 40, 70, 212, 246, 280][k];
            let hy = y - 54 + (k as i32 % 3) * 10;
            draw::rect(hx, hy, 22, 16, rgb(56, 48, 44));
            draw::rect(hx + 4, hy + 5, 4, 4, rgb(255, 210, 120));
            draw::rect(hx + 13, hy + 5, 4, 4, if k % 2 == 0 { rgb(255, 200, 110) } else { rgb(30, 26, 24) });
        }
    }

    fn draw_ship(&self, cam: i32) {
        let (s, c) = (sin(self.heading), cos(self.heading));
        let (x0, y0) = (self.x >> 8, (self.y >> 8) - cam);
        let p = |px: i32, py: i32| (x0 + (px * c - py * s) / 4096, y0 + (px * s + py * c) / 4096);
        let sink = if self.phase == Phase::Sunk { self.t.min(120) } else { 0 };
        let k = |col: u32| draw::scale(col, 256 - sink * 2);
        let (hull, deck) = (k(rgb(150, 36, 28)), k(rgb(170, 160, 136)));
        draw::tri([p(0, -13), p(-6, -4), p(6, -4)], [hull, hull, hull]);
        draw::quad_st([p(-6, -4), p(6, -4), p(-6, 10), p(6, 10)], [hull, hull, k(rgb(90, 20, 16)), k(rgb(90, 20, 16))], 0);
        draw::tri([p(0, -10), p(-4, -3), p(4, -3)], [deck, deck, deck]);
        draw::quad_st([p(-4, -3), p(4, -3), p(-4, 8), p(4, 8)], [deck, deck, deck, deck], 0);
        draw::quad_st([p(-3, 1), p(3, 1), p(-3, 6), p(3, 6)], [k(rgb(230, 230, 220)); 4], 0);
        if self.phase != Phase::Sunk || self.t / 8 % 2 == 0 {
            let (lx, ly) = p(-6, 0);
            let (rx, ry) = p(6, 0);
            draw::rect(lx, ly, 2, 2, rgb(255, 40, 30));
            draw::rect(rx - 1, ry, 2, 2, rgb(40, 255, 70));
        }
    }

    fn draw_text(&self) {
        let ink = rgb(240, 225, 190);
        match self.phase {
            Phase::Title => {
                panel(60, 30, 200, 128);
                text_c(46, b"ALBATROSS", rgb(255, 200, 120));
                text_c(60, b"THE LAST MILE", ink);
                match &self.card {
                    Some(log) if log.crossings > 0 => {
                        text_c(80, b"MEMORY CARD 1 LOG", rgb(150, 190, 255));
                        let mut line = [b' '; 24];
                        put(&mut line, 0, b"FISH ");
                        num(&mut line, 5, log.fish, 1);
                        put(&mut line, 11, b"STRANGE ");
                        num(&mut line, 19, log.wrong, 1);
                        text_c(122, trim(&line), ink);
                        let mut line = [b' '; 24];
                        put(&mut line, 0, b"CROSSINGS ");
                        num(&mut line, 10, log.crossings, 3);
                        text_c(98, trim(&line), ink);
                        let mut line = [b' '; 24];
                        put(&mut line, 0, b"BEST ");
                        clock(&mut line, 5, log.best_frames);
                        put(&mut line, 11, b"SCRAPES ");
                        num(&mut line, 19, log.best_scrapes, 1);
                        text_c(110, trim(&line), ink);
                    }
                    Some(_) => text_c(98, b"NO CROSSINGS LOGGED YET.", ink),
                    None => {
                        text_c(92, b"NO MEMORY CARD IN SLOT 1:", rgb(255, 150, 120));
                        text_c(104, b"YOUR LOG WON'T BE SAVED.", rgb(255, 150, 120));
                    }
                }
                if self.t / 30 % 2 == 0 {
                    text_c(138, b"PRESS START", rgb(255, 255, 255));
                }
            }
            Phase::Story => {
                let page = if self.t < 240 { 0 } else { 1 };
                panel(20, 70, 280, 64);
                for (i, l) in STORY[page].iter().enumerate() {
                    text_c(82 + 14 * i as i32, l, ink);
                }
            }
            Phase::Sail => {
                draw::text(8, 8, b"HULL", ink);
                for i in 0..3 {
                    let c = if i < 3 - self.scrapes { rgb(90, 220, 110) } else { rgb(90, 30, 24) };
                    draw::rect(44 + i as i32 * 10, 9, 8, 6, c);
                }
                // panic: an eye that reddens and widens
                let p = self.panic as u32 * 255 / PANIC_MAX as u32;
                let (ex, ey) = (90, 11);
                let w = 3 + (p / 64) as i32;
                let eye = rgb(220, 220 - p * 3 / 4, 200 - p * 3 / 4);
                draw::tri([(ex - 9, ey), (ex, ey - w), (ex + 9, ey)], [eye; 3]);
                draw::tri([(ex - 9, ey), (ex, ey + w), (ex + 9, ey)], [eye; 3]);
                draw::rect(ex - 1, ey - 1, 3, 3, rgb(20, 10, 10));
                if self.lit {
                    draw::text(104, 8, b"LIGHT", rgb(255, 220, 140));
                }
                // the hold
                for i in 0..HOLD {
                    let c = if i >= self.n_hold { rgb(30, 34, 44) } else if FISH[self.hold[i] as usize].1 { rgb(120, 200, 90) } else { rgb(170, 180, 190) };
                    draw::rect(8 + i as i32 * 12, 224, 10, 8, c);
                }
                if let Some(r) = self.reel {
                    self.draw_reel(&r);
                } else if self.caught.1 > 0 {
                    let (f, _) = self.caught;
                    if f == 255 {
                        text_c(196, b"IT GOT AWAY.", rgb(200, 200, 200));
                    } else {
                        let (name, wrong) = FISH[f as usize];
                        let mut line = [b' '; 26];
                        put(&mut line, 0, b"CAUGHT: ");
                        put(&mut line, 8, name);
                        text_c(188, trim(&line), if wrong { rgb(150, 230, 110) } else { ink });
                        if wrong {
                            text_c(200, WRONG[f as usize - 4], rgb(150, 230, 110));
                        }
                    }
                } else if self.spot_near().is_some() {
                    text_c(196, if self.n_hold < HOLD { b"TRIANGLE: FISH" } else { b"THE HOLD IS FULL" }, rgb(200, 220, 255));
                }
                let mut line = [b' '; 5];
                clock(&mut line, 0, self.t);
                draw::text(312 - 40, 8, &line, ink);
                // progress up the right edge
                let p = ((WORLD_H - (self.y >> 8)) * 180 / (WORLD_H - SHORE)).clamp(0, 180);
                draw::rect(314, 30, 2, 180, rgb(40, 50, 70));
                draw::rect(312, 210 - p, 6, 3, rgb(240, 120, 80));
                if self.t < 240 && self.reel.is_none() {
                    text_c(212, b"X/UP: AHEAD  SQUARE: ASTERN  O: HORN", rgb(200, 200, 200));
                }
            }
            Phase::Sunk => {
                panel(40, 86, 240, 56);
                text_c(98, b"THE ALBATROSS IS HOLED.", rgb(255, 150, 120));
                text_c(112, b"TAKING ON WATER - TRY AGAIN.", ink);
                text_c(126, b"PRESS X", rgb(200, 200, 200));
            }
            Phase::Home => {
                panel(30, 60, 260, 108);
                text_c(66, b"KETTLE HARBOUR, 2:31 A.M.", rgb(255, 200, 120));
                let wrong = self.hold[..self.n_hold].iter().filter(|&&f| FISH[f as usize].1).count();
                let mut line = [b' '; 24];
                put(&mut line, 0, b"FISH LANDED ");
                num(&mut line, 12, self.n_hold as u32, 1);
                text_c(82, trim(&line), ink);
                let verdict: &[u8] = if wrong > 0 { b"NOBODY WILL BUY THE PALE ONES." } else if self.n_hold > 0 { b"ENOUGH TO PAY THE HARBOURMASTER." } else { b"HOME SAFE, AND EMPTY-HANDED." };
                text_c(94, verdict, if wrong > 0 { rgb(150, 230, 110) } else { ink });
                let mut line = [b' '; 24];
                put(&mut line, 0, b"TIME ");
                clock(&mut line, 5, self.t_sail);
                put(&mut line, 11, b"SCRAPES ");
                num(&mut line, 19, self.scrapes, 1);
                text_c(110, trim(&line), ink);
                let saved: &[u8] = match self.saved {
                    Some(true) => b"LOGGED ON MEMORY CARD 1.",
                    Some(false) => b"NOT SAVED: NO CARD / CARD FULL.",
                    None => b"",
                };
                text_c(128, saved, rgb(150, 190, 255));
                text_c(150, b"PRESS X", rgb(200, 200, 200));
            }
        }
    }
}

impl Game {
    fn draw_reel(&self, r: &Reel) {
        let (cx, cy, rad) = (160, 176, 22);
        panel(cx - 34, cy - 30, 68, 60);
        for k in 0..32 {
            let a = k * 8;
            let d = ((a - r.arc + 128) & 255) - 128;
            let c = if d.abs() <= REEL_ARC { rgb(90, 230, 110) } else { rgb(70, 70, 80) };
            let w = if d.abs() <= REEL_ARC { 3 } else { 1 };
            for k in 0..w {
                let rr = rad + 1 - k;
                let (p, q) = ((cx + rr * cos(a) / 4096, cy + rr * sin(a) / 4096), (cx + rr * cos(a + 8) / 4096, cy + rr * sin(a + 8) / 4096));
                draw::line_st(p, q, c, c, 0);
            }
        }
        let n = (cx + (rad - 2) * cos(r.needle) / 4096, cy + (rad - 2) * sin(r.needle) / 4096);
        draw::line_st((cx, cy), n, rgb(255, 230, 160), rgb(255, 230, 160), 0);
        for i in 0..3 {
            let c = if i < r.hits { rgb(90, 230, 110) } else if i < r.hits + r.misses.min(3 - r.hits) { rgb(200, 60, 40) } else { rgb(50, 50, 60) };
            draw::rect(cx - 13 + i as i32 * 10, cy + 24, 6, 3, c);
        }
        text_c(cy - 44, b"TRIANGLE IN THE GREEN", rgb(200, 220, 255));
    }
}

/// A filled disc as a gouraud fan (centre colour to edge colour).
fn disc_fill(x: i32, y: i32, r: i32, centre: u32, edge: u32) {
    for k in 0..12 {
        let (a, b) = (k * 256 / 12, (k + 1) * 256 / 12);
        draw::tri([(x, y), (x + r * cos(a) / 4096, y + r * sin(a) / 4096), (x + r * cos(b) / 4096, y + r * sin(b) / 4096)], [centre, edge, edge]);
    }
}

/// A lit disc for the mask pass (additive black: colour unchanged).
fn disc(x: i32, y: i32, r: i32) {
    if !(-r..240 + r).contains(&y) {
        return;
    }
    for k in 0..12 {
        let (a, b) = (k * 256 / 12, (k + 1) * 256 / 12);
        draw::tri_st([(x, y), (x + r * cos(a) / 4096, y + r * sin(a) / 4096), (x + r * cos(b) / 4096, y + r * sin(b) / 4096)], [0; 3], ST_ADD);
    }
}

fn panel(x: i32, y: i32, w: i32, h: i32) {
    draw::rect_st(x, y, w, h, rgb(140, 140, 130), ST_SUB);
    draw::rect(x, y, w, 1, rgb(160, 120, 70));
    draw::rect(x, y + h - 1, w, 1, rgb(160, 120, 70));
}

fn text_c(y: i32, s: &[u8], c: u32) {
    draw::text(160 - 4 * s.len() as i32, y, s, c);
}

fn put(line: &mut [u8], at: usize, s: &[u8]) {
    line[at..at + s.len()].copy_from_slice(s);
}

fn num(line: &mut [u8], at: usize, mut v: u32, width: usize) {
    let mut digits = [b'0'; 10];
    let mut n = 0;
    loop {
        digits[n] = b'0' + (v % 10) as u8;
        n += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    let n = n.max(width).min(line.len() - at);
    for i in 0..n {
        line[at + i] = digits[n - 1 - i];
    }
}

/// m:ss from frames (60 per second).
fn clock(line: &mut [u8], at: usize, frames: u32) {
    let s = frames / 60;
    num(line, at, (s / 60).min(9), 1);
    line[at + 1] = b':';
    num(line, at + 2, s % 60, 2);
}

fn trim(line: &[u8]) -> &[u8] {
    &line[..line.iter().rposition(|&b| b != b' ').map_or(0, |p| p + 1)]
}

/// The water's 15 colours, rotated by `phase`: bands of moonlit swell.
fn water_clut(phase: u32) -> [u32; 8] {
    const C: [(u32, u32, u32); 15] = [
        (4, 8, 16), (5, 9, 18), (6, 11, 21), (7, 13, 24), (8, 15, 27), (10, 18, 31), (12, 21, 35), (16, 26, 41),
        (22, 32, 48), (16, 26, 41), (12, 21, 35), (9, 16, 28), (7, 13, 24), (6, 11, 21), (5, 9, 18),
    ];
    let px = |i: usize| -> u32 {
        if i == 0 {
            return 0x0421; // never transparent
        }
        let (r, g, b) = C[(i - 1 + phase as usize) % 15];
        (r >> 2) | ((g >> 2) << 5) | ((b >> 2) << 10)
    };
    core::array::from_fn(|k| px(2 * k) | px(2 * k + 1) << 16)
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_main() -> ! {
    hw::init();
    draw::init(640, 480);
    hw::upload(704, 0, 16, 64, &assets::WATER);
    spu::init(&SOUNDS.0);
    spu::play(V_ENGINE, assets::ENGINE, 0x0600, 0);
    spu::play(V_SEA, assets::SEA, 0x0800, 0x1000);

    let mut game = Game::new();
    let mut buf = 0;
    let mut first = true;
    let mut phase = 0u32;
    loop {
        let pad = hw::read_pad();
        game.update(&pad);
        phase = phase.wrapping_add(1);
        hw::draw_sync();
        hw::upload(0, 481, 16, 1, &water_clut(phase / 6 % 15));
        game.draw(buf, phase);
        game.rng.next();
        hw::draw_sync();
        hw::vsync();
        hw::display_at(buf * 240);
        if first {
            hw::display_on(true);
            first = false;
        }
        buf ^= 1;
    }
}
