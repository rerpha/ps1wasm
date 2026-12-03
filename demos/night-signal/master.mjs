// Night Signal: masters the demo's CD image. Everything on the disc is made
// here from scratch: seven radio stations (original music, a synthesised
// "voice" and Morse code) encoded as one 8-channel interleaved XA-ADPCM
// stream, SPU sound effects, the painted background, the station script,
// and an ISO 9660 file system with SYSTEM.CNF and the program.
//   import { master } from './night-signal/master.mjs'; master(exe) -> { bin, cue }
// Run directly (node master.mjs [out.png]) to preview the background.

import fs from 'node:fs';
import zlib from 'node:zlib';

// ------------------------------------------------------------------ helpers

function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const mtof = (m) => 440 * 2 ** ((m - 69) / 12);
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const TAU = Math.PI * 2;

// ------------------------------------------------------------------ audio

export const RATE = 37800; // XA: 37.8 kHz mono, 4-bit
export const CHANNELS = 8; // interleave: one sector in eight per channel at 1x
const LOOP_SECTORS = 150; // per channel: 150 x 4032 samples = 16 s exactly
const N = LOOP_SECTORS * 4032;
const SECS = N / RATE;

/** Add `fn(t)` (t in seconds from the note start) for `dur` seconds at
 *  `t0`, wrapping around the loop so every station loops seamlessly. */
function note(buf, t0, dur, fn) {
  const i0 = Math.round(t0 * RATE);
  const n = Math.round(dur * RATE);
  for (let k = 0; k < n; k++) buf[(i0 + k) % N] += fn(k / RATE);
}

/** One-pole low-pass, run twice around the loop so the seam is clean. */
function lowpass(buf, hz) {
  const a = 1 - Math.exp((-TAU * hz) / RATE);
  let y = 0;
  for (let pass = 0; pass < 2; pass++) {
    for (let i = 0; i < N; i++) {
      y += a * (buf[i] - y);
      if (pass) buf[i] = y;
    }
  }
}
function highpass(buf, hz) {
  const lp = Float32Array.from(buf);
  lowpass(lp, hz);
  for (let i = 0; i < N; i++) buf[i] -= lp[i];
}

/** Feedback delay (echo/room), wrapping around the loop. */
function echo(buf, secs, fb, mix) {
  const d = Math.round(secs * RATE);
  const out = new Float32Array(N);
  for (let pass = 0; pass < 3; pass++) {
    for (let i = 0; i < N; i++) out[i] = buf[i] + fb * out[(i - d + N) % N];
  }
  for (let i = 0; i < N; i++) buf[i] += mix * (out[(i - d + N) % N]);
}

/** Medium-wave colour: band-limited, gently saturated, normalised. */
function radio(buf, lo = 220, hi = 4200) {
  highpass(buf, lo);
  lowpass(buf, hi);
  lowpass(buf, hi * 1.3);
  let peak = 0;
  for (let i = 0; i < N; i++) peak = Math.max(peak, Math.abs(buf[i]));
  for (let i = 0; i < N; i++) buf[i] = 0.92 * Math.tanh((1.25 * buf[i]) / peak);
  return buf;
}

// instruments: each returns fn(t) for note()
const env = (t, a, d) => (t < a ? t / a : Math.exp(-(t - a) * d));
const gate = (t, dur, r = 0.02) => (t > dur - r ? Math.max(0, (dur - t) / r) : 1);
const ePiano = (f, dur, v = 0.3) => (t) =>
  v * env(t, 0.004, 2.2) * gate(t, dur, 0.08) * Math.sin(TAU * f * t + 1.6 * Math.exp(-t * 5) * Math.sin(TAU * f * t));
const bassPluck = (f, dur, v = 0.5) => (t) =>
  v * env(t, 0.006, 3) * gate(t, dur, 0.04) * (Math.sin(TAU * f * t) + 0.3 * Math.sin(TAU * 2 * f * t));
const vibes = (f, dur, v = 0.25) => (t) =>
  v * env(t, 0.003, 1.4) * gate(t, dur, 0.1) * (1 + 0.25 * Math.sin(TAU * 5.5 * t)) *
  (Math.sin(TAU * f * t) + 0.2 * Math.exp(-t * 8) * Math.sin(TAU * 4 * f * t));
const musicBox = (f, v = 0.3) => (t) =>
  v * (Math.exp(-t * 2.6) * Math.sin(TAU * f * t) + 0.35 * Math.exp(-t * 7) * Math.sin(TAU * 2.76 * f * t) +
    0.12 * Math.exp(-t * 14) * Math.sin(TAU * 5.4 * f * t)) * Math.min(1, t / 0.002);
function saw(f, t) {
  const p = (f * t) % 1;
  return 2 * p - 1;
}
const pulse = (f, t, duty) => ((f * t) % 1 < duty ? 1 : -1);
const padSaw = (f, dur, v = 0.12) => (t) =>
  v * Math.min(1, t / 0.4) * gate(t, dur, 0.3) * (saw(f, t) + saw(f * 1.006, t) + saw(f * 0.497, t) * 0.6);
const acc = (f, dur, v = 0.16) => (t) =>
  v * Math.min(1, t / 0.03) * gate(t, dur, 0.05) * (1 + 0.15 * Math.sin(TAU * 6 * t)) *
  (pulse(f, t, 0.3) + pulse(f * 1.004, t, 0.25));
const organ = (f, dur, v = 0.1) => (t) => {
  const vib = 1 + 0.003 * Math.sin(TAU * 6.2 * t);
  let s = 0;
  for (const [h, w] of [[0.5, 0.5], [1, 1], [2, 0.7], [3, 0.35], [4, 0.4], [6, 0.15], [8, 0.2]]) s += w * Math.sin(TAU * f * h * vib * t);
  return v * Math.min(1, t / 0.06) * gate(t, dur, 0.12) * s;
};

function drums(r) {
  const kick = (v = 0.9) => (t) => v * Math.exp(-t * 9) * Math.sin(TAU * (45 * t + 70 * (1 - Math.exp(-t * 25)) / 25));
  const snare = (v = 0.5) => (t) => v * Math.exp(-t * 16) * ((r() * 2 - 1) * 0.8 + 0.4 * Math.sin(TAU * 185 * t));
  const hat = (v = 0.15) => (t) => v * Math.exp(-t * 60) * (r() * 2 - 1);
  const brush = (v = 0.12) => (t) => v * Math.sin(Math.PI * Math.min(1, t / 0.18)) * (r() * 2 - 1);
  const ride = (v = 0.1) => (t) =>
    v * Math.exp(-t * 6) * ((r() * 2 - 1) * 0.5 + Math.sin(TAU * 3120 * t) * 0.3 + Math.sin(TAU * 4370 * t) * 0.2);
  return { kick, snare, hat, brush, ride };
}

// Station 650: "Harbour Lights" — late-night jazz trio, 120 bpm swing.
function jazz() {
  const b = new Float32Array(N), beat = 0.5, r = rng(650), d = drums(r);
  const sw = (x) => Math.floor(x) + (x % 1 ? 2 / 3 : 0); // swing the off-beats
  const chords = [
    [43, [58, 62, 65, 69]], [36, [58, 62, 64, 69]], [41, [57, 60, 64, 67]], [38, [57, 60, 62, 66]],
    [43, [58, 62, 65, 69]], [36, [58, 62, 64, 69]], [45, [55, 60, 64, 67]], [43, [58, 62, 65, 69]],
  ];
  const walk = [[43, 46, 50, 49], [48, 52, 55, 54], [53, 52, 50, 48], [50, 54, 57, 44], [43, 46, 50, 49], [48, 46, 45, 44], [45, 48, 50, 51], [43, 46, 48, 42]];
  chords.forEach(([, v], bar) => {
    for (const [at, len] of [[1.5, 0.4], [3, 0.8]]) for (const m of v) note(b, (bar * 4 + sw(at)) * beat, len * beat + 0.15, ePiano(mtof(m), len * beat + 0.15, 0.08));
    walk[bar].forEach((m, k) => note(b, (bar * 4 + k) * beat, beat * 0.95, bassPluck(mtof(m), beat * 0.95, 0.42)));
    for (let k = 0; k < 4; k++) {
      note(b, (bar * 4 + k) * beat, 0.6, d.ride(0.06));
      if (k % 2) note(b, (bar * 4 + k + 2 / 3) * beat, 0.4, d.ride(0.04));
      note(b, (bar * 4 + k) * beat, 0.2, d.brush(k % 2 ? 0.07 : 0.04));
    }
  });
  const melody = [
    [0, 1.5, 74], [1.5, 0.5, 77], [2, 2, 76], [4, 1, 74], [5, 1, 72], [6, 2, 70], [8, 3, 69], [11, 1, 72],
    [12, 1.5, 78], [13.5, 0.5, 76], [14, 2, 74], [16, 1.5, 70], [17.5, 0.5, 74], [18, 2, 77],
    [20, 1, 76], [21, 1, 74], [22, 1, 72], [23, 1, 70], [24, 2, 72], [26, 2, 78], [28, 2, 77], [30, 1, 76], [31, 1, 72],
  ];
  for (const [at, len, m] of melody) note(b, sw(at) * beat, len * beat + 0.3, vibes(mtof(m), len * beat + 0.3, 0.2));
  echo(b, 0.11, 0.3, 0.25);
  return radio(b);
}

// Station 740: a music-box lullaby in 3/4, 90 bpm.
function lullaby() {
  const b = new Float32Array(N), beat = 60 / 90;
  const melody = [
    [0, 76], [2, 79], [3, 81], [4, 79], [5, 76], [6, 77], [8, 74], [9, 79],
    [12, 76], [14, 72], [15, 74], [16, 76], [17, 77], [18, 76], [19, 74], [20, 71], [21, 72],
  ];
  const arps = [[48, 55, 64], [45, 52, 60], [41, 48, 57], [43, 50, 59], [48, 55, 64], [41, 48, 57], [43, 50, 59], [48, 55, 60]];
  for (const [at, m] of melody) note(b, at * beat, 3, musicBox(mtof(m + 12), 0.32));
  arps.forEach((ch, bar) => ch.forEach((m, k) => note(b, (bar * 3 + k) * beat, 2.5, musicBox(mtof(m + 12), 0.14))));
  echo(b, 0.23, 0.35, 0.3);
  return radio(b, 300, 4500);
}

// Station 920: "Neon Coast FM" — synthwave, 120 bpm.
function synthwave() {
  const b = new Float32Array(N), beat = 0.5, r = rng(920), d = drums(r);
  const roots = [45, 41, 48, 43, 45, 41, 48, 40];
  const triads = { 45: [57, 60, 64], 41: [57, 60, 65], 48: [55, 60, 64], 43: [55, 59, 62], 40: [56, 59, 64] };
  const pads = new Float32Array(N);
  roots.forEach((root, bar) => {
    for (let k = 0; k < 8; k++) note(b, (bar * 4 + k / 2) * beat, beat / 2, bassPluck(mtof(root - 12 + (k % 2) * 12), beat * 0.45, 0.35));
    for (const m of triads[root]) note(pads, bar * 4 * beat, 4 * beat, padSaw(mtof(m), 4 * beat, 0.06));
    const arp = triads[root];
    for (let k = 0; k < 16; k++) {
      const m = arp[k % 3] + 12 * ((k >> 2) % 2);
      note(b, (bar * 4 + k / 4) * beat, 0.11, (t) => 0.07 * env(t, 0.002, 18) * pulse(mtof(m), t, 0.5));
    }
    for (let k = 0; k < 4; k++) {
      note(b, (bar * 4 + k) * beat, 0.5, k % 2 ? d.snare(0.42) : d.kick(0.8));
      note(b, (bar * 4 + k + 0.5) * beat, 0.1, d.hat(0.08));
    }
  });
  lowpass(pads, 1800);
  for (let i = 0; i < N; i++) b[i] += pads[i];
  const lead = [[0, 3, 76], [3, 1, 74], [4, 2, 72], [6, 2, 69], [8, 3, 67], [11, 1, 69], [12, 4, 71],
    [16, 3, 76], [19, 1, 79], [20, 2, 81], [22, 2, 79], [24, 3, 76], [27, 1, 74], [28, 4, 80]];
  for (const [at, len, m] of lead) note(b, at * beat, len * beat, (t) => 0.1 * Math.min(1, t / 0.02) * gate(t, len * beat, 0.1) * saw(mtof(m) * (1 + 0.004 * Math.sin(TAU * 5 * t)), t));
  echo(b, 0.375, 0.35, 0.3);
  return radio(b);
}

// Station 1040: a sea shanty on accordion with stomps and claps.
function shanty() {
  const b = new Float32Array(N), beat = 0.5, r = rng(1040), d = drums(r);
  const melody = [
    [0, 1, 62], [1, 1, 65], [2, 1.5, 69], [3.5, 0.5, 67], [4, 1, 65], [5, 1, 64], [6, 2, 62],
    [8, 1, 60], [9, 1, 64], [10, 1.5, 67], [11.5, 0.5, 65], [12, 1, 64], [13, 1, 62], [14, 2, 60],
    [16, 1, 62], [17, 1, 65], [18, 1, 69], [19, 1, 72], [20, 1, 70], [21, 1, 69], [22, 1, 67], [23, 1, 65],
    [24, 1.5, 64], [25.5, 0.5, 65], [26, 1, 67], [27, 1, 64], [28, 3, 62],
  ];
  for (const [at, len, m] of melody) note(b, at * beat, len * beat, acc(mtof(m + 12), len * beat, 0.12));
  const bars = [[38, [62, 65, 69]], [38, [62, 65, 69]], [36, [60, 64, 67]], [36, [60, 64, 67]], [38, [62, 65, 69]], [41, [60, 65, 69]], [45, [61, 64, 69]], [38, [62, 65, 69]]];
  bars.forEach(([root, ch], bar) => {
    for (let k = 0; k < 4; k++) {
      const t = (bar * 4 + k) * beat;
      if (k % 2 === 0) note(b, t, beat * 0.8, bassPluck(mtof(root + (k ? 7 : 0)), beat * 0.8, 0.4));
      else for (const m of ch) note(b, t, beat * 0.5, acc(mtof(m), beat * 0.5, 0.05));
      note(b, t, 0.3, k % 2 ? d.snare(0.25) : d.kick(0.55));
    }
  });
  echo(b, 0.09, 0.25, 0.2);
  return radio(b);
}

// Station 1180: a slow chorale on pipe organ, 60 bpm.
function hymn() {
  const b = new Float32Array(N);
  const ch = [[43, 55, 62, 71], [42, 57, 62, 69], [40, 55, 59, 67], [38, 54, 62, 66], [36, 55, 64, 67], [35, 55, 62, 67], [33, 57, 60, 64], [38, 54, 62, 66],
    [43, 55, 62, 71], [40, 55, 64, 71], [36, 55, 64, 72], [38, 57, 66, 74], [40, 59, 67, 71], [36, 60, 64, 69], [38, 57, 62, 66], [31, 55, 62, 67]];
  ch.forEach((c, k) => c.forEach((m) => note(b, k, 1.05, organ(mtof(m), 1.05, m < 48 ? 0.09 : 0.06))));
  echo(b, 0.31, 0.5, 0.35);
  return radio(b, 160, 3800);
}

const MORSE = {
  A: '.-', B: '-...', C: '-.-.', D: '-..', E: '.', F: '..-.', G: '--.', H: '....', I: '..', J: '.---', K: '-.-', L: '.-..', M: '--',
  N: '-.', O: '---', P: '.--.', Q: '--.-', R: '.-.', S: '...', T: '-', U: '..-', V: '...-', W: '.--', X: '-..-', Y: '-.--', Z: '--..',
  0: '-----', 1: '.----', 2: '..---', 3: '...--', 4: '....-', 5: '.....', 6: '-....', 7: '--...', 8: '---..', 9: '----.',
};

/** Morse station: CW tone with fading. Returns { buf, cues } with one cue
 *  per character, timed at the end of the character. */
function morse(text, hz, seed) {
  const b = new Float32Array(N), r = rng(seed);
  let units = 0;
  for (const w of text.split(' ')) {
    for (const c of w) units += [...MORSE[c]].reduce((s, e) => s + (e === '.' ? 2 : 4), 0) + 2;
    units += 4;
  }
  const unit = Math.min(0.075, (SECS - 1.2) / units);
  let t = 0.5;
  const cues = [];
  const key = (len) => note(b, t, len * unit + 0.006, (x) => 0.5 * Math.min(1, x / 0.005) * Math.min(1, (len * unit + 0.006 - x) / 0.005) * Math.sin(TAU * hz * x));
  for (const w of text.split(' ')) {
    for (const c of w) {
      for (const e of MORSE[c]) {
        const len = e === '.' ? 1 : 3;
        key(len);
        t += (len + 1) * unit;
      }
      t += 2 * unit;
      cues.push([t, c]);
    }
    t += 4 * unit;
    cues.push([t, ' ']);
  }
  cues.pop();
  // slow fading (QSB) and a faint carrier hum
  for (let i = 0; i < N; i++) b[i] *= 0.65 + 0.35 * Math.sin((TAU * 2 * i) / N) ** 2;
  for (let i = 0; i < N; i++) b[i] += 0.02 * (r() * 2 - 1);
  console.log(`  morse "${text.slice(0, 20)}...": ${(1.2 / unit).toFixed(0)} wpm, ends at ${t.toFixed(1)} s`);
  return { buf: radio(b, 300, 2500).map((v) => v * 0.6), cues };
}

// Station 560: Coast Radio. A "voice" is synthesised from the script itself
// (vowels -> formants, consonants -> noise or stops), so its rhythm follows
// the captions, which reads like a distant broadcast.
const FORMANTS = { a: [730, 1090, 2440], e: [530, 1840, 2480], i: [300, 2200, 3000], o: [570, 840, 2410], u: [320, 870, 2240], y: [300, 2200, 3000] };
function voice(lines) {
  const b = new Float32Array(N), r = rng(560);
  const words = [];
  let t = 0.4;
  const cues = [];
  for (const line of lines) {
    cues.push([t, line]);
    const ws = line.toLowerCase().split(/\s+/).filter(Boolean);
    ws.forEach((w, wi) => {
      const syl = w.match(/[aeiouy]+[^aeiouy]*/g) || [w];
      const pre = w.match(/^[^aeiouy]*/)[0];
      syl.forEach((s, si) => {
        const onset = si === 0 ? pre : s.match(/[^aeiouy]*$/)[0];
        const v = s.match(/[aeiouy]/)[0];
        const dur = 0.12 + 0.04 * r();
        words.push({ t, dur, f: FORMANTS[v], stress: si === 0 ? 1 : 0, fric: /[sfzhvxc]/.test(onset) || /[sz]$/.test(s), stop: /^[ptkbdg]/.test(onset) });
        t += dur + 0.02;
      });
      t += /[,.:]$/.test(w) ? 0.28 : 0.06;
      if (wi === ws.length - 1) t += 0.15;
    });
  }
  if (t > SECS - 0.3) throw new Error(`voice script too long: ${t.toFixed(1)} s`);
  // render: glottal source -> three formant resonators, plus fricatives
  const res = (fc, bw) => {
    const R = Math.exp((-Math.PI * bw) / RATE);
    return { a1: -2 * R * Math.cos((TAU * fc) / RATE), a2: R * R, g: 1 - R, y1: 0, y2: 0 };
  };
  let phase = 0, wi = 0;
  const fs = [500, 1500, 2500], amp = { v: 0, n: 0 };
  const rs = [res(500, 90), res(1500, 110), res(2500, 160)];
  let nlp = 0;
  for (let i = 0; i < N; i++) {
    const tt = i / RATE;
    while (wi < words.length - 1 && tt > words[wi].t + words[wi].dur) wi++;
    const w = words[wi];
    const local = tt - w.t;
    const on = local >= 0 && local < w.dur;
    const phraseT = cues.reduce((p, [ct]) => (ct <= tt ? ct : p), 0);
    const f0 = (128 - 14 * Math.min(1, (tt - phraseT) / 3) + (on && w.stress ? 9 : 0)) * (1 + 0.01 * Math.sin(TAU * 4.7 * tt));
    let target = 0, ntarget = 0;
    if (on) {
      target = w.stop && local < 0.03 ? 0 : 1;
      if (w.fric && local < 0.06) ntarget = 0.6, target *= 0.3;
      if (w.stop && local < 0.012) ntarget = 0.8;
      for (let k = 0; k < 3; k++) fs[k] += (w.f[k] - fs[k]) * 0.004;
    }
    amp.v += (target - amp.v) * 0.006;
    amp.n += (ntarget - amp.n) * 0.05;
    for (let k = 0; k < 3; k++) {
      const R = Math.exp((-Math.PI * [90, 110, 160][k]) / RATE);
      rs[k].a1 = -2 * R * Math.cos((TAU * fs[k]) / RATE);
      rs[k].a2 = R * R;
      rs[k].g = 1 - R;
    }
    phase = (phase + f0 / RATE) % 1;
    const src = (phase < 0.4 ? Math.sin((Math.PI * phase) / 0.4) ** 2 : 0) - 0.25;
    let s = 0;
    for (const [k, rk] of rs.entries()) {
      const y = rk.g * src - rk.a1 * rk.y1 - rk.a2 * rk.y2;
      rk.y2 = rk.y1;
      rk.y1 = y;
      s += y * [1, 0.7, 0.35][k];
    }
    const n = r() * 2 - 1;
    nlp += 0.5 * (n - nlp);
    b[i] = amp.v * s * 6 + amp.n * (n - nlp) * 0.3;
  }
  // a little room tone so the gaps aren't dead air
  for (let i = 0; i < N; i++) b[i] += 0.004 * (r() * 2 - 1) + 0.01 * Math.sin((TAU * 60 * i) / RATE);
  return { buf: radio(b, 250, 3400), cues };
}

// ------------------------------------------------------------------ ADPCM

const POS = [0, 60, 115, 98, 122];
const NEG = [0, 0, -52, -55, -60];

/** Encode 28 samples (`x`, from `off`) with ADPCM given the decoder history
 *  `st` = [old, older]; filters 0..maxFilter, best squared error. Returns
 *  { filter, shift, nibbles } and advances `st`. */
function encodeUnit(x, off, st, maxFilter) {
  let best = null;
  for (let f = 0; f <= maxFilter; f++) {
    // ideal residual peak picks the starting shift
    let peak = 0, o = st[0], oo = st[1];
    for (let j = 0; j < 28; j++) {
      const p = (o * POS[f] + oo * NEG[f] + 32) >> 6;
      peak = Math.max(peak, Math.abs(x[off + j] - p));
      oo = o;
      o = x[off + j];
    }
    let s0 = 12;
    while (s0 > 0 && (7 << (12 - s0)) < peak) s0--;
    for (let shift = Math.max(0, s0 - 1); shift <= Math.min(12, s0 + 1); shift++) {
      let err = 0, o2 = st[0], oo2 = st[1];
      const nib = new Array(28);
      for (let j = 0; j < 28; j++) {
        const p = (o2 * POS[f] + oo2 * NEG[f] + 32) >> 6;
        const q = 1 << (12 - shift);
        const t = clamp(Math.round((x[off + j] - p) / q), -8, 7);
        const d = clamp(t * q + p, -32768, 32767);
        err += (d - x[off + j]) ** 2;
        nib[j] = t & 15;
        oo2 = o2;
        o2 = d;
      }
      if (!best || err < best.err) best = { err, filter: f, shift, nibbles: nib, st: [o2, oo2] };
    }
  }
  st[0] = best.st[0];
  st[1] = best.st[1];
  return best;
}

/** One XA sound sector payload (18 groups x 128 bytes) from 4032 samples. */
function xaSector(x, off, st) {
  const out = new Uint8Array(2304);
  for (let g = 0; g < 18; g++) {
    const grp = out.subarray(g * 128, g * 128 + 128);
    for (let u = 0; u < 8; u++) {
      const e = encodeUnit(x, off + (g * 8 + u) * 28, st, 3);
      const param = (e.filter << 4) | e.shift;
      grp[4 + u] = param;
      if (u < 4) grp[u] = param;
      else grp[8 + u] = param;
      for (let j = 0; j < 28; j++) grp[16 + (u >> 1) + j * 4] |= e.nibbles[j] << ((u & 1) * 4);
    }
  }
  return out;
}

/** SPU ADPCM (16-byte blocks). `loop`: repeat from the start; otherwise a
 *  silent looping block follows so the voice rests quietly. */
function spuAdpcm(samples, loop) {
  const n = Math.ceil(samples.length / 28);
  const x = new Int16Array(n * 28);
  x.set(samples);
  const out = new Uint8Array((n + (loop ? 0 : 1)) * 16);
  const st = [0, 0];
  for (let k = 0; k < n; k++) {
    // a looped sample's first block can't depend on history (it's reached
    // from the end of the sample when it loops)
    const e = encodeUnit(x, k * 28, st, loop && k === 0 ? 0 : 4);
    const blk = out.subarray(k * 16, k * 16 + 16);
    blk[0] = (e.filter << 4) | e.shift;
    blk[1] = loop ? (k === 0 ? 4 : 0) | (k === n - 1 ? 3 : 0) : 0;
    for (let j = 0; j < 28; j++) blk[2 + (j >> 1)] |= e.nibbles[j] << ((j & 1) * 4);
  }
  if (!loop) out[n * 16 + 1] = 7;
  return out;
}

const toPcm = (buf) => Int16Array.from(buf, (v) => clamp(Math.round(v * 32767), -32768, 32767));

/** Sound effects for the SPU at 22.05 kHz: rain on glass (loop), thunder. */
function sounds() {
  const SR = 22050, r = rng(7);
  const rain = new Float32Array(SR * 2);
  let lp = 0, lp2 = 0;
  for (let pass = 0; pass < 2; pass++) {
    for (let i = 0; i < rain.length; i++) {
      const n = r() * 2 - 1;
      lp += 0.25 * (n - lp);
      lp2 += 0.02 * (n - lp2);
      if (pass) rain[i] = 0.25 * (lp - lp2) + 0.25 * lp2;
    }
  }
  for (let k = 0; k < 160; k++) {
    // individual drops hitting the glass
    const at = Math.floor(r() * rain.length), f = 2500 + r() * 3000, v = 0.1 + 0.25 * r();
    for (let j = 0; j < 400; j++) rain[(at + j) % rain.length] += v * Math.exp(-j / 40) * Math.sin((TAU * f * j) / SR);
  }
  const thunder = new Float32Array(SR * 3);
  let t1 = 0, t2 = 0;
  for (let i = 0; i < thunder.length; i++) {
    const t = i / SR, n = r() * 2 - 1;
    t1 += 0.03 * (n - t1);
    t2 += 0.004 * (n - t2);
    const crack = t < 0.25 ? Math.exp(-t * 14) * (n - t1) : 0;
    const roll = Math.min(1, t / 0.15) * Math.exp(-t * 1.2) * (1 + 0.6 * Math.sin(TAU * 1.7 * t) * Math.sin(TAU * 0.9 * t));
    thunder[i] = 0.6 * crack + 2.5 * roll * (t1 * 0.4 + t2 * 3);
  }
  const norm = (b, g) => {
    const p = b.reduce((m, v) => Math.max(m, Math.abs(v)), 0);
    return toPcm(b.map((v) => (g * v) / p));
  };
  const parts = [spuAdpcm(norm(rain, 0.7), true), spuAdpcm(norm(thunder, 0.95), false)];
  // SOUNDS.SPU: u32 count, u32 byte offsets (from the data start), data
  const head = 4 + 4 * parts.length;
  const total = parts.reduce((s, p) => s + p.length, 0);
  const out = new Uint8Array(Math.ceil((head + total) / 64) * 64 + 64);
  const dv = new DataView(out.buffer);
  dv.setUint32(0, parts.length, true);
  let at = 0;
  parts.forEach((p, i) => {
    dv.setUint32(4 + 4 * i, at, true);
    out.set(p, head + at);
    at += p.length;
  });
  return { data: out, head };
}

// ------------------------------------------------------------------ script

// The engine (src/main.rs) knows nothing about the stations: it reads them
// from SCRIPT.DAT. Kinds: 0 music, 1 voice (timed captions), 2 Morse (one cue
// per character), 3 Morse heard only after the lamp is lit.
const WEATHER = [
  'COAST RADIO. SHIPPING FORECAST.',
  'GULL ROCK, FARROW BANK:',
  'SOUTHWEST GALE EIGHT, RISING NINE.',
  'RAIN. FOG PATCHES. VISIBILITY POOR.',
  'THE TRAWLER ALBATROSS IS OVERDUE.',
  'ALL SHIPS, KEEP A LISTENING WATCH.',
];
const SOS = 'SOS SOS DE ALBATROSS ADRIFT NR GULL ROCK';
const REPLY = 'GULL ROCK DE ALBATROSS LIGHT IN SIGHT TNX';

function stations() {
  const w = voice(WEATHER), sos = morse(SOS, 640, 810), rep = morse(REPLY, 700, 811);
  return [
    { khz: 560, kind: 1, ch: 0, name: 'COAST RADIO', blurb: ['A WEATHER BULLETIN, FAINT', 'THROUGH THE STORM.'], buf: w.buf, cues: w.cues },
    { khz: 650, kind: 0, ch: 1, name: 'HARBOUR LIGHTS', blurb: ['LATE-NIGHT JAZZ FROM THE', 'MAINLAND.'], buf: jazz() },
    { khz: 740, kind: 0, ch: 2, name: 'NIGHT NURSERY', blurb: ['A MUSIC BOX LULLABY. SOMEONE,', 'SOMEWHERE, CAN\'T SLEEP EITHER.'], buf: lullaby() },
    { khz: 810, kind: 2, ch: 3, name: 'UNKNOWN SIGNAL', blurb: ['MORSE CODE. HOLD STEADY', 'AND COPY IT DOWN.'], buf: sos.buf, cues: sos.cues },
    { khz: 920, kind: 0, ch: 4, name: 'NEON COAST FM', blurb: ['SYNTHS FROM THE CITY ACROSS', 'THE BAY.'], buf: synthwave() },
    { khz: 1040, kind: 0, ch: 5, name: 'THE FO\'C\'SLE', blurb: ['A SHANTY. THE BAR CROWD AT', 'KETTLE HARBOUR SINGS ALONG.'], buf: shanty() },
    { khz: 1180, kind: 0, ch: 6, name: 'ST. BRENDAN\'S', blurb: ['A MIDNIGHT HYMN ON THE', 'ORGAN.'], buf: hymn() },
    { khz: 810, kind: 3, ch: 7, name: 'ALBATROSS', blurb: ['THE TRAWLER, ANSWERING', 'IN MORSE.'], buf: rep.buf, cues: rep.cues },
  ];
}

/** SCRIPT.DAT: "NSIG", u16 count, u16 0, then per station 112 bytes:
 *  u16 kHz, u8 kind, u8 channel, u16 cue count, u16 cue offset, name[24],
 *  blurb 2 x [40]; then cues of 44 bytes: u16 ms, u8 len, u8 0, text[40]. */
function script(st) {
  const cues = st.flatMap((s) => s.cues || []);
  const out = new Uint8Array(8 + st.length * 112 + cues.length * 44);
  const dv = new DataView(out.buffer);
  const str = (at, s, max) => {
    if (s.length > max) throw new Error(`text too long: ${s}`);
    for (let i = 0; i < s.length; i++) out[at + i] = s.charCodeAt(i);
  };
  str(0, 'NSIG', 4);
  dv.setUint16(4, st.length, true);
  let cueAt = 8 + st.length * 112;
  st.forEach((s, i) => {
    const o = 8 + i * 112;
    dv.setUint16(o, s.khz, true);
    out[o + 2] = s.kind;
    out[o + 3] = s.ch;
    dv.setUint16(o + 4, (s.cues || []).length, true);
    dv.setUint16(o + 6, cueAt, true);
    str(o + 8, s.name, 24);
    str(o + 32, s.blurb[0], 40);
    str(o + 72, s.blurb[1] || '', 40);
    for (const [t, text] of s.cues || []) {
      dv.setUint16(cueAt, Math.round(t * 1000), true);
      out[cueAt + 2] = text.length;
      str(cueAt + 4, text, 40);
      cueAt += 44;
    }
  });
  return out;
}

// ------------------------------------------------------------------ picture

// Painted at build time, loaded from the disc into VRAM by the program,
// which draws everything that moves on top. Layout shared with src/scene.rs.
export const LAYOUT = { glass: [48, 14, 272, 118], lamp: [229, 29], horizon: 80, dial: [46, 142, 226, 170], eye: [252, 156] };

function noise2(seed) {
  const r = rng(seed), P = new Float32Array(256 * 256).map(() => r());
  const at = (x, y) => P[(y & 255) * 256 + (x & 255)];
  const sm = (t) => t * t * (3 - 2 * t);
  const v = (x, y) => {
    const xi = Math.floor(x), yi = Math.floor(y), fx = sm(x - xi), fy = sm(y - yi);
    const a = at(xi, yi), b = at(xi + 1, yi), c = at(xi, yi + 1), d = at(xi + 1, yi + 1);
    return a + (b - a) * fx + (c - a) * fy + (a - b - c + d) * fx * fy;
  };
  return (x, y, oct = 4) => {
    let s = 0, w = 0.5, f = 1;
    for (let o = 0; o < oct; o++, w *= 0.5, f *= 2) s += w * v(x * f, y * f);
    return s;
  };
}

export function paint() {
  const W = 320, H = 240, img = new Float32Array(W * H * 3);
  const n = noise2(3), n2 = noise2(9);
  const set = (x, y, c) => img.set(c, (y * W + x) * 3);
  const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
  const [gx0, gy0, gx1, gy1] = LAYOUT.glass, hz = LAYOUT.horizon;
  const lampLight = (x, y) => 0.35 + 0.9 * Math.exp(-(((x - 300) / 190) ** 2 + ((y - 230) / 150) ** 2));
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      let c;
      const L = lampLight(x, y);
      if (x >= gx0 && x < gx1 && y >= gy0 && y < gy1) {
        if (y < hz) {
          const t = (y - gy0) / (hz - gy0);
          c = mix([5, 7, 20], [34, 30, 58], t ** 1.5);
          const cl = n(x / 38, y / 12, 5);
          const lit = Math.exp(-(((x - 100) / 60) ** 2 + ((y - 34) / 26) ** 2));
          c = mix(c, mix([22, 22, 40], [92, 92, 120], lit), clamp((cl - 0.45) * 3, 0, 0.85));
          const md = Math.hypot(x - 100, y - 34);
          if (md < 6.5) c = mix([210, 214, 200], [160, 164, 150], md / 6.5);
          else c = c.map((v) => v + 60 * Math.exp(-md / 9));
        } else {
          const t = (y - hz) / (gy1 - hz);
          c = mix([22, 28, 48], [6, 12, 22], t ** 0.7);
          const wave = n2(x / (14 - 10 * t), y / 1.6, 3);
          c = c.map((v) => v + 26 * (wave - 0.5));
          const refl = Math.exp(-(((x - 100) / (8 + 26 * t)) ** 2));
          if (wave > 0.55) c = mix(c, [150, 155, 150], refl * (wave - 0.55) * 3);
        }
        // the rock and the (dark) lighthouse
        const rockTop = 97 + 4 * Math.abs(Math.sin(x * 0.13)) + 4 * n(x / 6, 1) + Math.max(0, 204 - x) * 0.7 + Math.max(0, x - 254) * 1.1;
        if (x > 186 && x < 272 && y > rockTop) {
          const g = n(x / 4, y / 4, 3), d = y - rockTop;
          c = mix([12, 12, 16], [58, 58, 68], g * (x < 232 ? 1 : 0.55) * (d < 2 ? 1.6 : 1));
          if (y > 113 && n2(x / 2, y, 2) > 0.62) c = [120, 130, 140]; // surf
        }
        const half = 8.5 - (100 - y) * 0.035;
        if (y >= 34 && y < 102 && Math.abs(x - 229) < half) {
          const u = (x - 229) / half;
          const shade = 0.25 + 0.75 * clamp(1 - (u + 0.4) ** 2, 0, 1);
          const band = (y > 52 && y < 62) || (y > 76 && y < 86);
          c = (band ? [150, 40, 36] : [200, 198, 190]).map((v) => v * shade * 0.75);
        }
        if (y >= 31 && y < 35 && Math.abs(x - 229) < 11) c = y === 31 ? [60, 60, 64] : [24, 24, 28];
        if (y >= 23 && y < 31 && Math.abs(x - 229) < 7) c = Math.abs(x - 229) % 4 === 3 ? [20, 20, 22] : [38, 42, 52];
        if (y >= 17 && y < 23 && Math.abs(x - 229) < 1 + (y - 17) * 1.3) c = [30, 30, 34];
        // the glass has a cold sheen
        c = c.map((v, i) => v * 0.92 + [4, 6, 10][i]);
      } else if (x >= gx0 - 8 && x < gx1 + 8 && y >= gy0 - 6 && y < gy1 + 14) {
        // window frame and sill
        const sill = y >= gy1 + 4;
        const edge = Math.min(x - (gx0 - 8), gx1 + 7 - x, y - (gy0 - 6), sill ? 99 : gy1 + 13 - y);
        const g = n2(x / 2, y / 22, 3);
        c = [96, 58, 32].map((v) => v * (0.75 + 0.5 * g) * (edge < 1 ? 1.35 : 1) * (sill && y < gy1 + 6 ? 1.3 : 1));
        if (!sill && x >= gx0 && x < gx1 && y >= gy1) c = c.map((v) => v * 0.7);
        c = c.map((v) => v * L);
      } else {
        // wood-panelled wall
        const plank = Math.floor(x / 22);
        const seam = x % 22 === 0;
        const g = n2(x / 1.5 + plank * 37, y / 30, 4);
        c = [62, 40, 28].map((v) => v * (0.7 + 0.6 * g) * (seam ? 0.5 : 1) * (1 + 0.08 * Math.sin(plank * 2.3)));
        c = c.map((v) => v * L);
      }
      set(x, y, c);
    }
  }
  // desk
  for (let y = 196; y < H; y++) for (let x = 0; x < W; x++) {
    const g = n2(x / 40, y / 1.2, 4);
    const c = [120, 74, 40].map((v) => v * (0.6 + 0.5 * g) * (y === 196 ? 1.4 : 1) * lampLight(x, y) * 0.8);
    set(x, y, c);
  }
  // the radio: a walnut cabinet with an arched top
  const [cx0, cy0, cx1, cy1] = [30, 128, 290, 210];
  for (let y = cy0; y < cy1; y++) for (let x = cx0; x < cx1; x++) {
    const ax = (x - 160) / 130, top = cy0 + 10 * ax * ax * ax * ax;
    if (y < top) continue;
    const edge = Math.min(x - cx0, cx1 - 1 - x, y - top, cy1 - 1 - y);
    const g = n(x / 3 + 50, y / 18, 4);
    const gloss = 1 + 0.35 * Math.exp(-(((y - cy0 - 12) / 5) ** 2));
    let c = [118, 62, 30].map((v) => v * (0.55 + 0.6 * g) * gloss * lampLight(x, y));
    if (edge < 2) c = c.map((v) => v * (edge < 1 ? 0.5 : 1.25));
    set(x, y, c);
  }
  // dial: brass bezel around dark glass
  const [dx0, dy0, dx1, dy1] = LAYOUT.dial;
  for (let y = dy0 - 4; y < dy1 + 4; y++) for (let x = dx0 - 4; x < dx1 + 4; x++) {
    const inside = x >= dx0 && x < dx1 && y >= dy0 && y < dy1;
    if (inside) set(x, y, [14 + 6 * n2(x / 9, y / 9), 10, 7]);
    else {
      const t = (y - (dy0 - 4)) / (dy1 - dy0 + 8);
      set(x, y, mix([220, 180, 96], [110, 78, 34], t).map((v) => v * (0.9 + 0.2 * n2(x, y, 1))));
    }
  }
  // magic-eye tube in a bezel, speaker cloth, two knobs
  const [ex, ey] = LAYOUT.eye;
  for (let y = ey - 16; y <= ey + 16; y++) for (let x = ex - 16; x <= ex + 16; x++) {
    const d = Math.hypot(x - ex, y - ey);
    if (d < 11) set(x, y, [6, 12, 8]);
    else if (d < 15) set(x, y, mix([210, 170, 90], [100, 70, 30], (y - ey + 15) / 30));
  }
  for (let y = 178; y < 204; y++) for (let x = 92; x < 228; x++) {
    const weave = ((x + y) % 2 ? 0.85 : 1) * (0.8 + 0.3 * n2(x / 2, y / 2, 2));
    let c = [72, 58, 44].map((v) => v * weave * lampLight(x, y));
    if ((x - 92) % 17 < 2) c = [150, 112, 50].map((v) => v * lampLight(x, y));
    set(x, y, c);
  }
  for (const kx of [60, 260]) for (let y = 176; y < 206; y++) for (let x = kx - 15; x <= kx + 15; x++) {
    const d = Math.hypot(x - kx, y - 191);
    if (d < 12) {
      const l = clamp(1 - Math.hypot(x - kx + 4, y - 187) / 14, 0, 1);
      const rib = Math.abs(Math.sin(Math.atan2(y - 191, x - kx) * 12)) > 0.8 && d > 9 ? 0.7 : 1;
      set(x, y, [20 + 90 * l * l, 16 + 70 * l * l, 12 + 50 * l * l].map((v) => v * rib));
    } else if (d < 13.5) set(x, y, [10, 8, 6]);
  }
  return img;
}

/** Float RGB (0..255) to 15-bit with 4x4 ordered dithering. */
function to15(img, W, H) {
  const bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
  const out = new Uint8Array(W * H * 2);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const i = (y * W + x) * 3, d = (bayer[(y & 3) * 4 + (x & 3)] / 16 - 0.5) * 8;
    const q = (v) => clamp(Math.round((v + d) / 8.2258), 0, 31);
    const px = q(img[i]) | (q(img[i + 1]) << 5) | (q(img[i + 2]) << 10);
    out[(y * W + x) * 2] = px & 255;
    out[(y * W + x) * 2 + 1] = px >> 8;
  }
  return out;
}

// ------------------------------------------------------------------ disc

const EDC = new Uint32Array(256).map((_, i) => {
  let e = i;
  for (let j = 0; j < 8; j++) e = (e >>> 1) ^ (e & 1 ? 0xd8018001 : 0);
  return e >>> 0;
});
const edc = (buf, from, to) => {
  let e = 0;
  for (let i = from; i < to; i++) e = (e >>> 8) ^ EDC[(e ^ buf[i]) & 255];
  return e >>> 0;
};
const ECC_F = new Uint8Array(256), ECC_B = new Uint8Array(256);
for (let i = 0; i < 256; i++) {
  const j = ((i << 1) ^ (i & 0x80 ? 0x11d : 0)) & 255;
  ECC_F[i] = j;
  ECC_B[i ^ j] = i;
}
function eccBlock(s, majorCount, minorCount, majorMult, minorInc, dest) {
  const size = majorCount * minorCount;
  for (let major = 0; major < majorCount; major++) {
    let index = (major >> 1) * majorMult + (major & 1), a = 0, b = 0;
    for (let minor = 0; minor < minorCount; minor++) {
      const t = s[0xc + index];
      index += minorInc;
      if (index >= size) index -= size;
      a ^= t;
      b ^= t;
      a = ECC_F[a];
    }
    a = ECC_B[ECC_F[a] ^ b];
    s[dest + major] = a;
    s[dest + major + majorCount] = a ^ b;
  }
}
const bcd = (v) => ((v / 10) << 4) | v % 10;

/** A raw Mode 2 sector: Form 1 (2048 data bytes, EDC+ECC) or Form 2 (2324). */
function sector(lba, sub, data) {
  const s = new Uint8Array(2352);
  s.fill(0xff, 1, 11);
  const a = lba + 150;
  s.set([bcd(Math.floor(a / 4500)), bcd(Math.floor(a / 75) % 60), bcd(a % 75), 2], 12);
  s.set(sub, 16);
  s.set(sub, 20);
  s.set(data, 24);
  if (sub[2] & 0x20) {
    new DataView(s.buffer).setUint32(2348, edc(s, 16, 2348), true);
  } else {
    new DataView(s.buffer).setUint32(2072, edc(s, 16, 2072), true);
    const hdr = s.slice(12, 16);
    s.fill(0, 12, 16); // Mode 2 ECC treats the header as zero
    eccBlock(s, 86, 24, 2, 86, 0x81c);
    eccBlock(s, 52, 43, 86, 88, 0x8c8);
    s.set(hdr, 12);
  }
  return s;
}

const both16 = (v) => [v & 255, v >> 8, v >> 8, v & 255];
const both32 = (v) => [v & 255, (v >> 8) & 255, (v >> 16) & 255, v >>> 24, v >>> 24, (v >> 16) & 255, (v >> 8) & 255, v & 255];
function dirRecord(name, lba, size, dir) {
  const r = [0, 0, ...both32(lba), ...both32(size), 126, 1, 1, 0, 0, 0, 0, dir ? 2 : 0, 0, 0, ...both16(1), name.length, ...name];
  if (r.length % 2) r.push(0);
  r[0] = r.length;
  return r;
}
const ascii = (s) => [...s].map((c) => c.charCodeAt(0));

/** Build the disc image around the program `exe`. */
export function master(exe) {
  console.log('night-signal: synthesising the stations...');
  const st = stations();
  const room = to15(paint(), 320, 240);
  const snd = sounds();
  const scr = script(st);
  const cnf = ascii('BOOT = cdrom:\\PSX.EXE;1\r\nTCB = 4\r\nEVENT = 10\r\nSTACK = 801FFF00\r\n');

  const files = [['SYSTEM.CNF', cnf], ['ROOM.IMG', room], ['SOUNDS.SPU', snd.data], ['SCRIPT.DAT', scr], ['PSX.EXE', exe]];
  let lba = 21;
  const placed = files.map(([name, data]) => {
    const f = { name, data, lba, size: data.length };
    lba += Math.ceil(data.length / 2048);
    return f;
  });
  const xaLba = lba, xaSectors = LOOP_SECTORS * CHANNELS + 8; // + end markers
  placed.push({ name: 'RADIO.XA', lba: xaLba, size: xaSectors * 2048 });
  const total = xaLba + xaSectors;

  const user = new Uint8Array(xaLba * 2048); // Form 1 area
  const root = [...dirRecord([0], 20, 2048, true), ...dirRecord([1], 20, 2048, true)];
  // ISO 9660 wants directory records sorted by name
  const sorted = [...placed].sort((a, b) => (a.name < b.name ? -1 : 1));
  for (const f of sorted) root.push(...dirRecord(ascii(f.name + ';1'), f.lba, f.size, false));
  user.set(root, 20 * 2048);
  for (const f of placed) if (f.data) user.set(f.data, f.lba * 2048);
  user.set([1, 0, 20, 0, 0, 0, 1, 0, 0, 0], 18 * 2048);
  user.set([1, 0, 0, 0, 0, 20, 0, 1, 0, 0], 19 * 2048);
  const pvd = user.subarray(16 * 2048, 17 * 2048);
  pvd.set([1, ...ascii('CD001'), 1]);
  pvd.fill(32, 8, 72);
  pvd.set(ascii('PLAYSTATION'), 8);
  pvd.set(ascii('NIGHT_SIGNAL'), 40);
  pvd.set(both32(total), 80);
  pvd.set(both16(1), 120);
  pvd.set(both16(1), 124);
  pvd.set(both16(2048), 128);
  pvd.set(both32(10), 132);
  pvd.set([18, 0, 0, 0], 140);
  pvd.set([0, 0, 0, 19], 148);
  pvd.set(dirRecord([0], 20, 2048, true).slice(0, 34), 156);
  pvd.fill(32, 190, 813);
  pvd[881] = 1;
  user.set([255, ...ascii('CD001'), 1], 17 * 2048);

  const bin = new Uint8Array(total * 2352);
  for (let i = 0; i < xaLba; i++) {
    const last = i === 20 || placed.some((f) => f.data && i === f.lba + Math.ceil(f.size / 2048) - 1);
    const sub = [0, 0, (i === 16 ? 0x01 : 0) | (i === 17 ? 0x81 : 0) | 0x08 | (last ? 0x81 : 0), 0];
    bin.set(sector(i, sub, user.subarray(i * 2048, i * 2048 + 2048)), i * 2352);
  }
  // XA: channel c's k-th sector at RADIO.XA + 8k + c; Form 2, real-time audio
  const pcm = st.map((s) => toPcm(s.buf));
  const state = pcm.map(() => [0, 0]);
  for (let k = 0; k < LOOP_SECTORS; k++) {
    for (let c = 0; c < CHANNELS; c++) {
      const payload = new Uint8Array(2324);
      payload.set(xaSector(pcm[c], k * 4032, state[c]));
      const i = xaLba + k * CHANNELS + c;
      bin.set(sector(i, [1, c, 0x64, 0x00], payload), i * 2352);
    }
  }
  // end markers: data sectors the program sees as "loop now"
  for (let k = 0; k < 8; k++) {
    const i = xaLba + LOOP_SECTORS * CHANNELS + k, d = new Uint8Array(2048);
    d.set(ascii('NSIG-LOOP'));
    bin.set(sector(i, [1, 0, 0x08 | (k === 7 ? 0x81 : 0), 0], d), i * 2352);
  }
  checkXa(pcm, bin, xaLba);
  const cue = 'FILE "night-signal.bin" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n';
  console.log(`night-signal: ${total} sectors, RADIO.XA at LBA ${xaLba}`);
  return { bin, cue };
}

/** Decode the stream back and check the encoder (SNR per channel). */
function checkXa(pcm, bin, xaLba) {
  pcm.forEach((src, c) => {
    const st = [0, 0];
    let sig = 0, err = 0;
    for (let k = 0; k < LOOP_SECTORS; k++) {
      const s = bin.subarray((xaLba + k * CHANNELS + c) * 2352);
      if (s[17] !== c || s[18] !== 0x64) throw new Error('XA interleave');
      for (let g = 0; g < 18; g++) for (let u = 0; u < 8; u++) {
        const grp = s.subarray(24 + g * 128), p = grp[4 + u], f = p >> 4, sh = p & 15;
        for (let j = 0; j < 28; j++) {
          const nib = (grp[16 + (u >> 1) + j * 4] >> ((u & 1) * 4)) & 15;
          const t = (nib << 28) >> 28;
          const v = clamp(((t << 12) >> sh) + ((st[0] * POS[f] + st[1] * NEG[f] + 32) >> 6), -32768, 32767);
          st[1] = st[0];
          st[0] = v;
          const x = src[k * 4032 + (g * 8 + u) * 28 + j];
          sig += x * x;
          err += (v - x) ** 2;
        }
      }
    }
    const snr = 10 * Math.log10(sig / err);
    if (snr < 20) throw new Error(`XA channel ${c}: SNR ${snr.toFixed(1)} dB`);
  });
}

// previews: node master.mjs [room.png]   the painted background
//           node master.mjs --wav DIR     each station as a WAV file
if (import.meta.url === `file://${process.argv[1]}`) {
  if (process.argv[2] === '--wav') {
    const dir = process.argv[3] || '/tmp';
    for (const s of stations()) {
      const pcm = toPcm(s.buf), out = Buffer.alloc(44 + pcm.length * 2);
      out.write('RIFF', 0);
      out.writeUInt32LE(36 + pcm.length * 2, 4);
      out.write('WAVEfmt ', 8);
      out.writeUInt32LE(16, 16);
      out.writeUInt16LE(1, 20);
      out.writeUInt16LE(1, 22);
      out.writeUInt32LE(RATE, 24);
      out.writeUInt32LE(RATE * 2, 28);
      out.writeUInt16LE(2, 32);
      out.writeUInt16LE(16, 34);
      out.write('data', 36);
      out.writeUInt32LE(pcm.length * 2, 40);
      pcm.forEach((v, i) => out.writeInt16LE(v, 44 + 2 * i));
      const file = `${dir}/${s.khz}-${s.name.toLowerCase().replace(/[^a-z]+/g, '-')}.wav`;
      fs.writeFileSync(file, out);
      const rms = Math.sqrt(pcm.reduce((a, v) => a + v * v, 0) / pcm.length);
      console.log(`${file}: rms ${rms.toFixed(0)}`);
    }
  } else {
    const img = paint();
    const out = process.argv[2] || '/tmp/night-signal-room.png';
    fs.writeFileSync(out, png(320, 240, (x, y, c) => clamp(Math.round(img[(y * 320 + x) * 3 + c]), 0, 255)));
    console.log(`wrote ${out}`);
  }
}

function png(w, h, px) {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) for (let c = 0; c < 3; c++) raw[y * (w * 3 + 1) + 1 + x * 3 + c] = px(x, y, c);
  const crc = (b) => {
    let c = ~0;
    for (const v of b) {
      c ^= v;
      for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (c & 1 ? 0xedb88320 : 0);
    }
    return ~c >>> 0;
  };
  const chunk = (type, data) => {
    const b = Buffer.alloc(12 + data.length);
    b.writeUInt32BE(data.length, 0);
    b.write(type, 4, 'ascii');
    data.copy(b, 8);
    b.writeUInt32BE(crc(b.subarray(4, 8 + data.length)), 8 + data.length);
    return b;
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}
