//! Sound effects on SPU voices 16-23 (the radio has 0-15): the engine
//! (pitched through the gears), tyre squeal, police sirens that wail and
//! pan with where the nearest cop is, the horn, crashes and the cash chime.

use crate::sounds::*;
use psx_rt::spu;

const V_ENGINE: usize = 16;
const V_SKID: usize = 17;
const V_SIREN: usize = 18;
const V_HORN: usize = 19;
const V_CRASH: usize = 20;
const V_CHIME: usize = 21;
const V_HELI: usize = 22;

/// Instant attack, held at full level: the loops sound until keyed off,
/// the one-shots decay by themselves.
const HELD: (u16, u16) = (0x000F, (0x7F << 6) | 0x0A);

/// What the sound needs to know about this tick.
pub struct Scene {
    /// 0: no engine (on foot, menus).
    pub kmh: i32,
    pub throttle: bool,
    /// Sideways speed (world units per tick).
    pub slide: i32,
    /// The nearest chasing cop: distance and side (-64 left .. 64 right).
    pub siren: Option<(i32, i32)>,
    pub heat: i32,
    pub horn: bool,
    /// The police helicopter's distance, if it's up.
    pub heli: Option<i32>,
}

pub struct Audio {
    t: u32,
    started: bool,
}

impl Audio {
    pub const fn new() -> Audio {
        Audio { t: 0, started: false }
    }

    fn start(&mut self) {
        for (v, inst) in [(V_ENGINE, I_ENGINE), (V_SKID, I_SKID), (V_SIREN, I_SIREN), (V_HORN, I_HORN), (V_HELI, I_ENGINE)] {
            spu::play_env(v, inst, 0x1000, 0, 0, HELD.0, HELD.1);
        }
        self.started = true;
    }

    /// Every game tick.
    pub fn update(&mut self, s: &Scene) {
        if !self.started {
            self.start();
        }
        self.t = self.t.wrapping_add(1);
        // engine: revs climb through each gear and drop at the change
        if s.kmh > 0 || s.throttle {
            const GEARS: [i32; 6] = [0, 32, 64, 100, 140, 240];
            let k = s.kmh.abs();
            let g = (1..GEARS.len()).find(|&g| k < GEARS[g]).unwrap_or(GEARS.len() - 1);
            let (lo, hi) = (GEARS[g - 1], GEARS[g]);
            let rev = ((k - lo) * 256 / (hi - lo)).clamp(0, 256);
            let pitch = 0x0500 + rev * 9 + g as i32 * 0x60 + if s.throttle { 0x80 } else { 0 };
            let vol = if s.throttle { 0x1100 } else { 0x0A00 };
            spu::set(V_ENGINE, pitch as u16, vol, vol);
        } else {
            spu::set(V_ENGINE, 0x0400, 0, 0);
        }
        // tyres squeal when the car slides
        let skid = ((s.slide - 3) * 0x500).clamp(0, 0x1800) as u16;
        let wobble = (self.t % 7) as u16 * 0x20;
        spu::set(V_SKID, 0x0E00 + wobble, skid, skid);
        // sirens: a slow wail, a fast yelp at high heat
        match s.siren {
            Some((d, side)) if s.heat > 0 && d < 3200 => {
                let period = if s.heat >= 3 { 24 } else { 90 };
                let ph = (self.t % period) as i32 * 4096 / period as i32;
                let tri = if ph < 2048 { ph } else { 4096 - ph };
                let pitch = (0x1200 + tri / 2) as u16;
                let vol = (0x2400 * (3200 - d) / 3200) as u32;
                let l = (vol * (64 - side.max(0)) as u32 / 64) as u16;
                let r = (vol * (64 + side.min(0)) as u32 / 64) as u16;
                spu::set(V_SIREN, pitch, l, r);
            }
            _ => spu::set(V_SIREN, 0x0B00, 0, 0),
        }
        // the helicopter: a low rotor thud, pulsing
        let heli = match s.heli {
            Some(d) if d < 4000 => (0x2800 * (4000 - d) / 4000) as u16 >> if self.t % 3 == 0 { 0 } else { 2 },
            _ => 0,
        };
        spu::set(V_HELI, 0x0130, heli, heli);
        let horn = if s.horn { 0x2000 } else { 0 };
        spu::set(V_HORN, 0x0C00, horn, horn);
    }

    /// All quiet (menus, the title).
    pub fn hush(&mut self) {
        if !self.started {
            self.start();
        }
        for v in [V_ENGINE, V_SKID, V_SIREN, V_HORN, V_HELI] {
            spu::set(v, 0x1000, 0, 0);
        }
    }

    pub fn crash(&mut self, impact: i32) {
        let vol = (impact * 0x300).clamp(0x0800, 0x3800) as u16;
        spu::play_env(V_CRASH, I_CRASH, 0x0700 + (self.t % 5) as u16 * 0x80, vol, vol, HELD.0, HELD.1);
    }

    pub fn chime(&mut self) {
        spu::play_env(V_CHIME, I_CHIME, 0x0800, 0x2400, 0x2400, HELD.0, HELD.1);
    }
}
