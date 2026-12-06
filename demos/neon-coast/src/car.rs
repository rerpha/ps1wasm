//! Cars: box models drawn through the GTE, arcade physics with drifting for
//! the player, lane-following traffic and pursuing police.

use crate::gfx::{self, Frame, OT_DECAL, ST_ADD, ST_SUB};
use crate::gte::{self, Mat, SV, V3};
use crate::math::{self, rgb, scale_rgb, Rng};
use crate::world::{self, View, CELL, N};

pub const FX: i32 = 256; // position/velocity sub-units per world unit

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Player,
    Civilian,
    Police,
    /// Left at the kerb (the player's last car): sits there, collides.
    Parked,
}

#[derive(Clone, Copy)]
pub struct Car {
    pub kind: Kind,
    pub x: i32, // world * FX
    pub z: i32,
    pub vx: i32,
    pub vz: i32,
    pub yaw: i32, // 0..4096
    pub draw_yaw: i32,
    pub color: u32,
    pub active: bool,
    // traffic lane following
    pub dir: i32,      // 0 +z, 1 +x, 2 -z, 3 -x
    pub node: (i32, i32), // next intersection
    pub next_dir: i32,
    pub speed: i32,    // cruising speed (FX/frame)
    pub wait: i32,
    pub came: (i32, i32),
    pub stuck: i32,
    /// Police livery and lights (also on a stolen police car).
    pub cop_look: bool,
    pub model: Model,
}

/// Body styles, each with its own handling.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Sedan,
    /// Low and fast: the "Coaster".
    Sports,
    /// Tall, slower, with an open bed.
    Pickup,
    Taxi,
}

impl Model {
    /// Extra engine and tyre levels this body gives (on top of Doc's).
    pub fn tune(self) -> (i32, i32) {
        match self {
            Model::Sports => (2, 1),
            Model::Pickup => (-1, -1),
            _ => (0, 0),
        }
    }
    pub fn name(self) -> &'static [u8] {
        match self {
            Model::Sedan => b"SEDAN",
            Model::Sports => b"COASTER GT",
            Model::Pickup => b"PICKUP",
            Model::Taxi => b"TAXI",
        }
    }
}

impl Car {
    pub const fn empty() -> Car {
        Car { kind: Kind::Civilian, x: 0, z: 0, vx: 0, vz: 0, yaw: 0, draw_yaw: 0, color: 0, active: false, dir: 0, node: (0, 0), next_dir: 0, speed: 0, wait: 0, came: (0, 0), stuck: 0, cop_look: false, model: Model::Sedan }
    }
    pub fn wx(&self) -> i32 {
        self.x / FX
    }
    pub fn wz(&self) -> i32 {
        self.z / FX
    }
    pub fn fwd_speed(&self) -> i32 {
        (self.vx * math::sin(self.yaw) + self.vz * math::cos(self.yaw)) >> 12
    }
}

fn dir_vec(d: i32) -> (i32, i32) {
    [(0, 1), (1, 0), (0, -1), (-1, 0)][(d & 3) as usize]
}

fn right_vec(d: i32) -> (i32, i32) {
    dir_vec(d + 1)
}

// ---------------------------------------------------------------- player

pub struct Input {
    pub throttle: i32, // 0..256
    pub brake: i32,    // 0..256
    pub steer: i32,    // -256..256 (positive = right)
    pub handbrake: bool,
}

/// The player's car as tuned at the garage (levels 0-3).
#[derive(Clone, Copy, Default)]
pub struct Tune {
    pub engine: i32,
    pub tyres: i32,
}

/// Returns impact strength (0 = no crash).
pub fn drive(c: &mut Car, inp: &Input, tune: Tune) -> i32 {
    let (s, co) = (math::sin(c.yaw), math::cos(c.yaw));
    let mut vf = (c.vx * s + c.vz * co) >> 12;
    let mut vs = (c.vx * co - c.vz * s) >> 12;
    // each engine level: more top speed and pull
    let max = (46 + 4 * tune.engine.clamp(-1, 5)) * FX;
    const MAX: i32 = 46 * FX;
    const REV: i32 = -14 * FX;
    if inp.throttle > 0 {
        let acc = ((FX * 7 / 8) * (max - vf).max(0) / MAX + FX / 8) * (8 + tune.engine.clamp(-1, 5)) / 8;
        vf += (acc * inp.throttle) >> 8;
    }
    if inp.brake > 0 {
        if vf > FX {
            vf -= ((FX * 3 / 2) * inp.brake) >> 8;
        } else if vf > REV {
            vf -= ((FX / 3) * inp.brake) >> 8;
        }
    }
    if inp.throttle == 0 && inp.brake == 0 {
        vf -= vf / 48 + vf.signum() * 8;
    }
    if inp.handbrake {
        vf -= vf / 24;
    }
    vf = vf.clamp(REV, max);
    // steering: stronger at low-medium speed, reversed when reversing
    let sp = vf.abs();
    let tyres = tune.tyres.clamp(-1, 4);
    let grip_turn = (sp * 40 / (10 * FX)).min(40) - (sp / (FX * 3)).min(12 - 2 * tyres);
    let mut turn = (inp.steer * grip_turn.max(0)) >> 8;
    if inp.handbrake {
        turn = turn * 3 / 2;
    }
    if vf < 0 {
        turn = -turn;
    }
    c.yaw = (c.yaw + turn) & 4095;
    // lateral grip: handbrake lets the car slide
    // tyres: less sideways slip (the handbrake still lets go)
    let grip = if inp.handbrake { 250 } else { 190 - 14 * tyres };
    vs = (vs * grip) >> 8;
    let (s, co) = (math::sin(c.yaw), math::cos(c.yaw));
    c.vx = (vf * s + vs * co) >> 12;
    c.vz = (vf * co - vs * s) >> 12;
    let impact = integrate(c, 44);
    c.draw_yaw = c.yaw;
    impact
}

/// Move by velocity with collision; returns the impact speed (into the
/// wall) if something was hit. Along the wall the car keeps sliding.
fn integrate(c: &mut Car, r: i32) -> i32 {
    let (nx, nz) = (c.x + c.vx, c.z + c.vz);
    let (cx, cz, hit) = world::collide(nx / FX, nz / FX, r);
    if !hit {
        c.x = nx;
        c.z = nz;
        return 0;
    }
    // the wall's normal: the way the collision pushed us (whole units, so
    // add it on and keep the fraction)
    let (px, pz) = (cx - nx / FX, cz - nz / FX);
    c.x = nx + px * FX;
    c.z = nz + pz * FX;
    let len = math::len2(px, pz);
    if len == 0 {
        return 0;
    }
    let (ux, uz) = (px * 4096 / len, pz * 4096 / len);
    let vn = (c.vx * ux + c.vz * uz) >> 12; // < 0: moving into the wall
    if vn >= 0 {
        return 0;
    }
    // take out the motion into the wall with a little bounce, keep most of
    // the motion along it (scraping costs a bit of speed)
    let j = -vn * 5 / 4;
    c.vx += (ux * j) >> 12;
    c.vz += (uz * j) >> 12;
    let scrape = 248 - (-vn * 64 / (46 * FX)).min(64);
    c.vx = (c.vx * scrape) >> 8;
    c.vz = (c.vz * scrape) >> 8;
    // the wall turns the car along it (driving forwards), so it glances
    // off and carries on instead of grinding into it
    let (s, co) = (math::sin(c.yaw), math::cos(c.yaw));
    let fwd = (c.vx * s + c.vz * co) >> 12;
    if fwd > 2 * FX {
        let along = math::atan2(c.vx, c.vz);
        c.yaw = (c.yaw + math::angle_diff(along, c.yaw) / 3) & 4095;
    }
    -vn
}

// ---------------------------------------------------------------- traffic

pub fn spawn_civilian(c: &mut Car, rng: &mut Rng) {
    let gi = rng.range(N as u32 + 1) as i32;
    let gj = rng.range(N as u32) as i32;
    *c = Car::empty();
    c.kind = Kind::Civilian;
    c.active = true;
    c.dir = 0;
    c.node = (gi, gj + 1);
    c.came = (gi, gj);
    let (rx, rz) = right_vec(0);
    c.x = (gi * CELL + rx * 64) * FX;
    c.z = (gj * CELL + rz * 64 + 400) * FX;
    c.yaw = 0;
    c.draw_yaw = 0;
    c.speed = (14 + rng.range(10) as i32) * FX;
    c.color = [rgb(220, 40, 40), rgb(250, 210, 40), rgb(40, 110, 220), rgb(240, 240, 240), rgb(40, 180, 120), rgb(250, 120, 30), rgb(30, 30, 40), rgb(200, 60, 200)][rng.range(8) as usize];
    c.model = match rng.range(20) {
        0..=9 => Model::Sedan,
        10..=12 => Model::Sports,
        13..=16 => Model::Pickup,
        _ => Model::Taxi,
    };
    match c.model {
        Model::Taxi => c.color = rgb(250, 200, 30),
        Model::Sports => c.speed += 4 * FX,
        _ => {}
    }
    c.next_dir = choose_dir(c.node, c.dir, rng);
}

fn grid_ok(n: (i32, i32)) -> bool {
    (0..=N).contains(&n.0) && (0..=N).contains(&n.1)
}

fn choose_dir(node: (i32, i32), dir: i32, rng: &mut Rng) -> i32 {
    for _ in 0..8 {
        let r = rng.range(10);
        let d = if r < 5 { dir } else if r < 8 { (dir + 1) & 3 } else { (dir + 3) & 3 };
        let (dx, dz) = dir_vec(d);
        if grid_ok((node.0 + dx, node.1 + dz)) {
            return d;
        }
    }
    (dir + 2) & 3
}

/// Lane-following traffic. `others` is used to keep distance.
pub fn traffic_step(cars: &mut [Car], idx: usize, rng: &mut Rng, player: (i32, i32)) {
    let me = cars[idx];
    if !me.active || me.kind != Kind::Civilian {
        return;
    }
    let mut c = me;
    if c.wait > 0 {
        c.wait -= 1;
        // knocked about: just slide to a halt
        c.x += c.vx;
        c.z += c.vz;
        c.vx = c.vx * 7 / 8;
        c.vz = c.vz * 7 / 8;
        if c.wait == 0 {
            // snap back onto the lane
            let (rx, rz) = right_vec(c.dir);
            let (fx, fz) = dir_vec(c.dir);
            let (nx, nz) = (c.node.0 * CELL + rx * 64, c.node.1 * CELL + rz * 64);
            let along = (c.wx() - nx) * fx + (c.wz() - nz) * fz;
            let along = along.clamp(-CELL + 200, -60);
            c.x = (nx + fx * along) * FX;
            c.z = (nz + fz * along) * FX;
            c.yaw = c.dir * 1024;
        }
        cars[idx] = c;
        return;
    }
    let (fx, fz) = dir_vec(c.dir);
    // keep distance to cars ahead (and the player)
    let mut target = c.speed;
    let mut check = |ox: i32, oz: i32| {
        let (dx, dz) = (ox - c.wx(), oz - c.wz());
        let ahead = dx * fx + dz * fz;
        let side = (dx * fz - dz * fx).abs();
        if ahead > 0 && ahead < 320 && side < 90 {
            target = target.min((ahead - 170).max(0) * FX / 8);
        }
    };
    for (k, o) in cars.iter().enumerate() {
        if k != idx && o.active {
            check(o.wx(), o.wz());
        }
    }
    check(player.0, player.1);
    let mut sp = math::len2(c.vx / 16, c.vz / 16) * 16;
    if sp < target { sp = (sp + FX / 2).min(target) } else { sp = (sp - FX * 2).max(target) }
    // turn point: where the current lane meets the next one
    let (rx, rz) = right_vec(c.dir);
    let (nrx, nrz) = right_vec(c.next_dir);
    let tp = if c.next_dir == c.dir {
        (c.node.0 * CELL + rx * 64, c.node.1 * CELL + rz * 64)
    } else {
        (c.node.0 * CELL + (rx + nrx) * 64, c.node.1 * CELL + (rz + nrz) * 64)
    };
    let remaining = (tp.0 * FX - c.x) * fx / FX + (tp.1 * FX - c.z) * fz / FX; // world units
    let step = sp / FX;
    if remaining <= step {
        // pass the turn point and continue on the new heading
        let over = step - remaining.max(0);
        c.dir = c.next_dir;
        let (nfx, nfz) = dir_vec(c.dir);
        c.x = (tp.0 + nfx * over) * FX;
        c.z = (tp.1 + nfz * over) * FX;
        c.came = c.node;
        c.node = (c.node.0 + nfx, c.node.1 + nfz);
        c.next_dir = choose_dir(c.node, c.dir, rng);
        c.yaw = c.dir * 1024;
    } else {
        c.x += fx * sp;
        c.z += fz * sp;
    }
    c.vx = fx * sp;
    c.vz = fz * sp;
    // visual yaw eases into turns
    let d = math::angle_diff(c.yaw, c.draw_yaw);
    c.draw_yaw = (c.draw_yaw + d / 3) & 4095;
    cars[idx] = c;
}

// ---------------------------------------------------------------- police

pub fn spawn_police(c: &mut Car, near: (i32, i32), rng: &mut Rng) {
    // pick an intersection ~2 blocks away from the player
    let (pi, pj) = ((near.0 + CELL / 2) / CELL, (near.1 + CELL / 2) / CELL);
    let mut node = (pi, pj);
    for _ in 0..10 {
        let (dx, dz) = [(2, 0), (-2, 0), (0, 2), (0, -2), (2, 2), (-2, -2), (2, -2), (-2, 2)][rng.range(8) as usize];
        let n = ((pi + dx).clamp(0, N), (pj + dz).clamp(0, N));
        if n != (pi, pj) {
            node = n;
            break;
        }
    }
    *c = Car::empty();
    c.kind = Kind::Police;
    c.cop_look = true;
    c.active = true;
    c.x = node.0 * CELL * FX;
    c.z = node.1 * CELL * FX;
    c.node = node;
    c.came = node;
    c.color = rgb(240, 240, 244);
    c.yaw = math::atan2(near.0 - node.0 * CELL, near.1 - node.1 * CELL);
    c.draw_yaw = c.yaw;
}

/// Chase the player through the road grid; close up, ram them directly.
pub fn police_step(c: &mut Car, player: (i32, i32), level: i32) {
    if !c.active {
        return;
    }
    let (px, pz) = player;
    let (dx, dz) = (px - c.wx(), pz - c.wz());
    let dist = math::len2(dx / 4, dz / 4) * 4;
    let target = if dist < 900 {
        (px, pz)
    } else {
        let (tx, tz) = (c.node.0 * CELL, c.node.1 * CELL);
        if math::len2(tx - c.wx(), tz - c.wz()) < 220 {
            // choose the neighbouring intersection closest to the player
            let mut best = c.node;
            let mut bd = i32::MAX;
            for d in 0..4 {
                let (ox, oz) = dir_vec(d);
                let n = (c.node.0 + ox, c.node.1 + oz);
                if !grid_ok(n) || n == c.came {
                    continue;
                }
                let nd = math::len2((n.0 * CELL - px) / 4, (n.1 * CELL - pz) / 4);
                if nd < bd {
                    bd = nd;
                    best = n;
                }
            }
            c.came = c.node;
            c.node = best;
        }
        (c.node.0 * CELL, c.node.1 * CELL)
    };
    let want = math::atan2(target.0 - c.wx(), target.1 - c.wz());
    let diff = math::angle_diff(want, c.yaw);
    let steer = (diff * 4).clamp(-256, 256);
    let fast = 34 + level * 3;
    let sharp = diff.abs() > 500;
    let inp = Input {
        throttle: if sharp && c.fwd_speed() > 18 * FX { 0 } else { 256 },
        brake: if sharp && c.fwd_speed() > 18 * FX { 200 } else { 0 },
        steer,
        handbrake: false,
    };
    // cap the speed so the player can escape
    let hit = drive(c, &inp, Tune::default());
    let sp = c.fwd_speed();
    if sp > fast * FX {
        let k = fast * FX * 256 / sp;
        c.vx = (c.vx * k) >> 8;
        c.vz = (c.vz * k) >> 8;
    }
    // unstick from walls by reversing for a moment
    if hit > 0 || sp.abs() < FX * 2 {
        c.stuck += 1;
    } else {
        c.stuck = 0;
    }
    if c.stuck > 20 {
        c.yaw = (c.yaw + 2048 + 300) & 4095;
        c.stuck = 0;
        if dist > 900 {
            // re-pick the nearest node
            c.node = (((c.wx() + CELL / 2) / CELL).clamp(0, N), ((c.wz() + CELL / 2) / CELL).clamp(0, N));
            c.came = c.node;
        }
    }
}

/// No more heat: brake to a stop (the game removes cops once out of sight).
pub fn give_up(c: &mut Car) {
    if c.active {
        let inp = Input { throttle: 0, brake: 256, steer: 0, handbrake: false };
        drive(c, &inp, Tune::default());
    }
}

/// Push two cars apart if they overlap; returns relative impact speed.
pub fn bump(a: &mut Car, b: &mut Car) -> i32 {
    let (dx, dz) = (b.wx() - a.wx(), b.wz() - a.wz());
    if dx.abs() > 200 || dz.abs() > 200 {
        return 0;
    }
    let d = math::len2(dx, dz);
    const R: i32 = 110;
    if d >= R {
        return 0;
    }
    let d = d.max(1);
    let push = (R - d) * FX / 2;
    let (nx, nz) = (dx * 4096 / d, dz * 4096 / d);
    a.x -= (nx * push) >> 12;
    a.z -= (nz * push) >> 12;
    b.x += (nx * push) >> 12;
    b.z += (nz * push) >> 12;
    // exchange the velocity along the normal (equal masses, lossy)
    let va = (a.vx * nx + a.vz * nz) >> 12;
    let vb = (b.vx * nx + b.vz * nz) >> 12;
    let rel = va - vb;
    if rel > 0 {
        let j = rel * 3 / 4;
        a.vx -= (nx * j) >> 12;
        a.vz -= (nz * j) >> 12;
        b.vx += (nx * j) >> 12;
        b.vz += (nz * j) >> 12;
    }
    rel.max(FX)
}

// ---------------------------------------------------------------- drawing

#[derive(Clone, Copy)]
pub struct BoxPart {
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub side: u32,
    pub top: u32,
    pub lod: bool, // drawn at distance too
}

fn parts(c: &Car, t: u32) -> ([BoxPart; 12], usize) {
    let body = c.color;
    let glass = rgb(30, 44, 70);
    let tyre = rgb(24, 24, 26);
    let dark = scale_rgb(body, 150);
    let roof = if c.cop_look { rgb(20, 20, 30) } else { body };
    let lower = if c.cop_look { rgb(20, 20, 30) } else { dark };
    let head = rgb(255, 250, 210);
    let tail = rgb(200, 20, 20);
    let p = |min: [i32; 3], max: [i32; 3], side: u32, top: u32, lod: bool| BoxPart { min, max, side, top, lod };
    let none = || p([0; 3], [0; 3], 0, 0, false);
    // wheels at the corners: (half track, front, rear, radius)
    let wheels = |w: i32, f: i32, r: i32, h: i32| {
        [
            p([-w - 4, -h, f - 13], [-w + 8, 0, f + 13], tyre, tyre, false),
            p([w - 8, -h, f - 13], [w + 4, 0, f + 13], tyre, tyre, false),
            p([-w - 4, -h, r - 13], [-w + 8, 0, r + 13], tyre, tyre, false),
            p([w - 8, -h, r - 13], [w + 4, 0, r + 13], tyre, tyre, false),
        ]
    };
    let (mut v, mut n) = match c.model {
        Model::Sports => {
            let w = wheels(44, 58, -60, 22);
            (
                [
                    p([-46, -24, -90], [46, -10, 90], lower, body, true),
                    p([-46, -34, -90], [46, -24, 90], body, body, true),
                    p([-34, -54, -40], [34, -34, 18], glass, roof, true),
                    w[0], w[1], w[2], w[3],
                    p([-40, -30, 90], [-22, -24, 93], head, head, false),
                    p([22, -30, 90], [40, -24, 93], head, head, false),
                    p([-44, -30, -93], [44, -26, -90], tail, tail, false),
                    p([-44, -50, -92], [44, -46, -78], dark, dark, false), // spoiler
                    none(),
                ],
                11,
            )
        }
        Model::Pickup => {
            let w = wheels(44, 54, -62, 28);
            (
                [
                    p([-44, -34, -92], [44, -14, 92], lower, body, true),
                    p([-44, -50, 10], [44, -34, 92], body, body, true),
                    p([-38, -84, 4], [38, -50, 54], glass, roof, true),
                    w[0], w[1], w[2], w[3],
                    p([-38, -44, 92], [-20, -36, 95], head, head, false),
                    p([20, -44, 92], [38, -36, 95], head, head, false),
                    p([-44, -50, -92], [-38, -34, 10], body, body, true), // bed sides
                    p([38, -50, -92], [44, -34, 10], body, body, true),
                    p([-38, -50, -95], [38, -34, -92], tail, dark, false),
                ],
                12,
            )
        }
        _ => {
            let w = wheels(40, 61, -61, 24);
            (
                [
                    p([-42, -30, -88], [42, -12, 88], lower, body, true),
                    p([-42, -44, -88], [42, -30, 88], body, body, true),
                    p([-35, -72, -42], [35, -44, 30], glass, roof, true),
                    w[0], w[1], w[2], w[3],
                    p([-38, -40, 88], [-20, -32, 91], head, head, false),
                    p([20, -40, 88], [38, -32, 91], head, head, false),
                    p([-40, -40, -91], [40, -34, -88], tail, tail, false),
                    none(),
                    none(),
                ],
                10,
            )
        }
    };
    if c.model == Model::Taxi {
        // the roof sign
        v[n] = p([-14, -82, -10], [14, -72, 4], rgb(255, 250, 220), rgb(30, 30, 30), true);
        n += 1;
    }
    if c.cop_look {
        let flash = (t / 4) & 1 == 0;
        let (r, b) = (rgb(255, 30, 30), rgb(30, 60, 255));
        v[n] = p([-30, -80, -8], [30, -72, 8], if flash { r } else { b }, if flash { b } else { r }, true);
        n += 1;
    }
    (v, n)
}

/// Face corner indices (Z order) for a box: +z, -z, +x, -x, top.
const FACES: [[usize; 4]; 4] = [[5, 4, 7, 6], [0, 1, 2, 3], [1, 5, 3, 7], [4, 0, 6, 2]];
const TOP: [usize; 4] = [4, 5, 0, 1];

/// Draw boxes (model space, y up is negative) at camera-space `tc`, turned
/// by `yaw`, lit by the sun; `far` skips the parts not marked `lod`.
pub fn draw_boxes(v: &View, f: &mut Frame, tc: [i32; 3], yaw: i32, parts: &[BoxPart], far: bool) {
    let (s, co) = (math::sin(yaw), math::cos(yaw));
    let obj = Mat([[co, 0, s], [0, 4096, 0], [-s, 0, co]]);
    gte::set_rot(&v.m.mul(&obj));
    gte::set_trans(tc);
    // face lighting from the sun (world normals of local +z, -z, +x, -x)
    let sun = v.sun;
    let lit = |nx: i32, nz: i32| {
        let d = (nx * sun[0] + nz * sun[2]) >> 12;
        ((150 + ((d.max(0) * 110) >> 12)) * v.amb) >> 8
    };
    let lights = [lit(s, co), lit(-s, -co), lit(co, -s), lit(-co, s)];
    let top_light = ((170 + (((-sun[1]).max(0) * 90) >> 12)) * v.amb) >> 8;
    for p in parts {
        if far && !p.lod {
            continue;
        }
        let mut vs = [V3::default(); 8];
        for (k, vv) in vs.iter_mut().enumerate() {
            *vv = V3::new(
                if k & 1 != 0 { p.max[0] } else { p.min[0] },
                if k & 2 != 0 { p.max[1] } else { p.min[1] },
                if k & 4 != 0 { p.max[2] } else { p.min[2] },
            );
        }
        let mut sv = [SV::default(); 8];
        gte::project(&vs, &mut sv);
        let mut face = |idx: &[usize; 4], col: u32, light: i32| {
            let q = [&sv[idx[0]], &sv[idx[1]], &sv[idx[2]], &sv[idx[3]]];
            if !q.iter().all(|p| p.ok) || gfx::cross(q[0], q[1], q[2]) <= 0 || !gfx::fits(&q) {
                return;
            }
            let z = gfx::ot_z((q[0].z + q[1].z + q[2].z + q[3].z) >> 2);
            let ct = v.cshade(col, light, q[0].z);
            let cb = v.cshade(col, light * 3 / 4, q[3].z);
            f.gquad(z, [q[0].xy, q[1].xy, q[2].xy, q[3].xy], [ct, ct, cb, cb], None);
        };
        for (k, idx) in FACES.iter().enumerate() {
            face(idx, p.side, lights[k]);
        }
        face(&TOP, p.top, top_light);
    }
    gte::set_rot(&v.m);
}

#[inline(never)]
pub fn draw(v: &View, f: &mut Frame, c: &Car) {
    let (wx, wz) = (c.wx(), c.wz());
    if !v.visible([wx, -40, wz], 160) {
        return;
    }
    let tc = v.to_cam([wx, 0, wz]);
    let far = tc[2] > 2600;
    let (s, co) = (math::sin(c.draw_yaw), math::cos(c.draw_yaw));
    let (ps, n) = parts(c, v.t);
    draw_boxes(v, f, tc, c.draw_yaw, &ps[..n], far);

    // blob shadow and, at night, headlight beams on the road
    let mut g = [V3::default(); 8];
    let pt = |lx: i32, lz: i32| V3::new(wx + ((lx * co + lz * s) >> 12) - wx, -1, wz + ((-lx * s + lz * co) >> 12) - wz);
    g[0] = pt(-52, 100);
    g[1] = pt(52, 100);
    g[2] = pt(-52, -100);
    g[3] = pt(52, -100);
    g[4] = pt(-34, 92);
    g[5] = pt(34, 92);
    g[6] = pt(-170, 620);
    g[7] = pt(170, 620);
    gte::set_trans(tc);
    let mut sv = [SV::default(); 8];
    gte::project(&g, &mut sv);
    if sv[..4].iter().all(|p| p.ok) {
        let k = 40 + (v.amb >> 2) as u32;
        f.gquad(OT_DECAL, [sv[0].xy, sv[1].xy, sv[2].xy, sv[3].xy], [rgb(k, k, k); 4], Some(ST_SUB));
    }
    if v.night > 40 && !far && sv[4..].iter().all(|p| p.ok) && gfx::fits(&[&sv[4], &sv[5], &sv[6], &sv[7]]) {
        let beam = scale_rgb(rgb(150, 140, 100), v.night);
        f.gquad(OT_DECAL, [sv[4].xy, sv[5].xy, sv[6].xy, sv[7].xy], [beam, beam, 0, 0], Some(ST_ADD));
    }
    // police light glow
    if c.cop_look && c.kind != Kind::Parked {
        let top = V3::new(0, -90, 0);
        let r = gte::rtpt(top, top, top);
        if r[0].ok {
            let (bx, by) = (gfx::sx(&r[0]), gfx::sy(&r[0]));
            let rad = (9000 / r[0].z.max(1)).clamp(3, 60);
            let flash = (v.t / 4) & 1 == 0;
            let col = scale_rgb(if flash { rgb(255, 40, 40) } else { rgb(40, 80, 255) }, 140 + v.night / 2);
            let z = gfx::ot_z(r[0].z - 30);
            for (a, b) in [((0, -1), (1, 0)), ((1, 0), (0, 1)), ((0, 1), (-1, 0)), ((-1, 0), (0, -1))] {
                f.gtri(z, [gfx::xy(bx + a.0 * rad, by + a.1 * rad), gfx::xy(bx + b.0 * rad, by + b.1 * rad), gfx::xy(bx, by)], [0, 0, col], Some(ST_ADD));
            }
        }
    }
}
