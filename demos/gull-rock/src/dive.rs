//! Chapter III, The Descent — a short 3D story, made for ps1wasm.
//! The morning after the storm, Ines takes the bathysphere Petrel down
//! below Gull Rock to find out where the pale fish came from.
//!
//! Shows off the GTE's lighting and depth cueing: the searchlight is the
//! light matrix's first light, aimed wherever you look (transformed into
//! each model's space), daylight from above is the second and fades with
//! depth, and NCDS blends everything far away into the water's colour (the
//! far colour). Plus RTPT/RTPS projection, NCLIP backface culling, AVSZ
//! depth sorting into an ordering table, and linked-list DMA. Bare metal.


use psx_rt::draw::{self, rgb};
use psx_rt::gte::{self, cos, sin, Mat, SV, V3};
use psx_rt::hw::{self, btn};
use psx_rt::ot::{self, Frame, ST_ADD, ST_SUB};
use psx_rt::spu;

mod assets {
    include!(concat!(env!("OUT_DIR"), "/dive_assets.rs"));
}

#[repr(C, align(4))]
struct Aligned<T: ?Sized>(T);
static SOUNDS: &Aligned<[u8; assets::SOUNDS_LEN]> = &Aligned(*include_bytes!(concat!(env!("OUT_DIR"), "/dive_sounds.bin")));

// ------------------------------------------------------------------ world
// Units: 10 cm. y is depth (down), so the sea floor is at 6000 = 600 m.

const FLOOR: i32 = 6000;
const WRECK_AT: [i32; 3] = [-240, 4170, 430];
const SHOAL_DEPTH: i32 = 1150;
const FOG_NEAR: i32 = 250;
const FOG_FAR: i32 = 1900;

const WALL_X: i32 = -460;
const WALL_COLS: usize = 17; // z from -1200 step 150
const WALL_ROWS: usize = 64; // y from 0 step 100
const FLOOR_N: usize = 21; // x, z from -2000 step 200

static mut WALL: [V3; WALL_COLS * WALL_ROWS] = [V3::new(0, 0, 0); WALL_COLS * WALL_ROWS];
static mut WALL_N: [V3; WALL_COLS * WALL_ROWS] = [V3::new(0, 0, 0); WALL_COLS * WALL_ROWS];
static mut FLOOR_V: [V3; FLOOR_N * FLOOR_N] = [V3::new(0, 0, 0); FLOOR_N * FLOOR_N];
static mut FLOOR_NV: [V3; FLOOR_N * FLOOR_N] = [V3::new(0, 0, 0); FLOOR_N * FLOOR_N];

fn hash(a: i32, b: i32) -> i32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as i32
}

/// Smooth value noise, 0..4096, on a lattice of `cell` units.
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

fn build_world() {
    let wall = unsafe { &mut *core::ptr::addr_of_mut!(WALL) };
    let wall_n = unsafe { &mut *core::ptr::addr_of_mut!(WALL_N) };
    let wx = |y: i32, z: i32| WALL_X - noise(y, z, 400) / 14 - noise(y + 77, z, 130) / 26 - noise(z, y, 60) / 90 + (z * z) / 4000;
    for r in 0..WALL_ROWS {
        for c in 0..WALL_COLS {
            let (y, z) = (r as i32 * 100, -1200 + c as i32 * 150);
            wall[r * WALL_COLS + c] = V3::new(wx(y, z), y, z);
            // facing +x, tilted by the surface's slope
            let (dy, dz) = (wx(y + 50, z) - wx(y - 50, z), wx(y, z + 75) - wx(y, z - 75));
            wall_n[r * WALL_COLS + c] = gte::normalize([100, -dy, -dz * 100 / 150]);
        }
    }
    let fl = unsafe { &mut *core::ptr::addr_of_mut!(FLOOR_V) };
    let fl_n = unsafe { &mut *core::ptr::addr_of_mut!(FLOOR_NV) };
    let fy = |x: i32, z: i32| FLOOR - noise(x, z, 700) / 14 - noise(x + 300, z, 200) / 70;
    for i in 0..FLOOR_N {
        for j in 0..FLOOR_N {
            let (x, z) = (-2000 + j as i32 * 200, -2000 + i as i32 * 200);
            fl[i * FLOOR_N + j] = V3::new(x, fy(x, z), z);
            let (dx, dz) = (fy(x + 100, z) - fy(x - 100, z), fy(x, z + 100) - fy(x, z - 100));
            fl_n[i * FLOOR_N + j] = gte::normalize([dx, -200, dz]);
        }
    }
}

/// The 1891 wreck: a broken hull, a deckhouse and a snapped mast, in
/// model space (y down), flat-shaded faces of `[a, b, c, d]` (GPU quad
/// order; d = c for a triangle) wound so (b-a)x(c-a) points outwards, and a
/// colour.
const HULL: [V3; 20] = [
    // hull: stern bottom L/R, stern deck L/R, mid bottom L/R, mid deck L/R
    V3::new(-45, 0, -200), V3::new(45, 0, -200), V3::new(-60, -90, -200), V3::new(60, -90, -200),
    V3::new(-50, 0, 110), V3::new(50, 0, 110), V3::new(-62, -90, 110), V3::new(62, -90, 110),
    // bow keel, bow stem
    V3::new(0, -10, 230), V3::new(0, -105, 250),
    // deckhouse
    V3::new(-34, -90, -160), V3::new(34, -90, -160), V3::new(-34, -90, -70), V3::new(34, -90, -70),
    V3::new(-34, -150, -160), V3::new(34, -150, -160), V3::new(-34, -150, -70), V3::new(34, -150, -70),
    // mast stump
    V3::new(0, -90, 40), V3::new(10, -230, 60),
];
const HULL_FACES: [([usize; 4], u32); 15] = [
    ([2, 6, 0, 4], rgb(92, 70, 52)),  // port side
    ([7, 3, 5, 1], rgb(92, 70, 52)),  // starboard side
    ([6, 9, 4, 8], rgb(86, 64, 48)),  // port bow
    ([9, 7, 8, 5], rgb(86, 64, 48)),  // starboard bow
    ([3, 2, 1, 0], rgb(70, 54, 40)),  // transom
    ([2, 3, 6, 7], rgb(110, 92, 70)), // deck
    ([6, 7, 9, 9], rgb(110, 92, 70)), // foredeck
    ([1, 0, 5, 4], rgb(60, 50, 40)),  // keel
    ([5, 4, 8, 8], rgb(60, 50, 40)),
    ([15, 14, 11, 10], rgb(120, 112, 96)), // deckhouse front
    ([16, 17, 12, 13], rgb(120, 112, 96)), // back
    ([14, 16, 10, 12], rgb(108, 100, 86)), // port
    ([17, 15, 13, 11], rgb(108, 100, 86)), // starboard
    ([17, 16, 15, 14], rgb(90, 84, 72)),   // roof
    ([18, 19, 18, 19], rgb(80, 66, 50)),   // mast (drawn as a line)
];

// ------------------------------------------------------------------ view

struct View {
    rot: Mat,
    pos: [i32; 3],
    /// Looking direction (world, 4.12).
    fwd: [i32; 3],
    /// Daylight left at this depth, 0..4096.
    day: i32,
    /// The searchlight is on.
    lamp: bool,
}

impl View {
    /// Put a model (rotation `m`, at `at`) into the GTE: transform, and its
    /// lights (searchlight from the camera, daylight from above) in model
    /// space.
    fn model(&self, m: &Mat, at: [i32; 3]) {
        gte::set_rot(&self.rot.mul(m));
        let d = [at[0] - self.pos[0], at[1] - self.pos[1], at[2] - self.pos[2]];
        gte::set_trans(self.rot.apply(d));
        let mt = m.transpose();
        let lamp = mt.apply([-self.fwd[0], -self.fwd[1], -self.fwd[2]]);
        let up = mt.apply([0, -4096, 0]);
        gte::set_light_dirs(&Mat([lamp, up, [0, 0, 0]]));
    }

    /// The colour a lit vertex gets: base colour through the cone of the
    /// searchlight (which reaches ~110 m) and the GTE's NCDS lighting with
    /// depth cueing.
    fn shade(&self, v: &SV, n: V3, base: u32) -> u32 {
        let floor = self.day.max(400);
        let k = if self.lamp {
            let (dx, dy) = (v.x() - 160, v.y() - 112);
            let cone = (4096 - (dx * dx + dy * dy) * 4096 / (130 * 130)).max(0);
            let reach = (4096 - v.z * 4096 / 1700).max(0);
            let spot = cone * reach / 4096;
            floor + spot * (4096 - floor) / 4096
        } else {
            floor
        };
        gte::light(n, draw::scale(base, (k / 16) as u32), gte::fog(v.z, FOG_NEAR, FOG_FAR))
    }
}

/// Depth slot: 2.. (slot 1 is the porthole frame, 0 the text).
fn zslot(z: i32) -> usize {
    ((z >> 1).max(0) as usize + 2).min(ot::OT_DEPTH)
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

/// A grid of vertices (rows x cols) with normals, drawn as lit quads.
fn draw_grid(f: &mut Frame, view: &View, verts: &[V3], normals: &[V3], cols: usize, rows: core::ops::Range<usize>, color: impl Fn(usize) -> u32) {
    let mut prev_sv = [SV::default(); 21];
    let mut prev_c = [0u32; 21];
    let mut cur_sv = [SV::default(); 21];
    let mut cur_c = [0u32; 21];
    for (k, r) in rows.clone().enumerate() {
        let row = &verts[r * cols..(r + 1) * cols];
        let mut c = 0;
        while c < cols {
            let (a, b, d) = (row[c], row[(c + 1).min(cols - 1)], row[(c + 2).min(cols - 1)]);
            let s = gte::rtpt(a, b, d);
            for (i, sv) in s.iter().enumerate() {
                if c + i < cols {
                    cur_sv[c + i] = *sv;
                }
            }
            c += 3;
        }
        for c in 0..cols {
            cur_c[c] = if cur_sv[c].ok() { view.shade(&cur_sv[c], normals[r * cols + c], color(r * cols + c)) } else { 0 };
        }
        if k > 0 {
            for c in 0..cols - 1 {
                let (a, b, cc, d) = (&prev_sv[c], &prev_sv[c + 1], &cur_sv[c], &cur_sv[c + 1]);
                if !fits(&[a, b, cc, d]) || gte::nclip(a, b, cc) <= 0 {
                    continue;
                }
                let z = gte::avsz4(a, b, cc, d);
                f.quad(zslot(z), [a.xy, b.xy, cc.xy, d.xy], [prev_c[c], prev_c[c + 1], cur_c[c], cur_c[c + 1]], None);
            }
        }
        prev_sv = cur_sv;
        prev_c = cur_c;
    }
}

// ------------------------------------------------------------------ story

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Title,
    Dive,
    Ascend,
    End,
}

const INTRO: [[&[u8]; 2]; 3] = [
    [b"GULL ROCK, THE MORNING AFTER.", b""],
    [b"INES TAKES THE PETREL DOWN TO FIND", b"WHAT THE ALBATROSS'S NETS BROUGHT UP."],
    [b"STICK/D-PAD: LOOK   X: DESCEND", b"SQUARE: PHOTOGRAPH   O: LAMP"],
];

/// Things to photograph: name, the line logged when you do.
const SUBJECTS: [(&[u8], [&[u8]; 2]); 4] = [
    (b"SILVERFISH SHOAL", [b"A SHOAL OF SILVERFISH, TURNING", b"AS ONE. PHOTOGRAPHED."]),
    (b"LANTERN JELLIES", [b"LANTERN JELLIES, LIT FROM INSIDE.", b"PHOTOGRAPHED."]),
    (b"THE WRECK", [b"ON THE BOW: ALBATROSS - 1891.", b"THE SAME NAME. LOST WITH ALL HANDS."]),
    (b"THE EYE", [b"IT IS LOOKING AT THE LAMP.", b"BLOW THE BALLAST - UP, NOW!"]),
];

const JELLIES: usize = 14;
const FISH: usize = 26;
const SNOW: usize = 70;
const BODY: usize = 28;

struct Game {
    /// The end card was read: the chapter is over.
    done: bool,
    phase: Phase,
    t: u32,
    yaw: i32,
    pitch: i32,
    depth: i32,
    speed: i32,
    lamp: bool,
    photos: [bool; 4],
    flash: i32,
    msg: ([&'static [u8]; 2], u32),
    snow: [[i32; 3]; SNOW],
    jellies: [[i32; 4]; JELLIES],
    beast_t: i32,
    ping_t: u32,
    prev: u16,
    rng: u32,
    told: u32,
}

impl Game {
    fn new() -> Game {
        let mut rng = 0x1234_5678u32;
        let mut r = |n: i32| {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng % n as u32) as i32
        };
        let snow = core::array::from_fn(|_| [r(800) - 400, r(800) - 400, r(800) - 400]);
        let jellies = core::array::from_fn(|i| {
            let a = 1024 + r(1800) - 900; // within ~80 degrees of straight ahead
            let d = 200 + r(320);
            [d * cos(a) / 4096, 1700 + i as i32 * 140 + r(120), d * sin(a) / 4096, r(4096)]
        });
        Game {
            done: false,
            phase: Phase::Title,
            t: 0,
            yaw: 0,
            pitch: 0,
            depth: 40,
            speed: 0,
            lamp: true,
            photos: [false; 4],
            flash: 0,
            msg: ([&[], &[]], 0),
            snow,
            jellies,
            beast_t: -1,
            ping_t: 0,
            prev: 0,
            rng,
            told: 0,
        }
    }

    fn say(&mut self, l: [&'static [u8]; 2], frames: u32) {
        self.msg = (l, frames);
    }

    fn view(&self) -> View {
        // world -> camera: undo the yaw, then the pitch
        let rot = Mat::rot_x(-self.pitch).mul(&Mat::rot_y(-self.yaw));
        let fwd = [sin(self.yaw) * cos(self.pitch) / 4096, sin(self.pitch), cos(self.yaw) * cos(self.pitch) / 4096];
        View { rot, pos: [0, self.depth, 0], fwd, day: (4096 - self.depth * 4096 / 1700).max(0), lamp: self.lamp }
    }

    fn update(&mut self, pad: &hw::Pad) {
        let press = pad.buttons & !self.prev;
        self.prev = pad.buttons;
        self.t += 1;
        self.msg.1 = self.msg.1.saturating_sub(1);
        self.flash = (self.flash - 40).max(0);
        match self.phase {
            Phase::Title => {
                let step = (self.t / 160) as usize;
                if step < INTRO.len() {
                    self.msg = (INTRO[step], 2);
                }
                if step >= INTRO.len() || press & (btn::CROSS | btn::START) != 0 && self.t > 20 {
                    self.phase = Phase::Dive;
                    self.t = 0;
                    self.say([b"PETREL AWAY.", b""], 120);
                }
                return;
            }
            Phase::End => {
                if press & (btn::CROSS | btn::START) != 0 && self.t > 120 {
                    self.done = true;
                }
                return;
            }
            _ => {}
        }
        // looking around
        let dx = (pad.buttons & btn::RIGHT != 0) as i32 - (pad.buttons & btn::LEFT != 0) as i32;
        let dy = (pad.buttons & btn::DOWN != 0) as i32 - (pad.buttons & btn::UP != 0) as i32;
        self.yaw = (self.yaw + dx * 24 + pad.lx / 5) & 4095;
        self.pitch = (self.pitch + dy * 16 + pad.ly / 7).clamp(-700, 800);
        if press & btn::CIRCLE != 0 {
            self.lamp = !self.lamp;
        }
        match self.phase {
            Phase::Dive => {
                let want = if pad.buttons & btn::CROSS != 0 { 9 } else { 1 };
                self.speed += (want - self.speed).signum();
                self.depth = (self.depth + self.speed).min(FLOOR - 160);
                if press & btn::SQUARE != 0 {
                    self.photograph();
                }
                self.story();
            }
            Phase::Ascend => {
                self.depth -= 14 + (self.t as i32 / 30);
                if self.depth < 1200 && self.t > 200 {
                    self.phase = Phase::End;
                    self.t = 0;
                }
            }
            _ => {}
        }
        if self.beast_t >= 0 {
            self.beast_t += 1;
        }
        self.sound(pad);
        for s in self.snow.iter_mut() {
            s[1] -= 2 + self.speed / 2; // drifting past as we sink
            if s[1] < -400 {
                s[1] += 800;
            }
            if s[1] > 400 {
                s[1] -= 800;
            }
        }
    }

    fn story(&mut self) {
        let d = self.depth;
        let beats: [(i32, [&'static [u8]; 2]); 4] = [
            (800, [b"THE LAST OF THE SUNLIGHT.", b""]),
            (1600, [b"NO LIGHT NOW BUT THE LAMP.", b""]),
            (3900, [b"A SHAPE ON THE LEDGE TO PORT...", b"(LOOK LEFT AND DOWN)"]),
            (FLOOR - 200, [b"THE FLOOR. PALE CORAL, LIKE BONE.", b""]),
        ];
        for (k, &(at, l)) in beats.iter().enumerate() {
            if d >= at && self.told & (1 << k) == 0 {
                self.told |= 1 << k;
                self.say(l, 240);
            }
        }
        if d >= FLOOR - 170 && self.beast_t < 0 {
            self.beast_t = 0;
        }
        if self.beast_t == 300 {
            self.say([b"SOMETHING LARGE ON THE SONAR,", b"CIRCLING. SO VERY LARGE."], 300);
            spu::play(V_CALL, assets::CALL, 0x0800, 0x3800, 14);
        }
        if self.beast_t > 300 + 60 * 25 || (self.photos[3] && self.flash == 0) {
            self.phase = Phase::Ascend;
            self.t = 0;
        }
    }

    fn photograph(&mut self) {
        self.flash = 255;
        spu::play(V_SHUTTER, assets::SHUTTER, 0x0800, 0x2800, 8);
        let v = self.view();
        // what's in the middle of the frame, close enough and lit
        let mut best = None;
        for k in 0..4 {
            if self.photos[k] {
                continue;
            }
            if let Some(at) = self.subject_at(k) {
                gte::set_rot(&v.rot);
                let d = [at[0] - v.pos[0], at[1] - v.pos[1], at[2] - v.pos[2]];
                gte::set_trans(v.rot.apply(d));
                let s = gte::rtps(V3::new(0, 0, 0));
                if s.ok() && s.z < 1000 && (s.x() - 160).abs() < 70 && (s.y() - 112).abs() < 60 {
                    best = Some(k);
                }
            }
        }
        match best {
            Some(k) => {
                self.photos[k] = true;
                self.say(SUBJECTS[k].1, 300);
                if k == 3 {
                    spu::play(V_CALL, assets::CALL, 0x0600, 0x3FFF, 14);
                }
            }
            None => self.say([b"NOTHING IN THE FRAME.", b""], 90),
        }
    }

    /// Where photo subject `k` is now (world), if it's around.
    fn subject_at(&self, k: usize) -> Option<[i32; 3]> {
        match k {
            0 => {
                let (c, _) = self.shoal_centre();
                ((self.depth - SHOAL_DEPTH).abs() < 700).then_some(c)
            }
            1 => self.jellies.iter().map(|j| [j[0], j[1], j[2]]).min_by_key(|j| (j[1] - self.depth).abs() + (j[0].abs() + j[2].abs()) / 2),
            2 => Some([WRECK_AT[0], WRECK_AT[1] - 60, WRECK_AT[2]]),
            _ => (self.beast_t > 300).then(|| self.beast(0).0),
        }
    }

    fn shoal_centre(&self) -> ([i32; 3], i32) {
        let a = self.t as i32 * 7;
        ([220 * cos(a) / 4096, SHOAL_DEPTH + 60 * sin(a * 2) / 4096, 480 + 160 * sin(a) / 4096], a)
    }

    /// Segment `i` of the creature: position and radius.
    fn beast(&self, i: usize) -> ([i32; 3], i32) {
        let a = self.beast_t * 3 - i as i32 * 46;
        let r = 760 + 160 * sin(a / 3) / 4096;
        let y = FLOOR - 230 + 120 * sin(a / 2 + i as i32 * 90) / 4096;
        let radius = match i {
            0 => 70,
            1..=3 => 110 + i as i32 * 20,
            _ => (180 - (i as i32 - 4) * 6).max(30),
        };
        ([r * cos(a) / 4096, y, r * sin(a) / 4096], radius)
    }

    fn sound(&mut self, pad: &hw::Pad) {
        let deep = (self.depth / 30).min(0x1800) as u16;
        spu::set(V_HUM, 0x0800, 0x0800 + deep, 0x0800 + deep);
        let sinking = (self.phase == Phase::Dive && (pad.buttons & btn::CROSS != 0)) || self.phase == Phase::Ascend;
        let b = if sinking { 0x1800 } else { 0x0300 };
        spu::set(V_BUBBLES, if self.phase == Phase::Ascend { 0x0A00 } else { 0x0700 }, b, b);
        let period = if self.beast_t > 300 { 70 } else { 260 };
        if self.t >= self.ping_t {
            self.ping_t = self.t + period;
            spu::play(V_PING, assets::PING, 0x0800, 0x1400, 10);
        }
    }

    // -------------------------------------------------------------- drawing

    fn draw(&self, f: &mut Frame) {
        let v = self.view();
        // the water: its colour is also the far colour things fade into
        let day = v.day;
        let water = |k: i32| rgb((2 + 12 * k / 4096) as u32, (6 + 46 * k / 4096) as u32, (12 + 58 * k / 4096) as u32);
        let (top, bottom) = (water((day + 400).min(4096)), water(day));
        let wc = water(day);
        gte::set_far_color((wc & 0xFF) as i32, ((wc >> 8) & 0xFF) as i32, (wc >> 16) as i32);
        gte::set_ambient(6 + 20 * day / 4096, 10 + 40 * day / 4096, 18 + 50 * day / 4096);
        let s = day;
        // the lamp overdrives a little (NCDS allows light up to ~2x)
        gte::set_light_colors(&Mat([[6200, 1400 * s / 4096, 0], [5800, 3000 * s / 4096, 0], [4800, 3600 * s / 4096, 0]]));
        f.quad(ot::OT_BACK, [draw::xy(0, 0), draw::xy(320, 0), draw::xy(0, 240), draw::xy(320, 240)], [top, top, bottom, bottom], None);

        // the cliff, the floor
        v.model(&Mat::IDENTITY, [0, 0, 0]);
        let wall = unsafe { &*core::ptr::addr_of!(WALL) };
        let wall_n = unsafe { &*core::ptr::addr_of!(WALL_N) };
        let r0 = ((self.depth - 1000) / 100).max(0) as usize;
        let r1 = ((self.depth + 1100) / 100 + 1).min(WALL_ROWS as i32) as usize;
        if r0 + 1 < r1 {
            draw_grid(f, &v, wall, wall_n, WALL_COLS, r0..r1, |i| {
                // strata: bands of lighter and darker rock down the cliff
                let h = (hash(i as i32, 7) & 31) as u32;
                let band = [0u32, 26, 10, 36, 4][(i / WALL_COLS / 3) % 5];
                rgb(92 + h + band, 86 + h + band, 76 + h / 2 + band / 2)
            });
        }
        if self.depth > FLOOR - 1600 {
            let fl = unsafe { &*core::ptr::addr_of!(FLOOR_V) };
            let fl_n = unsafe { &*core::ptr::addr_of!(FLOOR_NV) };
            draw_grid(f, &v, fl, fl_n, FLOOR_N, 0..FLOOR_N, |i| {
                let h = (hash(i as i32, 3) & 31) as u32;
                rgb(150 + h, 142 + h, 120 + h)
            });
            self.draw_coral(f, &v);
        }
        if (self.depth - WRECK_AT[1]).abs() < 1400 {
            self.draw_wreck(f, &v);
        }
        if (self.depth - SHOAL_DEPTH).abs() < 1200 {
            self.draw_shoal(f, &v);
        }
        if self.beast_t >= 0 {
            self.draw_beast(f, &v);
        }
        self.draw_jellies(f, &v);
        self.draw_snow(f, &v);
        if self.lamp {
            // the beam in the water
            f.glow(3, 160, 112, 110, rgb(22, 24, 20));
        }
        self.draw_porthole(f);
        self.draw_text(f);
        self.draw_overlays(f);
    }

    fn draw_coral(&self, f: &mut Frame, v: &View) {
        for k in 0..30 {
            let (x, z) = ((hash(k, 1) % 1800) - 900, (hash(k, 2) % 1800) - 900);
            let h = 160 + hash(k, 3) % 300;
            v.model(&Mat::rot_y(hash(k, 4)), [x, FLOOR - 40, z]);
            let pts = [V3::new(0, -h, 0), V3::new(-30, 0, -30), V3::new(30, 0, -30), V3::new(0, 0, 40)];
            let s = gte::rtpt(pts[1], pts[2], pts[3]);
            let tip = gte::rtps(pts[0]);
            let col = rgb(235, 228, 205);
            for (a, b) in [(0usize, 1usize), (1, 2), (2, 0)] {
                let (pa, pb) = (&s[a], &s[b]);
                // (this winding is counter-clockwise when facing us)
                if !fits(&[&tip, pa, pb]) || gte::nclip(&tip, pa, pb) >= 0 {
                    continue;
                }
                let n = gte::normalize([
                    (pts[a + 1].x as i32 + pts[b + 1].x as i32) / 2,
                    -40,
                    (pts[a + 1].z as i32 + pts[b + 1].z as i32) / 2,
                ]);
                let z = gte::avsz3(&tip, pa, pb);
                f.tri(zslot(z), [tip.xy, pa.xy, pb.xy], [v.shade(&tip, n, col), v.shade(pa, n, col), v.shade(pb, n, col)], None);
            }
        }
    }

    fn draw_wreck(&self, f: &mut Frame, v: &View) {
        // lying on the ledge, heeled over and down by the bow
        // the ledge it came to rest on: a slab of rock out from the cliff
        v.model(&Mat::IDENTITY, [WRECK_AT[0], WRECK_AT[1] + 20, WRECK_AT[2]]);
        let ledge = [V3::new(-260, -30, -340), V3::new(220, 10, -300), V3::new(-300, 30, 330), V3::new(200, 0, 360)];
        let l = gte::rtpt(ledge[0], ledge[1], ledge[2]);
        let l3 = gte::rtps(ledge[3]);
        if fits(&[&l[0], &l[1], &l[2], &l3]) {
            let n = gte::normalize([0, -4096, 0]);
            let rock = rgb(104, 98, 88);
            let z = gte::avsz4(&l[0], &l[1], &l[2], &l3) + 8; // under the hull
            f.quad(zslot(z), [l[0].xy, l[1].xy, l[2].xy, l3.xy], [v.shade(&l[0], n, rock), v.shade(&l[1], n, rock), v.shade(&l[2], n, rock), v.shade(&l3, n, rock)], None);
        }
        let m = Mat::rot_y(1300).mul(&Mat::rot_z(330)).mul(&Mat::rot_x(-120));
        v.model(&m, WRECK_AT);
        let mut s = [SV::default(); 21];
        let mut i = 0;
        while i < HULL.len() {
            let r = gte::rtpt(HULL[i], HULL[(i + 1).min(HULL.len() - 1)], HULL[(i + 2).min(HULL.len() - 1)]);
            for k in 0..3 {
                if i + k < HULL.len() {
                    s[i + k] = r[k];
                }
            }
            i += 3;
        }
        for &(q, col) in HULL_FACES.iter() {
            let (a, b, c, d) = (&s[q[0]], &s[q[1]], &s[q[2]], &s[q[3]]);
            if q[0] == q[2] {
                // the mast: a thin quad between two points
                if fits(&[a, b]) {
                    let w = (300 / a.z.max(1)).clamp(1, 4);
                    let n = gte::normalize([1, -1, 1]);
                    let ca = v.shade(a, n, col);
                    let cb = v.shade(b, n, col);
                    let z = (a.z + b.z) / 2;
                    let o = |p: &SV, dx: i32| draw::xy(p.x() + dx, p.y());
                    f.quad(zslot(z), [o(a, -w), o(a, w), o(b, -w), o(b, w)], [ca, ca, cb, cb], None);
                }
                continue;
            }
            // faces wind so (b-a)x(c-a) points out: then NCLIP < 0 faces us
            if !fits(&[a, b, c, d]) || gte::nclip(a, b, c) >= 0 {
                continue;
            }
            // flat normal from the model-space face
            let p = |k: usize| [HULL[q[k]].x as i32, HULL[q[k]].y as i32, HULL[q[k]].z as i32];
            let (p0, p1, p2) = (p(0), p(1), p(2));
            let (e1, e2) = ([p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]], [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]]);
            let n = gte::normalize([e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]]);
            let z = gte::avsz4(a, b, c, d);
            let cs = [v.shade(a, n, col), v.shade(b, n, col), v.shade(c, n, col), v.shade(d, n, col)];
            if q[2] == q[3] {
                f.tri(zslot(z), [a.xy, b.xy, c.xy], [cs[0], cs[1], cs[2]], None);
            } else {
                f.quad(zslot(z), [a.xy, b.xy, c.xy, d.xy], cs, None);
            }
        }
    }

    fn draw_shoal(&self, f: &mut Frame, v: &View) {
        let (c, a) = self.shoal_centre();
        for i in 0..FISH {
            let k = i as i32;
            let off = [(hash(k, 9) % 240) - 120, (hash(k, 10) % 120) - 60, (hash(k, 11) % 240) - 120];
            let wob = sin(self.t as i32 * 40 + k * 300) / 200;
            let heading = a + 1024 + wob;
            let at = [c[0] + off[0] + off[2] * sin(a) / 4096, c[1] + off[1] + wob / 2, c[2] + off[2] * cos(a) / 4096];
            v.model(&Mat::rot_y(heading), at);
            let flick = sin(self.t as i32 * 300 + k * 700) / 400;
            // nose, back, belly, tail fork
            let s = gte::rtpt(V3::new(0, 0, 44), V3::new(0, -15, -8), V3::new(0, 12, -8));
            let t = gte::rtps(V3::new(flick * 2, 0, -44));
            if !fits(&[&s[0], &s[1], &s[2], &t]) {
                continue;
            }
            // a flat fish: light the side we see
            let side = if gte::nclip(&s[0], &s[1], &s[2]) > 0 { 3550 } else { -3550 };
            let n = V3::new(side, -2048, 0); // and catching the light from above
            let silver = rgb(170, 180, 190);
            let cs = [v.shade(&s[0], n, silver), v.shade(&s[1], n, rgb(90, 110, 130)), v.shade(&s[2], n, silver)];
            let z = zslot(gte::avsz3(&s[0], &s[1], &s[2]));
            f.tri(z, [s[0].xy, s[1].xy, s[2].xy], cs, None);
            f.tri(z, [t.xy, s[1].xy, s[2].xy], [cs[1], cs[1], cs[2]], None);
        }
    }

    fn draw_jellies(&self, f: &mut Frame, v: &View) {
        gte::set_rot(&v.rot);
        for j in &self.jellies {
            if (j[1] - self.depth).abs() > 900 {
                continue;
            }
            let pulse = sin(self.t as i32 * 30 + j[3]);
            let at = [j[0], j[1] + pulse / 200, j[2]];
            let d = [at[0] - v.pos[0], at[1] - v.pos[1], at[2] - v.pos[2]];
            gte::set_trans(v.rot.apply(d));
            let s = gte::rtps(V3::new(0, 0, 0));
            if !s.ok() {
                continue;
            }
            let r = (8000 / s.z).clamp(3, 70) * (4096 + pulse / 4) / 4096;
            let fade = (4096 - gte::fog(s.z, 300, 1600)) as u32;
            let col = draw::scale(if j[3] & 1 == 0 { rgb(120, 60, 160) } else { rgb(50, 140, 160) }, fade / 16);
            f.glow(zslot(s.z), s.x(), s.y(), r, col);
            f.glow(zslot(s.z), s.x(), s.y() - r / 4, r / 3, draw::scale(rgb(220, 220, 255), fade / 16));
            for k in -1..=1 {
                let (x0, y0) = (s.x() + k * r / 3, s.y() + r / 3);
                let sway = sin(self.t as i32 * 20 + k * 900 + j[3]) * r / 4096 / 2;
                f.tri(zslot(s.z) + 1, [draw::xy(x0 - 1, y0), draw::xy(x0 + 1, y0), draw::xy(x0 + sway, y0 + r * 2)], [col, col, 0], Some(ST_ADD));
            }
        }
    }

    fn draw_snow(&self, f: &mut Frame, v: &View) {
        gte::set_rot(&v.rot);
        gte::set_trans([0, 0, 0]);
        for p in &self.snow {
            let s = gte::rtps(V3::new(p[0], p[1], p[2]));
            if s.ok() && s.x() >= 0 && s.x() < 320 && s.y() >= 0 && s.y() < 240 {
                let k = (4096 - gte::fog(s.z, 50, 450)) as u32 / 40;
                f.rect(zslot(s.z), s.x(), s.y(), 1 + (s.z < 150) as i32, 1, rgb(k, k, k), Some(ST_ADD));
            }
        }
    }

    fn draw_beast(&self, f: &mut Frame, v: &View) {
        // rings of six around a spine, joined into a long body
        v.model(&Mat::IDENTITY, [0, 0, 0]);
        let mut prev: Option<([SV; 6], [u32; 6])> = None;
        for i in 0..BODY {
            let (c, r) = self.beast(i);
            let (next, _) = self.beast((i + 1).min(BODY - 1));
            let dir = gte::normalize([next[0] - c[0], next[1] - c[1], next[2] - c[2]]);
            // a side vector across the body (horizontal) and up
            let side = gte::normalize([-(dir.z as i32), 0, dir.x as i32]);
            let mut ring = [SV::default(); 6];
            let mut cols = [0u32; 6];
            for k in 0..6 {
                let a = k as i32 * 4096 / 6;
                let (ca, sa) = (cos(a), sin(a));
                let n = [side.x as i32 * ca / 4096, sa, side.z as i32 * ca / 4096];
                let p = V3::new(c[0] + n[0] * r / 4096, c[1] + n[1] * r / 4096, c[2] + n[2] * r / 4096);
                ring[k] = gte::rtps(p);
                cols[k] = if ring[k].ok() { v.shade(&ring[k], gte::normalize(n), rgb(70, 74, 80)) } else { 0 };
            }
            if let Some((pr, pc)) = prev {
                for k in 0..6 {
                    let k2 = (k + 1) % 6;
                    let (a, b, cc, d) = (&pr[k], &pr[k2], &ring[k], &ring[k2]);
                    if !fits(&[a, b, cc, d]) {
                        continue;
                    }
                    let z = gte::avsz4(a, b, cc, d);
                    f.quad(zslot(z), [a.xy, b.xy, cc.xy, d.xy], [pc[k], pc[k2], cols[k], cols[k2]], None);
                }
            }
            // glowing spots along the flank, and the eye
            gte::set_trans(v.rot.apply([c[0] - v.pos[0], c[1] - v.pos[1], c[2] - v.pos[2]]));
            let centre = gte::rtps(V3::new(0, -r * 3 / 4, 0));
            v.model(&Mat::IDENTITY, [0, 0, 0]);
            if centre.ok() && (i == 0 || i % 3 == 1) {
                let fade = (4096 - gte::fog(centre.z, 600, 2600)) as u32;
                let (rad, col) = if i == 0 { ((6000 / centre.z).clamp(2, 30), rgb(255, 230, 140)) } else { ((2400 / centre.z).clamp(1, 10), rgb(60, 200, 255)) };
                f.glow(zslot(centre.z) - 1, centre.x(), centre.y(), rad, draw::scale(col, fade / 16));
            }
            prev = Some((ring, cols));
        }
    }

    fn draw_porthole(&self, f: &mut Frame) {
        // a brass ring round a round window; black beyond
        let (cx, cy, r) = (160, 112, 112);
        let n = 24;
        for k in 0..n {
            let (a0, a1) = (k * 4096 / n, (k + 1) * 4096 / n);
            let p = |a: i32, rad: i32| draw::xy(cx + rad * cos(a) / 4096, cy + rad * sin(a) / 4096);
            let brass = rgb(110 + (40 * sin(a0 + 3000) / 4096 + 40) as u32 / 2, 80, 40);
            f.quad(1, [p(a0, r), p(a1, r), p(a0, r + 10), p(a1, r + 10)], [brass, brass, rgb(50, 36, 18), rgb(50, 36, 18)], None);
            f.quad(1, [p(a0, r + 10), p(a1, r + 10), p(a0, 400), p(a1, 400)], [rgb(16, 14, 12); 4], None);
        }
        // rivets
        for k in 0..12 {
            let a = k * 4096 / 12;
            f.rect(1, cx + (r + 5) * cos(a) / 4096 - 1, cy + (r + 5) * sin(a) / 4096 - 1, 3, 3, rgb(200, 160, 90), None);
        }
    }

    /// Camera flash and fades: over the porthole, under the text. (Slot 0
    /// runs after slot 1; within a slot the last-linked packet runs first,
    /// so these go in after the text.)
    fn draw_overlays(&self, f: &mut Frame) {
        if self.flash > 0 {
            let k = self.flash as u32;
            f.rect(0, 0, 0, 320, 240, rgb(k, k, k), Some(ST_ADD));
        }
        if self.phase == Phase::End || self.phase == Phase::Title && self.t < 60 {
            let k = if self.phase == Phase::End { (self.t * 4).min(255) } else { 255 - self.t * 4 };
            f.rect(0, 0, 0, 320, 240, rgb(k, k, k), Some(ST_SUB));
        }
    }

    fn draw_text(&self, f: &mut Frame) {
        let ink = rgb(240, 225, 190);
        if self.phase == Phase::End {
            if self.t > 60 {
                f.text_c(90, b"INES SURFACED AT 6:12 WITH", ink);
                let n = self.photos.iter().filter(|&&p| p).count();
                let mut l = *b"0 PHOTOGRAPHS.";
                l[0] = b'0' + n as u8;
                f.text_c(104, &l, ink);
                if self.photos[3] {
                    f.text_c(122, b"NOBODY BELIEVED THE LAST ONE.", rgb(150, 230, 255));
                }
                f.text_c(150, b"X: GO ON", rgb(160, 150, 140));
            }
            return;
        }
        if self.msg.1 > 0 {
            f.text_c(196, self.msg.0[0], ink);
            f.text_c(208, self.msg.0[1], ink);
        }
        if self.phase == Phase::Title {
            f.text_c(40, b"THE DESCENT", rgb(255, 200, 120));
            return;
        }
        // depth and photos on the brass
        let m = self.depth / 10;
        let mut d = *b"DEPTH 000M";
        d[6] = b'0' + (m / 100 % 10) as u8;
        d[7] = b'0' + (m / 10 % 10) as u8;
        d[8] = b'0' + (m % 10) as u8;
        f.text(4, 4, &d, rgb(255, 210, 140));
        let mut p = *b"PHOTOS 0/4";
        p[7] = b'0' + self.photos.iter().filter(|&&x| x).count() as u8;
        f.text(316 - 80, 4, &p, rgb(255, 210, 140));
        if !self.lamp {
            f.text(4, 228, b"LAMP OFF", rgb(150, 150, 150));
        }
    }
}

const V_HUM: usize = 0;
const V_BUBBLES: usize = 1;
const V_PING: usize = 2;
const V_SHUTTER: usize = 3;
const V_CALL: usize = 4;

/// Play the chapter; returns when it's over.
pub fn run() {
    hw::init();
    draw::init(640, 480);
    gte::set_screen(160, 112, 200);
    build_world();
    spu::init(&SOUNDS.0);
    spu::reverb((1 << V_PING) | (1 << V_CALL) | (1 << V_SHUTTER), 0x3000);
    spu::play(V_HUM, assets::HUM, 0x0800, 0x0800, 10);
    spu::play(V_BUBBLES, assets::BUBBLES, 0x0700, 0x0300, 10);

    let mut game = Game::new();
    let mut frame = Frame::new(10);
    let mut buf = 0;
    let mut first = true;
    let mut flip = hw::lines();
    while !game.done {
        let pad = hw::read_pad();
        game.update(&pad);
        game.rng = game.rng.wrapping_mul(1_103_515_245).wrapping_add(12345);
        frame.begin(buf);
        game.draw(&mut frame);
        hw::draw_sync();
        // 30 fps: flip on the first vblank at least two frames after the last
        while hw::lines().wrapping_sub(flip) & 0xFFFF < 2 * 263 - 40 {}
        hw::vsync();
        flip = hw::lines();
        // show the frame drawn last time while this one draws
        hw::display_at((buf as u32 ^ 1) * 240);
        if first {
            hw::display_on(true);
            first = false;
        }
        frame.send();
        buf ^= 1;
        // one game step per video frame keeps time when we flip at 30 fps
        game.update(&pad);
    }
}
