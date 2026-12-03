//! Night Signal — a short story for the PlayStation, made for ps1wasm as a
//! showcase of the CD-ROM drive: the game boots from its own disc (ISO 9660,
//! SYSTEM.CNF), loads its picture, sounds and script from files, and plays
//! seven radio stations from one 8-channel interleaved XA-ADPCM stream,
//! switching channels as you turn the dial. The SPU mixes the CD audio with
//! sampled rain and thunder and the noise generator's static.
//!
//! Runs bare metal (no BIOS calls); the station content is authored in
//! master.mjs, which also builds the disc.

#![no_std]
#![no_main]

mod cd;
mod gfx;
mod spu;

use gfx::{GLASS, HORIZON, LAMP};
use psx_rt::draw::{self, rgb, ST_ADD};
use psx_rt::hw::{self, btn};

// ------------------------------------------------------------------ files

static mut SECTOR: [u32; 512] = [0; 512];
static mut ROOM: [u32; 320 * 240 / 2] = [0; 320 * 240 / 2];
static mut SOUNDS: [u32; 64 * 512] = [0; 64 * 512];
static mut SCRIPT: [u32; 8 * 512] = [0; 8 * 512];

fn find(name: &[u8]) -> Option<(u32, u32)> {
    cd::find(name, unsafe { &mut *core::ptr::addr_of_mut!(SECTOR) })
}

/// Read a whole file into `buf` (rounded up to sectors); its size in bytes.
fn load(name: &[u8], buf: &mut [u32]) -> Option<usize> {
    let (lba, size) = find(name)?;
    let words = (size as usize).div_ceil(2048) * 512;
    (words <= buf.len() && cd::read(lba, &mut buf[..words])).then_some(size as usize)
}

fn bytes(buf: &'static [u32]) -> &'static [u8] {
    unsafe { core::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 4) }
}

// ------------------------------------------------------------------ script

const MUSIC: u8 = 0;
const VOICE: u8 = 1;
const MORSE: u8 = 2;
const REPLY: u8 = 3;

#[derive(Clone, Copy)]
struct Station {
    khz: i32,
    kind: u8,
    chan: u8,
    cues: &'static [u8],
    name: &'static [u8],
    blurb: [&'static [u8]; 2],
}

impl Station {
    fn cue_count(&self) -> usize {
        self.cues.len() / 44
    }
    /// (time in ms, text) of cue `i`.
    fn cue(&self, i: usize) -> (u32, &'static [u8]) {
        let c = &self.cues[i * 44..];
        (u32::from(c[0]) | u32::from(c[1]) << 8, &c[4..4 + c[2] as usize])
    }
}

fn cstr(b: &'static [u8]) -> &'static [u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

fn parse(s: &'static [u8]) -> Option<([Station; 8], usize)> {
    let u16le = |i: usize| usize::from(s[i]) | usize::from(s[i + 1]) << 8;
    if &s[..4] != b"NSIG" {
        return None;
    }
    let n = u16le(4).min(8);
    let none = Station { khz: 0, kind: MUSIC, chan: 0, cues: &[], name: &[], blurb: [&[], &[]] };
    let mut out = [none; 8];
    for (i, st) in out.iter_mut().enumerate().take(n) {
        let o = 8 + i * 112;
        let (count, at) = (u16le(o + 4), u16le(o + 6));
        *st = Station {
            khz: u16le(o) as i32,
            kind: s[o + 2],
            chan: s[o + 3],
            cues: &s[at..at + count * 44],
            name: cstr(&s[o + 8..o + 32]),
            blurb: [cstr(&s[o + 32..o + 72]), cstr(&s[o + 72..o + 112])],
        };
    }
    Some((out, n))
}

// ------------------------------------------------------------------ story

const CLIMB: [[&[u8]; 2]; 3] = [
    [b"YOU TAKE THE STORM LANTERN", b"AND CLIMB THE NINETY-SEVEN STEPS."],
    [b"THE WIND SCREAMS AT THE GALLERY.", b"YOUR HANDS SHAKE. THE WICK CATCHES."],
    [b"THE GREAT LENS BEGINS TO TURN.", b""],
];

const INTRO: [[&[u8]; 2]; 3] = [
    [b"GULL ROCK LIGHT. 1:04 A.M.", b"THE STORM HAS TAKEN THE POWER LINE."],
    [b"THE GREAT LAMP IS DARK, BUT THE", b"BATTERY RADIO STILL WORKS."],
    [b"TUNE WITH LEFT/RIGHT OR THE STICK.", b"TRIANGLE OPENS THE KEEPER'S LOG."],
];

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Intro,
    Listen,
    Climb,
    Lit,
}

#[derive(Clone, Copy)]
struct Drop {
    x: i32,
    y: i32, // 1/16 px
    vy: i32,
    len: i32,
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

const NOTES_MAX: usize = 8;

struct Game {
    st: [Station; 8],
    n: usize,
    phase: Phase,
    t: u32, // frames in the current phase
    /// Dial position in 1/16 kHz.
    dial: i32,
    held: u32,
    tuned: Option<usize>,
    strength: i32,
    chan: u8,
    /// Frames since the stream (re)started: its play position.
    stream_t: u32,
    /// Play position (ms) when cues were last checked.
    last_ms: u32,
    heard: [[bool; 64]; 2],
    copied: [bool; 2],
    found: u8,
    listened: [u32; 8],
    notes: [&'static [u8]; NOTES_MAX],
    n_notes: usize,
    /// A story message shown instead of what's on the radio: lines, frames left.
    msg: ([&'static [u8]; 2], u32),
    log_open: bool,
    prev: u16,
    rng: Rng,
    drops: [Drop; 40],
    streaks: [(i32, i32); 48],
    flash: i32,
    next_flash: i32,
    thunder_in: i32,
    beam: i32,
    ship_t: i32,
}

impl Game {
    fn new(st: [Station; 8], n: usize) -> Game {
        let mut rng = Rng(0x2545_F491);
        let drops = core::array::from_fn(|_| Drop {
            x: GLASS.0 + rng.below((GLASS.2 - GLASS.0) as u32),
            y: (GLASS.1 + rng.below(100)) * 16,
            vy: 4 + rng.below(20),
            len: 2 + rng.below(6),
        });
        let streaks = core::array::from_fn(|_| (GLASS.0 + rng.below(260), GLASS.1 + rng.below(110)));
        let mut g = Game {
            st,
            n,
            phase: Phase::Intro,
            t: 0,
            dial: 1300 * 16,
            held: 0,
            tuned: None,
            strength: 0,
            chan: 0,
            stream_t: 0,
            last_ms: 0,
            heard: [[false; 64]; 2],
            copied: [false; 2],
            found: 0,
            listened: [0; 8],
            notes: [&[]; NOTES_MAX],
            n_notes: 0,
            msg: ([&[], &[]], 0),
            log_open: false,
            prev: 0,
            rng,
            drops,
            streaks,
            flash: 0,
            next_flash: 240,
            thunder_in: -1,
            beam: 0,
            ship_t: 0,
        };
        g.note(b"STORM. POWER LINE DOWN, LAMP DARK.");
        g
    }

    fn note(&mut self, s: &'static [u8]) {
        if self.n_notes < NOTES_MAX && !self.notes[..self.n_notes].contains(&s) {
            self.notes[self.n_notes] = s;
            self.n_notes += 1;
        }
    }

    fn say(&mut self, a: &'static [u8], b: &'static [u8], frames: u32) {
        self.msg = ([a, b], frames);
    }

    /// Stations you can hear now: the Morse at 810 kHz changes once the
    /// lamp is lit.
    fn audible(&self, i: usize) -> bool {
        match self.st[i].kind {
            MORSE => self.phase != Phase::Lit,
            REPLY => self.phase == Phase::Lit,
            _ => true,
        }
    }

    fn update(&mut self, pad: &hw::Pad) {
        let press = pad.buttons & !self.prev;
        self.prev = pad.buttons;
        self.t += 1;
        self.stream_t += 1;
        if cd::poll_end() && self.stream_t > 60 || self.stream_t > 60 * 17 {
            cd::restart();
            self.stream_t = 0;
            self.last_ms = 0;
        }
        if self.msg.1 > 0 && self.msg.1 != u32::MAX {
            self.msg.1 -= 1;
        }
        if press & btn::TRIANGLE != 0 && self.phase != Phase::Climb {
            self.log_open = !self.log_open;
        }
        match self.phase {
            Phase::Intro => {
                let step = (self.t / 200) as usize;
                if step >= INTRO.len() || press & (btn::CROSS | btn::START) != 0 && self.t > 30 {
                    self.phase = Phase::Listen;
                    self.t = 0;
                } else {
                    self.msg = (INTRO[step], 2);
                }
            }
            Phase::Listen => {
                if self.copied[0] && press & btn::CROSS != 0 {
                    self.phase = Phase::Climb;
                    self.t = 0;
                    self.msg.1 = 0;
                    self.log_open = false;
                }
            }
            Phase::Climb => {
                if self.t >= 60 + 220 * CLIMB.len() as u32 {
                    self.phase = Phase::Lit;
                    self.t = 0;
                    self.note(b"LAMP LIT BY HAND AT 1:52.");
                    self.say(b"GULL ROCK LIGHT IS BURNING.", b"KEEP LISTENING ON 810 KHZ.", 400);
                }
            }
            Phase::Lit => {
                self.beam = (self.beam + 1) % 360;
                if self.t > 300 {
                    self.ship_t += 1;
                }
                if self.t == 300 {
                    self.say(b"A LIGHT BLINKS FAR OUT ON THE", b"WATER. SOMEONE HAS SEEN YOU.", 300);
                }
            }
        }
        if self.phase != Phase::Climb && self.phase != Phase::Intro && !self.log_open {
            self.tune(pad);
        }
        self.listen();
        self.weather();
    }

    fn tune(&mut self, pad: &hw::Pad) {
        let dir = (pad.buttons & btn::RIGHT != 0) as i32 - (pad.buttons & btn::LEFT != 0) as i32;
        if dir != 0 {
            self.held += 1;
            let speed = if self.held > 40 { 64 } else if self.held > 12 { 24 } else { 8 };
            self.dial += dir * speed;
        } else {
            self.held = 0;
            if pad.lx != 0 {
                self.dial += pad.lx / 2;
            } else if let Some(i) = self.tuned {
                // let go near a station: the dial settles on it
                let d = self.st[i].khz * 16 - self.dial;
                if d.abs() < 10 * 16 {
                    self.dial += d / 6 + d.signum();
                }
            }
        }
        self.dial = self.dial.clamp(gfx::KHZ_MIN * 16, gfx::KHZ_MAX * 16);
    }

    /// Signal strength, the XA channel, and what you hear on it.
    fn listen(&mut self) {
        // cues between the last check and now were heard if tuned in
        let (before, now) = (self.last_ms, self.stream_t * 1000 / 60);
        self.last_ms = now;
        let khz = self.dial / 16;
        let near = (0..self.n).filter(|&i| self.audible(i)).min_by_key(|&i| (self.st[i].khz - khz).abs());
        let (mut s, mut tuned) = (0, None);
        if let Some(i) = near {
            let d = (self.st[i].khz * 16 - self.dial).abs();
            s = (256 - (d - 4 * 16).max(0) * 256 / (18 * 16)).clamp(0, 256);
            if s > 0 {
                tuned = Some(i);
            }
            if self.st[i].chan != self.chan {
                self.chan = self.st[i].chan;
                cd::channel(self.chan);
            }
        }
        if self.phase == Phase::Climb {
            s = 0;
        }
        self.strength = s;
        self.tuned = tuned;
        let Some(i) = tuned.filter(|_| s > 150) else { return };
        let st = self.st[i];
        self.found |= 1 << i;
        self.listened[i] += 1;
        match st.kind {
            VOICE if self.listened[i] > 60 * 6 => self.note(b"ALBATROSS OVERDUE. GALE RISING."),
            MORSE | REPLY => {
                let k = (st.kind - MORSE) as usize;
                for c in 0..st.cue_count().min(64) {
                    let (t, _) = st.cue(c);
                    if t > before && t <= now {
                        self.heard[k][c] = true;
                    }
                }
                if st.kind == MORSE {
                    self.note(b"810 KHZ: MORSE. A DISTRESS CALL?");
                }
                let all = (0..st.cue_count().min(64)).all(|c| self.heard[k][c] || st.cue(c).1 == b" ");
                if all && !self.copied[k] {
                    self.copied[k] = true;
                    if k == 0 {
                        self.note(b"ALBATROSS ADRIFT NEAR GULL ROCK!");
                        self.note(b"WITHOUT THE LIGHT THEY'LL HIT THE REEF.");
                        self.say(b"THE ALBATROSS IS DRIFTING ONTO THE", b"REEF! PRESS X: LIGHT THE LAMP.", u32::MAX);
                    } else {
                        self.note(b"ALBATROSS HAS THE LIGHT IN SIGHT.");
                        self.say(b"THE ALBATROSS SEES YOUR LIGHT.", b"ALL HANDS SAFE. THE END - THANKS!", 600);
                    }
                }
            }
            _ => {}
        }
    }

    /// Rain, lightning and thunder.
    fn weather(&mut self) {
        for d in self.drops.iter_mut() {
            d.y += d.vy;
            if self.rng.0 % 7 == 0 {
                d.vy = (d.vy + 1).min(40);
            }
            if d.y > GLASS.3 * 16 {
                d.x = GLASS.0 + self.rng.below((GLASS.2 - GLASS.0) as u32);
                d.y = GLASS.1 * 16;
                d.vy = 2 + self.rng.below(12);
                d.len = 2 + self.rng.below(6);
            }
        }
        for s in self.streaks.iter_mut() {
            s.0 -= 3;
            s.1 += 9;
            if s.1 > GLASS.3 {
                s.1 -= GLASS.3 - GLASS.1;
                s.0 = GLASS.0 + self.rng.below(300);
            }
        }
        self.rng.next();
        self.flash = (self.flash - 24).max(0);
        self.next_flash -= 1;
        if self.next_flash <= 0 {
            self.flash = 255;
            self.next_flash = 360 + self.rng.below(900);
            self.thunder_in = 10 + self.rng.below(60);
        } else if self.next_flash == 6 && self.rng.below(2) == 0 {
            self.flash = 140; // a flicker before the next strike
        }
        if self.thunder_in >= 0 {
            self.thunder_in -= 1;
            if self.thunder_in < 0 {
                let v = 0x3800 - self.rng.below(0x1800) as u16;
                spu::volume(spu::THUNDER, v, v - 0x600);
                spu::key_on(spu::THUNDER);
            }
        }
    }

    fn mix(&self) {
        let s = self.strength as u32;
        let radio = if self.phase == Phase::Climb { 0 } else { s * s / 256 * 0x5800 / 256 };
        spu::cd_volume(radio as u16);
        let st = if self.phase == Phase::Climb { 0 } else { 0x0300 + (256 - s) * 0x0A00 / 256 + self.flash as u32 * 6 };
        spu::volume(spu::STATIC, st as u16, st as u16);
        let rain = if self.phase == Phase::Climb { 0x2C00 } else { 0x1400 };
        spu::volume(spu::RAIN, rain, rain);
    }

    // -------------------------------------------------------------- drawing

    fn draw(&self) {
        gfx::clip(GLASS.0, GLASS.1, GLASS.2, GLASS.3);
        if self.phase == Phase::Lit {
            self.draw_light();
        }
        for &(x, y) in &self.streaks {
            gfx::line((x, y), (x - 3, y + 9), rgb(0, 0, 0), rgb(28, 32, 40), ST_ADD);
        }
        if self.flash > 0 {
            let f = self.flash as u32;
            gfx::quad(
                [(GLASS.0, GLASS.1), (GLASS.2, GLASS.1), (GLASS.0, HORIZON + 10), (GLASS.2, HORIZON + 10)],
                [rgb(f * 3 / 4, f * 3 / 4, f), rgb(f / 2, f / 2, f * 3 / 4), rgb(f / 4, f / 4, f / 3), rgb(f / 5, f / 5, f / 4)],
                ST_ADD,
            );
        }
        for d in &self.drops {
            let y = d.y / 16;
            gfx::line((d.x, y - d.len), (d.x, y), rgb(4, 5, 6), rgb(60, 66, 76), ST_ADD);
        }
        gfx::unclip();
        // window bars
        let bar = draw::scale(rgb(70, 42, 24), 200 + self.flash as u32 / 4);
        gfx::rect(159, GLASS.1, 3, GLASS.3 - GLASS.1, bar);
        gfx::rect(GLASS.0, 63, GLASS.2 - GLASS.0, 3, bar);
        if self.flash > 0 {
            let f = self.flash as u32 / 8;
            gfx::rect_blend(0, 0, 320, 240, rgb(f, f, f + 4), ST_ADD);
        }

        let name: &[u8] = match self.tuned {
            Some(i) if self.strength > 60 => self.st[i].name,
            _ => b"",
        };
        let (mut marks, mut n) = ([0i32; 8], 0);
        for i in (0..self.n).filter(|&i| self.audible(i)) {
            marks[n] = self.st[i].khz;
            n += 1;
        }
        gfx::dial(self.dial / 16, &marks[..n], name, 200 + (self.rng.0 % 12));
        gfx::magic_eye(self.strength, (self.rng.0 % 9) as i32);

        self.draw_caption();
        if self.log_open {
            self.draw_log();
        }
        if self.phase == Phase::Climb {
            self.draw_climb();
        }
        if self.phase == Phase::Intro && self.t < 64 {
            gfx::fade(255 - self.t * 4);
        }
    }

    /// The lighthouse beam sweeping round, and later the ship's lights.
    fn draw_light(&self) {
        let (lx, ly) = LAMP;
        // two opposite beams; cos/sin from a coarse table (degrees)
        let c = cos(self.beam);
        let s = cos(self.beam + 270);
        for side in [1, -1] {
            let dx = c * side; // -128..128: across the window
            let facing = s * side; // > 0: towards the viewer
            if facing < 0 && dx.abs() < 40 {
                continue; // behind the tower
            }
            // a cone: longer the more it points across, a soft halo round a core
            let len = 16 + dx.abs() * 2;
            let ex = lx + dx * len / 128;
            let w = 4 + len / 6;
            let k = if facing > 0 { 150 } else { 100 };
            let core = rgb(k, k * 9 / 10, k * 6 / 10);
            let halo = draw::scale(core, 110);
            gfx::quad([(lx, ly - 3), (ex, ly - w), (lx, ly + 3), (ex, ly + w)], [halo, 0, halo, 0], ST_ADD);
            gfx::quad([(lx, ly - 1), (ex, ly - w / 3), (lx, ly + 1), (ex, ly + w / 3)], [core, 0, core, 0], ST_ADD);
        }
        let face = s.max(0) as u32; // 0..128
        gfx::glow(lx, ly, 8 + (face / 6) as i32, rgb(120 + face, 110 + face, 70 + face / 2));
        if face > 110 {
            let f = (face - 110) * 3;
            gfx::rect_blend(GLASS.0, GLASS.1, GLASS.2 - GLASS.0, GLASS.3 - GLASS.1, rgb(f, f, f * 3 / 4), ST_ADD);
        }
        if self.ship_t > 0 {
            let x = 60 + (self.ship_t / 30).min(120);
            let y = HORIZON + 1 + (self.ship_t / 600).min(3);
            let blink = (self.ship_t / 20) % 4 != 0;
            gfx::glow(x, y - 2, 4, rgb(110, 110, 90));
            gfx::rect(x, y - 3, 1, 1, rgb(255, 255, 230));
            if blink {
                gfx::rect(x - 2, y, 1, 1, rgb(255, 40, 30));
                gfx::rect(x + 2, y, 1, 1, rgb(40, 255, 80));
            }
        }
    }

    fn draw_caption(&self) {
        let (lines, color): ([&[u8]; 2], u32) = if self.msg.1 > 0 {
            (self.msg.0, rgb(255, 236, 180))
        } else if let Some(i) = self.tuned.filter(|_| self.strength > 150) {
            let st = &self.st[i];
            match st.kind {
                VOICE => {
                    // the latest caption and the one before it
                    let now = self.stream_t * 1000 / 60;
                    let cur = (0..st.cue_count()).filter(|&c| st.cue(c).0 <= now).last();
                    match cur {
                        Some(c) => ([if c > 0 { st.cue(c - 1).1 } else { b"" }, st.cue(c).1], rgb(200, 220, 255)),
                        None => (st.blurb, rgb(200, 200, 200)),
                    }
                }
                MORSE | REPLY => return self.draw_copy(st),
                _ => (st.blurb, rgb(200, 200, 200)),
            }
        } else if self.phase == Phase::Listen || self.phase == Phase::Lit {
            ([b"", b"STATIC."], rgb(130, 130, 130))
        } else {
            return;
        };
        if lines[0].is_empty() && lines[1].is_empty() {
            return;
        }
        gfx::rect_blend(0, 212, 320, 28, rgb(110, 110, 110), draw::ST_SUB);
        gfx::text_c(216, lines[0], color);
        gfx::text_c(227, lines[1], color);
    }

    /// The Morse copied so far ('_' for characters not yet heard), wrapped
    /// over two lines.
    fn draw_copy(&self, st: &Station) {
        let k = (st.kind - MORSE) as usize;
        let n = st.cue_count().min(64);
        let mut line = [[b' '; 40]; 2];
        let (mut row, mut col) = (0, 0);
        let mut c = 0;
        while c < n && row < 2 {
            // whole words: wrap before one that doesn't fit
            let mut end = c;
            while end < n && st.cue(end).1 != b" " {
                end += 1;
            }
            if col + (end - c) > 38 {
                row += 1;
                col = 0;
                if row == 2 {
                    break;
                }
            }
            for w in c..end {
                line[row][col] = if self.heard[k][w] { st.cue(w).1[0] } else { b'_' };
                col += 1;
            }
            col += 1;
            c = end + 1;
        }
        gfx::rect_blend(0, 212, 320, 28, rgb(110, 110, 110), draw::ST_SUB);
        let color = if self.copied[k] { rgb(160, 255, 170) } else { rgb(255, 220, 150) };
        for (r, l) in line.iter().enumerate() {
            let len = l.iter().rposition(|&b| b != b' ').map_or(0, |p| p + 1);
            gfx::text(160 - 4 * 38, 216 + 11 * r as i32, &l[..len], color);
        }
    }

    fn draw_log(&self) {
        gfx::rect_blend(16, 16, 288, 184, rgb(150, 150, 150), draw::ST_SUB);
        gfx::rect_blend(16, 16, 288, 184, rgb(24, 18, 10), ST_ADD);
        let ink = rgb(240, 220, 170);
        gfx::text(28, 26, b"KEEPER'S LOG - GULL ROCK LIGHT", rgb(255, 200, 120));
        let mut y = 42;
        for i in 0..self.n {
            if self.found & (1 << i) != 0 {
                let st = &self.st[i];
                let mut f = [b' '; 5];
                let mut v = st.khz;
                for p in (0..4).rev() {
                    f[p] = if v > 0 { b'0' + (v % 10) as u8 } else { b' ' };
                    v /= 10;
                }
                gfx::text(28, y, &f, ink);
                gfx::text(28 + 48, y, st.name, ink);
                y += 10;
            }
        }
        if y == 42 {
            gfx::text(28, y, b"NO STATIONS FOUND YET.", ink);
            y += 10;
        }
        y += 6;
        for i in 0..self.n_notes {
            gfx::text(28, y, b"-", rgb(255, 200, 120));
            gfx::text(40, y, self.notes[i], ink);
            y += 10;
        }
        gfx::text_c(186, b"TRIANGLE: CLOSE", rgb(150, 140, 120));
    }

    fn draw_climb(&self) {
        let t = self.t;
        let dark = if t < 60 { t * 255 / 60 } else if t > 60 + 220 * 3 - 60 { (60 + 220 * 3 - t) * 255 / 60 } else { 255 };
        gfx::fade(dark);
        if t >= 60 && dark > 200 {
            // the storm lantern, swaying as you climb
            let sway = cos((t * 3) as i32) / 16;
            let f = 150 + (t * 7 % 13) as u32;
            gfx::glow(160 + sway, 70, 60, rgb(f / 2, f / 3, f / 8));
            gfx::glow(160 + sway, 70, 10, rgb(f, f * 3 / 4, f / 3));
        }
        if t >= 60 {
            let i = ((t - 60) / 220).min(2) as usize;
            let local = (t - 60) % 220;
            let a = if local < 30 { local * 8 } else if local > 190 { (220 - local) * 8 } else { 240 };
            let c = rgb(a, a * 9 / 10, a * 7 / 10);
            gfx::text_c(104, CLIMB[i][0], c);
            gfx::text_c(118, CLIMB[i][1], c);
        }
    }
}

/// cos(deg) * 128 from a quarter-wave table.
fn cos(deg: i32) -> i32 {
    const Q: [i32; 10] = [128, 126, 120, 111, 98, 82, 64, 44, 22, 0];
    let d = deg.rem_euclid(360);
    let q = |a: i32| {
        let i = (a / 10) as usize;
        let f = a % 10;
        if i >= 9 { 0 } else { Q[i] + (Q[i + 1] - Q[i]) * f / 10 }
    };
    match d {
        0..=89 => q(d),
        90..=179 => -q(180 - d),
        180..=269 => -q(d - 180),
        _ => q(360 - d),
    }
}

fn error_screen(msg: &[u8]) -> ! {
    hw::display_on(true);
    let mut buf = 0;
    loop {
        draw::begin(buf);
        draw::fill(0, buf * 240, 320, 240, 0);
        gfx::text_c(100, b"NIGHT SIGNAL", rgb(255, 200, 120));
        gfx::text_c(120, msg, rgb(220, 220, 220));
        hw::draw_sync();
        hw::vsync();
        hw::display_at(buf * 240);
        buf ^= 1;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_main() -> ! {
    hw::init();
    draw::init(640, 480);
    spu::init();
    if !cd::init() {
        error_screen(b"PLEASE BOOT ME FROM MY DISC.");
    }
    // a title card while the files load
    draw::begin(0);
    draw::fill(0, 0, 320, 240, 0);
    gfx::text_c(104, b"NIGHT SIGNAL", rgb(255, 200, 120));
    gfx::text_c(122, b"A STORY IN EIGHT CHANNELS", rgb(140, 130, 120));
    hw::draw_sync();
    hw::display_at(0);
    hw::display_on(true);
    let room = unsafe { &mut *core::ptr::addr_of_mut!(ROOM) };
    let sounds = unsafe { &mut *core::ptr::addr_of_mut!(SOUNDS) };
    let script = unsafe { &mut *core::ptr::addr_of_mut!(SCRIPT) };
    let ok = load(b"ROOM.IMG;1", room).is_some() && load(b"SOUNDS.SPU;1", sounds).is_some() && load(b"SCRIPT.DAT;1", script).is_some();
    let xa = find(b"RADIO.XA;1");
    let parsed = parse(bytes(script));
    let (Some((xa_lba, _)), Some((st, n)), true) = (xa, parsed, ok) else {
        error_screen(b"DISC READ ERROR.");
    };
    hw::upload(320, 0, 320, 240, room);

    // SOUNDS.SPU: u32 count, u32 offsets, then the ADPCM data
    let count = sounds[0] as usize;
    let head = 1 + count;
    spu::upload(spu::BASE, &sounds[head..]);
    let at = |i: usize| spu::BASE + sounds[1 + i];
    spu::voice(spu::RAIN, at(0), 0x0800, 10);
    spu::voice(spu::STATIC, spu::BASE, 0x1000, 10);
    spu::noise_voice(spu::STATIC);
    spu::voice(spu::THUNDER, at(1), 0x0800, 20);
    spu::key_on(spu::RAIN);
    spu::key_on(spu::STATIC);

    let mut game = Game::new(st, n);
    game.listen();
    cd::stream(xa_lba, game.chan);
    let mut buf = 1;
    loop {
        let pad = hw::read_pad();
        game.update(&pad);
        game.mix();
        gfx::begin(buf);
        game.draw();
        hw::draw_sync();
        hw::vsync();
        hw::display_at(buf * 240);
        buf ^= 1;
    }
}
