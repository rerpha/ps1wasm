//! The score: six 8-bar sections at 100 bpm, played on all 24 SPU voices by
//! a sequencer that runs in the timer-2 interrupt (240 Hz: a 16th note is
//! exactly 36 ticks). The visuals follow the music's position.
//!
//! Voices: 0-3 strings, 4-5 bass, 6-9 bells, 10 kick, 11 snare, 12-13 hats,
//! 14-17 piano, 18 wind (noise generator), 19-21 harmony bells, 22 the
//! vibrato oscillator (silent) and 23 the lead it pitch-modulates.

use super::assets::*;
use psx_rt::spu;

pub const TICK_HZ: u32 = 240;
const TICKS_PER_STEP: u32 = 36;
pub const STEPS_PER_SECTION: u32 = 128; // 8 bars of 16ths
pub const SECTIONS: u32 = 6;

/// Total 240 Hz ticks since the start (wraps after ~200 days).
static mut TICKS: u32 = 0;
/// 16th-note steps played.
static mut STEP: u32 = 0;
/// Jump to this section at the next step (set by the main loop).
static mut SKIP_TO: Option<u32> = None;

pub fn step() -> u32 {
    unsafe { core::ptr::read_volatile(core::ptr::addr_of!(STEP)) }
}
pub fn ticks() -> u32 {
    unsafe { core::ptr::read_volatile(core::ptr::addr_of!(TICKS)) }
}
pub fn section() -> u32 {
    (step() / STEPS_PER_SECTION).min(SECTIONS - 1)
}
/// Position in the current section in 1/240 s ticks.
pub fn section_ticks() -> u32 {
    (step() % STEPS_PER_SECTION) * TICKS_PER_STEP + ticks() % TICKS_PER_STEP
}
pub fn skip_to(s: u32) {
    unsafe { core::ptr::write_volatile(core::ptr::addr_of_mut!(SKIP_TO), Some(s)) };
}

/// Chords per bar: (root MIDI note, minor).
const CHORDS: [[(u8, bool); 8]; 6] = [
    [(50, true), (46, false), (53, false), (48, false), (50, true), (46, false), (55, true), (57, false)], // lens
    [(50, true), (55, true), (46, false), (57, false), (50, true), (55, true), (48, false), (57, false)], // tide
    [(50, true), (48, false), (46, false), (48, false), (50, true), (48, false), (46, false), (57, false)], // swarm
    [(55, true), (51, false), (50, true), (57, false), (55, true), (51, false), (48, true), (50, false)], // storm
    [(46, false), (53, false), (55, true), (50, true), (51, false), (46, false), (48, false), (57, false)], // memory
    [(50, false), (57, false), (59, true), (55, false), (50, false), (57, false), (55, false), (57, false)], // dawn
];

/// Lead melodies (swarm, dawn): a note per 16th, 0 = keep the last.
const SWARM_LEAD: [[u8; 16]; 8] = [
    [74, 0, 0, 77, 0, 0, 81, 0, 79, 0, 77, 0, 76, 0, 74, 0],
    [72, 0, 0, 76, 0, 0, 79, 0, 77, 0, 76, 0, 74, 0, 72, 0],
    [70, 0, 0, 74, 0, 0, 77, 0, 79, 0, 77, 0, 74, 0, 70, 0],
    [72, 0, 0, 0, 76, 0, 0, 0, 79, 0, 0, 0, 81, 0, 0, 0],
    [81, 0, 0, 79, 0, 0, 77, 0, 76, 0, 77, 0, 79, 0, 81, 0],
    [79, 0, 0, 76, 0, 0, 72, 0, 74, 0, 76, 0, 79, 0, 76, 0],
    [77, 0, 0, 74, 0, 0, 70, 0, 72, 0, 74, 0, 77, 0, 74, 0],
    [73, 0, 0, 0, 76, 0, 0, 0, 79, 0, 0, 0, 81, 0, 0, 0],
];
const DAWN_LEAD: [[u8; 16]; 8] = [
    [78, 0, 0, 0, 81, 0, 79, 0, 78, 0, 76, 0, 74, 0, 0, 0],
    [76, 0, 0, 0, 81, 0, 0, 0, 85, 0, 83, 0, 81, 0, 0, 0],
    [83, 0, 0, 0, 81, 0, 78, 0, 74, 0, 76, 0, 78, 0, 0, 0],
    [79, 0, 0, 0, 78, 0, 76, 0, 74, 0, 0, 0, 71, 0, 0, 0],
    [74, 0, 78, 0, 81, 0, 86, 0, 85, 0, 83, 0, 81, 0, 0, 0],
    [85, 0, 0, 0, 83, 0, 81, 0, 79, 0, 78, 0, 76, 0, 0, 0],
    [79, 0, 78, 0, 76, 0, 74, 0, 71, 0, 74, 0, 79, 0, 0, 0],
    [81, 0, 0, 0, 0, 0, 0, 0, 76, 0, 0, 0, 73, 0, 69, 0],
];

fn chord_notes(root: u8, minor: bool) -> [u8; 4] {
    [root, root + if minor { 3 } else { 4 }, root + 7, root + 12]
}

fn pitch(note: u8) -> u16 {
    PITCH[note.min(127) as usize]
}

/// Strings and lead: slow-ish attack, held, long release; the rest: instant
/// attack, held at full level (the samples decay themselves), shortish release.
const PAD_ENV: (u16, u16) = (0x3A0F, (0x7F << 6) | 0x18);
const LEAD_ENV: (u16, u16) = (0x200F, (0x7F << 6) | 0x10);
const HIT_ENV: (u16, u16) = (0x000F, (0x7F << 6) | 0x0C);

fn play(v: usize, inst: u32, note: u8, vol: u16, pan: i32, env: (u16, u16)) {
    // pan -64 (left) .. 64 (right)
    let l = (vol as i32 * (64 - pan.max(0)) / 64) as u16;
    let r = (vol as i32 * (64 + pan.min(0)) / 64) as u16;
    spu::play_env(v, inst, pitch(note), l, r, env.0, env.1);
}

pub fn init() {
    unsafe {
        TICKS = 0;
        STEP = 0;
        core::ptr::write_volatile(core::ptr::addr_of_mut!(SKIP_TO), None);
    }
    spu::reverb(
        0x0F | (0xF << 6) | (0xF << 14) | (0x7 << 19) | (1 << 23), // strings, bells, piano, harmony, lead
        0x2800,
    );
    spu::noise_and_pmod(1 << 18, 1 << 23);
    spu::noise_clock(0x30);
    // the vibrato oscillator runs all the time, silently (~5.6 Hz)
    spu::play_env(22, I_LFO, 0x0480, 0, 0, 0x000F, 0x7F << 6);
}

/// Timer-2 interrupt: advance time, play a step every 36 ticks.
pub fn irq() {
    unsafe {
        TICKS = TICKS.wrapping_add(1);
        if TICKS.is_multiple_of(TICKS_PER_STEP) {
            if let Some(s) = core::ptr::replace(core::ptr::addr_of_mut!(SKIP_TO), None) {
                STEP = s * STEPS_PER_SECTION;
                for v in 0..22 {
                    spu::key_off(v);
                }
                spu::key_off(23);
            }
            play_step(STEP);
            STEP = STEP.wrapping_add(1);
        }
    }
}

fn play_step(step: u32) {
    let sec = ((step / STEPS_PER_SECTION) % SECTIONS) as usize;
    let bar = ((step / 16) % 8) as usize;
    let s = (step % 16) as usize;
    let (root, minor) = CHORDS[sec][bar];
    let notes = chord_notes(root, minor);

    // strings: the chord, re-struck each bar (the storm bars are tremolo)
    if s == 0 || (sec == 3 && s % 4 == 0) {
        let vol = [0x1600, 0x1000, 0x1200, 0x1800, 0x1300, 0x1A00][sec];
        for (k, &n) in notes.iter().enumerate() {
            play(k, I_PAD, n + 12, vol, (k as i32 - 1) * 24, PAD_ENV);
        }
    }
    // bass
    let bass_hit = match sec {
        0 | 4 => s == 0,
        1 => s == 0 || s == 10,
        2 => s % 2 == 0,
        3 => s == 0 || s == 8,
        _ => s % 4 == 0,
    };
    if bass_hit {
        let n = if sec == 2 && s % 4 == 2 { root } else { root - 12 };
        // the bass sample is two octaves below the others' base note
        play(4 + (s / 2) % 2, I_BASS, n + 24, 0x2400, 0, HIT_ENV);
    }
    // bells: arpeggios in the tide, swarm and dawn
    let arp = match sec {
        1 => true,
        2 | 5 => s % 2 == 0,
        _ => false,
    };
    if arp {
        let k = (s + bar) % 4;
        let n = notes[k] + if s >= 8 { 24 } else { 12 };
        play(6 + s % 4, I_BELL, n, if sec == 1 { 0x1400 } else { 0x0E00 }, if k % 2 == 0 { -40 } else { 40 }, HIT_ENV);
    }
    // drums
    const KICK: [u16; 6] = [0x0101, 0, 0x0941, 0x0401, 0, 0x1111];
    const SNARE: [u16; 6] = [0, 0, 0x1010, 0x0100, 0, 0x1010];
    const HAT: [u16; 6] = [0x4444, 0x4444, 0x5555, 0, 0, 0x5555];
    let on = |p: u16| p & (1 << s) != 0;
    if on(KICK[sec]) {
        play(10, I_KICK, 60, 0x3800, 0, HIT_ENV);
    }
    if on(SNARE[sec]) {
        play(11, I_SNARE, 60, 0x2600, 8, HIT_ENV);
    }
    if on(HAT[sec]) {
        let vol = if s % 4 == 2 { 0x1400 } else { 0x0A00 };
        play(12 + s % 2, I_HAT, 60 + (s % 4 == 2) as u8 * 5, vol, -30, HIT_ENV);
    }
    // piano: stabs in the lens, arpeggios in the memory, chords at dawn
    let piano = match sec {
        0 => s == 0 || s == 6 || s == 12,
        4 => s % 2 == 0,
        5 => s == 0 || s == 8,
        _ => false,
    };
    if piano {
        if sec == 4 {
            let n = notes[(s / 2) % 4] + if (s / 2) % 8 >= 4 { 24 } else { 12 };
            play(14 + (s / 2) % 4, I_PIANO, n, 0x2200, 0, HIT_ENV);
        } else {
            for (k, &n) in notes[..3].iter().enumerate() {
                play(14 + k, I_PIANO, n + 12, 0x1600, (k as i32 - 1) * 30, HIT_ENV);
            }
        }
    }
    // wind: the noise generator swelling through the storm
    if sec == 3 && step.is_multiple_of(STEPS_PER_SECTION) {
        spu::play_env(18, I_SILENCE, 0x1000, 0x1800, 0x1800, 0x4A0F, (0x7F << 6) | 0x1C);
    } else if sec != 3 && step.is_multiple_of(STEPS_PER_SECTION) {
        spu::key_off(18);
    }
    // harmony bells: a high answer every other bar
    if (sec == 1 || sec == 4) && bar % 2 == 1 && s == 8 {
        play(19 + bar / 2 % 3, I_BELL, notes[2] + 24, 0x0C00, 50, HIT_ENV);
    }
    // the lead, with vibrato from voice 22
    let lead = match sec {
        2 => SWARM_LEAD[bar][s],
        5 => DAWN_LEAD[bar][s],
        _ => 0,
    };
    if lead != 0 {
        play(23, I_LEAD, lead, 0x1C00, 0, LEAD_ENV);
    } else if (sec != 2 && sec != 5) && s == 0 && bar == 0 {
        spu::key_off(23);
    }
}
