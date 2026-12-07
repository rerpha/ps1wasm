//! The car radio: three stations of original music, sequenced on the SPU
//! from the timer-2 interrupt (240 Hz). Each station plays its two songs in
//! turn; the station you're not on keeps time, so tuning back finds it
//! mid-song, like a real broadcast.
//!
//! Voices 0-15 are the radio's; 16-23 are the game's sound effects.

use crate::sounds::*;
use psx_rt::spu;

pub const TICK_HZ: u32 = 240;

#[derive(Clone, Copy)]
enum Chords {
    /// Held pad chords, re-struck each bar.
    Pad,
    /// Marimba stabs on the off-beats (`mask`).
    Marimba(u16),
    /// Strummed guitar on `mask`.
    Strum(u16),
    /// Brass stabs on `mask`.
    Brass(u16),
}

struct Song {
    name: &'static [u8],
    artist: &'static [u8],
    /// Ticks per 16th note (240 Hz).
    tps: u32,
    /// One chord per bar, 8 bars: (root MIDI note, minor).
    chords: [(u8, bool); 8],
    chord_part: Chords,
    kick: u16,
    snare: u16,
    clap: u16,
    hat: u16,
    rim: u16,
    /// Bass on these 16ths; the octave alternates on odd steps if `pump`.
    bass: u16,
    pump: bool,
    /// Lead rhythm and the chord tone (0-3, +4 an octave up) per hit.
    lead_mask: u16,
    lead_tones: [u8; 8],
    lead_inst: u32,
    /// Arpeggio (marimba) on these 16ths.
    arp: u16,
}

const fn bits(steps: &[u8]) -> u16 {
    let mut m = 0u16;
    let mut i = 0;
    while i < steps.len() {
        m |= 1 << steps[i];
        i += 1;
    }
    m
}

pub struct Station {
    pub name: &'static [u8],
    pub dj: &'static [u8],
    songs: [Song; 2],
}

pub const STATIONS: [Station; 3] = [
    Station {
        name: b"NEON 99.1",
        dj: b"SYNTHS FOR THE NIGHT DRIVE",
        songs: [
            Song {
                name: b"PALM GLOW",
                artist: b"THE VELVET LASERS",
                tps: 36, // 100 bpm
                chords: [(57, true), (53, false), (48, false), (55, false), (57, true), (53, false), (48, false), (52, false)],
                chord_part: Chords::Pad,
                kick: bits(&[0, 4, 8, 12]),
                snare: bits(&[4, 12]),
                clap: 0,
                hat: bits(&[2, 6, 10, 14]),
                rim: 0,
                bass: 0x5555,
                pump: true,
                lead_mask: bits(&[0, 3, 6, 8, 10, 12]),
                lead_tones: [4, 6, 5, 4, 2, 1, 2, 0],
                lead_inst: I_LEAD,
                arp: 0,
            },
            Song {
                name: b"CHROME HEART",
                artist: b"MIRA NOVA",
                tps: 32, // 112 bpm
                chords: [(50, true), (46, false), (53, false), (48, false), (50, true), (46, false), (43, false), (45, false)],
                chord_part: Chords::Pad,
                kick: bits(&[0, 4, 8, 12]),
                snare: bits(&[4, 12]),
                clap: bits(&[12]),
                hat: 0x5555,
                rim: 0,
                bass: 0xFFFF,
                pump: false,
                lead_mask: bits(&[0, 2, 4, 7, 10]),
                lead_tones: [6, 5, 4, 2, 4, 5, 6, 7],
                lead_inst: I_LEAD,
                arp: 0xAAAA,
            },
        ],
    },
    Station {
        name: b"CALIENTE 104",
        dj: b"LA ISLA SUENA AQUI",
        songs: [
            Song {
                name: b"FUEGO LENTO",
                artist: b"DJ MARISOL",
                tps: 38, // 95 bpm, dembow
                chords: [(59, true), (55, false), (50, false), (57, false), (59, true), (55, false), (50, false), (57, false)],
                chord_part: Chords::Marimba(bits(&[2, 5, 10, 13])),
                kick: bits(&[0, 4, 8, 12]),
                snare: bits(&[3, 6, 11, 14]),
                clap: 0,
                hat: bits(&[2, 6, 10, 14]),
                rim: bits(&[3, 7, 11, 15]),
                bass: bits(&[0, 3, 8, 11]),
                pump: false,
                lead_mask: bits(&[0, 3, 6, 10, 12]),
                lead_tones: [4, 5, 4, 2, 1, 2, 4, 1],
                lead_inst: I_MARIMBA,
                arp: 0,
            },
            Song {
                name: b"TU Y YO EN LA PLAYA",
                artist: b"KIKO SOL",
                tps: 38,
                chords: [(57, true), (53, false), (48, false), (55, false), (57, true), (53, false), (55, false), (52, false)],
                chord_part: Chords::Brass(bits(&[0, 6, 12])),
                kick: bits(&[0, 4, 8, 12]),
                snare: bits(&[3, 6, 11, 14]),
                clap: bits(&[6, 14]),
                hat: 0x5555,
                rim: 0,
                bass: bits(&[0, 3, 6, 8, 11, 14]),
                pump: false,
                lead_mask: 0,
                lead_tones: [0; 8],
                lead_inst: I_MARIMBA,
                arp: bits(&[1, 2, 5, 9, 10, 13]),
            },
        ],
    },
    Station {
        name: b"GATOR COUNTRY 88.3",
        dj: b"SWAMP ROCK, NO APOLOGIES",
        songs: [
            Song {
                name: b"MUDDY TIRES",
                artist: b"BOONE AND THE BAYOU BOYS",
                tps: 30, // 120 bpm
                chords: [(55, false), (55, false), (48, false), (55, false), (50, false), (48, false), (55, false), (50, false)],
                chord_part: Chords::Strum(bits(&[0, 6, 8, 14])),
                kick: bits(&[0, 8, 10]),
                snare: bits(&[4, 12]),
                clap: 0,
                hat: 0x5555,
                rim: 0,
                bass: bits(&[0, 4, 8, 12]),
                pump: false,
                lead_mask: bits(&[0, 2, 3, 6, 11, 12]),
                lead_tones: [0, 1, 2, 4, 2, 1, 0, 1],
                lead_inst: I_GUITAR,
                arp: 0,
            },
            Song {
                name: b"SALT MARSH SWEETHEART",
                artist: b"LORETTA KANE",
                tps: 34, // 106 bpm
                chords: [(52, false), (57, false), (52, false), (59, false), (52, false), (57, false), (59, false), (52, false)],
                chord_part: Chords::Strum(bits(&[0, 4, 8, 12])),
                kick: bits(&[0, 8]),
                snare: bits(&[4, 12]),
                clap: 0,
                hat: bits(&[2, 6, 10, 14]),
                rim: bits(&[7, 15]),
                bass: bits(&[0, 6, 8, 14]),
                pump: false,
                lead_mask: bits(&[0, 4, 6, 8, 12]),
                lead_tones: [4, 2, 1, 0, 1, 2, 4, 5],
                lead_inst: I_GUITAR,
                arp: 0,
            },
        ],
    },
];

/// 16 bars per song, then the next one.
const BARS_PER_SONG: u32 = 16;

static mut TICKS: u32 = 0;
/// The station on (STATIONS.len(): off), its step and the song in it.
static mut ON: usize = 0;
static mut VOLUME: u16 = 0x2000;
/// Per station: the tick its current song started, which song.
static mut SONG_AT: [u32; 3] = [0; 3];
static mut SONG: [usize; 3] = [0; 3];
static mut LAST_STEP: u32 = u32::MAX;

/// The timer interrupt.
pub fn irq() {
    unsafe {
        TICKS = TICKS.wrapping_add(1);
        // every station keeps time (songs change on their own)
        for s in 0..STATIONS.len() {
            let song = &STATIONS[s].songs[SONG[s]];
            if TICKS.wrapping_sub(SONG_AT[s]) >= song.tps * 16 * BARS_PER_SONG {
                SONG_AT[s] = TICKS;
                SONG[s] = (SONG[s] + 1) % 2;
            }
        }
        let on = ON;
        if on >= STATIONS.len() {
            return;
        }
        let song = &STATIONS[on].songs[SONG[on]];
        let t = TICKS.wrapping_sub(SONG_AT[on]);
        let step = t / song.tps;
        if step != LAST_STEP {
            LAST_STEP = step;
            play_step(song, step, VOLUME);
        }
    }
}

pub fn init() {
    spu::reverb(0x0F | (7 << 12), 0x1C00); // chords, arpeggio and lead
    irq_setup();
}

fn irq_setup() {
    psx_rt::irq::install(irq);
    psx_rt::irq::timer2(TICK_HZ);
    psx_rt::irq::enable(true);
}

/// Tune to station `s` (STATIONS.len(): off).
pub fn tune(s: usize) {
    unsafe {
        core::ptr::write_volatile(core::ptr::addr_of_mut!(ON), s);
        core::ptr::write_volatile(core::ptr::addr_of_mut!(LAST_STEP), u32::MAX);
    }
    // a clean cut between stations
    for v in 0..16 {
        spu::set(v, 0x1000, 0, 0);
        spu::key_off(v);
    }
}

pub fn station() -> usize {
    unsafe { core::ptr::read_volatile(core::ptr::addr_of!(ON)) }
}

/// Music level (0..0x3FFF), for ducking under the dialogue.
pub fn set_volume(v: u16) {
    unsafe { core::ptr::write_volatile(core::ptr::addr_of_mut!(VOLUME), v) };
}

/// What's playing on station `s`: (song, artist).
pub fn now_playing(s: usize) -> (&'static [u8], &'static [u8]) {
    let k = unsafe { core::ptr::read_volatile(core::ptr::addr_of!(SONG[s])) };
    let song = &STATIONS[s].songs[k];
    (song.name, song.artist)
}

/// Song changes, so the game can show the new title: a counter per station.
pub fn song_id(s: usize) -> (usize, u32) {
    unsafe { (core::ptr::read_volatile(core::ptr::addr_of!(SONG[s])), core::ptr::read_volatile(core::ptr::addr_of!(SONG_AT[s]))) }
}

fn pitch(note: u8) -> u16 {
    PITCH[note.min(127) as usize]
}

const PAD_ENV: (u16, u16) = (0x380F, (0x7F << 6) | 0x16);
const HIT_ENV: (u16, u16) = (0x000F, (0x7F << 6) | 0x0C);
const LEAD_ENV: (u16, u16) = (0x100F, (0x7F << 6) | 0x0E);

fn play(v: usize, inst: u32, note: u8, vol: u32, pan: i32, env: (u16, u16), master: u16) {
    let vol = vol * master as u32 / 0x2000;
    let l = (vol as i32 * (64 - pan.max(0)) / 64).min(0x3FFF) as u16;
    let r = (vol as i32 * (64 + pan.min(0)) / 64).min(0x3FFF) as u16;
    spu::play_env(v, inst, pitch(note), l, r, env.0, env.1);
}

fn play_step(song: &Song, step: u32, m: u16) {
    let bar = ((step / 16) % 8) as usize;
    let s = (step % 16) as usize;
    let (root, minor) = song.chords[bar];
    let third = root + if minor { 3 } else { 4 };
    let tones = [root, third, root + 7, root + 12, root + 12, third + 12, root + 19, root + 24];
    let on = |mask: u16| mask & (1 << s) != 0;
    // the second half of each song drops the lead for the first four bars
    let section = (step / 16) / 8;

    match song.chord_part {
        Chords::Pad => {
            if s == 0 {
                for (k, &t) in tones.iter().enumerate().take(3) {
                    play(k, I_PAD, t + 12, 0x0F00, (k as i32 - 1) * 30, PAD_ENV, m);
                }
            }
        }
        Chords::Marimba(mask) => {
            if on(mask) {
                for (k, &t) in tones.iter().enumerate().take(3) {
                    play(k, I_MARIMBA, t + 12, 0x1000, (k as i32 - 1) * 24, HIT_ENV, m);
                }
            }
        }
        Chords::Strum(mask) => {
            if on(mask) {
                // a downstroke: the voices a hair apart isn't possible within
                // one step, so spread them across the stereo field instead
                for (k, &t) in tones.iter().enumerate().take(4) {
                    play(k, I_GUITAR, t + 12, 0x1000, (k as i32 * 2 - 3) * 14, HIT_ENV, m);
                }
            }
        }
        Chords::Brass(mask) => {
            if on(mask) {
                for (k, &t) in tones.iter().enumerate().take(3) {
                    play(k, I_BRASS, t + 12, 0x1200, (k as i32 - 1) * 20, HIT_ENV, m);
                }
            }
        }
    }
    if on(song.bass) {
        let up = song.pump && s % 2 == 1;
        // the bass sample sits two octaves below the others
        let n = root - 12 + if up { 12 } else { 0 };
        play(4 + s % 2, I_BASS, n + 24, 0x2000, 0, HIT_ENV, m);
    }
    if on(song.kick) {
        play(6, I_KICK, 60, 0x3000, 0, HIT_ENV, m);
    }
    if on(song.snare) {
        play(7, I_SNARE, 60, 0x2000, 6, HIT_ENV, m);
    }
    if on(song.clap) {
        play(8, I_CLAP, 60, 0x1800, -6, HIT_ENV, m);
    }
    if on(song.hat) {
        play(9 + s % 2, I_HAT, 62, if s % 4 == 2 { 0x1200 } else { 0x0900 }, -28, HIT_ENV, m);
    }
    if on(song.rim) {
        play(11, I_RIM, 60, 0x1000, 30, HIT_ENV, m);
    }
    if on(song.arp) {
        let k = (s + bar) % 4;
        play(12, I_MARIMBA, tones[k] + 24, 0x0C00, if k % 2 == 0 { -40 } else { 40 }, HIT_ENV, m);
    }
    if on(song.lead_mask) && !(section == 1 && bar < 4) {
        // the motif climbs through the chord; bars 4 and 8 answer lower
        let hit = (song.lead_mask & ((1u16 << s) - 1)).count_ones() as usize;
        let mut tone = song.lead_tones[(hit + bar) % 8] as usize;
        if bar % 4 == 3 {
            tone = tone.saturating_sub(2);
        }
        let env = if song.lead_inst == I_LEAD { LEAD_ENV } else { HIT_ENV };
        play(13 + s % 2, song.lead_inst, tones[tone.min(7)] + 12, 0x1400, 10, env, m);
    }
}
