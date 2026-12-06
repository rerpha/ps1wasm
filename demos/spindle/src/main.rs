//! Spindle — a CD player for the PlayStation in the style of the classic
//! skinnable desktop players, made for ps1wasm. It boots from its own
//! mixed-mode disc and plays the CD-DA tracks after the data track.
//!
//! Shows off CD-DA: the table of contents (GetTN/GetTD), Play with
//! autopause, position (GetlocP), seeking, the CD audio volume matrix
//! (stereo, mono, reversed), and the SPU mixing CD audio (volume, balance,
//! reverb). The spectrum analyser and oscilloscope are the real music: the
//! SPU writes CD audio into capture buffers in its RAM, read back by DMA
//! and run through a little DFT. The full-screen visualiser feeds the last
//! frame back as a texture, zoomed and turned. Bare metal, no BIOS calls.

#![no_std]
#![no_main]

use psx_rt::cd;
use psx_rt::draw::{self, rgb, xy};
use psx_rt::gte::{cos, sin};
use psx_rt::hw::{self, btn};
use psx_rt::ot::{self, Frame, ST_ADD};
use psx_rt::spu;

const MAX_TRACKS: usize = 12;
const BANDS: usize = 18;

#[derive(Clone, Copy, Default)]
struct Track {
    number: u8,
    len: u32, // seconds
    title: [u8; 24],
    artist: [u8; 24],
}

fn trim(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Copy, PartialEq)]
enum Vis {
    Bars,
    Scope,
    Full,
}

#[derive(Clone, Copy, PartialEq)]
enum Output {
    Stereo,
    Mono,
    Reverse,
    Hall,
}

struct Player {
    tracks: [Track; MAX_TRACKS],
    n: usize,
    cur: usize,
    sel: usize,
    state: State,
    /// Seconds into the current track, and frames since it was read.
    pos: u32,
    pos_frames: u32,
    abs: u32,
    volume: i32,  // 0..16
    balance: i32, // -8..8
    output: Output,
    shuffle: bool,
    repeat: bool,
    vis: Vis,
    bands: [i32; BANDS],
    peaks: [i32; BANDS],
    scope: [i16; 128],
    t: u32,
    prev: u16,
    held: u32,
    rng: u32,
    message: (&'static [u8], u32),
    vis_since: u32,
}

// ------------------------------------------------------------------ audio

static mut CAPTURE: [u32; 256] = [0; 256]; // 256 samples left + 256 right

/// cos/sin of each band's frequency for a 256-sample DFT (44.1 kHz), and a
/// Hann window.
const BINS: [u32; BANDS] = [1, 2, 3, 4, 5, 6, 8, 10, 12, 15, 19, 24, 30, 37, 46, 57, 72, 90];

impl Player {
    /// The last ~6 ms of CD audio from the SPU's capture buffers: spectrum
    /// bands (with falling peaks) and the oscilloscope trace.
    fn analyse(&mut self) {
        let cap = unsafe { &mut *core::ptr::addr_of_mut!(CAPTURE) };
        // the half not being written: 256 samples = 512 bytes
        let half = if spu::capture_half() == 0 { 0x200 } else { 0 };
        spu::read(half, &mut cap[..128]);
        spu::read(0x400 + half, &mut cap[128..]);
        let sample = |i: usize| -> i32 {
            let w = |k: usize| (cap[k / 2] >> ((k & 1) * 16)) as i16 as i32;
            (w(i) + w(256 + i)) / 2
        };
        for k in 0..128 {
            self.scope[k] = sample(k * 2) as i16;
        }
        for (b, &bin) in BINS.iter().enumerate() {
            let (mut re, mut im) = (0i32, 0i32);
            let mut i = 0;
            while i < 256 {
                // Hann window, then correlate with the band's frequency
                let w = 2048 - cos((i as i32) * 16) / 2;
                let s = sample(i) * w / 4096;
                let a = (bin as i32 * i as i32 * 16) & 4095;
                re += s * cos(a) / 4096;
                im += s * sin(a) / 4096;
                i += 2; // every other sample: 22 kHz is plenty for a picture
            }
            let mag = (re.unsigned_abs() + im.unsigned_abs()) as i32;
            // log-ish height 0..48
            let mut h = 0;
            let mut m = mag >> 6;
            while m > 0 && h < 48 {
                h += 4;
                m >>= 1;
            }
            self.bands[b] = if h > self.bands[b] { h } else { (self.bands[b] - 2).max(h) };
            self.peaks[b] = if self.bands[b] >= self.peaks[b] { self.bands[b] } else { self.peaks[b] - (self.t % 2) as i32 };
        }
    }

    fn apply_output(&self) {
        let v = (self.volume * 0x7FFF / 16) as u32;
        let l = v * (8 - self.balance.max(0)) as u32 / 8;
        let r = v * (8 + self.balance.min(0)) as u32 / 8;
        spu::cd_volume(l as u16, r as u16);
        match self.output {
            Output::Stereo | Output::Hall => cd::volume(0x80, 0, 0x80, 0),
            Output::Mono => cd::volume(0x40, 0x40, 0x40, 0x40),
            Output::Reverse => cd::volume(0, 0x80, 0, 0x80),
        }
        spu::cd_audio(true, self.output == Output::Hall);
    }

    // -------------------------------------------------------------- control

    fn say(&mut self, m: &'static [u8]) {
        self.message = (m, 90);
    }

    fn play(&mut self, k: usize) {
        if k >= self.n {
            return;
        }
        self.cur = k;
        self.sel = k;
        if cd::play(self.tracks[k].number) {
            self.state = State::Playing;
            self.pos = 0;
            self.pos_frames = 0;
        }
    }

    fn next_index(&mut self, step: i32) -> Option<usize> {
        if self.shuffle && self.n > 1 {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 17;
            self.rng ^= self.rng << 5;
            let k = (self.cur + 1 + (self.rng as usize % (self.n - 1))) % self.n;
            return Some(k);
        }
        let k = self.cur as i32 + step;
        if k >= self.n as i32 {
            self.repeat.then_some(0)
        } else if k < 0 {
            Some(0)
        } else {
            Some(k as usize)
        }
    }

    fn seek(&mut self, secs: i32) {
        if self.state == State::Stopped {
            return;
        }
        if secs < 0 && self.pos as i32 + secs < 0 {
            self.play(self.cur);
            return;
        }
        let target = (self.abs as i32 + secs * 75).max(0) as u32;
        if cd::play_from(target) {
            self.state = State::Playing;
            self.pos = (self.pos as i32 + secs).max(0) as u32;
            self.pos_frames = 0;
        }
    }

    fn update(&mut self, pad: &hw::Pad) {
        let press = pad.buttons & !self.prev;
        let repeatable = if pad.buttons == self.prev && pad.buttons != 0 { self.held += 1; self.held > 18 && self.held % 6 == 0 } else { self.held = 0; false };
        let hit = |m: u16| press & m != 0 || (repeatable && pad.buttons & m != 0);
        self.prev = pad.buttons;
        self.t += 1;
        self.pos_frames += 1;
        self.message.1 = self.message.1.saturating_sub(1);

        if press & btn::CROSS != 0 {
            match (self.state, self.sel == self.cur) {
                (State::Playing, true) => {
                    cd::pause();
                    self.state = State::Paused;
                }
                (State::Paused, true) => {
                    // resume from where the head is
                    if cd::play_from(self.abs) {
                        self.state = State::Playing;
                        self.pos_frames = 0;
                    }
                }
                _ => self.play(self.sel),
            }
        }
        if press & btn::SQUARE != 0 {
            cd::stop();
            self.state = State::Stopped;
            self.pos = 0;
        }
        if press & btn::R1 != 0 {
            if let Some(k) = self.next_index(1) {
                self.play(k);
            }
        }
        if press & btn::L1 != 0 {
            if let Some(k) = self.next_index(-1) {
                self.play(k);
            }
        }
        if hit(btn::RIGHT) {
            self.seek(5);
        }
        if hit(btn::LEFT) {
            self.seek(-5);
        }
        if hit(btn::DOWN) {
            self.sel = (self.sel + 1) % self.n.max(1);
        }
        if hit(btn::UP) {
            self.sel = (self.sel + self.n.max(1) - 1) % self.n.max(1);
        }
        let mut out_changed = false;
        if hit(btn::R2) && self.volume < 16 {
            self.volume += 1;
            out_changed = true;
        }
        if hit(btn::L2) && self.volume > 0 {
            self.volume -= 1;
            out_changed = true;
        }
        let bal = pad.rx / 16;
        if pad.analog && bal != self.balance {
            self.balance = bal.clamp(-8, 8);
            out_changed = true;
        }
        if press & btn::CIRCLE != 0 {
            self.output = match self.output {
                Output::Stereo => Output::Mono,
                Output::Mono => Output::Reverse,
                Output::Reverse => Output::Hall,
                Output::Hall => Output::Stereo,
            };
            self.say(match self.output {
                Output::Stereo => b"OUTPUT: STEREO",
                Output::Mono => b"OUTPUT: MONO (CD VOLUME MATRIX)",
                Output::Reverse => b"OUTPUT: LEFT/RIGHT SWAPPED",
                Output::Hall => b"OUTPUT: CONCERT HALL (SPU REVERB)",
            });
            out_changed = true;
        }
        if out_changed {
            self.apply_output();
        }
        if press & btn::SELECT != 0 {
            self.shuffle = !self.shuffle;
            self.say(if self.shuffle { b"SHUFFLE ON" } else { b"SHUFFLE OFF" });
        }
        if press & btn::START != 0 {
            self.repeat = !self.repeat;
            self.say(if self.repeat { b"REPEAT ALL ON" } else { b"REPEAT OFF" });
        }
        if press & btn::TRIANGLE != 0 {
            self.vis_since = self.t;
            self.vis = match self.vis {
                Vis::Bars => Vis::Scope,
                Vis::Scope => Vis::Full,
                Vis::Full => Vis::Bars,
            };
        }

        // the drive: a finished track (autopause), and the head's position
        if cd::track_ended() && self.state == State::Playing {
            match self.next_index(1) {
                Some(k) => self.play(k),
                None => {
                    self.state = State::Stopped;
                    self.pos = 0;
                }
            }
        }
        if self.state == State::Playing && self.t % 15 == 0 {
            if let Some((track, rel, abs)) = cd::position() {
                if let Some(k) = (0..self.n).find(|&k| self.tracks[k].number == track) {
                    self.cur = k;
                }
                self.pos = rel;
                self.abs = abs;
                self.pos_frames = 0;
            }
        }
        self.analyse();
    }

    fn shown_pos(&self) -> u32 {
        if self.state == State::Playing {
            (self.pos + self.pos_frames / 60).min(self.tracks[self.cur].len)
        } else {
            self.pos
        }
    }

    // -------------------------------------------------------------- drawing

    fn draw(&self, f: &mut Frame) {
        if self.vis == Vis::Full {
            return self.draw_full(f);
        }
        f.quad(ot::OT_BACK, [xy(0, 0), xy(320, 0), xy(0, 240), xy(320, 240)], [rgb(30, 34, 44), rgb(30, 34, 44), rgb(10, 12, 18), rgb(10, 12, 18)], None);
        self.draw_main(f);
        self.draw_list(f);
    }

    fn panel(&self, f: &mut Frame, x: i32, y: i32, w: i32, h: i32, title: &[u8]) {
        let (hi, mid, lo) = (rgb(110, 116, 136), rgb(58, 62, 78), rgb(20, 22, 30));
        f.rect(60, x, y, w, h, lo, None);
        f.rect(59, x + 1, y + 1, w - 2, h - 2, mid, None);
        f.quad(58, [xy(x + 1, y + 1), xy(x + w - 1, y + 1), xy(x + 1, y + 2), xy(x + w - 1, y + 2)], [hi; 4], None);
        // title bar: a striped gradient with the name in the middle
        let (t0, t1) = (rgb(40, 60, 150), rgb(160, 120, 40));
        f.quad(57, [xy(x + 3, y + 3), xy(x + w - 3, y + 3), xy(x + 3, y + 12), xy(x + w - 3, y + 12)], [t0, t1, lo, lo], None);
        let tw = 8 * title.len() as i32;
        f.rect(56, x + w / 2 - tw / 2 - 4, y + 3, tw + 8, 9, mid, None);
        f.text(x + w / 2 - tw / 2, y + 4, title, rgb(230, 230, 240));
    }

    /// A seven-segment digit in the LED colour.
    fn digit(&self, f: &mut Frame, x: i32, y: i32, d: u32, on: u32) {
        const SEG: [u8; 10] = [0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F];
        let s = SEG[d as usize % 10];
        let off = rgb(10, 40, 16);
        let parts = [(1, 0, 6, 2), (7, 1, 2, 7), (7, 9, 2, 7), (1, 16, 6, 2), (0, 9, 2, 7), (0, 1, 2, 7), (1, 8, 6, 2)];
        for (k, &(px, py, w, h)) in parts.iter().enumerate() {
            let c = if s & (1 << k) != 0 { on } else { off };
            f.rect(20, x + px, y + py, w, h, c, None);
        }
    }

    fn slider(&self, f: &mut Frame, x: i32, y: i32, w: i32, v: i32, max: i32, label: &[u8]) {
        f.text(x, y - 1, label, rgb(170, 180, 200));
        let sx = x + 8 * label.len() as i32 + 4;
        f.rect(30, sx, y + 2, w, 3, rgb(14, 16, 22), None);
        let fill = rgb(40, 160, 70);
        f.quad(29, [xy(sx, y + 2), xy(sx + w * v / max, y + 2), xy(sx, y + 5), xy(sx + w * v / max, y + 5)], [rgb(30, 90, 40), fill, rgb(30, 90, 40), fill], None);
        let k = sx + w * v / max - 3;
        f.rect(28, k, y, 6, 7, rgb(190, 196, 210), None);
    }

    fn draw_main(&self, f: &mut Frame) {
        let (x, y, w, h) = (6, 4, 308, 118);
        self.panel(f, x, y, w, h, b"SPINDLE");
        // the display: LED clock, state, spectrum or scope
        let (lx, ly, lw, lh) = (x + 6, y + 16, 108, 62);
        f.rect(40, lx, ly, lw, lh, rgb(4, 6, 8), None);
        let led = rgb(40, 255, 90);
        let p = self.shown_pos();
        let (m, s) = (p / 60, p % 60);
        let blink = self.state == State::Paused && self.t % 40 < 20;
        if !blink {
            self.digit(f, lx + 34, ly + 4, m / 10, led);
            self.digit(f, lx + 46, ly + 4, m % 10, led);
            f.rect(20, lx + 58, ly + 8, 2, 2, led, None);
            f.rect(20, lx + 58, ly + 15, 2, 2, led, None);
            self.digit(f, lx + 62, ly + 4, s / 10, led);
            self.digit(f, lx + 74, ly + 4, s % 10, led);
        }
        // play/pause/stop symbol
        let (sx, sy) = (lx + 8, ly + 6);
        match self.state {
            State::Playing => f.tri(20, [xy(sx, sy), xy(sx + 10, sy + 6), xy(sx, sy + 12)], [led; 3], None),
            State::Paused => {
                f.rect(20, sx, sy, 3, 12, led, None);
                f.rect(20, sx + 6, sy, 3, 12, led, None);
            }
            State::Stopped => f.rect(20, sx, sy + 1, 10, 10, led, None),
        }
        let (vx, vy, vh) = (lx + 4, ly + 28, 30);
        match self.vis {
            Vis::Bars | Vis::Full => {
                for b in 0..BANDS {
                    let bx = vx + b as i32 * 5 + 6;
                    let hgt = self.bands[b] * vh / 48;
                    if hgt > 0 {
                        let top = vy + vh - hgt;
                        f.quad(21, [xy(bx, top), xy(bx + 4, top), xy(bx, vy + vh), xy(bx + 4, vy + vh)], [rgb(240, 60, 40), rgb(240, 60, 40), rgb(40, 220, 60), rgb(40, 220, 60)], None);
                    }
                    let pk = vy + vh - self.peaks[b] * vh / 48 - 1;
                    f.rect(20, bx, pk, 4, 1, rgb(200, 200, 210), None);
                }
            }
            Vis::Scope => {
                for k in 0..99 {
                    let a = vy + vh / 2 - self.scope[k] as i32 * vh / 2 / 16384;
                    let b = vy + vh / 2 - self.scope[k + 1] as i32 * vh / 2 / 16384;
                    let (a, b) = (a.clamp(vy, vy + vh), b.clamp(vy, vy + vh));
                    f.quad(21, [xy(vx + k as i32, a), xy(vx + k as i32 + 1, b), xy(vx + k as i32, a + 1), xy(vx + k as i32 + 1, b + 1)], [led; 4], None);
                }
            }
        }
        // marquee: number, title, artist and time, scrolling
        let (mx, my, mw) = (x + 120, y + 16, 180);
        f.rect(40, mx, my, mw, 12, rgb(4, 6, 8), None);
        let tr = &self.tracks[self.cur.min(self.n.saturating_sub(1))];
        let mut line = [b' '; 96];
        let mut n = 0;
        let mut push = |s: &[u8]| {
            for &c in s {
                if n < line.len() {
                    line[n] = c;
                    n += 1;
                }
            }
        };
        push(&[b'0' + (self.cur as u8 + 1) / 10, b'0' + (self.cur as u8 + 1) % 10, b'.', b' ']);
        push(trim(&tr.title));
        push(b" - ");
        push(trim(&tr.artist));
        push(&[b' ', b'(', b'0' + (tr.len / 60) as u8, b':', b'0' + (tr.len % 60 / 10) as u8, b'0' + (tr.len % 10) as u8, b')']);
        push(b"  ***  ");
        let total = n;
        let shift = (self.t / 2) as usize;
        let first = (shift / 8) % total;
        let sub = (shift % 8) as i32;
        // the box's edges cover the text that runs past them (linked before
        // the text, so they're drawn after it)
        f.rect(0, mx - 16, my, 16, 12, rgb(58, 62, 78), None);
        f.rect(0, mx + mw, my, 16, 12, rgb(58, 62, 78), None);
        let mut buf = [b' '; 24];
        for (k, c) in buf.iter_mut().enumerate() {
            *c = line[(first + k) % total];
        }
        f.text(mx + 2 - sub, my + 2, &buf, led);
        // stream details, like the players' kbps / kHz readout
        f.text(mx, my + 16, b"1411", led);
        f.text(mx + 36, my + 16, b"KBPS", rgb(170, 180, 200));
        f.text(mx + 76, my + 16, b"44", led);
        f.text(mx + 96, my + 16, b"KHZ", rgb(170, 180, 200));
        let out: &[u8] = match self.output {
            Output::Stereo => b"STEREO",
            Output::Mono => b"MONO",
            Output::Reverse => b"REVERSE",
            Output::Hall => b"HALL",
        };
        f.text(mx + 128, my + 16, out, led);
        self.slider(f, mx, my + 30, 108, self.volume, 16, b"VOL");
        self.slider(f, mx, my + 42, 108, self.balance + 8, 16, b"BAL");
        // seek bar
        let (bx, by, bw) = (x + 6, y + 84, w - 12);
        f.rect(30, bx, by, bw, 5, rgb(14, 16, 22), None);
        let len = self.tracks[self.cur.min(self.n.saturating_sub(1))].len.max(1);
        let px = bx + (bw - 12) * p as i32 / len as i32;
        f.rect(29, px, by - 1, 12, 7, rgb(190, 196, 210), None);
        // transport buttons (drawn icons), then the toggles; lit while on
        let mut cx = x + 6;
        let icons = [(0, false), (1, self.state == State::Playing), (2, self.state == State::Paused), (3, self.state == State::Stopped), (4, false)];
        for (icon, on) in icons {
            self.button(f, cx, y + 96, 26, on);
            let (ix, iy) = (cx + 9, y + 99);
            let ink = if on { rgb(200, 255, 200) } else { rgb(220, 224, 236) };
            match icon {
                0 => {
                    f.rect(18, ix, iy, 2, 8, ink, None);
                    f.tri(18, [xy(ix + 9, iy), xy(ix + 2, iy + 4), xy(ix + 9, iy + 8)], [ink; 3], None);
                }
                1 => f.tri(18, [xy(ix + 1, iy), xy(ix + 9, iy + 4), xy(ix + 1, iy + 8)], [ink; 3], None),
                2 => {
                    f.rect(18, ix + 1, iy, 3, 8, ink, None);
                    f.rect(18, ix + 6, iy, 3, 8, ink, None);
                }
                3 => f.rect(18, ix + 1, iy, 8, 8, ink, None),
                _ => {
                    f.tri(18, [xy(ix, iy), xy(ix + 7, iy + 4), xy(ix, iy + 8)], [ink; 3], None);
                    f.rect(18, ix + 8, iy, 2, 8, ink, None);
                }
            }
            cx += 29;
        }
        cx += 8;
        let toggles: [(&[u8], bool); 3] = [(b"SHUF", self.shuffle), (b"REP", self.repeat), (b"VIS", self.vis != Vis::Bars)];
        for (l, on) in toggles {
            let bw = 8 * l.len() as i32 + 12;
            self.button(f, cx, y + 96, bw, on);
            f.text(cx + 6, y + 99, l, if on { rgb(200, 255, 200) } else { rgb(220, 224, 236) });
            cx += bw + 3;
        }
    }

    fn button(&self, f: &mut Frame, x: i32, y: i32, w: i32, on: bool) {
        let c = if on { rgb(70, 110, 70) } else { rgb(70, 74, 92) };
        f.rect(31, x, y, w, 14, rgb(16, 18, 24), None);
        f.quad(30, [xy(x + 1, y + 1), xy(x + w - 1, y + 1), xy(x + 1, y + 13), xy(x + w - 1, y + 13)], [c, c, rgb(30, 32, 40), rgb(30, 32, 40)], None);
    }

    fn draw_list(&self, f: &mut Frame) {
        let (x, y, w, h) = (6, 126, 308, 110);
        self.panel(f, x, y, w, h, b"PLAYLIST");
        f.rect(40, x + 6, y + 16, w - 12, h - 34, rgb(4, 6, 8), None);
        let mut total = 0;
        for k in 0..self.n {
            let tr = &self.tracks[k];
            total += tr.len;
            let ly = y + 20 + k as i32 * 12;
            if k == self.sel {
                f.rect(39, x + 7, ly - 2, w - 14, 11, rgb(30, 50, 120), None);
            }
            let col = if k == self.cur && self.state != State::Stopped { rgb(255, 255, 255) } else { rgb(40, 255, 90) };
            let mut l = [b' '; 32];
            l[0] = b'0' + (k as u8 + 1) / 10;
            l[1] = b'0' + (k as u8 + 1) % 10;
            l[2] = b'.';
            let t = trim(&tr.title);
            l[4..4 + t.len().min(24)].copy_from_slice(&t[..t.len().min(24)]);
            f.text(x + 10, ly, &l, col);
            let time = [b'0' + (tr.len / 60) as u8, b':', b'0' + (tr.len % 60 / 10) as u8, b'0' + (tr.len % 10) as u8];
            f.text(x + w - 46, ly, &time, col);
        }
        // the footer: a message, else the totals and a rotating hint
        const HINTS: [&[u8]; 4] = [b"X PLAY/PAUSE  [] STOP", b"L1 R1 TRACK  < > SEEK", b"L2 R2 VOLUME  O OUTPUT", b"/\\ VISUALS  SEL SHUFFLE"];
        if self.message.1 > 0 {
            f.text(x + 8, y + h - 14, self.message.0, rgb(255, 210, 120));
        } else {
            let mut info = *b"0 TRACKS 0:00";
            info[0] = b'0' + self.n as u8;
            info[9] = b'0' + (total / 60 % 10) as u8;
            info[11] = b'0' + (total % 60 / 10) as u8;
            info[12] = b'0' + (total % 10) as u8;
            f.text(x + 8, y + h - 14, &info, rgb(170, 180, 200));
            let hint = HINTS[(self.t / 180) as usize % HINTS.len()];
            f.text(x + w - 8 - 8 * hint.len() as i32, y + h - 14, hint, rgb(255, 210, 120));
        }
    }

    /// Full screen: the last frame fed back slightly zoomed and turned
    /// (textured from the frame buffer, in 64-pixel strips: one 15-bit
    /// texture page each), with the spectrum as a ring of light.
    fn draw_full(&self, f: &mut Frame) {
        if self.t - self.vis_since < 3 {
            // a clean start: black in both buffers
            f.rect(ot::OT_BACK, 0, 0, 320, 240, 0, None);
            return;
        }
        let src_y = (f.buf ^ 1) as u32 * 256; // the frame on screen now
        let zoom = 4096 + 120 + self.bands[1] * 4;
        let turn = sin(self.t as i32 * 7) / 200;
        let warp = |x: i32, y: i32| {
            let (dx, dy) = (x - 160, y - 120);
            let (c, s) = (cos(turn), sin(turn));
            let (rx, ry) = ((dx * c - dy * s) / 4096, (dx * s + dy * c) / 4096);
            xy(160 + rx * zoom / 4096, 120 + ry * zoom / 4096)
        };
        for k in 0..5 {
            let x0 = k * 64;
            let tpage = (k as u32) | (2 << 7) | ((src_y / 256) << 4);
            let fade = rgb(118, 116, 122);
            f.tquad(ot::OT_DEPTH, [warp(x0, 0), warp(x0 + 64, 0), warp(x0, 240), warp(x0 + 64, 240)], [fade; 4], [(0, 0), (63, 0), (0, 239), (63, 239)], 0, tpage, false);
        }
        // a ring of bands, coloured round the wheel
        let hue = self.t as i32 * 20;
        for b in 0..BANDS {
            let a = b as i32 * 4096 / BANDS as i32 + self.t as i32 * 6;
            let r0 = 30;
            let r1 = 30 + self.bands[b] * 2;
            let c = rgb((128 + sin(hue + b as i32 * 200) / 34) as u32, (128 + sin(hue + 1365 + b as i32 * 200) / 34) as u32, (128 + sin(hue + 2730 + b as i32 * 200) / 34) as u32);
            let p = |a: i32, r: i32| xy(160 + cos(a) * r / 4096, 120 + sin(a) * r / 4096);
            f.quad(10, [p(a - 60, r0), p(a + 60, r0), p(a - 60, r1), p(a + 60, r1)], [c, c, 0, 0], Some(ST_ADD));
        }
        // and the waveform across the middle
        for k in 0..127 {
            let (x0, x1) = (k as i32 * 320 / 128, (k as i32 + 1) * 320 / 128);
            let (y0, y1) = (120 + self.scope[k] as i32 / 256, 120 + self.scope[k + 1] as i32 / 256);
            f.quad(9, [xy(x0, y0), xy(x1, y1), xy(x0, y0 + 2), xy(x1, y1 + 2)], [rgb(200, 220, 255); 4], Some(ST_ADD));
        }
        // the title on a dark strip (else the feedback echoes it)
        let tr = &self.tracks[self.cur.min(self.n.saturating_sub(1))];
        f.rect(1, 0, 220, 320, 20, 0, None);
        f.text(8, 224, trim(&tr.title), rgb(255, 255, 255));
    }
}

static mut SECTOR: [u32; 512] = [0; 512];
static SILENCE: [u8; 64] = [0; 64];

fn no_disc() -> ! {
    hw::display_on(true);
    let mut buf = 0;
    loop {
        draw::begin(buf);
        draw::fill(0, buf * 256, 320, 240, 0);
        draw::area(0, buf * 256, 320, 240);
        draw::text(160 - 4 * 14, 110, b"SPINDLE PLAYER", rgb(255, 210, 120));
        draw::text(160 - 4 * 28, 126, b"PLEASE BOOT ME FROM MY DISC.", rgb(220, 220, 220));
        hw::draw_sync();
        hw::vsync();
        hw::display_at(buf * 256);
        buf ^= 1;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_main() -> ! {
    hw::init();
    // frame buffers at y = 0 and 256 so each is in one texture page row
    // (the visualiser textures from them); the font's CLUT below them
    draw::init(640, 500);
    spu::init(&SILENCE);
    if !cd::init() {
        no_disc();
    }
    let mut p = Player {
        tracks: [Track::default(); MAX_TRACKS],
        n: 0,
        cur: 0,
        sel: 0,
        state: State::Stopped,
        pos: 0,
        pos_frames: 0,
        abs: 0,
        volume: 13,
        balance: 0,
        output: Output::Stereo,
        shuffle: false,
        repeat: true,
        vis: Vis::Bars,
        bands: [0; BANDS],
        peaks: [0; BANDS],
        scope: [0; 128],
        t: 0,
        prev: 0,
        held: 0,
        rng: 0x2545_F491,
        message: (b"WELCOME TO SPINDLE", 150),
        vis_since: 0,
    };
    // titles from TRACKS.TXT, the table of contents from the drive
    let sector = unsafe { &mut *core::ptr::addr_of_mut!(SECTOR) };
    let mut names = [[[0u8; 24]; 2]; MAX_TRACKS];
    if let Some((lba, size)) = cd::find(b"TRACKS.TXT;1", sector) {
        if cd::read(lba, sector) {
            let bytes = |i: usize| (sector[i / 4] >> ((i % 4) * 8)) as u8;
            let (mut line, mut field, mut col) = (0, 0, 0);
            for i in 0..(size as usize).min(2048) {
                match bytes(i) {
                    b'\n' => {
                        line += 1;
                        field = 0;
                        col = 0;
                    }
                    b'|' => {
                        field = 1;
                        col = 0;
                    }
                    c if line < MAX_TRACKS && col < 24 => {
                        names[line][field][col] = c;
                        col += 1;
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some((first, last)) = cd::track_count() {
        let lead_out = cd::track_start(0).unwrap_or(0);
        for t in first..=last {
            let Some(start) = cd::track_start(t) else { continue };
            if t == first {
                continue; // track 1 is the data track
            }
            let end = if t == last { lead_out } else { cd::track_start(t + 1).unwrap_or(lead_out) };
            if p.n < MAX_TRACKS {
                let [title, artist] = names[p.n];
                p.tracks[p.n] = Track { number: t, len: end.saturating_sub(start), title, artist };
                p.n += 1;
            }
        }
    }
    p.apply_output();
    let mut frame = Frame::new(10);
    let mut buf = 0;
    let mut first = true;
    loop {
        let pad = hw::read_pad();
        p.update(&pad);
        frame.begin_area(buf, 0, buf as u32 * 256, 320, 240, true);
        p.draw(&mut frame);
        hw::draw_sync();
        hw::vsync();
        hw::display_at((buf as u32 ^ 1) * 256);
        if first {
            hw::display_on(true);
            first = false;
            p.play(0);
        }
        frame.send();
        buf ^= 1;
    }
}
