//! Chapter IV, Last Post — a short 3D flying story, made for
//! ps1wasm. The morning after the storm, Teo flies the island mail in the
//! seaplane Kittiwake: Gull Rock light, Farrow Bank, Kettle Harbour (with
//! the Albatross crew's letters home) and the city across the bay, while
//! the dawn turns to day.
//!
//! Shows off a sun-lit heightmap terrain (one grid for sea, sand, grass and
//! rock), the GTE's lighting and depth cueing animated through the sunrise
//! (light colour, ambient and far colour change as the sun climbs; the
//! morning mist is the depth cueing), a sky gradient that banks with the
//! plane, RTPT/NCLIP/AVSZ4 and ordering tables. Bare metal, no BIOS calls.


use psx_rt::draw::{self, rgb, xy};
use psx_rt::gte::{self, cos, sin, Mat, SV, V3};
use psx_rt::hw::{self, btn};
use psx_rt::ot::{self, Frame, ST_ADD, ST_SUB};
use psx_rt::spu;

mod assets {
    include!(concat!(env!("OUT_DIR"), "/post_assets.rs"));
}

#[repr(C, align(4))]
struct Aligned<T: ?Sized>(T);
static SOUNDS: &Aligned<[u8; assets::SOUNDS_LEN]> = &Aligned(*include_bytes!(concat!(env!("OUT_DIR"), "/post_sounds.bin")));

// ------------------------------------------------------------------ world
// x east, z north, y down (heights are negative y); sea level y = 0.

const N: usize = 64;
const CELL: i32 = 320;
const ORIGIN: i32 = -(N as i32) * CELL / 2;
const VIEW: i32 = 11; // cells drawn each way
const FOG_NEAR: i32 = 1400;
const FOG_FAR: i32 = 3500;

static mut HEIGHT: [i16; (N + 1) * (N + 1)] = [0; (N + 1) * (N + 1)];
static mut NORMAL: [V3; (N + 1) * (N + 1)] = [V3::new(0, 0, 0); (N + 1) * (N + 1)];
static mut COLOR: [u32; (N + 1) * (N + 1)] = [0; (N + 1) * (N + 1)];

fn hash(a: i32, b: i32) -> i32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as i32
}

/// Smooth value noise 0..4096 on a lattice of `cell` units.
fn noise(x: i32, y: i32, cell: i32) -> i32 {
    let (xi, yi) = (x.div_euclid(cell), y.div_euclid(cell));
    let (fx, fy) = (x.rem_euclid(cell) * 4096 / cell, y.rem_euclid(cell) * 4096 / cell);
    let s = |t: i32| t * t / 4096 * (3 * 4096 - 2 * t) / 4096;
    let (sx, sy) = (s(fx), s(fy));
    let h = |a: i32, b: i32| hash(a, b) / 16;
    let top = h(xi, yi) + (h(xi + 1, yi) - h(xi, yi)) * sx / 4096;
    let bot = h(xi, yi + 1) + (h(xi + 1, yi + 1) - h(xi, yi + 1)) * sx / 4096;
    top + (bot - top) * sy / 4096
}

/// A smooth hill: `peak` at the centre, nothing beyond radius `r`
/// (`sx`, `sz` stretch it).
fn bump(x: i32, z: i32, cx: i32, cz: i32, r: i32, peak: i32, sx: i32, sz: i32) -> i32 {
    let (dx, dz) = ((x - cx) as i64 * sx as i64 / 4096, (z - cz) as i64 * sz as i64 / 4096);
    let d2 = (dx * dx + dz * dz) * 4096 / (r as i64 * r as i64);
    if d2 >= 4096 {
        return 0;
    }
    let k = 4096 - d2;
    (peak as i64 * k * k / 4096 / 4096) as i32
}

const GULL: (i32, i32) = (2600, 2900);
const FARROW: (i32, i32) = (-4300, 1500);
const KETTLE: (i32, i32) = (0, -3600);
const CITY: (i32, i32) = (6400, -4300);

/// Height above the sea (negative: under water) at a world point.
fn height(x: i32, z: i32) -> i32 {
    let mut h = -140 + noise(x, z, 2400) / 30;
    h += bump(x, z, GULL.0, GULL.1, 420, 300, 4096, 4096);
    h += bump(x, z, FARROW.0, FARROW.1, 1700, 380, 2600, 4096);
    h += bump(x, z, -7200, 4800, 1500, 520, 4096, 4096);
    h += bump(x, z, 5200, 3600, 1100, 260, 4096, 3000);
    // the mainland along the south, with the harbour's cove cut into it
    if z < -2600 {
        h += ((-2600 - z) / 2).min(560) + noise(x, z, 900) / 18;
    }
    h -= bump(x, z, KETTLE.0, KETTLE.1 + 300, 1100, 520, 4096, 4096);
    // the city stands on a flattened shore
    let flat = bump(x, z, CITY.0, CITY.1, 1500, 4096, 4096, 4096);
    h = h + (110 - h) * flat / 4096;
    if h > 40 {
        h += (noise(x + 999, z, 500) - 2048) * (h - 40).min(300) / 300 / 16;
    }
    h
}

fn build_world() {
    let hm = unsafe { &mut *core::ptr::addr_of_mut!(HEIGHT) };
    let nm = unsafe { &mut *core::ptr::addr_of_mut!(NORMAL) };
    let cm = unsafe { &mut *core::ptr::addr_of_mut!(COLOR) };
    for i in 0..=N {
        for j in 0..=N {
            let (x, z) = (ORIGIN + j as i32 * CELL, ORIGIN + i as i32 * CELL);
            hm[i * (N + 1) + j] = height(x, z) as i16;
        }
    }
    let at = |i: isize, j: isize| -> i32 {
        let (i, j) = (i.clamp(0, N as isize) as usize, j.clamp(0, N as isize) as usize);
        (hm[i * (N + 1) + j] as i32).max(0)
    };
    for i in 0..=N {
        for j in 0..=N {
            let (ii, jj) = (i as isize, j as isize);
            let h = hm[i * (N + 1) + j] as i32;
            let (dx, dz) = (at(ii, jj + 1) - at(ii, jj - 1), at(ii + 1, jj) - at(ii - 1, jj));
            nm[i * (N + 1) + j] = gte::normalize([-dx, -2 * CELL, -dz]);
            let v = (hash(i as i32, j as i32) & 15) as u32;
            cm[i * (N + 1) + j] = if h <= 0 {
                let deep = (-h).min(140) as u32;
                rgb(40 - deep / 6, 92 - deep / 3, 120 - deep / 4)
            } else if h < 30 {
                rgb(196 + v, 178 + v, 128 + v)
            } else if h < 330 {
                let n = (noise(i as i32 * 97, j as i32 * 97, 300) / 256) as u32;
                rgb(70 + n + v, 116 + n + v, 52 + v)
            } else {
                rgb(128 + v, 122 + v, 112 + v)
            };
        }
    }
}

/// Ground (or sea) level under a point, as a y coordinate.
fn ground_y(x: i32, z: i32) -> i32 {
    let hm = unsafe { &*core::ptr::addr_of!(HEIGHT) };
    let (fx, fz) = ((x - ORIGIN).clamp(0, N as i32 * CELL - 1), (z - ORIGIN).clamp(0, N as i32 * CELL - 1));
    let (j, i) = ((fx / CELL) as usize, (fz / CELL) as usize);
    let (tx, tz) = (fx % CELL, fz % CELL);
    let h = |i: usize, j: usize| hm[i * (N + 1) + j] as i32;
    let top = h(i, j) + (h(i, j + 1) - h(i, j)) * tx / CELL;
    let bot = h(i + 1, j) + (h(i + 1, j + 1) - h(i + 1, j)) * tx / CELL;
    -(top + (bot - top) * tz / CELL).max(0)
}

// ------------------------------------------------------------------ view

struct View {
    rot: Mat,
    pos: [i32; 3],
}

impl View {
    fn model(&self, m: &Mat, at: [i32; 3], sun: [i32; 3]) {
        gte::set_rot(&self.rot.mul(m));
        gte::set_trans(self.rot.apply([at[0] - self.pos[0], at[1] - self.pos[1], at[2] - self.pos[2]]));
        let mt = m.transpose();
        gte::set_light_dirs(&Mat([mt.apply(sun), mt.apply([0, -4096, 0]), [0, 0, 0]]));
    }
}

fn shade(v: &SV, n: V3, base: u32) -> u32 {
    gte::light(n, base, gte::fog(v.z, FOG_NEAR, FOG_FAR))
}

fn zslot(z: i32) -> usize {
    ((z >> 3).max(0) as usize + 2).min(ot::OT_DEPTH)
}

fn fits(v: &[&SV]) -> bool {
    let (mut x0, mut x1, mut y0, mut y1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for s in v {
        if !s.ok() {
            return false;
        }
        x0 = x0.min(s.x());
        x1 = x1.max(s.x());
        y0 = y0.min(s.y());
        y1 = y1.max(s.y());
    }
    x1 - x0 < 1000 && y1 - y0 < 500 && x1 >= 0 && x0 < 320 && y1 >= 0 && y0 < 240
}

/// A box (x/y/z half-sizes, y up from the base) with flat-lit faces, in
/// the current model space; top colour separate.
fn draw_box(f: &mut Frame, hx: i32, hz: i32, top_y: i32, side: u32, top: u32) {
    let p = [
        V3::new(-hx, 0, -hz), V3::new(hx, 0, -hz), V3::new(hx, 0, hz), V3::new(-hx, 0, hz),
        V3::new(-hx, top_y, -hz), V3::new(hx, top_y, -hz), V3::new(hx, top_y, hz), V3::new(-hx, top_y, hz),
    ];
    let a = gte::rtpt(p[0], p[1], p[2]);
    let b = gte::rtpt(p[3], p[4], p[5]);
    let c = gte::rtpt(p[6], p[7], p[7]);
    let s = [a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1]];
    // faces as GPU quads (0 1 / 2 3), outward (b-a)x(c-a): NCLIP < 0 faces us
    let faces: [([usize; 4], [i32; 3], u32); 5] = [
        ([4, 5, 0, 1], [0, 0, -4096], side),
        ([5, 6, 1, 2], [4096, 0, 0], side),
        ([6, 7, 2, 3], [0, 0, 4096], side),
        ([7, 4, 3, 0], [-4096, 0, 0], side),
        ([7, 6, 4, 5], [0, -4096, 0], top),
    ];
    for (q, n, col) in faces {
        let (v0, v1, v2, v3) = (&s[q[0]], &s[q[1]], &s[q[2]], &s[q[3]]);
        if !fits(&[v0, v1, v2, v3]) || gte::nclip(v0, v1, v2) >= 0 {
            continue;
        }
        let n = V3::new(n[0], n[1], n[2]);
        let z = gte::avsz4(v0, v1, v2, v3);
        f.quad(zslot(z), [v0.xy, v1.xy, v2.xy, v3.xy], [shade(v0, n, col), shade(v1, n, col), shade(v2, n, col), shade(v3, n, col)], None);
    }
}

// ------------------------------------------------------------------ story

struct Stop {
    name: &'static [u8],
    ring: [i32; 3],
    lines: [&'static [u8]; 2],
}

const STOPS: [Stop; 4] = [
    Stop { name: b"GULL ROCK LIGHT", ring: [2250, -420, 2700], lines: [b"GULL ROCK: LAMP WICKS AND OIL FOR ADA,", b"WITH THANKS FROM THE ALBATROSS."] },
    Stop { name: b"FARROW BANK", ring: [-3900, -560, 1300], lines: [b"FARROW BANK: SEED POTATOES, AND THE", b"NEWS THAT EVERYONE CAME HOME."] },
    Stop { name: b"KETTLE HARBOUR", ring: [0, -420, -3150], lines: [b"KETTLE HARBOUR: FIVE LETTERS FROM", b"THE CREW, WRITTEN BY LAMPLIGHT."] },
    Stop { name: b"NEON COAST", ring: [5900, -700, -3700], lines: [b"NEON COAST: A PARCEL FOR ROSA, AND A", b"PHOTOGRAPH NOBODY BELIEVES."] },
];

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Title,
    Fly,
    End,
}

const INTRO: [[&[u8]; 2]; 3] = [
    [b"KETTLE HARBOUR, DAWN.", b"THE STORM HAS BLOWN ITSELF OUT."],
    [b"TEO TAKES THE KITTIWAKE UP WITH", b"THE MORNING MAIL. FOUR STOPS."],
    [b"D-PAD/STICK: BANK AND CLIMB", b"X: THROTTLE   FLY THROUGH THE RINGS"],
];

struct Game {
    /// The end card was read: the chapter is over.
    done: bool,
    phase: Phase,
    t: u32,
    pos: [i32; 3], // 1/16 units
    yaw: i32,
    pitch: i32,
    roll: i32,
    speed: i32,
    next: usize,
    sun: i32, // 0 = dawn .. 4096 = day
    msg: ([&'static [u8]; 2], u32),
    warn: u32,
    prev: u16,
    flight_t: u32,
}

impl Game {
    fn new() -> Game {
        Game {
            done: false,
            phase: Phase::Title,
            t: 0,
            pos: [-300 * 16, -260 * 16, -2700 * 16],
            yaw: 300,
            pitch: 40,
            roll: 0,
            speed: 0,
            next: 0,
            sun: 0,
            msg: ([&[], &[]], 0),
            warn: 0,
            prev: 0,
            flight_t: 0,
        }
    }

    fn p(&self) -> [i32; 3] {
        [self.pos[0] >> 4, self.pos[1] >> 4, self.pos[2] >> 4]
    }

    fn fwd(&self) -> [i32; 3] {
        [sin(self.yaw) * cos(self.pitch) / 4096, -sin(self.pitch), cos(self.yaw) * cos(self.pitch) / 4096]
    }

    fn update(&mut self, pad: &hw::Pad) {
        let press = pad.buttons & !self.prev;
        self.prev = pad.buttons;
        self.t += 1;
        self.msg.1 = self.msg.1.saturating_sub(1);
        self.warn = self.warn.saturating_sub(1);
        match self.phase {
            Phase::Title => {
                let step = (self.t / 170) as usize;
                if step < INTRO.len() {
                    self.msg = (INTRO[step], 2);
                }
                if step >= INTRO.len() || press & (btn::CROSS | btn::START) != 0 && self.t > 20 {
                    self.phase = Phase::Fly;
                    self.t = 0;
                    self.say([b"FIRST STOP: GULL ROCK LIGHT.", b"FOLLOW THE ARROW."], 240);
                }
                // circling gently while the titles run
                self.fly(&hw::Pad { lx: 30, ..hw::Pad::default() });
            }
            Phase::Fly => {
                self.flight_t += 1;
                self.fly(pad);
                self.deliver();
            }
            Phase::End => {
                self.fly(&hw::Pad { lx: 30, ..hw::Pad::default() });
                if press & (btn::CROSS | btn::START) != 0 && self.t > 180 {
                    self.done = true;
                }
            }
        }
        // the sun climbs with every delivery
        let target = (self.next as i32 * 4096 / 4).min(4096);
        self.sun += (target - self.sun).signum() * 6.min((target - self.sun).abs());
        self.sound(pad);
    }

    fn say(&mut self, l: [&'static [u8]; 2], frames: u32) {
        self.msg = (l, frames);
    }

    fn fly(&mut self, pad: &hw::Pad) {
        let steer = (pad.buttons & btn::RIGHT != 0) as i32 - (pad.buttons & btn::LEFT != 0) as i32 + pad.lx / 48;
        let climb = (pad.buttons & btn::UP != 0) as i32 - (pad.buttons & btn::DOWN != 0) as i32 - pad.ly / 48;
        // bank towards the stick, level out when let go; turn with the bank
        let want_roll = (steer * 520).clamp(-760, 760);
        self.roll += (want_roll - self.roll) / 10;
        self.yaw = (self.yaw + self.roll / 36) & 4095;
        let want_pitch = (climb * 260).clamp(-300, 340);
        self.pitch += (want_pitch - self.pitch) / 14;
        let throttle = pad.buttons & (btn::CROSS | btn::R1) != 0;
        let want = if throttle { 24 * 16 } else { 15 * 16 };
        self.speed += (want - self.speed).signum() * 8;
        let f = self.fwd();
        for k in 0..3 {
            self.pos[k] += f[k] * self.speed / 4096;
        }
        // keep clear of the ground and the edge of the map
        let p = self.p();
        let g = ground_y(p[0], p[2]) - 50;
        if p[1] > g {
            self.pos[1] = g * 16;
            self.pitch = self.pitch.max(180);
            if self.phase == Phase::Fly && self.warn == 0 {
                self.say([b"TOO LOW! PULL UP!", b""], 90);
                self.warn = 120;
            }
        }
        self.pos[1] = self.pos[1].max(-2600 * 16);
        let lim = (-ORIGIN - 1200) * 16;
        if self.pos[0].abs() > lim || self.pos[2].abs() > lim {
            // turn back towards the islands
            let to_centre = (atan2(-p[0], -p[2]) - self.yaw + 2048) & 4095;
            self.yaw = (self.yaw + if to_centre > 2048 { 12 } else { -12 }) & 4095;
        }
    }

    fn deliver(&mut self) {
        if self.next >= STOPS.len() {
            return;
        }
        let s = &STOPS[self.next];
        let p = self.p();
        let d = [p[0] - s.ring[0], p[1] - s.ring[1], p[2] - s.ring[2]];
        if d[0].abs() < 210 && d[1].abs() < 210 && d[2].abs() < 210 && d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 210 * 210 {
            self.say(s.lines, 330);
            spu::play(V_CHIME, assets::CHIME, 0x0800, 0x2C00, 12);
            self.next += 1;
            if self.next == STOPS.len() {
                self.phase = Phase::End;
                self.t = 0;
            }
        }
    }

    fn sound(&self, pad: &hw::Pad) {
        let s = self.speed as u32 / 16;
        let throttle = (pad.buttons & (btn::CROSS | btn::R1) != 0) as u16;
        spu::set(V_ENGINE, 0x0700 + s as u16 * 20, 0x1600 + throttle * 0x600, 0x1600 + throttle * 0x600);
        let w = 0x0400 + (self.pitch.unsigned_abs() as u16).min(400) * 8;
        spu::set(V_WIND, 0x0800, w, w);
        let p = self.p();
        if self.t % 400 == 50 {
            let near = [GULL, KETTLE].iter().any(|&(x, z)| (p[0] - x).abs() + (p[2] - z).abs() < 1800);
            if near && p[1] > -900 {
                spu::play(V_GULL, assets::GULL, 0x0800 + (self.t as u16 % 3) * 0x80, 0x1800, 10);
            }
        }
    }

    // -------------------------------------------------------------- drawing

    fn view(&self) -> View {
        // chasing the plane: behind and above, banking a little with it
        let p = self.p();
        let back = [sin(self.yaw) * 340 / 4096, 0, cos(self.yaw) * 340 / 4096];
        let pos = [p[0] - back[0], p[1] - 70 - sin(self.pitch) * 120 / 4096, p[2] - back[2]];
        let rot = Mat::rot_z(-self.roll / 3).mul(&Mat::rot_x(-(self.pitch / 2 - 60))).mul(&Mat::rot_y(-self.yaw));
        View { rot, pos }
    }

    /// Dawn to day: (sun direction, sun colour, ambient, far colour, zenith).
    fn sky(&self) -> ([i32; 3], [i32; 3], [i32; 3], [i32; 3], [i32; 3]) {
        let k = self.sun;
        let mix = |a: [i32; 3], b: [i32; 3]| [a[0] + (b[0] - a[0]) * k / 4096, a[1] + (b[1] - a[1]) * k / 4096, a[2] + (b[2] - a[2]) * k / 4096];
        let elev = 100 + 500 * k / 4096; // the sun climbs from the eastern sea
        let az = 1024 - 300 * k / 4096;
        let dir = [cos(elev) * sin(az) / 4096, -sin(elev), cos(elev) * cos(az) / 4096];
        (
            dir,
            mix([4300, 2500, 1500], [4200, 4000, 3600]),
            mix([46, 36, 52], [52, 60, 76]),
            mix([236, 150, 120], [176, 204, 228]),
            mix([60, 70, 130], [70, 120, 200]),
        )
    }

    fn draw(&self, f: &mut Frame) {
        let v = self.view();
        let (sun, sun_c, amb, far, zen) = self.sky();
        gte::set_far_color(far[0], far[1], far[2]);
        gte::set_ambient(amb[0], amb[1], amb[2]);
        gte::set_light_colors(&Mat([[sun_c[0], 900, 0], [sun_c[1], 1100, 0], [sun_c[2], 1500, 0]]));
        self.draw_sky(f, &v, sun, far, zen);
        self.draw_terrain(f, &v, sun);
        self.draw_places(f, &v, sun);
        self.draw_rings(f, &v);
        self.draw_plane(f, &v, sun);
        self.draw_hud(f);
    }

    /// Sky gradient from the view direction of a 5x4 grid of screen points,
    /// so the horizon tilts and moves with the camera; the sun as a glow.
    fn draw_sky(&self, f: &mut Frame, v: &View, sun: [i32; 3], far: [i32; 3], zen: [i32; 3]) {
        let inv = v.rot.transpose();
        let col = |sx: i32, sy: i32| {
            let d = inv.apply([(sx - 160) * 16, (sy - 112) * 16, 200 * 16]);
            let len = gte::isqrt((d[0] as i64 * d[0] as i64 + d[1] as i64 * d[1] as i64 + d[2] as i64 * d[2] as i64) as u64).max(1) as i32;
            let up = (-d[1] * 4096 / len).clamp(0, 4096);
            let k = (up * 3).min(4096);
            rgb((far[0] + (zen[0] - far[0]) * k / 4096) as u32, (far[1] + (zen[1] - far[1]) * k / 4096) as u32, (far[2] + (zen[2] - far[2]) * k / 4096) as u32)
        };
        let (gx, gy) = (4, 3);
        for j in 0..gy {
            for i in 0..gx {
                let (x0, x1) = (i * 320 / gx, (i + 1) * 320 / gx);
                let (y0, y1) = (j * 240 / gy, (j + 1) * 240 / gy);
                f.quad(ot::OT_BACK, [xy(x0, y0), xy(x1, y0), xy(x0, y1), xy(x1, y1)], [col(x0, y0), col(x1, y0), col(x0, y1), col(x1, y1)], None);
            }
        }
        // the sun, far away in its direction
        let c = v.rot.apply([sun[0], sun[1], sun[2]]);
        if c[2] > 400 {
            let (x, y) = (160 + c[0] * 200 / c[2], 112 + c[1] * 200 / c[2]);
            let warm = 4096 - self.sun / 2;
            f.glow(ot::OT_BACK - 1, x, y, 60, rgb(120, (60 + 60 * (4096 - warm) / 4096) as u32, 30));
            f.glow(ot::OT_BACK - 1, x, y, 16, rgb(255, 240, 200));
        }
    }

    fn draw_terrain(&self, f: &mut Frame, v: &View, sun: [i32; 3]) {
        v.model(&Mat::IDENTITY, [0, 0, 0], sun);
        let hm = unsafe { &*core::ptr::addr_of!(HEIGHT) };
        let nm = unsafe { &*core::ptr::addr_of!(NORMAL) };
        let cm = unsafe { &*core::ptr::addr_of!(COLOR) };
        let p = self.p();
        let ci = ((p[2] - ORIGIN) / CELL).clamp(0, N as i32);
        let cj = ((p[0] - ORIGIN) / CELL).clamp(0, N as i32);
        let (i0, i1) = ((ci - VIEW).max(0) as usize, (ci + VIEW).min(N as i32) as usize);
        let (j0, j1) = ((cj - VIEW).max(0) as usize, (cj + VIEW).min(N as i32) as usize);
        let w = j1 - j0 + 1;
        let mut prev_s = [SV::default(); 2 * VIEW as usize + 1];
        let mut prev_c = [0u32; 2 * VIEW as usize + 1];
        let mut cur_s = prev_s;
        let mut cur_c = prev_c;
        let vert = |i: usize, j: usize| {
            let h = (hm[i * (N + 1) + j] as i32).max(0);
            V3::new(ORIGIN + j as i32 * CELL, -h, ORIGIN + i as i32 * CELL)
        };
        for i in i0..=i1 {
            let mut k = 0;
            while k < w {
                let r = gte::rtpt(vert(i, j0 + k), vert(i, j0 + (k + 1).min(w - 1)), vert(i, j0 + (k + 2).min(w - 1)));
                for (m, s) in r.iter().enumerate() {
                    if k + m < w {
                        cur_s[k + m] = *s;
                    }
                }
                k += 3;
            }
            for k in 0..w {
                let idx = i * (N + 1) + j0 + k;
                cur_c[k] = if cur_s[k].ok() { shade(&cur_s[k], nm[idx], cm[idx]) } else { 0 };
            }
            if i > i0 {
                for k in 0..w - 1 {
                    // rows run south to north: quad (prev k, prev k+1 / cur k,
                    // cur k+1), seen from above when NCLIP < 0
                    let (a, b, c, d) = (&prev_s[k], &prev_s[k + 1], &cur_s[k], &cur_s[k + 1]);
                    if !fits(&[a, b, c, d]) || gte::nclip(a, b, c) >= 0 {
                        continue;
                    }
                    let z = gte::avsz4(a, b, c, d);
                    f.quad(zslot(z), [a.xy, b.xy, c.xy, d.xy], [prev_c[k], prev_c[k + 1], cur_c[k], cur_c[k + 1]], None);
                }
            }
            prev_s = cur_s;
            prev_c = cur_c;
        }
    }

    fn draw_places(&self, f: &mut Frame, v: &View, sun: [i32; 3]) {
        let p = self.p();
        let near = |x: i32, z: i32| (x - p[0]).abs() < 4200 && (z - p[2]).abs() < 4200;
        // Gull Rock light: banded tower, gallery, lamp room
        let (gx, gz) = (GULL.0, GULL.1);
        if near(gx, gz) {
            let gy = ground_y(gx, gz);
            for (k, col) in [(0, rgb(235, 232, 225)), (1, rgb(200, 40, 34)), (2, rgb(235, 232, 225)), (3, rgb(200, 40, 34))] {
                v.model(&Mat::IDENTITY, [gx, gy - k * 60, gz], sun);
                draw_box(f, 26 - k * 2, 26 - k * 2, -60, col, col);
            }
            v.model(&Mat::IDENTITY, [gx, gy - 240, gz], sun);
            draw_box(f, 30, 30, -8, rgb(40, 40, 44), rgb(60, 60, 64));
            v.model(&Mat::IDENTITY, [gx, gy - 248, gz], sun);
            draw_box(f, 16, 16, -30, rgb(255, 236, 170), rgb(50, 46, 44));
        }
        // houses: Farrow Bank village and round Kettle Harbour's cove
        for (k, &(cx, cz, n, spread)) in [(FARROW.0 + 300, FARROW.1, 9, 700), (KETTLE.0, KETTLE.1 - 900, 16, 1300)].iter().enumerate() {
            if !near(cx, cz) {
                continue;
            }
            for h in 0..n {
                let s = k as i32 * 50 + h;
                let (x, z) = (cx + hash(s, 1) % spread - spread / 2, cz + hash(s, 2) % (spread / 2) - spread / 4);
                let gy = ground_y(x, z);
                if gy > -8 {
                    continue; // not in the sea
                }
                v.model(&Mat::rot_y(hash(s, 3)), [x, gy, z], sun);
                let walls = [rgb(230, 222, 200), rgb(220, 196, 160), rgb(200, 210, 220)][(h % 3) as usize];
                draw_box(f, 34, 26, -40, walls, rgb(150, 60, 44));
            }
        }
        // Neon Coast: towers on the eastern shore
        if near(CITY.0, CITY.1) {
            for b in 0..14 {
                let (x, z) = (CITY.0 + (b % 5) * 220 - 440, CITY.1 + (b / 5) * 260 - 260);
                let h = 220 + hash(b, 9) % 620;
                v.model(&Mat::IDENTITY, [x, ground_y(x, z), z], sun);
                let c = [rgb(150, 160, 176), rgb(120, 130, 150), rgb(180, 170, 160)][(b % 3) as usize];
                draw_box(f, 60, 60, -h, c, rgb(90, 96, 110));
            }
        }
    }

    /// Rings to fly through: glowing hoops (screen-space), with a pillar of
    /// light so you can find them from afar.
    fn draw_rings(&self, f: &mut Frame, v: &View) {
        if self.next >= STOPS.len() {
            return;
        }
        gte::set_rot(&v.rot);
        let r = STOPS[self.next].ring;
        gte::set_trans(v.rot.apply([r[0] - v.pos[0], r[1] - v.pos[1], r[2] - v.pos[2]]));
        let c = gte::rtps(V3::new(0, 0, 0));
        let base = gte::rtps(V3::new(0, (ground_y(r[0], r[2]) - r[1]).min(1500) as i32, 0));
        if !c.ok() {
            return;
        }
        let pulse = 200 + (sin(self.t as i32 * 60) / 64) as u32;
        let gold = draw::scale(rgb(255, 200, 80), pulse);
        let rad = (190 * 200 / c.z).clamp(4, 300);
        let z = zslot(c.z);
        for k in 0..20 {
            let (a0, a1) = (k * 4096 / 20, (k + 1) * 4096 / 20);
            let pt = |a: i32, rr: i32| xy(c.x() + rr * cos(a) / 4096, c.y() + rr * sin(a) / 4096);
            f.quad(z, [pt(a0, rad), pt(a1, rad), pt(a0, rad * 4 / 5), pt(a1, rad * 4 / 5)], [gold, gold, 0, 0], Some(ST_ADD));
        }
        if base.ok() {
            let w = (40 * 200 / c.z).clamp(2, 40);
            let dim = draw::scale(gold, 90);
            f.quad(z + 1, [xy(c.x() - w, c.y()), xy(c.x() + w, c.y()), xy(base.x() - w, base.y()), xy(base.x() + w, base.y())], [dim, dim, 0, 0], Some(ST_ADD));
        }
    }

    fn draw_plane(&self, f: &mut Frame, v: &View, sun: [i32; 3]) {
        let m = Mat::rot_y(self.yaw).mul(&Mat::rot_x(-self.pitch)).mul(&Mat::rot_z(self.roll));
        v.model(&m, self.p(), sun);
        // fuselage (nose +z), wings, tailplane, fin, floats: (quad, normal, colour)
        let q = |a: [i32; 3], b: [i32; 3], c: [i32; 3], d: [i32; 3]| [V3::new(a[0], a[1], a[2]), V3::new(b[0], b[1], b[2]), V3::new(c[0], c[1], c[2]), V3::new(d[0], d[1], d[2])];
        let red = rgb(196, 52, 40);
        let cream = rgb(236, 226, 196);
        let dark = rgb(60, 54, 50);
        let parts: [([V3; 4], [i32; 3], u32, bool); 9] = [
            (q([-10, -12, 40], [10, -12, 40], [-6, -10, -60], [6, -10, -60]), [0, -4096, 0], red, false), // top
            (q([-10, 8, 40], [-10, -12, 40], [-6, 4, -60], [-6, -10, -60]), [-4096, 0, 0], red, false),  // port side
            (q([10, -12, 40], [10, 8, 40], [6, -10, -60], [6, 4, -60]), [4096, 0, 0], red, false),     // starboard
            (q([-90, -14, 22], [90, -14, 22], [-90, -14, 0], [90, -14, 0]), [0, -4096, 0], cream, true), // wing
            (q([-34, -8, -54], [34, -8, -54], [-34, -8, -66], [34, -8, -66]), [0, -4096, 0], cream, true), // tailplane
            (q([0, -10, -46], [0, -34, -62], [0, -10, -66], [0, -34, -68]), [4096, 0, 0], red, true),   // fin
            (q([-28, 34, 40], [-28, 34, -30], [-24, 28, 40], [-24, 28, -30]), [-4096, 0, 0], dark, true), // floats
            (q([28, 34, -30], [28, 34, 40], [24, 28, -30], [24, 28, 40]), [4096, 0, 0], dark, true),
            (q([-10, 8, 40], [10, 8, 40], [-10, -12, 40], [10, -12, 40]), [0, 0, 4096], rgb(120, 110, 100), false), // nose
        ];
        for (pts, n, col, both) in parts {
            let s = gte::rtpt(pts[0], pts[1], pts[2]);
            let s3 = gte::rtps(pts[3]);
            let (a, b, c, d) = (&s[0], &s[1], &s[2], &s3);
            if !fits(&[a, b, c, d]) {
                continue;
            }
            let facing = gte::nclip(a, b, c);
            if facing <= 0 && !both {
                continue;
            }
            // seen from below: light the underside
            let n = if facing < 0 { V3::new(-n[0], -n[1], -n[2]) } else { V3::new(n[0], n[1], n[2]) };
            let z = gte::avsz4(a, b, c, d);
            f.quad(zslot(z), [a.xy, b.xy, c.xy, d.xy], [shade(a, n, col), shade(b, n, col), shade(c, n, col), shade(d, n, col)], None);
        }
        // the propeller: a spinning blur
        let hub = gte::rtps(V3::new(0, -2, 44));
        if hub.ok() {
            let r = (26 * 200 / hub.z.max(1)).clamp(2, 80);
            f.glow(zslot(hub.z) - 1, hub.x(), hub.y(), r, rgb(60, 56, 50));
        }
    }

    fn draw_hud(&self, f: &mut Frame) {
        let ink = rgb(255, 245, 225);
        if self.phase == Phase::Title {
            f.text_c(36, b"LAST POST", rgb(255, 210, 140));
        }
        if self.msg.1 > 0 {
            f.rect(1, 0, 196, 320, 26, rgb(70, 70, 70), Some(ST_SUB));
            f.text_c(200, self.msg.0[0], ink);
            f.text_c(211, self.msg.0[1], ink);
        }
        if self.phase == Phase::End && self.t > 300 {
            f.rect(1, 20, 70, 280, 76, rgb(110, 110, 110), Some(ST_SUB));
            f.text_c(80, b"THE LAST POST IS DELIVERED.", rgb(255, 210, 140));
            f.text_c(94, b"THE SUN IS UP OVER THE BAY.", ink);
            let s = self.flight_t / 60;
            let mut l = *b"FLIGHT TIME 0:00";
            l[12] = b'0' + (s / 60 % 10) as u8;
            l[14] = b'0' + (s % 60 / 10) as u8;
            l[15] = b'0' + (s % 10) as u8;
            f.text_c(112, &l, ink);
            f.text_c(130, b"THE END. THANK YOU FOR PLAYING!", rgb(170, 160, 150));
        }
        if self.phase != Phase::Fly || self.next >= STOPS.len() {
            return;
        }
        // the next stop: name, distance and an arrow relative to the heading
        let s = &STOPS[self.next];
        let p = self.p();
        let (dx, dz) = (s.ring[0] - p[0], s.ring[2] - p[2]);
        let bearing = (atan2(dx, dz) - self.yaw) & 4095;
        let (cx, cy) = (160, 26);
        let tip = xy(cx + 12 * sin(bearing) / 4096, cy - 12 * cos(bearing) / 4096);
        let l = xy(cx + 7 * sin(bearing + 1400) / 4096, cy - 7 * cos(bearing + 1400) / 4096);
        let r = xy(cx + 7 * sin(bearing - 1400) / 4096, cy - 7 * cos(bearing - 1400) / 4096);
        f.tri(1, [tip, l, r], [rgb(255, 210, 90), rgb(160, 110, 30), rgb(160, 110, 30)], None);
        f.text_c(4, s.name, ink);
        let dist = gte::isqrt((dx as i64 * dx as i64 + dz as i64 * dz as i64) as u64) as i32 / 10; // metres
        let mut d = *b"0.0 KM";
        d[0] = b'0' + (dist / 1000 % 10) as u8;
        d[2] = b'0' + (dist / 100 % 10) as u8;
        f.text_c(40, &d, rgb(220, 220, 220));
        let mut m = *b"POST 0/4";
        m[5] = b'0' + self.next as u8;
        f.text(6, 4, &m, ink);
        if self.t < 600 {
            f.text_c(226, b"X: THROTTLE", rgb(200, 200, 200));
        }
    }
}

/// Angle (1/4096 turns, 0 = +z, clockwise towards +x) of a direction.
fn atan2(dx: i32, dz: i32) -> i32 {
    if dx == 0 && dz == 0 {
        return 0;
    }
    // octant reduction, then a polynomial for atan on [0, 1]
    let (ax, az) = (dx.abs(), dz.abs());
    let (num, den, swap) = if ax <= az { (ax, az, false) } else { (az, ax, true) };
    let t = (num as i64 * 4096 / den.max(1) as i64) as i32; // 0..4096
    // atan(t) / (2 pi) * 4096 ~ t * (0.1591 * 4 - ...) ; 512 at t = 4096
    let a = t * 652 / 4096 - t * (t - 4096) / 4096 * 94 / 4096;
    let a = if swap { 1024 - a } else { a };
    match (dx >= 0, dz >= 0) {
        (true, true) => a,
        (true, false) => 2048 - a,
        (false, false) => 2048 + a,
        (false, true) => 4096 - a,
    }
}

const V_ENGINE: usize = 0;
const V_WIND: usize = 1;
const V_CHIME: usize = 2;
const V_GULL: usize = 3;

/// Play the chapter; returns when it's over.
pub fn run() {
    hw::init();
    draw::init(640, 480);
    gte::set_screen(160, 112, 200);
    build_world();
    spu::init(&SOUNDS.0);
    spu::reverb((1 << V_CHIME) | (1 << V_GULL), 0x2400);
    spu::play(V_ENGINE, assets::ENGINE, 0x0800, 0x1600, 10);
    spu::play(V_WIND, assets::WIND, 0x0800, 0x0600, 10);

    let mut game = Game::new();
    let mut frame = Frame::new(10);
    let mut buf = 0;
    let mut first = true;
    let mut flip = hw::lines();
    while !game.done {
        let pad = hw::read_pad();
        game.update(&pad);
        frame.begin(buf);
        game.draw(&mut frame);
        hw::draw_sync();
        while hw::lines().wrapping_sub(flip) & 0xFFFF < 2 * 263 - 40 {}
        hw::vsync();
        flip = hw::lines();
        hw::display_at((buf as u32 ^ 1) * 240);
        if first {
            hw::display_on(true);
            first = false;
        }
        frame.send();
        buf ^= 1;
        game.update(&pad);
    }
}
