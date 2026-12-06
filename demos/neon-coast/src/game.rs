//! Game logic: the story, courier jobs, heat and police pursuits, camera,
//! HUD, title. Original setting and characters: Rosa and Milo, a couple
//! with a debt, pull one last job in the sunny, crooked city of Neon Coast,
//! with half the town filming them on its phones.

use crate::car::{self, Car, Input, Kind, FX};
use crate::gfx::{self, Frame, ST_ADD, ST_HALF};
use crate::gte::{self, SV, V3};
use psx_rt::hw::{btn, Pad};
use crate::math::{self, rgb, scale_rgb, Rng};
use crate::sky;
use crate::world::{self, View, CELL, LAND_MAX, LAND_MIN, N};

const CIVS: usize = 14;
const COPS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Title,
    Play,
    Paused,
    /// The story's last card, over the city; then free driving.
    Ending,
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
    },
    Mission {
        title: b"2. TOOLS",
        pickup: (at(9, 1), b"DOC'S GARAGE"),
        drop: (at(8, 7), b"PALMS MOTEL"),
        intro: [
            (ROSA, b"DOC HAS THE GEAR. HE CLOSES", b"WHEN THE GAME COMES ON."),
            (MILO, b"WHICH GAME?", b""),
            (ROSA, b"ANY GAME. DRIVE.", b""),
        ],
        got: [(MILO, b"DOC SAYS HI. AND THAT WE'RE", b"IDIOTS."), (ROSA, b"DOC'S RIGHT. GET BACK BEFORE", b"THE MANAGER COUNTS THE CARS.")],
        heat: 0,
        secs: 75,
        clean: false,
        done: [(ROSA, b"CORAL BANK. THE VAULT'S ON A", b"TIMER AT SUNSET. WE'LL BE THERE."), (MILO, b"ROMANTIC.", b"")],
        pay: 0,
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
    },
];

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
    big: Option<(&'static [u8], u32)>,
    big_timer: i32,
    pub perf_polys: u32,
    pub perf_vbl: u32,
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
            big: None,
            big_timer: 0,
            perf_polys: 0,
            perf_vbl: 0,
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
        g
    }

    fn reset_player(&mut self) {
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
        self.msg_timer = 30 * 5;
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
        let (px, pz) = (self.player.wx() / CELL, self.player.wz() / CELL);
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
        if self.mode != Mode::Paused {
            let speedup = if pad.buttons & btn::SELECT != 0 { 24 } else { 1 };
            self.tod = (self.tod + speedup) % (24 * 256);
        }

        match self.mode {
            Mode::Title => {
                if pressed & (btn::START | btn::CROSS) != 0 {
                    self.mode = Mode::Play;
                    self.reset_player();
                    self.tod = 6 * 256; // dawn: the gates open at six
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
            Mode::Play => {
                if pressed & btn::START != 0 {
                    self.mode = Mode::Paused;
                    return;
                }
            }
        }
        if pressed & btn::TRIANGLE != 0 {
            self.cam_mode = (self.cam_mode + 1) % 3;
        }

        // ---- player
        // (input stays live while "PULL OVER!" shows: you can still escape)
        let mut inp = Input { throttle: 0, brake: 0, steer: 0, handbrake: pad.buttons & btn::CIRCLE != 0 };
        {
            if pad.buttons & (btn::CROSS | btn::R2 | btn::UP) != 0 {
                inp.throttle = 256;
            }
            if pad.buttons & (btn::SQUARE | btn::L2 | btn::DOWN) != 0 {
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
        let impact = car::drive(&mut self.player, &inp);
        if impact > 12 * FX {
            self.shake = (impact / FX).min(20);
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
                let strong = hit > 10 * FX;
                if strong {
                    self.shake = (hit / FX).min(16);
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

        self.update_heat();
        self.update_job();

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
        if lateral > 3 * FX && self.player.fwd_speed().abs() > 6 * FX {
            self.views += 13 + self.views / 400;
        }
        if self.heat > 0 {
            self.views += 2 * self.heat as u32;
        }
        self.big_timer = (self.big_timer - 1).max(0);
        self.shake = (self.shake - 1).max(0);
    }

    fn update_traffic(&mut self) {
        let p = (self.player.wx(), self.player.wz());
        for k in 0..CIVS {
            car::traffic_step(&mut self.cars, k, &mut self.rng, p);
            // recycle cars that are far away
            let c = &self.cars[k];
            if math::len2(c.wx() - p.0, c.wz() - p.1) > 7000 && self.mode == Mode::Play {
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
            if level > 0 {
                car::police_step(cop, p, level);
            } else {
                car::give_up(cop);
            }
        }
    }

    fn update_heat(&mut self) {
        let p = (self.player.wx(), self.player.wz());
        let wanted_cops = [0, 1, 2, 2, 3, 4][self.heat as usize];
        let mut active = 0;
        let mut close = false;
        let mut touching = false;
        for k in CIVS..CIVS + COPS {
            let c = &self.cars[k];
            if !c.active {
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
        if self.heat > 0 && touching && self.player.fwd_speed().abs() < 3 * FX {
            self.busted_timer += 1;
            if self.busted_timer > 60 {
                self.busted_timer = 0;
                self.cash = (self.cash - 300).max(0);
                self.heat = 0;
                self.announce(b"BUSTED", rgb(80, 140, 255));
                for cop in &mut self.cars[CIVS..CIVS + COPS] {
                    cop.active = false;
                }
                self.reset_player();
                self.queued = 0;
                if self.story < STORY.len() {
                    self.say(ROSA, b"BAIL TOOK $300. NO MORE", b"MISTAKES. WE GO AGAIN.");
                    self.next_at = self.frame + 30 * 4;
                } else {
                    self.say(ROSA, b"THEY TOOK $300 IN 'FINES'.", b"I'LL GET YOU A NEW JOB.");
                    self.new_job();
                }
            }
        } else {
            self.busted_timer = 0;
        }
        // evading: heat drops while no cop is near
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
        let (px, pz) = (self.player.wx(), self.player.wz());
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
        let (px, pz) = (self.player.wx(), self.player.wz());
        let d = math::len2((self.marker.0 - px) / 4, (self.marker.1 - pz) / 4) * 4;
        match self.job {
            Job::Pickup => {
                if d < 200 {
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
                }
            }
        }
    }

    // ------------------------------------------------------------ camera

    fn camera(&mut self) {
        let v = &mut self.view;
        if self.mode == Mode::Title || self.mode == Mode::Ending {
            // slow orbit around downtown
            let a = (self.frame as i32 * 3) & 4095;
            let c = N * CELL / 2;
            let r = 3200;
            let pos = [c - ((math::sin(a) * r) >> 12), -1100, c - ((math::cos(a) * r) >> 12)];
            v.set_camera(pos, a, 230);
            return;
        }
        let p = &self.player;
        let d = math::angle_diff(p.yaw, self.cam_yaw);
        self.cam_yaw = (self.cam_yaw + d / 6) & 4095;
        let (dist, height, pitch) = match self.cam_mode {
            0 => (430, 170, 150),
            1 => (900, 520, 330),
            _ => (-60, 60, 30),
        };
        let yaw = if self.cam_mode == 2 { p.yaw } else { self.cam_yaw };
        // pull the chase camera in front of walls it would end up inside
        let mut dist = dist;
        while dist > 120 && world::collide(p.wx() - ((math::sin(yaw) * dist) >> 12), p.wz() - ((math::cos(yaw) * dist) >> 12), 30).2 && height < 400 {
            dist -= 60;
        }
        let mut pos = [p.wx() - ((math::sin(yaw) * dist) >> 12), -height, p.wz() - ((math::cos(yaw) * dist) >> 12)];
        if self.shake > 0 {
            let s = self.shake;
            pos[0] += ((self.frame * 7919) % 7) as i32 * s / 4 - s;
            pos[1] += ((self.frame * 104_729) % 5) as i32 * s / 4 - s / 2;
        }
        v.set_camera(pos, yaw, pitch);
    }

    // ------------------------------------------------------------ render

    pub fn render(&mut self, f: &mut Frame) {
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
        if cfg!(feature = "perf") {
            let n = fmt_num(&mut buf, b"P", self.perf_polys, 4, b"");
            f.text(10, 34, &buf[..n], rgb(255, 255, 0));
            let n = fmt_num(&mut buf, b"T", self.perf_vbl, 2, b"");
            f.text(10, 46, &buf[..n], rgb(255, 255, 0));
        }
        // speed
        let kmh = self.player.fwd_speed().abs() * 13 / (4 * FX);
        let n = fmt_num(&mut buf, b"", kmh as u32, 3, b" KM/H");
        f.text(10, 222, &buf[..n], rgb(255, 255, 255));
        // clock
        let (hh, mm) = (self.tod / 256, (self.tod % 256) * 60 / 256);
        let mut clk = [b'0'; 5];
        clk[0] += (hh / 10) as u8;
        clk[1] += (hh % 10) as u8;
        clk[2] = b':';
        clk[3] += (mm / 10) as u8;
        clk[4] += (mm % 10) as u8;
        f.text(258, 84, &clk, rgb(255, 255, 255));
        // job info
        let (px, pz) = (self.player.wx(), self.player.wz());
        let d = math::len2((self.marker.0 - px) / 4, (self.marker.1 - pz) / 4) * 4;
        let n = fmt_num(&mut buf, b"", (d * 3 / 100) as u32, 1, b"M");
        let w = (self.place.len() + 1 + n) as i32 * 8;
        f.text(160 - w / 2, 40, self.place, rgb(255, 220, 150));
        f.text(160 - w / 2 + (self.place.len() as i32 + 1) * 8, 40, &buf[..n], rgb(255, 255, 255));
        // views: the city films you
        if self.views > 0 {
            let (v, suf): (u32, &[u8]) = if self.views >= 1_000_000 { (self.views / 1_000_000, b"M VIEWS") } else if self.views >= 1000 { (self.views / 1000, b"K VIEWS") } else { (self.views, b" VIEWS") };
            let n = fmt_num(&mut buf, b"", v, 1, suf);
            f.text(10, 34, &buf[..n], rgb(255, 120, 200));
        }
        if self.job == Job::Deliver && self.timer > 0 {
            let s = (self.timer + 29) / 30;
            let mut tb = *b"TIME 0:00";
            tb[5] = b'0' + (s / 60).min(9) as u8;
            tb[7] = b'0' + ((s % 60) / 10) as u8;
            tb[8] = b'0' + (s % 10) as u8;
            let c = if s <= 10 && (self.frame / 8) % 2 == 0 { rgb(255, 60, 60) } else { rgb(255, 255, 255) };
            f.text(124, 52, &tb, c);
        }
        if self.clean && self.heat > 0 && self.job == Job::Deliver {
            f.text(112, 64, b"LOSE THE COPS", rgb(255, 90, 60));
        } else if self.hot {
            f.text(138, 64, b"HOT!", rgb(255, 90, 60));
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
            f.big_text(160 - 72, 90, 24, b"PAUSED", rgb(255, 255, 255), rgb(160, 160, 220));
            f.text(80, 124, b"START  RESUME", rgb(255, 255, 255));
            f.text(80, 136, b"SELECT FAST-FORWARD TIME", rgb(200, 200, 200));
        }
        // panels below the text
        if self.msg_timer > 0 {
            f.rect_st(0, 8, 182, 304, 28, rgb(30, 10, 40), ST_HALF);
        }
        if self.mode == Mode::Paused {
            f.rect_st(0, 0, 0, 320, 240, rgb(20, 20, 40), ST_HALF);
        }
        self.arrow(f);
        self.minimap(f);
        f.hud_state();
    }

    fn arrow(&self, f: &mut Frame) {
        let (px, pz) = (self.player.wx(), self.player.wz());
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
        let (px, py) = to(self.player.wx(), self.player.wz());
        let (s, c) = (math::sin(self.player.yaw), math::cos(self.player.yaw));
        let p = |fw: i32, rt: i32| gfx::xy(px + ((s * fw + c * rt) >> 12), py - ((c * fw - s * rt) >> 12));
        f.gtri(0, [p(5, 0), p(-3, 3), p(-3, -3)], [rgb(255, 255, 255); 3], None);
        // marker
        if (self.frame / 8) % 2 == 0 {
            let (x, y) = to(self.marker.0, self.marker.1);
            let col = if self.job == Job::Pickup { rgb(255, 210, 40) } else { rgb(60, 255, 110) };
            f.rect(0, x - 2, y - 2, 4, 4, col);
        }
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
        if (self.frame / 15) % 2 == 0 {
            f.text(116, 150, b"PRESS START", rgb(255, 255, 255));
        }
        f.text(28, 186, b"X/UP GAS  SQUARE/DOWN BRAKE", rgb(220, 220, 220));
        f.text(28, 197, b"O HANDBRAKE  TRIANGLE CAMERA", rgb(220, 220, 220));
        f.text(28, 208, b"SELECT FAST-FORWARD TIME", rgb(220, 220, 220));
        f.rect_st(0, 20, 180, 280, 40, rgb(20, 10, 30), ST_HALF);
        f.hud_state();
    }
}

impl Game {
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
