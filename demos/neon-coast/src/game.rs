//! Game logic: the story, courier jobs, heat and police pursuits, camera,
//! HUD, title. Original setting and characters: Rosa and Milo, a couple
//! with a debt, pull one last job in the sunny, crooked city of Neon Coast,
//! with half the town filming them on its phones.

use crate::car::{self, Car, Input, Kind, FX};
use crate::gfx::{self, Frame, ST_ADD, ST_HALF};
use crate::gte::{self, SV, V3};
use psx_rt::hw::{btn, Pad};
use crate::math::{self, lerp_rgb, rgb, scale_rgb, Rng};
use crate::audio::{self, Audio};
use crate::radio::{self, STATIONS};
use crate::person::{self, Person};
use crate::save;
use crate::sky;
use crate::world::{self, View, CELL, LAND_MAX, LAND_MIN, N};

const CIVS: usize = 14;
const COPS: usize = 4;
const PEDS: usize = 16;

/// The 24/7 stores: their blocks (the door is on the front building).
const STORE_BLOCKS: [(i32, i32); 4] = [(2, 2), (6, 3), (3, 7), (7, 7)];
const STORE_SHUT: u32 = 30 * 150; // ticks a robbed store stays closed

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Title,
    Play,
    Paused,
    /// The story's last card, over the city; then free driving.
    Ending,
    /// Doc's garage: repairs and upgrades (the game waits).
    Garage,
}

type Line = (u32, &'static [u8], &'static [u8]);

/// A story mission: get to `pickup`, then to `drop` (in time if `secs`,
/// with the police shaken off if `clean`).
struct Mission {
    title: &'static [u8],
    pickup: (i32, &'static [u8]),
    drop: (i32, &'static [u8]),
    intro: [Line; 3],
    got: [Line; 2],
    /// Heat on the pickup (the alarm goes off, ...).
    heat: i32,
    secs: i32,
    clean: bool,
    done: [Line; 2],
    pay: i32,
    /// The hour it starts (the story keeps its own clock).
    hour: i32,
    /// Views the mission brings (the city films the chase).
    views: u32,
    /// The pickup is a car to steal (a sports car, parked there): driving
    /// any Coaster GT does it.
    steal: bool,
}

/// Places on the map: intersection (i, j) packed as i * 16 + j.
const fn at(i: i32, j: i32) -> i32 {
    i * 16 + j
}

const STORY: [Mission; 5] = [
    Mission {
        title: b"1. OUT",
        pickup: (at(1, 9), b"COUNTY LOCKUP"),
        drop: (at(8, 7), b"PALMS MOTEL"),
        intro: [
            (MILO, b"THREE YEARS. THEY LET HER", b"OUT AT SIX. DON'T BE LATE."),
            (MILO, b"COUNTY LOCKUP. YELLOW BEAM.", b""),
            (MILO, b"", b""),
        ],
        got: [(ROSA, b"YOU KEPT THE CAR. AND THE", b"HAIR. I'M NOT SURE ABOUT EITHER."), (MILO, b"MISSED YOU TOO. MOTEL?", b"")],
        heat: 0,
        secs: 0,
        clean: false,
        done: [(ROSA, b"WE OWE GATOR GUS TWENTY", b"GRAND. HE WANTS IT BY FRIDAY."), (ROSA, b"ONE LAST JOB, MILO.", b"THEN WE'RE GONE. FOR GOOD.")],
        pay: 0,
        hour: 6,
        views: 0,
        steal: false,
    },
    Mission {
        title: b"2. WHEELS",
        pickup: (at(9, 5), b"SUNSET HOTEL VALET"),
        drop: (at(9, 1), b"DOC'S GARAGE"),
        intro: [
            (ROSA, b"THE BANK JOB NEEDS A FAST CAR.", b"NOT THIS ONE."),
            (MILO, b"HEY. SHE HAS FEELINGS.", b""),
            (ROSA, b"A COASTER GT IS SITTING AT THE", b"SUNSET HOTEL VALET. GO GET IT."),
        ],
        got: [(MILO, b"OH, SHE'S BEAUTIFUL. AND", b"THE VALET'S CALLING THE COPS."), (ROSA, b"DOC'S GARAGE. HE'LL SWAP", b"THE PLATES.")],
        heat: 1,
        secs: 0,
        clean: false,
        done: [(ROSA, b"CORAL BANK. THE VAULT'S ON A", b"TIMER AT SUNSET. WE'LL BE THERE."), (MILO, b"ROMANTIC.", b"")],
        pay: 0,
        hour: 13,
        views: 0,
        steal: true,
    },
    Mission {
        title: b"3. THE SCORE",
        pickup: (at(5, 5), b"CORAL BANK"),
        drop: (at(0, 2), b"BOATHOUSE"),
        intro: [
            (ROSA, b"IN AND OUT. NOBODY GETS", b"HURT. NOBODY GETS FAMOUS."),
            (MILO, b"CORAL BANK, DOWNTOWN.", b""),
            (MILO, b"", b""),
        ],
        got: [(ROSA, b"SILENT ALARM! THEY'RE COMING.", b"LOSE THEM, THEN THE BOATHOUSE."), (MILO, b"SMILE, BABE. WE'RE ON CAMERA.", b"")],
        heat: 3,
        secs: 0,
        clean: true,
        done: [(ROSA, b"WE DID IT. WE ACTUALLY", b"DID IT."), (MILO, b"I THINK I LEFT MY SUNGLASSES", b"IN THE VAULT.")],
        pay: 18000,
        hour: 18,
        views: 2_000_000,
        steal: false,
    },
    Mission {
        title: b"4. GONE VIRAL",
        pickup: (at(2, 6), b"CHANNEL 9"),
        drop: (at(0, 2), b"BOATHOUSE"),
        intro: [
            (ROSA, b"A TOURIST FILMED THE CHASE.", b"TWO MILLION VIEWS. AND COUNTING."),
            (ROSA, b"CHANNEL 9 HAS THE FULL TAPE", b"FOR THE SIX O'CLOCK NEWS."),
            (MILO, b"IS MY GOOD SIDE IN IT?", b"I'LL GO GET IT."),
        ],
        got: [(MILO, b"GOT THE TAPE. THE INTERN", b"ASKED FOR AN AUTOGRAPH."), (ROSA, b"BACK HERE BEFORE THE", b"NEWS STARTS!")],
        heat: 1,
        secs: 70,
        clean: false,
        done: [(ROSA, b"THE TAPE'S IN THE BAY.", b"NOW WE PAY GUS."), (MILO, b"AND THEN?", b"")],
        pay: 2000,
        hour: 17,
        views: 0,
        steal: false,
    },
    Mission {
        title: b"5. SQUARE",
        pickup: (at(10, 9), b"GATOR GUS'S MARINA"),
        drop: (at(5, 0), b"THE CAUSEWAY"),
        intro: [
            (ROSA, b"AND THEN WE DRIVE TILL THE", b"ROAD RUNS OUT."),
            (ROSA, b"GUS IS AT THE MARINA.", b"BRING THE BAG."),
            (MILO, b"", b""),
        ],
        got: [(ROSA, b"GUS TOOK THE MONEY AND CALLED", b"THE COPS! THAT LIZARD!"), (MILO, b"HOLD ON. THE CAUSEWAY'S THE", b"ONLY WAY OUT. SHAKE THEM FIRST.")],
        heat: 4,
        secs: 0,
        clean: true,
        done: [(MILO, b"", b""), (MILO, b"", b"")],
        pay: 0,
        hour: 21,
        views: 1_000_000,
        steal: false,
    },
];

/// Doc's garage (the one from mission 2): repairs and upgrades.
const GARAGE: i32 = at(9, 1);
const REPAIR: i32 = 500;
const UPGRADES: [(&[u8], [i32; 3]); 3] = [(b"ENGINE", [1500, 3000, 6000]), (b"TYRES", [1000, 2000, 4000]), (b"ARMOUR", [1000, 2500, 5000])];
/// Views that bring a sponsor's money: (views, dollars).
const DEALS: [(u32, i32); 4] = [(10_000, 500), (100_000, 2000), (1_000_000, 5000), (10_000_000, 10_000)];

const ENDING: [&[u8]; 6] = [
    b"THEY CROSSED THE CAUSEWAY WITH",
    b"THE TOP DOWN, A FULL TANK, NO DEBTS",
    b"AND FOUR MILLION VIEWS.",
    b"",
    b"NOBODY EVER FOUND THE SUNGLASSES.",
    b"X: KEEP DRIVING",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Pickup,
    Deliver,
}

pub struct Game {
    mode: Mode,
    rng: Rng,
    pub view: View,
    player: Car,
    cars: [Car; CIVS + COPS],
    prev_buttons: u16,
    frame: u32,
    tod: i32, // hours * 256
    cam_mode: u32,
    cam_yaw: i32,
    cam_dist: i32,
    shake: i32,
    cash: i32,
    heat: i32, // 0..5
    heat_timer: i32,
    hit_cooldown: i32,
    busted_timer: i32,
    job: Job,
    job_n: u32,
    hot: bool,
    marker: (i32, i32),
    timer: i32, // frames
    msg: [&'static [u8]; 2],
    msg_who: u32,
    msg_timer: i32,
    queue: [Line; 4],
    queued: usize,
    /// Story mission (STORY.len(): the story is over, free driving), and
    /// the frame its next step starts (0: none waiting).
    story: usize,
    next_at: u32,
    /// The deliver needs the police shaken off first.
    clean: bool,
    place: &'static [u8],
    /// People filming you: drifts and chases.
    views: u32,
    end_t: i32,
    won: bool,
    /// Car condition 0-100, upgrades (engine, tyres, armour), garage menu.
    hp: i32,
    up: [u8; 3],
    sel: usize,
    garage_armed: bool,
    deals: u8,
    /// None: no memory card. The saved game, if any, for the title.
    card: Option<Option<save::Save>>,
    title_sel: usize,
    audio: Audio,
    /// Out of the car: Milo on foot, and the people on the sidewalks.
    on_foot: bool,
    me: Person,
    peds: [Person; PEDS],
    /// The paint of the car being driven (before damage).
    car_color: u32,
    post: (&'static [u8], &'static [u8]),
    post_t: i32,
    /// The car a mission wants stolen (its slot), kept from recycling.
    target: Option<usize>,
    /// The police helicopter: up, position (world * FX), spotlight lag.
    heli: (bool, i32, i32),
    /// The stores' doors (world), the tick each reopens, and the hold-up.
    stores: [Option<(i32, i32)>; 4],
    shut: [u32; 4],
    rob_t: i32,
    /// The name of the car just got into, shown for a moment.
    caption: (&'static [u8], i32),
    /// The station/song caption's time left, and the song last announced.
    radio_popup: i32,
    song_seen: (usize, u32),
    cash_seen: i32,
    big: Option<(&'static [u8], u32)>,
    big_timer: i32,
    pub perf_polys: u32,
    pub perf_vbl: u32,
    /// Draw distance (0..256), eased down when frames run long and back up
    /// when there's time to spare: the fog hides where the city ends.
    detail: i32,
    /// CLUT parameters for this frame (uploaded once the GPU is idle).
    pub clut: (i32, i32, u32),
    pub phase: [u32; 4],
}

const ROSA: u32 = 0;
const MILO: u32 = 1;

impl Game {
    pub fn new() -> Game {
        let mut g = Game {
            mode: Mode::Title,
            rng: Rng(0x1234_5678),
            view: View::new(),
            player: Car::empty(),
            cars: [Car::empty(); CIVS + COPS],
            prev_buttons: 0,
            frame: 0,
            tod: 18 * 256,
            cam_mode: 0,
            cam_yaw: 0,
            cam_dist: 0,
            shake: 0,
            cash: 250,
            heat: 0,
            heat_timer: 0,
            hit_cooldown: 0,
            busted_timer: 0,
            job: Job::Pickup,
            job_n: 0,
            hot: false,
            marker: (0, 0),
            timer: 0,
            msg: [b"", b""],
            msg_who: ROSA,
            msg_timer: 0,
            queue: [(0, b"", b""); 4],
            queued: 0,
            story: 0,
            next_at: 0,
            clean: false,
            place: b"",
            views: 0,
            end_t: 0,
            won: false,
            hp: 100,
            up: [0; 3],
            sel: 0,
            garage_armed: true,
            deals: 0,
            card: save::load(),
            title_sel: 0,
            audio: Audio::new(),
            on_foot: false,
            me: Person::empty(),
            peds: [Person::empty(); PEDS],
            car_color: rgb(255, 60, 150),
            post: (b"", b""),
            post_t: 0,
            target: None,
            heli: (false, 0, 0),
            stores: [None; 4],
            shut: [0; 4],
            rob_t: 0,
            caption: (b"", 0),
            radio_popup: 0,
            song_seen: (0, 0),
            cash_seen: 250,
            big: None,
            big_timer: 0,
            perf_polys: 0,
            perf_vbl: 0,
            detail: 256,
            clut: (256, 0, 0),
            phase: [0; 4],
        };
        g.player.kind = Kind::Player;
        g.player.active = true;
        g.player.color = rgb(255, 60, 150);
        g.reset_player();
        for k in 0..CIVS {
            car::spawn_civilian(&mut g.cars[k], &mut g.rng);
        }
        // each store's door: in front of its block's front building
        for (k, &(i, j)) in STORE_BLOCKS.iter().enumerate() {
            if let Some(b) = world::block(i, j) {
                if let Some(bl) = b.b[..b.nb as usize].iter().min_by_key(|bl| bl.z0) {
                    g.stores[k] = Some((i * CELL + (bl.x0 as i32 + bl.x1 as i32) / 2, j * CELL + bl.z0 as i32 - 26));
                }
            }
        }
        g
    }

    fn reset_player(&mut self) {
        self.on_foot = false;
        self.me.active = false;
        let c = &mut self.player;
        c.x = (5 * CELL + 64) * FX;
        c.z = (4 * CELL + 300) * FX;
        c.vx = 0;
        c.vz = 0;
        c.yaw = 0;
        c.draw_yaw = 0;
        self.cam_yaw = 0;
    }

    fn say(&mut self, who: u32, a: &'static [u8], b: &'static [u8]) {
        self.msg = [a, b];
        self.msg_who = who;
        // long enough to read: 2 s and a bit per letter, at most 5 s
        self.msg_timer = (60 + 2 * (a.len() + b.len()) as i32).min(150);
    }

    /// Say `l` after what's being said (blank lines are skipped).
    fn queue(&mut self, l: Line) {
        if !l.1.is_empty() && self.queued < self.queue.len() {
            self.queue[self.queued] = l;
            self.queued += 1;
        }
    }

    fn lines(&mut self, ls: &[Line]) {
        for &l in ls {
            self.queue(l);
        }
    }

    /// Where Milo is: in the car or on foot.
    fn pos(&self) -> (i32, i32) {
        if self.on_foot { (self.me.wx(), self.me.wz()) } else { (self.player.wx(), self.player.wz()) }
    }

    /// Out of the car, onto the driver's side.
    fn get_out(&mut self) {
        let c = &self.player;
        let (s, co) = (math::sin(c.yaw), math::cos(c.yaw));
        // the driver's side is the left
        let (x, z) = (c.wx() - ((co * 64) >> 12), c.wz() + ((s * 64) >> 12));
        let (x, z, _) = world::collide(x, z, 14);
        self.me = Person::player(x * FX, z * FX, c.yaw);
        self.on_foot = true;
    }

    /// The car Milo could get into: None (the player's own), Some(k), or
    /// no car near (Err).
    fn car_near(&self) -> Result<Option<usize>, ()> {
        let (px, pz) = self.pos();
        let dist = |c: &Car| if c.active { math::len2(c.wx() - px, c.wz() - pz) } else { i32::MAX };
        // the nearest car in reach: his own, or someone else's
        let mut best = (dist(&self.player), None);
        for (k, c) in self.cars.iter().enumerate() {
            let d = dist(c);
            if d < best.0 {
                best = (d, Some(k));
            }
        }
        if best.0 < 120 { Ok(best.1) } else { Err(()) }
    }

    /// Into the car nearby: his own, or anyone's (the driver runs, and the
    /// police take an interest if they saw it).
    fn get_in(&mut self) {
        let Ok(which) = self.car_near() else { return };
        if let Some(k) = which {
            let was = self.cars[k].kind;
            let cop = self.cars[k].cop_look && was == Kind::Police;
            let mut stolen = self.cars[k];
            let mut left = self.player;
            left.kind = Kind::Parked;
            left.vx = 0;
            left.vz = 0;
            stolen.kind = Kind::Player;
            stolen.wait = 0;
            self.cars[k] = left;
            self.player = stolen;
            self.car_color = stolen.color;
            self.hp = 100;
            if was == Kind::Civilian || was == Kind::Police {
                // the driver gets out and runs
                let slot = (0..PEDS).find(|&i| !self.peds[i].active).unwrap_or((self.frame as usize) % PEDS);
                person::eject(&mut self.peds[slot], &mut self.rng, stolen.x - ((math::cos(stolen.yaw) * 70) >> 12) * FX, stolen.z + ((math::sin(stolen.yaw) * 70) >> 12) * FX);
            }
            if cop {
                self.add_heat(2);
                self.feed(b"@NEONCOAST_SCANNER", b"POLICE CRUISER STOLEN DOWNTOWN.");
            } else if was == Kind::Civilian {
                if self.cop_near(1500) {
                    self.add_heat(1);
                }
                self.views += 400;
                self.feed(b"@ROLLERGIRL_77", b"SOMEONE JUST TOOK MY UNCLE'S CAR");
            }
        }
        self.on_foot = false;
        self.me.active = false;
        self.caption = (self.player.model.name(), 60);
    }

    fn cop_near(&self, r: i32) -> bool {
        let (px, pz) = self.pos();
        self.cars[CIVS..CIVS + COPS].iter().any(|c| c.active && c.kind == Kind::Police && math::len2((c.wx() - px) / 4, (c.wz() - pz) / 4) * 4 < r)
    }

    /// A post on the social feed (the HUD shows it for a while).
    fn feed(&mut self, who: &'static [u8], what: &'static [u8]) {
        self.post = (who, what);
        self.post_t = 30 * 5;
    }

    /// From three stars the police send a helicopter: it follows Milo a
    /// bit slower than a fast car, and while it's overhead the heat stays.
    fn update_heli(&mut self) {
        let (px, pz) = self.pos();
        let (on, hx, hz) = self.heli;
        if self.heat >= 3 {
            if !on {
                // in from ahead, where the chase camera looks
                let yaw = if self.on_foot { self.me.yaw } else { self.player.yaw };
                self.heli = (true, (px + ((math::sin(yaw) * 1600) >> 12)) * FX, (pz + ((math::cos(yaw) * 1600) >> 12)) * FX);
                self.feed(b"@NEONCOAST_SCANNER", b"AIR UNIT JOINING THE PURSUIT.");
                return;
            }
            // hold station ahead of Milo, so it's in view of the chase camera
            let (vx, vz) = if self.on_foot { (0, 0) } else { (self.player.vx, self.player.vz) };
            let (ax, az) = (px * FX + vx * 18, pz * FX + vz * 18);
            let (dx, dz) = (ax - hx, az - hz);
            let d = math::len2(dx / FX, dz / FX).max(1);
            let step = (40 * FX).min(d * FX / 6);
            self.heli.1 += dx / d * step / FX;
            self.heli.2 += dz / d * step / FX;
        } else if on {
            // off home, out of sight
            self.heli.1 += 30 * FX;
            self.heli.2 -= 30 * FX;
            if math::len2(self.heli.1 / FX - px, self.heli.2 / FX - pz) > 5000 {
                self.heli.0 = false;
            }
        }
    }

    /// Ground distance from the helicopter, if it's up.
    fn heli_dist(&self) -> Option<i32> {
        let (px, pz) = self.pos();
        self.heli.0.then(|| math::len2(self.heli.1 / FX - px, self.heli.2 / FX - pz))
    }

    /// The store whose door Milo is at, on foot.
    fn store_here(&self) -> Option<usize> {
        if !self.on_foot {
            return None;
        }
        let (px, pz) = self.pos();
        (0..self.stores.len()).find(|&k| self.stores[k].is_some_and(|(x, z)| math::len2(x - px, z - pz) < 60))
    }

    /// Hold Square at a store's door: the till, two stars, and the store
    /// closes for a while.
    fn update_store(&mut self, pad: &Pad) {
        let Some(k) = self.store_here() else {
            self.rob_t = 0;
            return;
        };
        if self.frame < self.shut[k] || pad.buttons & btn::SQUARE == 0 {
            self.rob_t = 0;
            return;
        }
        self.rob_t += 1;
        if self.rob_t >= 60 {
            self.rob_t = 0;
            self.shut[k] = self.frame + STORE_SHUT;
            self.cash += 300 + self.rng.range(500) as i32;
            self.add_heat(2);
            self.views += 1500;
            self.announce(b"ROBBED!", rgb(80, 255, 140));
            const POSTS: [&[u8]; 3] = [b"GOT ROBBED AGAIN. NICE SHIRT THO", b"THE 24/7 ON MY BLOCK JUST GOT HIT", b"GUY IN PINK. TOOK THE TIP JAR TOO"];
            self.feed(b"@GAS_N_GO_GARY", POSTS[k % 3]);
        }
    }

    /// The pedestrians: walking, fleeing, getting run over.
    fn update_peds(&mut self) {
        let p = self.pos();
        let danger = if self.on_foot { None } else { Some(self.player) };
        for k in 0..PEDS {
            let ped = &mut self.peds[k];
            if !ped.active || math::len2((ped.wx() - p.0) / 4, (ped.wz() - p.1) / 4) * 4 > 2800 {
                person::spawn(ped, &mut self.rng, p);
                continue;
            }
            if person::step(ped, danger.as_ref()) == person::Event::Hit {
                self.audio.crash(4);
                self.shake = 4;
                self.views += 300;
                if self.cop_near(2000) {
                    self.add_heat(1);
                }
                const POSTS: [&[u8]; 3] = [b"PINK CAR HIT A GUY ON 5TH. HE'S OK", b"WHO TAUGHT THIS DRIVER??", b"NEON COAST DRIVERS SMH"];
                let what = POSTS[(self.frame % 3) as usize];
                self.feed(b"@SUNNY_SIDE_SAL", what);
            }
        }
        // Milo on foot, knocked over by traffic
        if self.on_foot {
            for c in self.cars.iter() {
                if c.active && c.kind != Kind::Parked && math::len2(c.wx() - self.me.wx(), c.wz() - self.me.wz()) < 60 && math::len2(c.vx / 16, c.vz / 16) * 16 > 4 * FX {
                    person::knock(&mut self.me, c);
                    self.shake = 6;
                }
            }
        }
    }

    /// The engine, tyres, sirens, horn and the cash chime; the radio's
    /// captions, and the music ducking under the dialogue.
    fn sound(&mut self, pad: &Pad, throttle: bool, slide: i32) {
        let (px, pz) = self.pos();
        let mut siren = None;
        for c in &self.cars[CIVS..CIVS + COPS] {
            if c.active {
                let (dx, dz) = (c.wx() - px, c.wz() - pz);
                let d = math::len2(dx / 4, dz / 4) * 4;
                if siren.is_none_or(|(sd, _)| d < sd) {
                    let side = (math::sin(math::atan2(dx, dz) - self.view.yaw) * 64) >> 12;
                    siren = Some((d, side));
                }
            }
        }
        let kmh = self.player.fwd_speed().abs() * 13 / (4 * FX);
        let kmh = if self.on_foot { 0 } else { kmh.max(1) };
        self.audio.update(&audio::Scene { kmh, throttle, slide, siren, heat: self.heat, horn: pad.buttons & btn::L2 != 0 && !self.on_foot, heli: self.heli_dist() });
        if self.cash > self.cash_seen {
            self.audio.chime();
        }
        self.cash_seen = self.cash;
        let st = radio::station();
        if st < STATIONS.len() {
            let id = radio::song_id(st);
            if id != self.song_seen {
                if self.song_seen.1 != 0 {
                    self.radio_popup = 30 * 3;
                }
                self.song_seen = id;
            }
        }
        self.radio_popup = (self.radio_popup - 1).max(0);
        radio::set_volume(if self.msg_timer > 0 { 0x1200 } else { 0x2000 });
    }

    /// A crash of `impact` (car speed units) dents the car; armour helps.
    fn damage(&mut self, impact: i32) {
        let hard = impact / FX - 10;
        if hard > 0 {
            self.hp -= hard * (4 - self.up[2] as i32) / 5;
            self.paint();
        }
    }

    /// The paint goes from pink towards grey scrap with the damage.
    fn paint(&mut self) {
        self.player.color = lerp_rgb(rgb(70, 60, 70), self.car_color, self.hp.clamp(0, 100) * 256 / 100);
    }

    /// Busted or wrecked: pay up, the cops call off, and the mission (or a
    /// new courier job) starts again.
    fn fail(&mut self, big: &'static [u8], line: Line, cost: i32) {
        self.cash = (self.cash - cost).max(0);
        self.heat = 0;
        self.heli.0 = false;
        self.hp = 100;
        self.paint();
        self.announce(big, rgb(80, 140, 255));
        for cop in &mut self.cars[CIVS..CIVS + COPS] {
            cop.active = false;
        }
        self.reset_player();
        self.queued = 0;
        if self.story < STORY.len() {
            self.say(line.0, line.1, line.2);
            self.next_at = self.frame + 30 * 4;
        } else {
            self.say(ROSA, b"THAT COST US. HERE'S", b"ANOTHER JOB.");
            self.new_job();
        }
    }

    fn save(&mut self, story: usize) {
        if self.card.is_none() {
            return;
        }
        let sv = save::Save { story: story as u8, cash: self.cash, up: self.up, views: self.views, deals: self.deals };
        if save::store(&sv) {
            self.card = Some(Some(sv));
        }
    }

    /// Stop at Doc's to open the garage (again once you've driven off).
    fn update_garage(&mut self) {
        let (gx, gz) = node(GARAGE);
        let d = math::len2((gx - self.player.wx()) / 4, (gz - self.player.wz()) / 4) * 4;
        if d > 400 {
            self.garage_armed = true;
        } else if d < 180 && self.garage_armed && !self.on_foot && self.player.fwd_speed().abs() < 2 * FX && self.next_at == 0 {
            self.garage_armed = false;
            self.mode = Mode::Garage;
            self.sel = 0;
            self.player.vx = 0;
            self.player.vz = 0;
        }
    }

    fn garage_menu(&mut self, pressed: u16) {
        if pressed & btn::DOWN != 0 {
            self.sel = (self.sel + 1) % 5;
        }
        if pressed & btn::UP != 0 {
            self.sel = (self.sel + 4) % 5;
        }
        if pressed & (btn::TRIANGLE | btn::START) != 0 || pressed & btn::CROSS != 0 && self.sel == 4 {
            self.mode = Mode::Play;
            return;
        }
        if pressed & btn::CROSS == 0 {
            return;
        }
        let price = self.price(self.sel);
        match price {
            Some(p) if p <= self.cash => {
                self.cash -= p;
                if self.sel == 0 {
                    self.hp = 100;
                    self.paint();
                    let lost = self.heat > 0;
                    self.heat = 0;
                    for cop in &mut self.cars[CIVS..CIVS + COPS] {
                        cop.active = false;
                    }
                    self.say(MILO, b"GOOD AS NEW.", if lost { b"AND THE COPS LOST US." } else { b"" });
                } else {
                    self.up[self.sel - 1] += 1;
                    self.say(MILO, b"DOC SAYS SHE'LL FEEL", b"LIKE A NEW CAR.");
                }
                self.save(self.story + self.won as usize);
            }
            Some(_) => self.say(MILO, b"CAN'T AFFORD THAT YET.", b""),
            None => {}
        }
    }

    /// What menu line `k` costs now (None: nothing to buy).
    fn price(&self, k: usize) -> Option<i32> {
        match k {
            0 => (self.hp < 100 || self.heat > 0).then_some(REPAIR),
            1..=3 => UPGRADES[k - 1].1.get(self.up[k - 1] as usize).copied(),
            _ => None,
        }
    }

    /// Enough views and a sponsor calls.
    fn update_deals(&mut self) {
        if let Some(&(v, pay)) = DEALS.get(self.deals as usize) {
            if self.views >= v && self.msg_timer == 0 && self.queued == 0 && self.next_at == 0 {
                self.deals += 1;
                self.cash += pay;
                self.announce(b"SPONSORED!", rgb(255, 120, 200));
                const LINES: [Line; 4] = [
                    (ROSA, b"A TYRE SHOP WANTS YOUR DRIFTS", b"IN THEIR AD. +$500."),
                    (ROSA, b"AN ENERGY DRINK SENT MONEY.", b"WE DON'T HAVE TO DRINK IT. +$2000"),
                    (ROSA, b"A MILLION VIEWS! A CAR WAX", b"BRAND PAID US. +$5000."),
                    (ROSA, b"TEN MILLION. A MOVIE STUDIO", b"WANTS THE RIGHTS. +$10000."),
                ];
                let (who, a, b) = LINES[self.deals as usize - 1];
                self.say(who, a, b);
            }
        }
    }

    /// Start story mission `self.story` (or a courier job once it's over).
    fn start_mission(&mut self) {
        self.next_at = 0;
        let Some(m) = STORY.get(self.story) else { return self.new_job_delayed() };
        self.job = Job::Pickup;
        self.hot = false;
        self.clean = false;
        self.timer = 0;
        self.marker = node(m.pickup.0);
        self.place = m.pickup.1;
        self.tod = m.hour * 256;
        self.target = None;
        if m.steal {
            // a red Coaster at the kerb, waiting for its owner
            let k = CIVS - 1;
            let mut c = Car::empty();
            c.kind = Kind::Parked;
            c.active = true;
            c.model = car::Model::Sports;
            c.color = rgb(230, 30, 40);
            // in the kerbside lane, clear of the corner's street lamp
            c.x = (self.marker.0 + 96) * FX;
            c.z = (self.marker.1 + 420) * FX;
            self.cars[k] = c;
            self.target = Some(k);
            self.marker = (c.wx(), c.wz());
        }
        self.announce(m.title, rgb(255, 190, 60));
        self.lines(&m.intro);
    }

    fn announce(&mut self, s: &'static [u8], color: u32) {
        self.big = Some((s, color));
        self.big_timer = 30 * 2;
    }

    fn new_job(&mut self) {
        self.job = Job::Pickup;
        self.job_n += 1;
        self.hot = self.job_n % 3 == 0;
        self.marker = self.random_node(3);
        self.timer = 0;
        if self.hot {
            self.say(ROSA, b"THIS ONE'S HOT, MILO.", b"EXPECT COMPANY. DOUBLE PAY.");
        } else {
            self.say(ROSA, b"GOT A PACKAGE FOR YOU.", b"FOLLOW THE ARROW TO PICK UP.");
        }
    }

    /// A random intersection at least `min` blocks from the player.
    fn random_node(&mut self, min: i32) -> (i32, i32) {
        let (px, pz) = (self.pos().0 / CELL, self.pos().1 / CELL);
        for _ in 0..30 {
            let n = (self.rng.range(N as u32 + 1) as i32, self.rng.range(N as u32 + 1) as i32);
            if (n.0 - px).abs() + (n.1 - pz).abs() >= min {
                return (n.0 * CELL, n.1 * CELL);
            }
        }
        (0, 0)
    }

    fn add_heat(&mut self, n: i32) {
        let before = self.heat;
        self.heat = (self.heat + n).min(5);
        self.heat_timer = 0;
        if before == 0 && self.heat > 0 {
            self.queue((MILO, b"COPS ON YOUR TAIL!", b"LOSE THEM - KEEP MOVING."));
        }
    }

    // ------------------------------------------------------------ update

    #[inline(never)]
    pub fn update(&mut self, pad: &Pad) {
        let pressed = pad.buttons & !self.prev_buttons;
        self.prev_buttons = pad.buttons;
        self.frame += 1;
        self.view.t = self.frame;
        if self.mode == Mode::Play {
            let speedup = if pad.buttons & btn::SELECT != 0 { 24 } else { 1 };
            self.tod = (self.tod + speedup) % (24 * 256);
        }

        if self.mode != Mode::Play {
            self.audio.hush();
        }
        match self.mode {
            Mode::Title => {
                let saved = matches!(self.card, Some(Some(_)));
                if saved && pressed & (btn::UP | btn::DOWN) != 0 {
                    self.title_sel ^= 1;
                }
                if pressed & (btn::START | btn::CROSS) != 0 {
                    self.mode = Mode::Play;
                    self.reset_player();
                    match self.card {
                        Some(Some(sv)) if self.title_sel == 0 => {
                            self.story = (sv.story as usize).min(STORY.len());
                            self.cash = sv.cash;
                            self.up = sv.up;
                            self.views = sv.views;
                            self.deals = sv.deals;
                            if self.story == STORY.len() {
                                self.say(ROSA, b"WELCOME BACK. MY COUSIN", b"HAS DELIVERIES FOR US.");
                            }
                        }
                        _ => {}
                    }
                    self.start_mission();
                }
                self.update_traffic();
                return;
            }
            Mode::Ending => {
                self.end_t += 1;
                if self.end_t > 90 && pressed & (btn::START | btn::CROSS) != 0 {
                    self.mode = Mode::Play;
                    self.say(ROSA, b"ONE MORE LAP OF THE OLD TOWN?", b"MY COUSIN HAS DELIVERIES.");
                    self.new_job_delayed();
                }
                self.update_traffic();
                return;
            }
            Mode::Paused => {
                if pressed & btn::START != 0 {
                    self.mode = Mode::Play;
                }
                return;
            }
            Mode::Garage => {
                self.garage_menu(pressed);
                return;
            }
            Mode::Play => {
                if pressed & btn::START != 0 {
                    self.mode = Mode::Paused;
                    return;
                }
            }
        }
        if pressed & btn::R2 != 0 {
            self.cam_mode = (self.cam_mode + 1) % 3;
        }
        if pressed & btn::TRIANGLE != 0 {
            if self.on_foot {
                self.get_in();
            } else if self.player.fwd_speed().abs() < 6 * FX {
                self.get_out();
            }
        }
        // the radio: L1/R1 through the stations and off
        if pressed & (btn::L1 | btn::R1) != 0 {
            let n = STATIONS.len() + 1;
            let cur = radio::station();
            radio::tune(if pressed & btn::R1 != 0 { (cur + 1) % n } else { (cur + n - 1) % n });
            self.radio_popup = 30 * 3;
            if let Some(st) = STATIONS.get(radio::station()) {
                self.feed(st.name, st.dj);
            }
        }

        // ---- player
        // (input stays live while "PULL OVER!" shows: you can still escape)
        let mut inp = Input { throttle: 0, brake: 0, steer: 0, handbrake: pad.buttons & btn::CIRCLE != 0 };
        {
            if pad.buttons & (btn::CROSS | btn::UP) != 0 {
                inp.throttle = 256;
            }
            if pad.buttons & (btn::SQUARE | btn::DOWN) != 0 {
                inp.brake = 256;
            }
            if pad.buttons & btn::LEFT != 0 {
                inp.steer = -256;
            }
            if pad.buttons & btn::RIGHT != 0 {
                inp.steer = 256;
            }
            if pad.lx != 0 {
                inp.steer = (pad.lx * 2).clamp(-256, 256);
            }
        }
        if self.on_foot {
            let fwd = if pad.buttons & (btn::UP | btn::CROSS) != 0 { 256 } else if pad.buttons & btn::DOWN != 0 { -128 } else { (-pad.ly * 2).clamp(-256, 256) };
            let turn = if pad.lx != 0 { (pad.lx * 2).clamp(-256, 256) } else { inp.steer };
            person::walk(&mut self.me, fwd, turn, pad.buttons & btn::CROSS != 0, &self.cars);
            inp = Input { throttle: 0, brake: 0, steer: 0, handbrake: true };
        }
        let (me, mt) = self.player.model.tune();
        let tune = car::Tune { engine: self.up[0] as i32 + me, tyres: self.up[1] as i32 + mt };
        let impact = car::drive(&mut self.player, &inp, tune);
        if !self.on_foot {
            if impact > 12 * FX {
                self.shake = (impact / FX).min(20);
            }
            self.damage(impact);
            if impact > 6 * FX {
                self.audio.crash(impact / FX);
            }
        }

        self.update_traffic();

        // ---- collisions between the player and other cars
        self.hit_cooldown = (self.hit_cooldown - 1).max(0);
        let mut heat_add = 0;
        for k in 0..CIVS + COPS {
            if !self.cars[k].active {
                continue;
            }
            let hit = car::bump(&mut self.player, &mut self.cars[k]);
            if hit > 0 {
                let strong = hit > 10 * FX && !self.on_foot;
                if strong {
                    self.shake = (hit / FX).min(16);
                    self.damage(hit);
                    self.audio.crash(hit / FX);
                }
                if self.cars[k].kind == Kind::Civilian {
                    self.cars[k].wait = 45;
                    if strong && self.hit_cooldown == 0 {
                        heat_add = 1;
                        self.hit_cooldown = 60;
                    }
                } else if strong && self.hit_cooldown == 0 {
                    heat_add = 1;
                    self.hit_cooldown = 60;
                }
            }
        }
        if heat_add > 0 {
            self.add_heat(heat_add);
        }
        // cars bumping each other
        for a in 0..CIVS + COPS {
            for b in a + 1..CIVS + COPS {
                if self.cars[a].active && self.cars[b].active {
                    let (l, r) = self.cars.split_at_mut(b);
                    if car::bump(&mut l[a], &mut r[0]) > 0 {
                        if l[a].kind == Kind::Civilian { l[a].wait = l[a].wait.max(20) }
                        if r[0].kind == Kind::Civilian { r[0].wait = r[0].wait.max(20) }
                    }
                }
            }
        }

        self.update_peds();
        self.update_heli();
        self.update_store(pad);
        self.update_heat();
        if self.hp <= 0 {
            self.fail(b"WRECKED", (ROSA, b"THE CAR'S SCRAP. DOC TOWED IT", b"BACK FOR $500. WE GO AGAIN."), 500);
            return;
        }
        self.update_job();
        self.update_garage();
        self.update_deals();

        if self.msg_timer > 0 {
            self.msg_timer -= 1;
        } else if self.queued > 0 {
            let (who, a, b) = self.queue[0];
            self.queue.copy_within(1.., 0);
            self.queued -= 1;
            self.say(who, a, b);
        }
        if self.next_at != 0 && self.frame >= self.next_at && self.queued == 0 {
            if self.won {
                // the causeway reached: the end
                self.won = false;
                self.story = STORY.len();
                self.next_at = 0;
                self.mode = Mode::Ending;
                self.end_t = 0;
            } else {
                self.start_mission();
            }
        }
        // views: people film drifts and chases
        let lateral = ((self.player.vx * math::cos(self.player.yaw) - self.player.vz * math::sin(self.player.yaw)) >> 12).abs();
        if lateral > 3 * FX && self.player.fwd_speed().abs() > 6 * FX && !self.on_foot {
            self.views += 13 + self.views / 400;
        }
        if self.heat > 0 {
            self.views += 2 * self.heat as u32;
        }
        self.sound(pad, inp.throttle > 0 && !self.on_foot, if self.on_foot { 0 } else { lateral / FX });
        self.post_t = (self.post_t - 1).max(0);
        self.caption.1 = (self.caption.1 - 1).max(0);
        self.big_timer = (self.big_timer - 1).max(0);
        self.shake = (self.shake - 1).max(0);
    }

    fn update_traffic(&mut self) {
        let p = self.pos();
        for k in 0..CIVS {
            car::traffic_step(&mut self.cars, k, &mut self.rng, p);
            // recycle cars that are far away
            let c = &self.cars[k];
            if math::len2(c.wx() - p.0, c.wz() - p.1) > 7000 && self.mode == Mode::Play && self.target != Some(k) {
                // respawn out of sight (not on top of the player)
                for _ in 0..6 {
                    car::spawn_civilian(&mut self.cars[k], &mut self.rng);
                    let c = &self.cars[k];
                    if math::len2(c.wx() - p.0, c.wz() - p.1) > 2500 {
                        break;
                    }
                }
            }
        }
        let level = self.heat;
        for cop in &mut self.cars[CIVS..CIVS + COPS] {
            if cop.kind != Kind::Police {
                continue; // a parked car left in the slot
            }
            if level > 0 {
                car::police_step(cop, p, level);
            } else {
                car::give_up(cop);
            }
        }
    }

    fn update_heat(&mut self) {
        let p = self.pos();
        let wanted_cops = [0, 1, 2, 2, 3, 4][self.heat as usize];
        let mut active = 0;
        let mut close = false;
        let mut touching = false;
        for k in CIVS..CIVS + COPS {
            let c = &self.cars[k];
            if !c.active || c.kind != Kind::Police {
                continue;
            }
            active += 1;
            let d = math::len2((c.wx() - p.0) / 4, (c.wz() - p.1) / 4) * 4;
            if d < 2200 {
                close = true;
            }
            if d < 150 {
                touching = true;
            }
            if self.heat == 0 && d > 1500 {
                self.cars[k].active = false;
            }
        }
        if active < wanted_cops && self.frame % 60 == 0 {
            for k in CIVS..CIVS + COPS {
                if !self.cars[k].active {
                    car::spawn_police(&mut self.cars[k], p, &mut self.rng);
                    break;
                }
            }
        }
        // busted: boxed in by a cop while (nearly) stopped
        if self.heat > 0 && touching && (self.on_foot || self.player.fwd_speed().abs() < 3 * FX) {
            self.busted_timer += 1;
            if self.busted_timer > 60 {
                self.busted_timer = 0;
                self.fail(b"BUSTED", (ROSA, b"BAIL TOOK $300. NO MORE", b"MISTAKES. WE GO AGAIN."), 300);
            }
        } else {
            self.busted_timer = 0;
        }
        // evading: heat drops while no cop is near (or the helicopter
        // overhead)
        let close = close || self.heli_dist().is_some_and(|d| d < 700);
        if self.heat > 0 {
            if close {
                self.heat_timer = 0;
            } else {
                self.heat_timer += 1;
                if self.heat_timer > 30 * 6 {
                    self.heat -= 1;
                    self.heat_timer = 0;
                    if self.heat == 0 {
                        self.say(ROSA, b"YOU LOST THEM.", b"NICE DRIVING, MILO.");
                    }
                }
            }
        }
    }

    fn update_job(&mut self) {
        if self.story < STORY.len() {
            return self.update_mission();
        }
        let (px, pz) = self.pos();
        let d = math::len2((self.marker.0 - px) / 4, (self.marker.1 - pz) / 4) * 4;
        match self.job {
            Job::Pickup => {
                if d < 200 {
                    self.job = Job::Deliver;
                    self.marker = self.random_node(4);
                    let dist = math::len2((self.marker.0 - px) / 4, (self.marker.1 - pz) / 4) * 4;
                    self.timer = 30 * (12 + dist / 520);
                    self.place = b"DROP";
                    self.say(MILO, b"GOT THE PACKAGE.", b"WHERE TO, ROSA?");
                    self.queue((ROSA, b"DROP POINT IS THE GREEN BEAM.", b"DON'T BE LATE."));
                    if self.hot {
                        self.add_heat(2);
                    }
                }
            }
            Job::Deliver => {
                self.timer -= 1;
                if d < 200 {
                    let pay = if self.hot { 1000 } else { 500 } + self.timer / 30 * 10;
                    self.cash += pay;
                    self.save(STORY.len());
                    self.announce(b"DELIVERED!", rgb(80, 255, 120));
                    self.say(ROSA, b"NICE WORK. MONEY'S IN", b"YOUR ACCOUNT. NEXT JOB SOON.");
                    self.new_job_delayed();
                } else if self.timer <= 0 {
                    self.announce(b"TOO LATE", rgb(255, 80, 80));
                    self.say(ROSA, b"TOO SLOW. THE CLIENT", b"WALKED. LET'S TRY ANOTHER.");
                    self.new_job_delayed();
                }
            }
        }
    }

    fn new_job_delayed(&mut self) {
        self.job_n += 1;
        self.job = Job::Pickup;
        self.hot = self.job_n % 3 == 0;
        self.marker = self.random_node(3);
        self.place = b"PICKUP";
        self.timer = 0;
        self.queue(if self.hot {
            (ROSA, b"NEXT ONE'S HOT. EXPECT COPS.", b"DOUBLE PAY. YELLOW BEAM.")
        } else {
            (ROSA, b"NEW PICKUP IS MARKED.", b"FOLLOW THE ARROW.")
        });
    }

    /// The story mission's steps: pickup, then the drop (in time, clean).
    fn update_mission(&mut self) {
        if self.next_at != 0 {
            return; // between steps
        }
        let m = &STORY[self.story];
        let (px, pz) = self.pos();
        let d = math::len2((self.marker.0 - px) / 4, (self.marker.1 - pz) / 4) * 4;
        let picked = if m.steal { !self.on_foot && self.player.model == car::Model::Sports } else { d < 200 };
        match self.job {
            Job::Pickup => {
                if picked {
                    self.target = None;
                    self.job = Job::Deliver;
                    self.marker = node(m.drop.0);
                    self.place = m.drop.1;
                    self.timer = m.secs * 30;
                    self.clean = m.clean;
                    self.hot = m.heat > 0;
                    self.queued = 0;
                    self.msg_timer = 0;
                    self.lines(&m.got);
                    if m.heat > 0 {
                        self.add_heat(m.heat);
                        self.queued = self.queued.min(2); // no "cops on your tail" on top
                    }
                }
            }
            Job::Deliver => {
                if m.secs > 0 {
                    self.timer -= 1;
                    if self.timer <= 0 {
                        self.announce(b"TOO LATE", rgb(255, 80, 80));
                        self.queued = 0;
                        self.say(ROSA, b"TOO SLOW. WE GO AGAIN", b"FROM THE TOP.");
                        self.next_at = self.frame + 30 * 4;
                        return;
                    }
                }
                if d < 200 {
                    if self.clean && self.heat > 0 {
                        if self.msg_timer == 0 {
                            self.say(ROSA, b"NOT WITH THE COPS ON US!", b"LOSE THEM FIRST.");
                        }
                        return;
                    }
                    self.cash += m.pay;
                    self.views = self.views.saturating_add(m.views);
                    self.hot = false;
                    self.queued = 0;
                    self.msg_timer = 0;
                    if self.story < STORY.len() - 1 {
                        self.announce(b"DONE", rgb(80, 255, 120));
                        self.lines(&m.done);
                    }
                    self.next_at = self.frame + 30 * 2;
                    if self.story < STORY.len() - 1 {
                        self.story += 1;
                    } else {
                        self.won = true; // the ending, once the lines are said
                    }
                    self.save(self.story + self.won as usize);
                }
            }
        }
    }

    // ------------------------------------------------------------ camera

    fn camera(&mut self) {
        if self.mode == Mode::Title || self.mode == Mode::Ending {
            let v = &mut self.view;
            // slow orbit around downtown
            let a = (self.frame as i32 * 3) & 4095;
            let c = N * CELL / 2;
            let r = 3200;
            let pos = [c - ((math::sin(a) * r) >> 12), -1100, c - ((math::cos(a) * r) >> 12)];
            v.set_camera(pos, a, 230);
            return;
        }
        let ((wx, wz), pyaw) = (self.pos(), if self.on_foot { self.me.yaw } else { self.player.yaw });
        let d = math::angle_diff(pyaw, self.cam_yaw);
        self.cam_yaw = (self.cam_yaw + d / if self.on_foot { 8 } else { 6 }) & 4095;
        let (dist, height, pitch) = match (self.on_foot, self.cam_mode) {
            (true, 1) => (520, 300, 300),
            (true, _) => (240, 120, 130),
            (false, 0) => (430, 170, 150),
            (false, 1) => (900, 520, 330),
            _ => (-60, 60, 30),
        };
        let yaw = if self.cam_mode == 2 && !self.on_foot { pyaw } else { self.cam_yaw };
        // pull the chase camera in front of walls it would end up inside,
        // smoothly: quick to come in, slow to go back out
        let mut want = dist;
        while want > 120 && world::collide(wx - ((math::sin(yaw) * want) >> 12), wz - ((math::cos(yaw) * want) >> 12), 30).2 && height < 400 {
            want -= 30;
        }
        if (self.cam_mode != 0 && !self.on_foot) || self.cam_dist == 0 {
            self.cam_dist = want;
        } else if want < self.cam_dist {
            self.cam_dist -= ((self.cam_dist - want) / 2).max(1);
        } else {
            self.cam_dist += (want - self.cam_dist + 7) / 8;
        }
        let dist = if self.cam_mode == 0 || self.on_foot { self.cam_dist } else { dist };
        let mut pos = [wx - ((math::sin(yaw) * dist) >> 12), -height, wz - ((math::cos(yaw) * dist) >> 12)];
        if self.shake > 0 {
            let s = self.shake;
            pos[0] += ((self.frame * 7919) % 7) as i32 * s / 4 - s;
            pos[1] += ((self.frame * 104_729) % 5) as i32 * s / 4 - s / 2;
        }
        self.view.set_camera(pos, yaw, pitch);
    }

    // ------------------------------------------------------------ render

    pub fn render(&mut self, f: &mut Frame) {
        // a frame takes two video frames (20 tenths); keep clear of that
        self.detail = if self.perf_vbl > 17 { (self.detail - 48).max(0) } else if self.perf_vbl < 13 { (self.detail + 6).min(256) } else { self.detail };
        self.view.fog_far = 3000 + self.detail * 1000 / 256;
        self.view.fog_near = self.view.fog_far - 2000;
        self.camera();
        let skyc = sky::apply(&mut self.view, self.tod);
        let v = &self.view;
        f.env();
        let t0 = psx_rt::hw::lines();
        sky::draw(v, f, &skyc);
        let t1 = psx_rt::hw::lines();
        world::draw(v, f);
        let t2 = psx_rt::hw::lines();
        self.phase = [t1.wrapping_sub(t0) & 0xFFFF, t2.wrapping_sub(t1) & 0xFFFF, f.polys, 0];
        for c in self.cars.iter() {
            if c.active {
                car::draw(v, f, c);
            }
        }
        for p in self.peds.iter() {
            person::draw(v, f, p);
        }
        for (k, door) in self.stores.iter().enumerate() {
            if let Some((x, z)) = *door {
                draw_store(v, f, x, z, self.frame >= self.shut[k]);
            }
        }
        if self.heli.0 {
            let (px, pz) = self.pos();
            draw_heli(v, f, self.heli.1 / FX, self.heli.2 / FX, self.frame, (px, pz), self.heli_dist().is_some_and(|d| d < 500));
        }
        if self.on_foot && self.mode != Mode::Title {
            person::draw(v, f, &self.me);
        }
        if self.mode == Mode::Ending {
            car::draw(v, f, &self.player);
            self.ending(f);
        } else if self.mode != Mode::Title {
            car::draw(v, f, &self.player);
            self.draw_marker(f);
            self.perf_polys = f.polys;
            self.hud(f);
        } else {
            self.title(f);
        }
        self.clut = (v.amb, v.night, skyc.horizon);
    }

    #[inline(never)]
    fn draw_marker(&self, f: &mut Frame) {
        let v = &self.view;
        let (mx, mz) = self.marker;
        let base = if self.job == Job::Pickup { rgb(255, 210, 40) } else { rgb(60, 255, 110) };
        let pulse = 190 + (math::sin(self.frame as i32 * 150) >> 6);
        let col = scale_rgb(base, pulse);
        v.origin([mx, 0, mz]);
        let r = 70;
        let hgt = -1800;
        for (ax, az) in [(r, 0), (0, r)] {
            let vs = [V3::new(-ax, hgt, -az), V3::new(ax, hgt, az), V3::new(-ax, 0, -az), V3::new(ax, 0, az)];
            let mut sv = [SV::default(); 4];
            gte::project(&vs, &mut sv);
            if sv.iter().all(|p| p.ok) && gfx::fits(&[&sv[0], &sv[1], &sv[2], &sv[3]]) {
                let z = gfx::ot_z((sv[2].z + sv[3].z) >> 1);
                let fade = 256 - v.fogf(sv[2].z) / 2;
                let c = scale_rgb(col, fade);
                f.gquad(z, [sv[0].xy, sv[1].xy, sv[2].xy, sv[3].xy], [0, 0, c, c], Some(ST_ADD));
            }
        }
        // ground ring
        let mut ring = [V3::default(); 9];
        ring[0] = V3::new(0, -2, 0);
        let rr = 150 + ((math::sin(self.frame as i32 * 100) * 20) >> 12);
        for k in 0..8 {
            let a = k as i32 * 512 + self.frame as i32 * 20;
            ring[k + 1] = V3::new((math::sin(a) * rr) >> 12, -2, (math::cos(a) * rr) >> 12);
        }
        let mut rs = [SV::default(); 9];
        gte::project(&ring, &mut rs);
        for k in 0..8 {
            let (a, b) = (&rs[k + 1], &rs[(k + 1) % 8 + 1]);
            if rs[0].ok && a.ok && b.ok {
                f.gtri(gfx::OT_DECAL, [rs[0].xy, a.xy, b.xy], [scale_rgb(col, 60), col, col], Some(ST_ADD));
            }
        }
    }

    // ------------------------------------------------------------ HUD

    #[inline(never)]
    fn hud(&self, f: &mut Frame) {
        // Text first (OT slot 0 runs newest-first, so panels queued after text
        // are drawn underneath it); texture state queued last.
        let mut buf = [0u8; 24];
        // cash
        let n = fmt_num(&mut buf, b"$", self.cash.max(0) as u32, 8, b"");
        f.text(10, 10, &buf[..n], rgb(110, 255, 130));
        // heat stars
        for k in 0..5 {
            let on = k < self.heat;
            let flash = on && self.heat_timer > 0 && (self.frame / 8) % 2 == 0;
            let c = if on && !flash { rgb(255, 220, 60) } else { rgb(90, 90, 100) };
            f.text(10 + k * 10, 22, b"*", c);
        }
        // the car's condition
        let hpc = if self.hp > 50 { rgb(110, 255, 130) } else if self.hp > 25 || (self.frame / 8) % 2 == 0 { rgb(255, 170, 40) } else { rgb(255, 50, 40) };
        f.rect(0, 11, 34, self.hp.clamp(0, 100) / 2, 3, hpc);
        f.rect(0, 10, 33, 52, 5, rgb(20, 20, 30));
        if cfg!(feature = "perf") {
            let n = fmt_num(&mut buf, b"P", self.perf_polys, 4, b"");
            f.text(10, 54, &buf[..n], rgb(255, 255, 0));
            let n = fmt_num(&mut buf, b"T", self.perf_vbl, 2, b"");
            f.text(10, 66, &buf[..n], rgb(255, 255, 0));
        }
        // speed
        if !self.on_foot {
            let kmh = self.player.fwd_speed().abs() * 13 / (4 * FX);
            let n = fmt_num(&mut buf, b"", kmh as u32, 1, b" KM/H");
            f.text(10, 222, &buf[..n], rgb(255, 255, 255));
        } else if let Some(k) = self.store_here() {
            let open = self.frame >= self.shut[k];
            let s: &[u8] = if !open { b"24/7: CLOSED (ROBBED)" } else if self.rob_t > 0 { b"EMPTYING THE TILL..." } else { b"HOLD SQUARE  ROB THE 24/7" };
            f.text(160 - 4 * s.len() as i32, 150, s, if open { rgb(120, 255, 160) } else { rgb(170, 170, 180) });
            if self.rob_t > 0 {
                f.rect(0, 110, 162, self.rob_t * 100 / 60, 4, rgb(120, 255, 160));
                f.rect(0, 109, 161, 102, 6, rgb(20, 30, 20));
            }
        } else if let Ok(which) = self.car_near() {
            let s: &[u8] = if which.is_none() { b"TRIANGLE  GET IN" } else { b"TRIANGLE  STEAL IT" };
            f.text(160 - 4 * s.len() as i32, 150, s, rgb(255, 255, 255));
        }
        if self.caption.1 > 0 && self.mode != Mode::Garage {
            let n = self.caption.0;
            f.text(160 - 4 * n.len() as i32, 64, n, rgb(255, 230, 160));
        }
        // the social feed: what the city is posting about you
        if self.post_t > 0 && self.mode != Mode::Garage {
            f.text(16, 156, self.post.0, rgb(120, 200, 255));
            f.text(16, 167, self.post.1, rgb(255, 255, 255));
        }
        // clock
        let (hh, mm) = (self.tod / 256, (self.tod % 256) * 60 / 256);
        let mut clk = [b'0'; 5];
        clk[0] += (hh / 10) as u8;
        clk[1] += (hh % 10) as u8;
        clk[2] = b':';
        clk[3] += (mm / 10) as u8;
        clk[4] += (mm % 10) as u8;
        if self.mode != Mode::Garage {
            f.text(258, 84, &clk, rgb(255, 255, 255));
        }
        // job info (not over the garage's menu)
        let shop = self.mode == Mode::Garage;
        let (px, pz) = self.pos();
        let d = math::len2((self.marker.0 - px) / 4, (self.marker.1 - pz) / 4) * 4;
        let n = fmt_num(&mut buf, b"", (d * 3 / 100) as u32, 1, b"M");
        let w = (self.place.len() + 1 + n) as i32 * 8;
        if !shop {
            f.text(160 - w / 2, 40, self.place, rgb(255, 220, 150));
            f.text(160 - w / 2 + (self.place.len() as i32 + 1) * 8, 40, &buf[..n], rgb(255, 255, 255));
        }
        // views: the city films you
        if self.views > 0 {
            let (v, suf): (u32, &[u8]) = if self.views >= 1_000_000 { (self.views / 1_000_000, b"M VIEWS") } else if self.views >= 1000 { (self.views / 1000, b"K VIEWS") } else { (self.views, b" VIEWS") };
            let n = fmt_num(&mut buf, b"", v, 1, suf);
            f.text(10, 42, &buf[..n], rgb(255, 120, 200));
        }
        if self.job == Job::Deliver && self.timer > 0 && !shop {
            let s = (self.timer + 29) / 30;
            let mut tb = *b"TIME 0:00";
            tb[5] = b'0' + (s / 60).min(9) as u8;
            tb[7] = b'0' + ((s % 60) / 10) as u8;
            tb[8] = b'0' + (s % 10) as u8;
            let c = if s <= 10 && (self.frame / 8) % 2 == 0 { rgb(255, 60, 60) } else { rgb(255, 255, 255) };
            f.text(124, 52, &tb, c);
        }
        if !shop && self.clean && self.heat > 0 && self.job == Job::Deliver {
            f.text(112, 64, b"LOSE THE COPS", rgb(255, 90, 60));
        } else if !shop && self.hot {
            f.text(138, 64, b"HOT!", rgb(255, 90, 60));
        }
        // the radio caption, top middle
        if self.radio_popup > 0 && !shop {
            let st = radio::station();
            if st < STATIONS.len() {
                let name = STATIONS[st].name;
                f.text(160 - 4 * name.len() as i32, 78, name, rgb(255, 120, 200));
                let (song, artist) = radio::now_playing(st);
                f.text(160 - 4 * song.len() as i32, 90, song, rgb(255, 255, 255));
                f.text(160 - 4 * artist.len() as i32, 101, artist, rgb(170, 200, 255));
            } else {
                f.text(160 - 4 * 9, 78, b"RADIO OFF", rgb(200, 200, 210));
            }
        }
        // dialogue
        if self.msg_timer > 0 {
            let (name, nc): (&[u8], u32) = if self.msg_who == ROSA { (b"ROSA:", rgb(255, 120, 200)) } else { (b"MILO:", rgb(100, 220, 255)) };
            f.text(16, 186, name, nc);
            f.text(64, 186, self.msg[0], rgb(255, 255, 255));
            f.text(64, 197, self.msg[1], rgb(255, 255, 255));
        }
        if self.big_timer > 0 {
            if let Some((s, c)) = self.big {
                let w = s.len() as i32 * 24;
                f.big_text(160 - w / 2, 96, 24, s, c, scale_rgb(c, 140));
            }
        }
        if self.busted_timer > 10 && (self.frame / 6) % 2 == 0 {
            f.text(116, 150, b"PULL OVER!", rgb(120, 160, 255));
        }
        if self.mode == Mode::Paused {
            f.big_text(160 - 72, 70, 24, b"PAUSED", rgb(255, 255, 255), rgb(160, 160, 220));
            let (title, goal): (&[u8], &[u8]) = match STORY.get(self.story) {
                Some(m) => (m.title, if self.job == Job::Pickup { b"GET TO THE YELLOW BEAM" } else { b"GET TO THE GREEN BEAM" }),
                None => (b"FREE RIDE", b"COURIER JOBS FOR THE COUSIN"),
            };
            f.text(160 - 4 * title.len() as i32, 104, title, rgb(255, 190, 60));
            f.text(160 - 4 * goal.len() as i32, 116, goal, rgb(255, 255, 255));
            f.text(160 - 4 * self.place.len() as i32, 128, self.place, rgb(255, 220, 150));
            f.text(60, 150, b"STOP AT DOC'S GARAGE (G ON", rgb(200, 200, 200));
            f.text(60, 161, b"THE MAP) FOR REPAIRS AND", rgb(200, 200, 200));
            f.text(60, 172, b"UPGRADES. START: RESUME", rgb(200, 200, 200));
        }
        if self.mode == Mode::Garage {
            self.garage_hud(f);
        }
        // panels below the text
        if self.post_t > 0 && !shop {
            f.rect_st(0, 10, 153, 8 * self.post.0.len().max(self.post.1.len()) as i32 + 12, 26, rgb(10, 30, 50), ST_HALF);
        }
        if self.msg_timer > 0 {
            f.rect_st(0, 8, 182, 304, 28, rgb(30, 10, 40), ST_HALF);
        }
        if self.mode == Mode::Paused {
            f.rect_st(0, 0, 0, 320, 240, rgb(20, 20, 40), ST_HALF);
        }
        if !shop {
            self.arrow(f);
        }
        self.minimap(f);
        f.hud_state();
    }

    fn arrow(&self, f: &mut Frame) {
        let (px, pz) = self.pos();
        let (dx, dz) = (self.marker.0 - px, self.marker.1 - pz);
        let a = math::atan2(dx, dz) - self.view.yaw;
        let (s, c) = (math::sin(a), math::cos(a));
        let (cx, cy) = (160, 24);
        // forward on screen is up
        let p = |fw: i32, rt: i32| gfx::xy(cx + ((s * fw + c * rt) >> 12), cy - ((c * fw - s * rt) >> 12));
        let col = if self.job == Job::Pickup { rgb(255, 210, 40) } else { rgb(60, 255, 110) };
        let dark = scale_rgb(col, 120);
        f.gtri(0, [p(12, 0), p(-8, 9), p(-4, 0)], [col, dark, col], None);
        f.gtri(0, [p(12, 0), p(-4, 0), p(-8, -9)], [col, col, dark], None);
        f.gtri(0, [p(13, 0), p(-9, 10), p(-9, -10)], [0, 0, 0], None);
    }

    #[inline(never)]
    fn minimap(&self, f: &mut Frame) {
        let (mx, my, size) = (242, 6, 72);
        let span = LAND_MAX - LAND_MIN;
        let to = |x: i32, z: i32| (mx + (x - LAND_MIN) * size / span, my + (LAND_MAX - z) * size / span);
        // player (triangle pointing along heading)
        let (px, py) = to(self.pos().0, self.pos().1);
        let yaw = if self.on_foot { self.me.yaw } else { self.player.yaw };
        let (s, c) = (math::sin(yaw), math::cos(yaw));
        let p = |fw: i32, rt: i32| gfx::xy(px + ((s * fw + c * rt) >> 12), py - ((c * fw - s * rt) >> 12));
        f.gtri(0, [p(5, 0), p(-3, 3), p(-3, -3)], [rgb(255, 255, 255); 3], None);
        // marker
        if (self.frame / 8) % 2 == 0 {
            let (x, y) = to(self.marker.0, self.marker.1);
            let col = if self.job == Job::Pickup { rgb(255, 210, 40) } else { rgb(60, 255, 110) };
            f.rect(0, x - 2, y - 2, 4, 4, col);
        }
        // the stores (green), Doc's garage (cyan)
        for (k, door) in self.stores.iter().enumerate() {
            if let (Some((x, z)), true) = (*door, self.frame >= self.shut[k]) {
                let (sx, sy) = to(x, z);
                f.rect(0, sx - 1, sy - 1, 3, 3, rgb(90, 255, 140));
            }
        }
        let (gx, gy) = to(node(GARAGE).0, node(GARAGE).1);
        f.rect(0, gx - 2, gy - 2, 5, 5, rgb(80, 220, 255));
        // police
        for k in CIVS..CIVS + COPS {
            let cc = &self.cars[k];
            if cc.active {
                let (x, y) = to(cc.wx(), cc.wz());
                f.rect(0, x - 1, y - 1, 3, 3, if (self.frame / 4) % 2 == 0 { rgb(255, 40, 40) } else { rgb(60, 80, 255) });
            }
        }
        // roads
        for k in 0..=N {
            let (x0, y0) = to(k * CELL, N * CELL);
            let (_, y1) = to(k * CELL, 0);
            f.rect(0, x0, y0, 1, y1 - y0 + 1, rgb(150, 150, 160));
            let (x0, y0) = to(0, k * CELL);
            let (x1, _) = to(N * CELL, k * CELL);
            f.rect(0, x0, y0, x1 - x0 + 1, 1, rgb(150, 150, 160));
        }
        // land and sea
        let (lx0, ly0) = to(LAND_MIN + 300, LAND_MAX - 300);
        let (lx1, ly1) = to(LAND_MAX - 300, LAND_MIN + 300);
        f.rect_st(0, lx0, ly0, lx1 - lx0, ly1 - ly0, rgb(120, 110, 80), ST_HALF);
        f.rect_st(0, mx - 2, my - 2, size + 4, size + 4, rgb(20, 70, 120), ST_HALF);
    }

    fn title(&self, f: &mut Frame) {
        let t = self.frame as i32;
        let y = 52 + ((math::sin(t * 40) * 4) >> 12);
        f.big_text(40, y, 24, b"NEON COAST", rgb(255, 90, 200), rgb(255, 190, 60));
        f.text(112, y + 30, b"ONE LAST JOB", rgb(120, 230, 255));
        f.text(60, y + 44, b"A STORY OF ROSA AND MILO", rgb(255, 160, 210));
        match self.card {
            Some(Some(sv)) => {
                let items: [&[u8]; 2] = [b"CONTINUE", b"NEW GAME"];
                for (k, it) in items.iter().enumerate() {
                    let on = k == self.title_sel;
                    let c = if on { rgb(255, 255, 255) } else { rgb(150, 150, 170) };
                    f.text(124, 140 + k as i32 * 12, it, c);
                    if on && (self.frame / 8) % 2 == 0 {
                        f.text(110, 140 + k as i32 * 12, b">", c);
                    }
                }
                let ch: &[u8] = match STORY.get(sv.story as usize) {
                    Some(m) => m.title,
                    None => b"FREE RIDE",
                };
                f.text(160 - 4 * ch.len() as i32, 168, ch, rgb(255, 190, 60));
            }
            card => {
                if (self.frame / 15) % 2 == 0 {
                    f.text(116, 150, b"PRESS START", rgb(255, 255, 255));
                }
                if card.is_none() {
                    f.text(52, 166, b"NO MEMORY CARD: NO SAVING", rgb(255, 140, 120));
                }
            }
        }
        f.text(28, 175, b"TRIANGLE GET IN/OUT, STEAL CARS", rgb(220, 220, 220));
        f.text(28, 186, b"X/UP GAS  SQUARE/DOWN BRAKE", rgb(220, 220, 220));
        f.text(28, 197, b"O HANDBRAKE  L1/R1 RADIO  L2 HORN", rgb(220, 220, 220));
        f.text(28, 208, b"SELECT FAST-FORWARD TIME", rgb(220, 220, 220));
        f.rect_st(0, 20, 180, 280, 40, rgb(20, 10, 30), ST_HALF);
        f.hud_state();
    }
}

impl Game {
    fn garage_hud(&self, f: &mut Frame) {
        let mut buf = [0u8; 24];
        f.big_text(160 - 5 * 24 / 2, 52, 24, b"DOC'S", rgb(80, 220, 255), rgb(40, 110, 160));
        for k in 0..5 {
            let y = 92 + k as i32 * 14;
            let on = k == self.sel;
            let c = if on { rgb(255, 255, 255) } else { rgb(170, 170, 190) };
            if on {
                f.text(56, y, b">", rgb(80, 220, 255));
            }
            let (name, lvl): (&[u8], Option<u8>) = match k {
                0 => (b"REPAIR & RESPRAY", None),
                1..=3 => (UPGRADES[k - 1].0, Some(self.up[k - 1])),
                _ => (b"DRIVE ON", None),
            };
            f.text(68, y, name, c);
            if let Some(l) = lvl {
                for i in 0..3 {
                    f.text(148 + i * 9, y, b"*", if i < l as i32 { rgb(255, 220, 60) } else { rgb(80, 80, 90) });
                }
            }
            match (k, self.price(k)) {
                (4, _) => {}
                (_, Some(p)) => {
                    let n = fmt_num(&mut buf, b"$", p as u32, 1, b"");
                    f.text(262 - 8 * n as i32, y, &buf[..n], if p <= self.cash { rgb(110, 255, 130) } else { rgb(255, 90, 80) });
                }
                (0, None) => f.text(262 - 8 * 7, y, b"NOT NOW", rgb(110, 110, 120)),
                (_, None) => f.text(262 - 8 * 3, y, b"MAX", rgb(255, 220, 60)),
            }
        }
        f.text(52, 170, b"X BUY   TRIANGLE LEAVE", rgb(200, 200, 200));
        f.rect_st(0, 40, 44, 240, 140, rgb(10, 20, 40), ST_HALF);
        f.rect_st(0, 40, 44, 240, 140, rgb(10, 20, 40), ST_HALF);
    }

    fn ending(&self, f: &mut Frame) {
        let shown = (self.end_t / 20).min(ENDING.len() as i32 - 1) as usize;
        f.big_text(160 - 3 * 24, 40, 24, b"SQUARE", rgb(255, 190, 60), rgb(255, 90, 200));
        for (k, l) in ENDING.iter().enumerate().take(shown + 1) {
            let last = k == ENDING.len() - 1;
            if last && (self.frame / 15) % 2 == 1 {
                continue;
            }
            let c = if last { rgb(255, 255, 255) } else { rgb(230, 230, 240) };
            f.text(160 - 4 * l.len() as i32, 100 + k as i32 * 13, l, c);
        }
        f.rect_st(0, 20, 92, 280, 86, rgb(20, 10, 30), ST_HALF);
        f.hud_state();
    }
}

/// A store's sign over its door: lit green when open.
fn draw_store(v: &View, f: &mut Frame, x: i32, z: i32, open: bool) {
    if !v.visible([x, -90, z], 60) {
        return;
    }
    let tc = v.to_cam([x, 0, z]);
    if tc[2] > 3000 {
        return;
    }
    let c = if open { rgb(70, 255, 150) } else { rgb(60, 70, 64) };
    let parts = [
        car::BoxPart { min: [-34, -112, -3], max: [34, -88, 3], side: c, top: c, lod: true },
        car::BoxPart { min: [-30, -86, -2], max: [-26, -60, 2], side: rgb(60, 60, 60), top: rgb(60, 60, 60), lod: false },
        car::BoxPart { min: [26, -86, -2], max: [30, -60, 2], side: rgb(60, 60, 60), top: rgb(60, 60, 60), lod: false },
    ];
    car::draw_boxes(v, f, tc, 0, &parts, tc[2] > 1500);
}

/// The police helicopter: body, tail, skids and a spinning rotor, with its
/// spotlight on the ground (bright when it has found Milo).
fn draw_heli(v: &View, f: &mut Frame, x: i32, z: i32, t: u32, target: (i32, i32), found: bool) {
    const ALT: i32 = 380;
    let yaw = math::atan2(target.0 - x, target.1 - z);
    if v.visible([x, -ALT, z], 220) {
        let tc = v.to_cam([x, 0, z]);
        let (navy, white, glass, metal) = (rgb(30, 40, 90), rgb(235, 235, 240), rgb(40, 60, 90), rgb(70, 70, 76));
        let bp = |min: [i32; 3], max: [i32; 3], c: u32| car::BoxPart { min, max, side: c, top: c, lod: true };
        let body = [
            bp([-26, -ALT - 40, -50], [26, -ALT, 40], navy),
            bp([-26, -ALT - 16, -50], [26, -ALT - 8, 40], white),
            bp([-22, -ALT - 36, 40], [22, -ALT - 6, 66], glass),
            bp([-5, -ALT - 30, -150], [5, -ALT - 20, -50], navy),
            bp([-2, -ALT - 56, -160], [2, -ALT - 22, -140], white),
            bp([-30, -ALT + 10, -40], [-26, -ALT + 14, 44], metal),
            bp([26, -ALT + 10, -40], [30, -ALT + 14, 44], metal),
        ];
        car::draw_boxes(v, f, tc, yaw, &body, false);
        let blade = [bp([-120, -ALT - 48, -5], [120, -ALT - 45, 5], metal)];
        let spin = (t as i32 * 700) & 4095;
        car::draw_boxes(v, f, tc, spin, &blade, false);
        car::draw_boxes(v, f, tc, spin + 1024, &blade, false);
    }
    // the spotlight on the ground, where the helicopter is looking
    let (sx, sz) = ((x + target.0) / 2 + (target.0 - x) / 3, (z + target.1) / 2 + (target.1 - z) / 3);
    let tc = v.to_cam([sx, 0, sz]);
    gte::set_trans(tc);
    let r = 110;
    let mut ring = [V3::default(); 9];
    ring[0] = V3::new(0, -2, 0);
    for k in 0..8 {
        let a = k as i32 * 512;
        ring[k + 1] = V3::new((math::sin(a) * r) >> 12, -2, (math::cos(a) * r) >> 12);
    }
    let mut rs = [SV::default(); 9];
    gte::project(&ring, &mut rs);
    let glow = scale_rgb(if found { rgb(150, 150, 120) } else { rgb(80, 80, 70) }, 80 + v.night * 3 / 4);
    for k in 0..8 {
        let (a, b) = (&rs[k + 1], &rs[(k + 1) % 8 + 1]);
        if rs[0].ok && a.ok && b.ok {
            f.gtri(gfx::OT_DECAL, [rs[0].xy, a.xy, b.xy], [glow, scale_rgb(glow, 90), scale_rgb(glow, 90)], Some(ST_ADD));
        }
    }
}

/// World position of intersection `at(i, j)`.
const fn node(p: i32) -> (i32, i32) {
    ((p / 16) * CELL, (p % 16) * CELL)
}

/// Write prefix + zero-padded number + suffix into buf, returns length.
fn fmt_num(buf: &mut [u8], pre: &[u8], mut n: u32, width: usize, suf: &[u8]) -> usize {
    let mut digits = [0u8; 10];
    let mut k = 0;
    loop {
        digits[k] = b'0' + (n % 10) as u8;
        n /= 10;
        k += 1;
        if n == 0 || k == 10 {
            break;
        }
    }
    while k < width {
        digits[k] = b'0';
        k += 1;
    }
    let mut p = 0;
    for &c in pre {
        buf[p] = c;
        p += 1;
    }
    for i in (0..k).rev() {
        buf[p] = digits[i];
        p += 1;
    }
    for &c in suf {
        buf[p] = c;
        p += 1;
    }
    p
}
