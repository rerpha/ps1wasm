//! People: the player on foot and the pedestrians on the sidewalks.
//!
//! Pedestrians walk loops round their block's sidewalk; they run from cars
//! coming at them fast, get knocked down by them (and get up, rubbing
//! their heads), and a driver pulled from a stolen car runs off.

use crate::car::{self, BoxPart, Car, FX};
use crate::gfx::{Frame, OT_DECAL, ST_SUB};
use crate::gte::{self, SV, V3};
use crate::math::{self, rgb, Rng};
use crate::world::{self, block, View, CELL, N};

/// The sidewalk loop: this far in from the intersection's centre lines.
const INSET: i32 = 150;
const SIDE: i32 = CELL - 2 * INSET;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Walk,
    /// Running from a car (ticks left).
    Flee(i32),
    /// Knocked over (ticks left).
    Down(i32),
}

#[derive(Clone, Copy)]
pub struct Person {
    pub active: bool,
    pub x: i32, // world * FX
    pub z: i32,
    pub yaw: i32,
    pub state: State,
    /// Walk cycle (0..4096).
    pub anim: i32,
    pub moving: i32,
    pub shirt: u32,
    pub legs: u32,
    pub skin: u32,
    /// Pedestrians: their block, place on its loop (FX) and direction;
    /// thrown off it by a car, they drift back.
    home: (i32, i32),
    s: i32,
    dir: i32,
    off: (i32, i32),
}

const SHIRTS: [u32; 8] = [
    rgb(240, 90, 150), rgb(70, 200, 210), rgb(250, 220, 90), rgb(240, 240, 240),
    rgb(120, 200, 90), rgb(250, 130, 60), rgb(90, 110, 230), rgb(200, 60, 60),
];
const SKINS: [u32; 4] = [rgb(240, 200, 170), rgb(200, 150, 110), rgb(150, 100, 70), rgb(100, 70, 50)];
const LEGS: [u32; 4] = [rgb(40, 50, 90), rgb(200, 190, 160), rgb(30, 30, 36), rgb(90, 120, 170)];

impl Person {
    pub const fn empty() -> Person {
        Person { active: false, x: 0, z: 0, yaw: 0, state: State::Walk, anim: 0, moving: 0, shirt: 0, legs: 0, skin: 0, home: (0, 0), s: 0, dir: 1, off: (0, 0) }
    }
    pub fn wx(&self) -> i32 {
        self.x / FX
    }
    pub fn wz(&self) -> i32 {
        self.z / FX
    }
    /// The player: Milo's pink shirt.
    pub fn player(x: i32, z: i32, yaw: i32) -> Person {
        Person { active: true, x, z, yaw, shirt: rgb(255, 80, 160), legs: rgb(240, 240, 235), skin: SKINS[1], ..Person::empty() }
    }
}

/// Point `s` (world units) round block (i, j)'s sidewalk loop, and the
/// direction of travel there (for `dir` = +1).
fn on_loop(home: (i32, i32), s: i32) -> (i32, i32, i32) {
    let s = s.rem_euclid(4 * SIDE);
    let (t, edge) = (s % SIDE, s / SIDE);
    let (ox, oz) = (home.0 * CELL, home.1 * CELL);
    let (lo, hi) = (INSET, CELL - INSET);
    match edge {
        0 => (ox + lo + t, oz + lo, 1024),
        1 => (ox + hi, oz + lo + t, 0),
        2 => (ox + hi - t, oz + hi, 3072),
        _ => (ox + lo, oz + hi - t, 2048),
    }
}

/// A pedestrian somewhere on a block near `near` (out of sight if possible).
pub fn spawn(p: &mut Person, rng: &mut Rng, near: (i32, i32)) {
    let (ci, cj) = (near.0 / CELL, near.1 / CELL);
    for _ in 0..12 {
        let i = (ci + rng.range(5) as i32 - 2).clamp(0, N - 1);
        let j = (cj + rng.range(5) as i32 - 2).clamp(0, N - 1);
        if block(i, j).is_none() {
            continue;
        }
        let s = rng.range((4 * SIDE) as u32) as i32;
        let (x, z, _) = on_loop((i, j), s);
        if math::len2((x - near.0) / 4, (z - near.1) / 4) * 4 < 700 {
            continue;
        }
        *p = Person {
            active: true,
            x: x * FX,
            z: z * FX,
            shirt: SHIRTS[rng.range(8) as usize],
            legs: LEGS[rng.range(4) as usize],
            skin: SKINS[rng.range(4) as usize],
            home: (i, j),
            s: s * FX,
            dir: if rng.range(2) == 0 { 1 } else { -1 },
            anim: rng.range(4096) as i32,
            ..Person::empty()
        };
        return;
    }
}

/// A driver pulled from their car, running off.
pub fn eject(p: &mut Person, rng: &mut Rng, x: i32, z: i32) {
    let (i, j) = (((x / FX) / CELL).clamp(0, N - 1), ((z / FX) / CELL).clamp(0, N - 1));
    *p = Person {
        active: true,
        x,
        z,
        shirt: SHIRTS[rng.range(8) as usize],
        legs: LEGS[rng.range(4) as usize],
        skin: SKINS[rng.range(4) as usize],
        home: (i, j),
        s: 0,
        dir: 1,
        state: State::Flee(90),
        ..Person::empty()
    };
    // join the nearest point of the block's loop (searched coarsely)
    let mut best = (i32::MAX, 0);
    for k in 0..32 {
        let s = k * SIDE / 8;
        let (lx, lz, _) = on_loop((i, j), s);
        let d = math::len2(lx - x / FX, lz - z / FX);
        if d < best.0 {
            best = (d, s);
        }
    }
    let (lx, lz, _) = on_loop((i, j), best.1);
    p.s = best.1 * FX;
    p.off = (x / FX - lx, z / FX - lz);
}

/// What happened to a pedestrian this tick.
#[derive(PartialEq, Eq)]
pub enum Event {
    None,
    /// Run down by the player's car.
    Hit,
}

/// One tick of a pedestrian; `danger` is the player's car (when driving).
pub fn step(p: &mut Person, danger: Option<&Car>) -> Event {
    if !p.active {
        return Event::None;
    }
    let mut event = Event::None;
    if let Some(c) = danger {
        let (dx, dz) = (p.wx() - c.wx(), p.wz() - c.wz());
        let d = math::len2(dx, dz);
        let speed = math::len2(c.vx / 16, c.vz / 16) * 16;
        let coming = (dx * c.vx + dz * c.vz) > 0; // the car is heading our way
        if d < 58 && speed > 3 * FX && !matches!(p.state, State::Down(_)) {
            // knocked flying along the car's path
            p.state = State::Down(100);
            p.off.0 += c.vx * 3 / FX;
            p.off.1 += c.vz * 3 / FX;
            p.yaw = math::atan2(c.vx, c.vz);
            event = Event::Hit;
        } else if d < 300 && speed > 4 * FX && coming && p.state == State::Walk {
            // run, the other way along the sidewalk
            let (_, _, along) = on_loop(p.home, p.s / FX);
            let fwd = (math::sin(along) * c.vx + math::cos(along) * c.vz) > 0;
            p.dir = if fwd { 1 } else { -1 };
            p.state = State::Flee(75);
        }
    }
    let speed = match p.state {
        State::Walk => 3 * FX / 2,
        State::Flee(t) => {
            p.state = if t > 1 { State::Flee(t - 1) } else { State::Walk };
            4 * FX
        }
        State::Down(t) => {
            p.state = if t > 1 { State::Down(t - 1) } else { State::Walk };
            0
        }
    };
    p.s += p.dir * speed;
    let (lx, lz, along) = on_loop(p.home, p.s / FX);
    if speed > 0 {
        // back towards the sidewalk after being thrown
        p.off.0 -= p.off.0.signum() * (p.off.0.abs() / 12 + 1).min(p.off.0.abs());
        p.off.1 -= p.off.1.signum() * (p.off.1.abs() / 12 + 1).min(p.off.1.abs());
        p.yaw = if p.dir > 0 { along } else { (along + 2048) & 4095 };
        p.anim = (p.anim + speed * 160 / FX) & 4095;
    }
    p.moving = speed;
    p.x = (lx + p.off.0) * FX;
    p.z = (lz + p.off.1) * FX;
    event
}

/// The player walking: `fwd` and `turn` (-256..256), `run`. Collides with
/// buildings and is pushed out of cars.
pub fn walk(p: &mut Person, fwd: i32, turn: i32, run: bool, cars: &[Car]) {
    if let State::Down(t) = p.state {
        p.state = if t > 1 { State::Down(t - 1) } else { State::Walk };
        p.moving = 0;
        return;
    }
    p.yaw = (p.yaw + turn * 70 / 256) & 4095;
    let speed = fwd * if run { 7 * FX } else { 3 * FX } / 256;
    let (nx, nz) = (p.x + ((math::sin(p.yaw) * speed) >> 12), p.z + ((math::cos(p.yaw) * speed) >> 12));
    let (cx, cz, _) = world::collide(nx / FX, nz / FX, 14);
    p.x = nx + (cx - nx / FX) * FX;
    p.z = nz + (cz - nz / FX) * FX;
    // cars are solid (a circle round each will do on foot)
    for c in cars {
        if !c.active {
            continue;
        }
        let (dx, dz) = (p.wx() - c.wx(), p.wz() - c.wz());
        let d = math::len2(dx, dz);
        if d < 70 {
            let d = d.max(1);
            p.x += dx * (70 - d) / d * FX;
            p.z += dz * (70 - d) / d * FX;
        }
    }
    p.moving = speed.abs();
    p.anim = (p.anim + speed.abs() * 160 / FX) & 4095;
}

/// Knocked over (by traffic, when on foot).
pub fn knock(p: &mut Person, c: &Car) {
    if !matches!(p.state, State::Down(_)) {
        p.state = State::Down(45);
        p.x += c.vx * 4;
        p.z += c.vz * 4;
    }
}

fn parts(p: &Person) -> ([BoxPart; 6], usize) {
    let bp = |min: [i32; 3], max: [i32; 3], c: u32, lod: bool| BoxPart { min, max, side: c, top: c, lod };
    let swing = if p.moving > 0 { (math::sin(p.anim) * 10) >> 12 } else { 0 };
    if let State::Down(_) = p.state {
        // lying on the ground
        return (
            [
                bp([-9, -12, 0], [9, 0, 40], p.legs, true),
                bp([-11, -14, 40], [11, 0, 70], p.shirt, true),
                bp([-6, -12, 70], [6, 0, 82], p.skin, false),
                bp([-16, -10, 44], [-11, 0, 66], p.skin, false),
                bp([11, -10, 44], [16, 0, 66], p.skin, false),
                bp([0; 3], [0; 3], 0, false),
            ],
            5,
        );
    }
    (
        [
            bp([-9, -40, -4 + swing], [-2, 0, 4 + swing], p.legs, true),
            bp([2, -40, -4 - swing], [9, 0, 4 - swing], p.legs, false),
            bp([-11, -70, -6], [11, -38, 6], p.shirt, true),
            bp([-6, -84, -6], [6, -70, 6], p.skin, true),
            bp([-15, -68, -3 - swing], [-11, -44, 3 - swing], p.skin, false),
            bp([11, -68, -3 + swing], [15, -44, 3 + swing], p.skin, false),
        ],
        6,
    )
}

#[inline(never)]
pub fn draw(v: &View, f: &mut Frame, p: &Person) {
    if !p.active {
        return;
    }
    let (wx, wz) = (p.wx(), p.wz());
    if !v.visible([wx, -40, wz], 60) {
        return;
    }
    let tc = v.to_cam([wx, 0, wz]);
    if tc[2] > 3200 {
        return;
    }
    let (ps, n) = parts(p);
    car::draw_boxes(v, f, tc, p.yaw, &ps[..n], tc[2] > 1600);
    // a small shadow
    gte::set_trans(tc);
    let g = [V3::new(-14, -1, -14), V3::new(14, -1, -14), V3::new(-14, -1, 14), V3::new(14, -1, 14)];
    let mut sv = [SV::default(); 4];
    gte::project(&g, &mut sv);
    if sv.iter().all(|s| s.ok) {
        let k = 30 + (v.amb >> 3) as u32;
        f.gquad(OT_DECAL, [sv[0].xy, sv[1].xy, sv[2].xy, sv[3].xy], [rgb(k, k, k); 4], Some(ST_SUB));
    }
}
