//! A 16-step sequencer playing procedurally generated music: drums, a
//! syncopated bass, a plucked arpeggio, a pad and a lead melody that is
//! re-generated from a seed (random walk over a pentatonic scale, chord tones
//! on strong beats). All patterns and progressions are generated or generic.

use super::spu::{self, adsr, Bank, Note, Wave};

// voice allocation
pub const V_KICK: usize = 0;
pub const V_LEAD: usize = 1; // voice 1's output is captured by the SPU (scope)
pub const V_HAT: usize = 2;
pub const V_BASS: usize = 3; // voice 3's output is captured too
pub const V_SNARE: usize = 4;
pub const V_ARP: usize = 5; // 5..8
pub const V_PAD: usize = 9; // 9..11
pub const V_LFO: usize = 12; // modulates voice 13 (pitch modulation)
pub const V_LEAD2: usize = 13; // vibrato lead (pitch-modulated)
pub const VOICES: usize = 14;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Track {
    Drums,
    Bass,
    Arp,
    Pad,
    Lead,
}
pub const TRACKS: [Track; 5] = [Track::Drums, Track::Bass, Track::Arp, Track::Pad, Track::Lead];

/// The voices a track plays on.
pub fn voices(t: Track) -> &'static [usize] {
    match t {
        Track::Drums => &[V_KICK, V_HAT, V_SNARE],
        Track::Bass => &[V_BASS],
        Track::Arp => &[V_ARP, V_ARP + 1, V_ARP + 2, V_ARP + 3],
        Track::Pad => &[V_PAD, V_PAD + 1, V_PAD + 2],
        Track::Lead => &[V_LEAD, V_LEAD2],
    }
}

/// Two generic progressions in a minor key: (root offset, minor?) per bar.
const PROG: [[(i32, bool); 4]; 2] = [[(0, true), (-4, false), (3, false), (-2, false)], [(-4, false), (-2, false), (-5, true), (0, true)]];
const PENTA: [i32; 5] = [0, 3, 5, 7, 10];

pub const KICK: u16 = 0b0000_0100_1000_0001;
pub const SNARE: u16 = 0b0001_0000_0001_0000;
pub const HAT: u16 = 0b0101_0101_0101_0101;
pub const BASS: u16 = 0b0100_1001_0100_1001;

pub struct Seq {
    pub step: u32, // 16ths since start
    pub bpm: u32,
    pub key: i32, // MIDI note of the tonic (A2 = 45)
    pub seed: u32,
    pub mute: [bool; 5],
    pub lead_wave: Wave,
    pub vibrato: bool,
    pub pan: i32,      // -256..256: arp, pad and lead (drums and bass stay centred)
    pub melody: [i8; 32], // two bars of lead notes (scale index, -1 = rest)
    acc: u32,          // scanlines since the last step
    arp_voice: usize,
    pub last_lead: i32,
    pub user_lead: Option<i32>, // note being played with the left stick
}

impl Seq {
    pub fn new() -> Seq {
        let mut s = Seq {
            step: 0,
            bpm: 120,
            key: 45,
            seed: 0x5EED,
            mute: [false; 5],
            lead_wave: Wave::Saw,
            vibrato: true,
            pan: 0,
            melody: [-1; 32],
            acc: 0,
            arp_voice: 0,
            last_lead: 0,
            user_lead: None,
        };
        s.compose();
        s
    }

    fn rng(&mut self) -> u32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed
    }

    /// Generate a new two-bar melody from the seed.
    pub fn compose(&mut self) {
        let mut pos = 5 + (self.rng() % 3) as i32; // index into the scale over 2 octaves
        let rhythm = [0b1010_1001_1010_0010u32, 0b1001_0010_1001_0110, 0b1000_1010_0010_1010, 0b1011_0000_1010_1100][(self.rng() % 4) as usize];
        for i in 0..32 {
            let hit = (rhythm >> (i % 16)) & 1 != 0 || (i % 8 == 0 && self.rng() % 3 == 0);
            if !hit {
                self.melody[i] = -1;
                continue;
            }
            let r = self.rng() % 10;
            pos += match r {
                0..=2 => -1,
                3..=5 => 1,
                6 => -2,
                7 => 2,
                _ => 0,
            };
            pos = pos.clamp(0, 11);
            self.melody[i] = pos as i8;
        }
    }

    fn chord(&self, bar: u32) -> (i32, bool) {
        let part = ((bar / 8) & 1) as usize;
        PROG[part][(bar % 4) as usize]
    }

    /// Scale index (0..12, two octaves of the pentatonic) to a MIDI note.
    pub fn scale_note(&self, idx: i32) -> i32 {
        self.key + 24 + 12 * (idx / 5) + PENTA[(idx % 5) as usize]
    }

    fn pan_vol(&self, v: u16) -> (u16, u16) {
        let l = (v as i32 * (256 - self.pan.max(0)) / 256) as u16;
        let r = (v as i32 * (256 + self.pan.min(0)) / 256) as u16;
        (l, r)
    }

    /// Advance by `lines` scanlines; plays every step that comes due.
    pub fn advance(&mut self, lines: u32, bank: &Bank) {
        // a 16th note at `bpm` lasts 15/bpm s = 263 * 59.29 * 15 / bpm lines
        let step_lines = 263 * 5929 * 15 / (100 * self.bpm);
        self.acc += lines;
        while self.acc >= step_lines {
            self.acc -= step_lines;
            self.play_step(bank);
            self.step += 1;
            if self.step % 32 == 0 && self.step % 128 != 0 {
                // keep the melody but vary it a little every two bars
                let i = (self.rng() % 32) as usize;
                if self.melody[i] >= 0 {
                    self.melody[i] = ((self.melody[i] as i32 + [1, -1, 2][(self.rng() % 3) as usize]).clamp(0, 11)) as i8;
                }
            }
        }
    }

    fn play_step(&mut self, bank: &Bank) {
        let s = self.step % 16;
        let bar = self.step / 16;
        let bit = 1u16 << s;
        let (root_off, minor) = self.chord(bar);
        let root = self.key + root_off;
        let third = if minor { 3 } else { 4 };
        let tones = [0, third, 7, 12];

        if !self.mute[0] {
            let fill = bar % 4 == 3;
            if KICK & bit != 0 || (fill && s == 14) {
                spu::key_on(V_KICK, &Note { addr: bank.kick, pitch: 0x1000, vol_l: 0x3FFF, vol_r: 0x3FFF, adsr: adsr::DRUM });
            }
            if SNARE & bit != 0 || (fill && s >= 13 && s % 2 == 1) {
                spu::key_on(V_SNARE, &Note { addr: bank.snare, pitch: 0x1000, vol_l: 0x2C00, vol_r: 0x2C00, adsr: adsr::DRUM });
            }
            if HAT & bit != 0 || (fill && s % 2 == 1) {
                let v = if s % 4 == 2 { 0x1800 } else { 0x0C00 };
                spu::key_on(V_HAT, &Note { addr: bank.silence, pitch: 0x1000, vol_l: v * 7 / 8, vol_r: v, adsr: adsr::HAT });
            }
        }
        if !self.mute[1] && BASS & bit != 0 {
            let n = root + [0, 0, 12, 0, 7, 0][(s / 3) as usize % 6];
            spu::key_on(V_BASS, &Note { addr: bank.wave[2], pitch: spu::wave_pitch(n), vol_l: 0x3000, vol_r: 0x3000, adsr: adsr::BASS });
        }
        if !self.mute[2] {
            let pattern = [0, 1, 2, 3, 2, 1, 2, 3];
            let n = root + 24 + tones[pattern[(s % 8) as usize]] + if s >= 8 { 12 } else { 0 };
            let v = V_ARP + self.arp_voice;
            self.arp_voice = (self.arp_voice + 1) % 4;
            let (l, r) = self.pan_vol(0x1400);
            spu::key_on(v, &Note { addr: bank.wave[1], pitch: spu::wave_pitch(n), vol_l: l, vol_r: r, adsr: adsr::PLUCK });
        }
        if !self.mute[3] && s == 0 {
            for (k, t) in [0, third, 7].iter().enumerate() {
                let n = root + 12 + t;
                let (l, r) = self.pan_vol(0x0C00);
                spu::key_on(V_PAD + k, &Note { addr: bank.wave[3], pitch: spu::wave_pitch(n), vol_l: l, vol_r: r, adsr: adsr::PAD });
            }
        }
        if !self.mute[4] && self.user_lead.is_none() {
            let m = self.melody[((bar % 2) * 16 + s) as usize];
            if m >= 0 {
                // strong beats snap to the nearest chord tone
                let mut n = self.scale_note(m as i32);
                if s % 4 == 0 {
                    let rel = (n - root).rem_euclid(12);
                    let best = [0, third, 7].iter().min_by_key(|&&t| (t - rel).abs()).copied().unwrap_or(0);
                    n += best - rel;
                }
                self.lead_on(n, 0x2400, bank);
            } else if s % 4 == 3 {
                self.lead_off();
            }
        }
    }

    /// Lead voice (plain, or pitch-modulated by the LFO voice when vibrato is on).
    pub fn lead_on(&mut self, note: i32, vol: u16, bank: &Bank) {
        let wave = bank.wave[self.lead_wave as usize];
        let (l, r) = self.pan_vol(vol);
        let n = Note { addr: wave, pitch: spu::wave_pitch(note), vol_l: l, vol_r: r, adsr: adsr::LEAD };
        let (on, off) = if self.vibrato { (V_LEAD2, V_LEAD) } else { (V_LEAD, V_LEAD2) };
        spu::key_off(off);
        spu::key_on(on, &n);
        // the plain lead voice always plays too (quietly) so the scope sees it
        if self.vibrato {
            spu::key_on(V_LEAD, &Note { vol_l: l / 4, vol_r: r / 4, ..n });
        }
        self.last_lead = note;
    }

    pub fn lead_off(&mut self) {
        spu::key_off(V_LEAD);
        spu::key_off(V_LEAD2);
    }

    pub fn lead_volume(&self, vol: u16) {
        let (l, r) = self.pan_vol(vol);
        spu::set_volume(if self.vibrato { V_LEAD2 } else { V_LEAD }, l, r);
    }

    /// Track activity for the visualiser: is this track's pattern active on step `s`?
    pub fn lane(&self, lane: usize, s: u32) -> bool {
        let bit = 1u16 << s;
        match lane {
            0 => KICK & bit != 0,
            1 => SNARE & bit != 0,
            2 => HAT & bit != 0,
            3 => BASS & bit != 0,
            _ => self.melody[(((self.step / 16) % 2) * 16 + s) as usize] >= 0,
        }
    }
}

/// Start the slow LFO voice that drives the vibrato (pitch modulation).
pub fn start_lfo(bank: &Bank) {
    // ~6 Hz: 6 / 393.75 * 4096 = 62; silent (volume 0) but still modulating
    spu::key_on(V_LFO, &Note { addr: bank.wave[0], pitch: 62, vol_l: 0, vol_r: 0, adsr: adsr::LFO });
    spu::set_pitch_mod(1 << V_LEAD2);
    spu::set_noise_voices(1 << V_HAT);
    spu::set_reverb_voices((1 << V_SNARE) | (0xF << V_ARP) | (0x7 << V_PAD) | (1 << V_LEAD) | (1 << V_LEAD2));
}
