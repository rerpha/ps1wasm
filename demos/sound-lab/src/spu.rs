//! SPU driver: instruments synthesised at start-up and encoded to the SPU's
//! 4-bit ADPCM, voices with ADSR envelopes, the hardware noise generator,
//! pitch modulation (vibrato), stereo volume and the reverb unit.

use psx_rt::hw::{r16, w16, w32};

const SPU: usize = 0xC00; // 0x1F801C00 relative to the I/O base

fn reg(off: usize, v: u16) {
    w16(SPU + off, v)
}

pub fn voice_reg(v: usize, off: usize, val: u16) {
    reg(v * 16 + off, val)
}

/// Current ADSR envelope level of a voice (0..0x7FFF), read back from the SPU.
pub fn envelope(v: usize) -> u16 {
    r16(SPU + v * 16 + 0xC)
}

fn wait_idle() {
    for _ in 0..10_000 {
        if r16(SPU + 0x1AE) & 0x400 == 0 {
            break;
        }
    }
}

fn set_cnt(v: u16) {
    reg(0x1AA, v);
    for _ in 0..10_000 {
        if r16(SPU + 0x1AE) & 0x3F == v & 0x3F {
            break;
        }
    }
}

/// SPUCNT bits we keep: enable, unmute, reverb on, noise clock.
fn cnt_base(noise: u16) -> u16 {
    0xC080 | (noise << 8)
}

static mut NOISE: u16 = 0x3C;

/// Hardware noise clock (6 bits: shift and step).
pub fn set_noise_clock(n: u16) {
    unsafe { NOISE = n & 0x3F };
    reg(0x1AA, cnt_base(n & 0x3F));
}

/// Write bytes to SPU RAM at `addr` through the data FIFO (manual transfer).
fn upload(addr: u32, data: &[u8]) {
    let noise = unsafe { NOISE };
    set_cnt(cnt_base(noise));
    reg(0x1AC, 0x0004); // normal transfer
    reg(0x1A6, (addr / 8) as u16);
    for chunk in data.chunks(64) {
        for pair in chunk.chunks(2) {
            let v = pair[0] as u16 | ((*pair.get(1).unwrap_or(&0) as u16) << 8);
            reg(0x1A8, v);
        }
        set_cnt(cnt_base(noise) | 0x10); // manual write
        wait_idle();
        set_cnt(cnt_base(noise));
    }
}

/// Offset (0 or 0x200) of the capture-buffer half the SPU is *not* writing
/// (SPUSTAT bit 11 says which half it is filling).
pub fn capture_half_ready() -> u32 {
    if r16(SPU + 0x1AE) & 0x800 != 0 { 0 } else { 0x200 }
}

/// Read SPU RAM into `out` with DMA channel 4 (used for the capture buffers).
pub fn read(addr: u32, out: &mut [u32]) {
    let noise = unsafe { NOISE };
    set_cnt(cnt_base(noise));
    reg(0x1AC, 0x0004);
    reg(0x1A6, (addr / 8) as u16);
    set_cnt(cnt_base(noise) | 0x30); // DMA read
    w32(0x0F0, psx_rt::hw::r32(0x0F0) | (8 << 16)); // enable DMA4
    w32(0x0C0, out.as_mut_ptr() as u32 & 0x00FF_FFFF);
    w32(0x0C4, (((out.len() / 16) as u32) << 16) | 16);
    w32(0x0C8, 0x0100_0200); // to RAM, block mode, start
    while psx_rt::hw::r32(0x0C8) & (1 << 24) != 0 {}
    set_cnt(cnt_base(noise));
}

// ---------------------------------------------------------------- ADPCM

/// Encode 28-sample blocks (filter 0, best shift per block). `loop_whole`
/// marks the sample as one loop; otherwise it plays once and stops.
fn encode(samples: &[i16], loop_whole: bool, out: &mut [u8]) -> usize {
    let blocks = samples.len().div_ceil(28);
    for b in 0..blocks {
        let blk = &samples[b * 28..((b + 1) * 28).min(samples.len())];
        let peak = blk.iter().map(|s| (*s as i32).abs()).max().unwrap_or(0);
        let mut shift = 12;
        while shift > 0 && 7 << (12 - shift) < peak {
            shift -= 1;
        }
        let q = 1i32 << (12 - shift);
        let o = &mut out[b * 16..b * 16 + 16];
        o[0] = shift as u8;
        o[1] = match (loop_whole, b == 0, b == blocks - 1) {
            (true, true, true) => 0x07,
            (true, true, false) => 0x04,
            (true, false, true) => 0x03,
            (false, _, true) => 0x01,
            _ => 0x00,
        };
        for k in 0..28 {
            let s = *blk.get(k).unwrap_or(&0) as i32;
            let n = ((s + if s >= 0 { q / 2 } else { -q / 2 }) / q).clamp(-8, 7) as u8 & 0xF;
            if k & 1 == 0 { o[2 + k / 2] = n } else { o[2 + k / 2] |= n << 4 }
        }
    }
    blocks * 16
}

// ---------------------------------------------------------------- instruments

/// Looping single-cycle waveforms: 112 samples (4 blocks), so pitch 0x1000
/// plays 44100 / 112 = 393.75 Hz.
pub const CYCLE: usize = 112;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Saw,
    Square,
    Organ,
}

/// SPU RAM addresses of the instruments (filled by `init`).
pub struct Bank {
    pub wave: [u32; 4],
    pub kick: u32,
    pub snare: u32,
    pub silence: u32,
}

static mut BUF: [u8; 16 * 1024] = [0; 16 * 1024];
static mut PCM: [i16; 14_000] = [0; 14_000];

fn sin_i(phase: i32) -> i32 {
    // phase 0..4096 per turn -> -32767..32767 (parabolic approximation)
    let p = phase & 4095;
    let x = if p < 2048 { p } else { p - 2048 }; // half turn
    let y = 4 * x * (2048 - x) / 2048; // 0..2048
    let y = y * 16; // 0..32768
    let y = y.min(32767);
    if p < 2048 { y } else { -y }
}

fn wave_sample(w: Wave, i: usize) -> i32 {
    let ph = (i * 4096 / CYCLE) as i32;
    match w {
        Wave::Sine => sin_i(ph) * 9 / 10,
        // band-limited: sum of harmonics with 1/n amplitudes
        Wave::Saw => (1..=8).map(|n| sin_i(ph * n) / n).sum::<i32>() * 6 / 10,
        Wave::Square => (1..=9).step_by(2).map(|n| sin_i(ph * n) / n).sum::<i32>() * 7 / 10,
        Wave::Organ => (sin_i(ph) / 2 + sin_i(ph * 2) / 3 + sin_i(ph * 3) / 5 + sin_i(ph * 4) / 8) * 9 / 10,
    }
}

pub fn init() -> Bank {
    // SPU on, everything silent while setting up
    reg(0x1AA, 0);
    reg(0x180, 0);
    reg(0x182, 0);
    reg(0x18C, 0xFFFF);
    reg(0x18E, 0x00FF);
    set_cnt(cnt_base(0x3C));
    let buf = unsafe { &mut *core::ptr::addr_of_mut!(BUF) };
    let pcm = unsafe { &mut *core::ptr::addr_of_mut!(PCM) };
    let mut addr = 0x1000u32; // 0x0000..0x0FFF: capture buffers
    let mut bank = Bank { wave: [0; 4], kick: 0, snare: 0, silence: 0 };
    let mut put = |samples: &[i16], looped: bool, addr: &mut u32| -> u32 {
        let n = encode(samples, looped, buf);
        upload(*addr, &buf[..n]);
        let at = *addr;
        *addr += (n as u32 + 15) & !15;
        at
    };
    for (k, w) in [Wave::Sine, Wave::Saw, Wave::Square, Wave::Organ].into_iter().enumerate() {
        for (i, s) in pcm[..CYCLE].iter_mut().enumerate() {
            *s = wave_sample(w, i).clamp(-32767, 32767) as i16;
        }
        bank.wave[k] = put(&pcm[..CYCLE], true, &mut addr);
    }
    // kick: a sine sweeping 160 -> 45 Hz with a fast decay (0.25 s)
    let n = 11_000;
    let mut phase = 0i32;
    for (i, s) in pcm[..n].iter_mut().enumerate() {
        let t = i as i32;
        let f = 45 + 115 * 2000 / (2000 + t); // Hz
        phase += f * 4096 / 44100 + 1;
        let amp = 32000 * 3000 / (3000 + t * 2);
        *s = (sin_i(phase) * amp / 32768) as i16;
    }
    bank.kick = put(&pcm[..n], false, &mut addr);
    // snare: noise burst plus a short 190 Hz body (0.2 s)
    let n = 8_800;
    let mut lfsr = 0xACE1u32;
    let mut phase = 0;
    for (i, s) in pcm[..n].iter_mut().enumerate() {
        lfsr = (lfsr >> 1) ^ (0u32.wrapping_sub(lfsr & 1) & 0xB400);
        let noise = (lfsr as i32 & 0xFFFF) - 0x8000;
        phase += 190 * 4096 / 44100;
        let t = i as i32;
        let body = sin_i(phase) * 1800 / (1800 + t * 3);
        let amp = 26000 * 1500 / (1500 + t);
        *s = ((noise * amp / 32768) * 7 / 10 + body * 4 / 10).clamp(-32767, 32767) as i16;
    }
    bank.snare = put(&pcm[..n], false, &mut addr);
    pcm[..28].fill(0);
    bank.silence = put(&pcm[..28], true, &mut addr);

    reverb_setup();
    reg(0x180, 0x3FFF);
    reg(0x182, 0x3FFF);
    bank
}

/// Reverb: a self-tuned medium room (work area 0x6000 bytes at the top of
/// SPU RAM). Register order follows the SPU's 0x1DC0..0x1DFF block.
fn reverb_setup() {
    reg(0x184, 0);
    reg(0x186, 0);
    reg(0x1A2, ((0x80000 - 0x6000) / 8) as u16);
    let cfg: [u16; 32] = [
        0x0080, 0x0060, // dAPF1, dAPF2
        0x7000, 0x5000, 0xC000, 0x3800, 0xD000, // vIIR, vCOMB1..4
        0x4000, 0x6000, 0x5800, // vWALL, vAPF1, vAPF2
        0x0BE0, 0x0B40, 0x0AA0, 0x0A00, 0x0960, 0x08C0, // mL/RSAME, mL/RCOMB1, mL/RCOMB2
        0x0B00, 0x0A60, // dL/RSAME
        0x0820, 0x0780, 0x06E0, 0x0640, 0x05A0, 0x0500, // mL/RDIFF, mL/RCOMB3, mL/RCOMB4
        0x0440, 0x03A0, // dL/RDIFF
        0x0300, 0x0260, 0x01C0, 0x0120, // mL/RAPF1, mL/RAPF2
        0x6000, 0x6000, // vL/RIN
    ];
    for (k, &v) in cfg.iter().enumerate() {
        reg(0x1C0 + 2 * k, v);
    }
}

pub fn set_reverb_depth(v: u16) {
    reg(0x184, v);
    reg(0x186, v);
}

// ---------------------------------------------------------------- voices

/// ADSR presets: (low word, high word).
pub mod adsr {
    pub const PAD: (u16, u16) = ((0x38 << 8) | (0x6 << 4) | 0xC, (0x7F << 6) | 0x0E);
    pub const LEAD: (u16, u16) = ((0x0C << 8) | (0x8 << 4) | 0xB, (0x7F << 6) | 0x0B);
    pub const BASS: (u16, u16) = ((0x02 << 8) | (0x7 << 4) | 0x9, (0x7F << 6) | 0x08);
    pub const PLUCK: (u16, u16) = ((0x02 << 8) | (0x5 << 4) | 0x4, (1 << 15) | (1 << 14) | (0x54 << 6) | 0x07);
    pub const DRUM: (u16, u16) = ((0xF << 4) | 0xF, (0x7F << 6) | 0x06);
    pub const HAT: (u16, u16) = ((0x2 << 4), (1 << 15) | (1 << 14) | (0x40 << 6) | 0x03);
    pub const LFO: (u16, u16) = (0xF, (0x7F << 6) | 0x1F);
}

pub struct Note {
    pub addr: u32,
    pub pitch: u16,
    pub vol_l: u16,
    pub vol_r: u16,
    pub adsr: (u16, u16),
}

pub fn key_on(v: usize, n: &Note) {
    voice_reg(v, 0x0, n.vol_l);
    voice_reg(v, 0x2, n.vol_r);
    voice_reg(v, 0x4, n.pitch);
    voice_reg(v, 0x6, (n.addr / 8) as u16);
    voice_reg(v, 0x8, n.adsr.0);
    voice_reg(v, 0xA, n.adsr.1);
    let bit = 1u32 << v;
    reg(0x188, bit as u16);
    reg(0x18A, (bit >> 16) as u16);
}

pub fn key_off(v: usize) {
    let bit = 1u32 << v;
    reg(0x18C, bit as u16);
    reg(0x18E, (bit >> 16) as u16);
}

pub fn set_volume(v: usize, l: u16, r: u16) {
    voice_reg(v, 0x0, l);
    voice_reg(v, 0x2, r);
}

/// Voices whose output goes through the reverb.
pub fn set_reverb_voices(mask: u32) {
    reg(0x198, mask as u16);
    reg(0x19A, (mask >> 16) as u16);
}

/// Voices that play the noise generator instead of their sample.
pub fn set_noise_voices(mask: u32) {
    reg(0x194, mask as u16);
    reg(0x196, (mask >> 16) as u16);
}

/// Voices whose pitch is modulated by the previous voice's output.
pub fn set_pitch_mod(mask: u32) {
    reg(0x190, mask as u16);
    reg(0x192, (mask >> 16) as u16);
}

/// Pitch register value for a MIDI note on a 393.75 Hz single-cycle wave.
pub fn wave_pitch(note: i32) -> u16 {
    (PITCH[(note.clamp(0, 127)) as usize]).min(0x3FFF)
}

const fn make_pitch() -> [u16; 128] {
    let mut t = [0u16; 128];
    let mut m = 0;
    while m < 128 {
        // 440 * 2^((m - 69) / 12) / 393.75 * 4096, 2^x by repeated semitones
        let mut f = 440.0f64;
        let mut k = 69;
        while k < m {
            f *= 1.059_463_094_359_295_3;
            k += 1;
        }
        while k > m {
            f /= 1.059_463_094_359_295_3;
            k -= 1;
        }
        let p = f / 393.75 * 4096.0 + 0.5;
        t[m] = if p > 65535.0 { 65535 } else { p as u16 };
        m += 1;
    }
    t
}
static PITCH: [u16; 128] = make_pitch();
