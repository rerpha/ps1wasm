//! Sound Lab — an original PlayStation music toy made for ps1wasm, showing
//! off what the other demos don't: the SPU (ADPCM instruments built at
//! start-up, ADSR envelopes, the noise generator, pitch modulation, stereo
//! and hardware reverb, envelope read-back and the voice capture buffers)
//! played live with the analog sticks, and GPU lines, polylines and
//! VRAM-to-VRAM copies (feedback trails).
//!
//! Bare metal: start-up and hardware access come from the psx-rt crate.


mod music;
mod spu;

use psx_rt::draw::{self, rgb, scale};
use music::{Seq, TRACKS, VOICES};
use psx_rt::hw::{self, btn};
use spu::Wave;

const TRACK_COLOURS: [u32; 5] = [rgb(255, 90, 90), rgb(255, 170, 60), rgb(80, 220, 255), rgb(170, 120, 255), rgb(120, 255, 140)];
const LANES: [&[u8]; 5] = [b"KICK", b"SNARE", b"HAT", b"BASS", b"LEAD"];
const NOTE_NAMES: [&[u8]; 12] = [b"C", b"C#", b"D", b"D#", b"E", b"F", b"F#", b"G", b"G#", b"A", b"A#", b"B"];

/// Voice -> track (for colours on the voice ring).
fn voice_track(v: usize) -> usize {
    match v {
        music::V_KICK | music::V_SNARE | music::V_HAT => 0,
        music::V_BASS => 1,
        5..=8 => 2,
        9..=11 => 3,
        _ => 4,
    }
}

/// Angle (0..4096, 0 = up, clockwise) of a stick vector.
fn angle(x: i32, y: i32) -> i32 {
    // octant + ratio approximation of atan2, good to ~1 degree
    let (ax, ay) = (x.abs(), y.abs());
    if ax == 0 && ay == 0 {
        return 0;
    }
    let (num, den, swap) = if ax <= ay { (ax, ay, false) } else { (ay, ax, true) };
    let t = (num << 12) / den;
    let mut a = (t * (512 + ((141 * (4096 - t)) >> 12))) >> 12;
    if swap {
        a = 1024 - a;
    }
    // screen coordinates: up is -y
    match (x >= 0, y <= 0) {
        (true, true) => a,
        (true, false) => 2048 - a,
        (false, false) => 2048 + a,
        (false, true) => (4096 - a) & 4095,
    }
}

fn sin(a: i32) -> i32 {
    // 0..4096 per turn -> -4096..4096 (parabolic)
    let p = a & 4095;
    let x = p & 2047;
    let y = 4 * x * (2048 - x) / 1024; // 0..4096
    if p < 2048 { y } else { -y }
}

fn cos(a: i32) -> i32 {
    sin(a + 1024)
}

static mut SCOPE: [[u32; 128]; 2] = [[0; 128]; 2];

/// The synth, until Select+Start.
pub fn run() {
    hw::init();
    draw::init(640, 480);
    let bank = spu::init();
    music::start_lfo(&bank);
    let mut seq = Seq::new();
    spu::set_reverb_depth(0x3000);

    let mut buf = 0u32;
    let mut last = hw::lines();
    let mut prev = !0u16; // the button that opened this is still down
    let mut paused = false;
    let mut noise = 0x3Cu16;
    let mut frame = 0u32;
    let mut verb = 0x3000u16;
    hw::vsync();
    hw::display_on(true);
    loop {
        let pad = hw::read_pad();
        if pad.buttons & (btn::SELECT | btn::START) == btn::SELECT | btn::START {
            break; // back to the lighthouse
        }
        let pressed = pad.buttons & !prev;
        prev = pad.buttons;
        frame += 1;

        // ---- buttons
        let mute_buttons = [btn::CROSS, btn::CIRCLE, btn::SQUARE, btn::TRIANGLE, btn::R1];
        for (k, &b) in mute_buttons.iter().enumerate() {
            if pressed & b != 0 {
                seq.mute[k] = !seq.mute[k];
                // muted: what's sounding stops (looped notes would ring on)
                if seq.mute[k] {
                    for &v in music::voices(TRACKS[k]) {
                        spu::key_off(v);
                    }
                }
            }
        }
        if pressed & btn::L1 != 0 {
            seq.lead_wave = match seq.lead_wave {
                Wave::Saw => Wave::Square,
                Wave::Square => Wave::Organ,
                Wave::Organ => Wave::Sine,
                Wave::Sine => Wave::Saw,
            };
        }
        if pressed & btn::L2 != 0 {
            seq.vibrato = !seq.vibrato;
            seq.lead_off();
        }
        if pressed & btn::R2 != 0 {
            seq.seed = seq.seed.wrapping_mul(1_103_515_245).wrapping_add(frame) | 1;
            seq.compose();
        }
        if pressed & btn::RIGHT != 0 {
            seq.bpm = (seq.bpm + 4).min(180);
        }
        if pressed & btn::LEFT != 0 {
            seq.bpm = (seq.bpm - 4).max(72);
        }
        if pressed & btn::UP != 0 {
            seq.key = (seq.key + 1).min(52);
        }
        if pressed & btn::DOWN != 0 {
            seq.key = (seq.key - 1).max(38);
        }
        if pressed & btn::SELECT != 0 {
            noise = [0x3C, 0x30, 0x24, 0x3F][(([0x3C, 0x30, 0x24, 0x3F].iter().position(|&n| n == noise).unwrap_or(0)) + 1) % 4];
            spu::set_noise_clock(noise);
        }
        if pressed & btn::START != 0 {
            paused = !paused;
            if paused {
                for v in 0..VOICES {
                    if v != music::V_LFO {
                        spu::key_off(v);
                    }
                }
                seq.user_lead = None; // re-trigger the held note on resume
            }
        }

        // ---- sticks: left plays the lead, right pans and sets the reverb
        let mag = ((pad.lx * pad.lx + pad.ly * pad.ly) as u32).isqrt() as i32;
        if pad.analog && mag > 36 && !paused {
            let idx = ((angle(pad.lx, pad.ly) + 4096 / 24) & 4095) * 12 / 4096; // 12 notes around the circle
            let note = seq.scale_note(idx);
            let vol = (0x1000 + mag.min(128) * 0x28) as u16;
            if seq.user_lead != Some(note) {
                seq.user_lead = Some(note);
                seq.lead_on(note, vol, &bank);
            } else {
                seq.lead_volume(vol);
            }
        } else if seq.user_lead.is_some() && mag < 28 {
            seq.user_lead = None;
            seq.lead_off();
        }
        if pad.analog {
            seq.pan = (pad.rx * 2).clamp(-256, 256);
            verb = (0x3000 - pad.ry * 0x50).clamp(0, 0x6000) as u16;
            spu::set_reverb_depth(verb);
        }

        // ---- music time (scanlines, so tempo holds even if a frame is slow)
        let now = hw::lines();
        let dt = now.wrapping_sub(last) & 0xFFFF;
        last = now;
        if !paused {
            seq.advance(dt, &bank);
        }

        // ---- capture buffers (voice 1 = lead, voice 3 = bass) for the scopes:
        // read the half the SPU isn't writing, so the trace has no seam
        let scope = unsafe { &mut *core::ptr::addr_of_mut!(SCOPE) };
        let half = spu::capture_half_ready();
        spu::read(0x800 + half, &mut scope[0]);
        spu::read(0xC00 + half, &mut scope[1]);

        render(buf, &seq, &pad, frame, paused, verb, scope);
        hw::draw_sync();
        hw::vsync();
        hw::display_at(buf * 240);
        buf ^= 1;
    }
    for v in 0..24 {
        spu::key_off(v);
    }
    spu::set_reverb_depth(0);
}

fn render(buf: u32, seq: &Seq, pad: &hw::Pad, frame: u32, paused: bool, verb: u16, scope: &[[u32; 128]; 2]) {
    let y0 = buf * 240;
    let other = (buf ^ 1) * 240;
    // background, then last frame's centre risen by a pixel: feedback trails
    draw::fill(0, y0, 320, 240, rgb(10, 8, 20));
    draw::copy(48, other + 66, 48, y0 + 65, 224, 108);
    draw::begin(buf);
    draw::rect_st(48, 64, 224, 110, rgb(14, 12, 10), draw::ST_SUB);

    // voice ring: one bar per voice, length = live envelope read back from the SPU
    let (cx, cy) = (160, 118);
    let kick = spu::envelope(music::V_KICK) as i32;
    let r0 = 14 + kick / 2600;
    for v in 0..VOICES {
        let env = spu::envelope(v) as i32;
        if v == music::V_LFO {
            continue;
        }
        let a = v as i32 * 4096 / VOICES as i32 + (frame as i32 * 4);
        let len = r0 + 4 + env / 700;
        let (s, c) = (sin(a), cos(a));
        let (ps, pc) = (sin(a + 1024), cos(a + 1024));
        let w = 4;
        let p = |r: i32, side: i32| (cx + (s * r + ps * side) / 4096, cy - (c * r + pc * side) / 4096);
        let col = scale(TRACK_COLOURS[voice_track(v)], (60 + env / 160).min(256) as u32);
        draw::gquad_add([p(r0, -w), p(r0, w), p(len, -1), p(len, 1)], [col, col, 0, 0]);
    }
    // ring outline (polyline)
    draw::polyline((0..=24).map(|k| {
        let a = k * 4096 / 24;
        (cx + sin(a) * r0 / 4096, cy - cos(a) * r0 / 4096)
    }), rgb(200, 180, 255));

    // header
    draw::text(8, 6, b"SOUND LAB", rgb(255, 120, 220));
    let mut b = [b' '; 24];
    let n = fmt(&mut b, b"BPM ", seq.bpm, b"  KEY ");
    let name = NOTE_NAMES[(seq.key % 12) as usize];
    b[n..n + name.len()].copy_from_slice(name);
    let n = n + name.len();
    b[n..n + 2].copy_from_slice(b"M ");
    draw::text(176, 6, &b[..n + 1], rgb(230, 230, 240));

    // step sequencer lanes with the playhead
    let step = seq.step % 16;
    for (lane, label) in LANES.iter().enumerate() {
        let track = [0, 0, 0, 1, 4][lane];
        let muted = seq.mute[track];
        let y = 18 + lane as i32 * 9;
        draw::text(4, y, label, if muted { rgb(90, 90, 100) } else { TRACK_COLOURS[track] });
        for s in 0..16 {
            let on = seq.lane(lane, s);
            let x = 56 + s as i32 * 16;
            let mut c = if on { TRACK_COLOURS[track] } else { rgb(40, 36, 60) };
            if muted {
                c = scale(c, 70);
            }
            if s == step && !paused {
                c = if on { rgb(255, 255, 255) } else { rgb(90, 80, 120) };
            }
            draw::rect(x, y + 1, 13, 6, c);
        }
    }

    // sticks (polyline circles with a dot)
    for (k, (sx, sy, lbl)) in [(pad.lx, pad.ly, &b"PLAY"[..]), (pad.rx, pad.ry, &b"PAN/VERB"[..])].iter().enumerate() {
        let (ox, oy) = if k == 0 { (30, 118) } else { (290, 118) };
        let col = if pad.analog { rgb(150, 140, 200) } else { rgb(60, 56, 80) };
        draw::polyline((0..=16).map(|i| {
            let a = i * 256;
            (ox + sin(a) * 22 / 4096, oy - cos(a) * 22 / 4096)
        }), col);
        draw::line(ox - 22, oy, ox + 22, oy, rgb(40, 36, 60));
        draw::line(ox, oy - 22, ox, oy + 22, rgb(40, 36, 60));
        let (dx, dy) = (ox + sx * 20 / 128, oy + sy * 20 / 128);
        draw::rect(dx - 2, dy - 2, 5, 5, if pad.analog { rgb(255, 255, 255) } else { rgb(80, 80, 90) });
        draw::text(ox - lbl.len() as i32 * 4, oy + 26, lbl, rgb(150, 140, 200));
    }

    // legend / status
    let wave: &[u8] = match seq.lead_wave {
        Wave::Saw => b"SAW",
        Wave::Square => b"SQUARE",
        Wave::Organ => b"ORGAN",
        Wave::Sine => b"SINE",
    };
    let mut st = [b' '; 40];
    let mut n = 0;
    for part in [&b"L1 "[..], wave, b"  L2 VIB ", if seq.vibrato { b"ON " } else { b"OFF" }, b"  VERB "] {
        st[n..n + part.len()].copy_from_slice(part);
        n += part.len();
    }
    let n = n + fmt(&mut st[n..], b"", verb as u32 * 100 / 0x6000, b"%");
    draw::text(8, 160, &st[..n], rgb(200, 200, 220));
    let legend: [(&[u8], usize); 5] = [(b"X DRUMS", 0), (b"O BASS", 1), (b"[] ARP", 2), (b"^ PAD", 3), (b"R1 LEAD", 4)];
    let mut x = 6;
    for (s, k) in legend {
        draw::text(x, 172, s, if seq.mute[k] { rgb(80, 80, 90) } else { TRACK_COLOURS[k] });
        x += (s.len() as i32 + 1) * 8;
    }

    // oscilloscopes: the SPU's own capture of voice 1 (lead) and voice 3 (bass)
    draw::rect(0, 184, 320, 56, rgb(16, 12, 30));
    for (k, (y, col)) in [(198, TRACK_COLOURS[4]), (224, TRACK_COLOURS[1])].iter().enumerate() {
        draw::line(0, *y, 319, *y, rgb(40, 34, 70));
        let words = &scope[k];
        draw::polyline((0..160).map(|i| {
            let w = words[i * 128 / 160 % 128];
            let s = (w & 0xFFFF) as i16 as i32;
            (i as i32 * 2, y - (s * 11 / 32768).clamp(-12, 12))
        }), *col);
    }
    if !pad.analog && (frame / 30) % 2 == 0 {
        draw::rect_st(52, 138, 216, 14, rgb(0, 0, 0), draw::ST_HALF);
        draw::text(56, 141, b"PRESS ANALOG FOR STICKS", rgb(255, 230, 120));
    }
    if paused {
        draw::text(136, 140, b"PAUSED", rgb(255, 255, 255));
    }
    draw::text(8, 230, b"R2 NEW TUNE  DPAD TEMPO/KEY", rgb(120, 110, 160));
}

/// pre + number + post into `out`; returns the length.
fn fmt(out: &mut [u8], pre: &[u8], mut v: u32, post: &[u8]) -> usize {
    let mut d = [0u8; 10];
    let mut k = 0;
    loop {
        d[k] = b'0' + (v % 10) as u8;
        v /= 10;
        k += 1;
        if v == 0 {
            break;
        }
    }
    let mut n = 0;
    for &c in pre {
        out[n] = c;
        n += 1;
    }
    for i in (0..k).rev() {
        out[n] = d[i];
        n += 1;
    }
    for &c in post {
        out[n] = c;
        n += 1;
    }
    n
}
