// Spindle: masters the player's disc. Track 1 is data (the player, its
// track list); tracks 2-5 are CD-DA: four original songs, synthesised here
// in stereo at 44.1 kHz, each a loop of ten bars at 120 bpm (20 s).
//   import { master } from './spindle/master.mjs'; master(exe) -> { bin, cue }
//   node master.mjs --wav DIR    writes the songs as WAV files

import fs from 'node:fs';
import { buildDisc } from '../shared/disc.mjs';

const SR = 44100;
const BPM = 120;
const BARS = 10;
const BEAT = 60 / BPM;
// whole sectors: 588 stereo frames each
const N = Math.round((BARS * 4 * BEAT * SR) / 588) * 588;
const TAU = Math.PI * 2;
const mtof = (m) => 440 * 2 ** ((m - 69) / 12);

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

/** A stereo song buffer; notes wrap round the loop. */
class Song {
  constructor() {
    this.l = new Float32Array(N);
    this.r = new Float32Array(N);
  }
  /** Add `fn(t)` for `dur` s at `t0` (in beats), panned -1..1. */
  add(t0, dur, fn, pan = 0) {
    const i0 = Math.round(t0 * BEAT * SR), n = Math.round(dur * SR);
    const gl = Math.cos(((pan + 1) * Math.PI) / 4), gr = Math.sin(((pan + 1) * Math.PI) / 4);
    for (let k = 0; k < n; k++) {
      const v = fn(k / SR), i = (i0 + k) % N;
      this.l[i] += v * gl;
      this.r[i] += v * gr;
    }
  }
}

function lowpass(buf, hz) {
  const a = 1 - Math.exp((-TAU * hz) / SR);
  let y = 0;
  for (let pass = 0; pass < 2; pass++) {
    for (let i = 0; i < N; i++) {
      y += a * (buf[i] - y);
      if (pass) buf[i] = y;
    }
  }
}

/** A small stereo room: feedback delays at different lengths per side,
 *  wrapping round the loop so the seam stays clean. */
function room(song, mix, fb = 0.6) {
  const taps = [[1123, 1601, 2203], [1277, 1789, 2411]];
  for (const [ch, ts] of [[song.l, taps[0]], [song.r, taps[1]]]) {
    const dry = Float32Array.from(ch);
    for (const d of ts) {
      const w = new Float32Array(N);
      for (let pass = 0; pass < 3; pass++) for (let i = 0; i < N; i++) w[i] = dry[i] + fb * w[(i - d + N) % N];
      for (let i = 0; i < N; i++) ch[i] += (mix / ts.length) * w[(i - d + N) % N];
    }
  }
}

function master16(song, gain = 0.9) {
  let peak = 1e-9;
  for (let i = 0; i < N; i++) peak = Math.max(peak, Math.abs(song.l[i]), Math.abs(song.r[i]));
  const out = new Int16Array(N * 2);
  for (let i = 0; i < N; i++) {
    out[2 * i] = Math.round(32767 * Math.tanh((gain * song.l[i]) / peak));
    out[2 * i + 1] = Math.round(32767 * Math.tanh((gain * song.r[i]) / peak));
  }
  return out;
}

// instruments: fn(t)
const env = (t, a, d) => (t < a ? t / a : Math.exp(-(t - a) * d));
const gate = (t, dur, r) => (t > dur - r ? Math.max(0, (dur - t) / r) : 1);
const saw = (f, t) => 2 * ((f * t) % 1) - 1;
const sq = (f, t, duty = 0.5) => ((f * t) % 1 < duty ? 1 : -1);
const tri = (f, t) => 1 - 4 * Math.abs(((f * t) % 1) - 0.5);
const kick = (v) => (t) => v * Math.exp(-t * 8) * Math.sin(TAU * (46 * t + 100 * (1 - Math.exp(-t * 28)) / 28));
const snare = (v, r) => (t) => v * Math.exp(-t * 15) * ((r() * 2 - 1) * 0.8 + 0.35 * Math.sin(TAU * 185 * t));
const hat = (v, r) => (t) => v * Math.exp(-t * 55) * (r() * 2 - 1);
const ep = (f, dur, v) => (t) => v * env(t, 0.003, 1.8) * gate(t, dur, 0.1) * Math.sin(TAU * f * t + 1.5 * Math.exp(-t * 4) * Math.sin(TAU * f * t));
const pad = (f, dur, v) => (t) => v * Math.min(1, t / 0.5) * gate(t, dur, 0.4) * (saw(f, t) + saw(f * 1.006, t) + 0.6 * saw(f * 0.5, t));
const pluck = (f, dur, v) => (t) => v * env(t, 0.004, 3.5) * gate(t, dur, 0.03) * (Math.sin(TAU * f * t) + 0.35 * saw(f, t));
const bell = (f, v) => (t) => v * Math.min(1, t / 0.002) * (Math.exp(-t * 1.8) * Math.sin(TAU * f * t) + 0.3 * Math.exp(-t * 6) * Math.sin(TAU * 2.76 * f * t));
const piano = (f, v) => (t) => v * Math.min(1, t / 0.003) * Math.exp(-t * 1.6) * (Math.sin(TAU * f * t) + 0.4 * Math.exp(-t * 3) * Math.sin(TAU * 2 * f * t) + 0.1 * Math.sin(TAU * 3 * f * t));
const chord = (root, minor, seventh = false) => [root, root + (minor ? 3 : 4), root + 7, ...(seventh ? [root + (minor ? 10 : 11)] : [])];

/** 1. Coastline Drive: synthwave, the city at night. */
function coastline() {
  const s = new Song(), r = rng(1);
  const prog = [[45, true], [41, false], [48, false], [43, false], [45, true], [41, false], [48, false], [43, false], [41, false], [40, false]];
  const padBus = new Song();
  prog.forEach(([root, minor], bar) => {
    const b = bar * 4;
    for (const m of chord(root + 12, minor)) padBus.add(b, 4 * BEAT, pad(mtof(m), 4 * BEAT, 0.05), (m % 3) - 1);
    for (let k = 0; k < 8; k++) s.add(b + k / 2, BEAT / 2, pluck(mtof(root - 12 + (k % 2) * 12), BEAT * 0.45, 0.3));
    const tones = chord(root + 24, minor);
    for (let k = 0; k < 16; k++) s.add(b + k / 4, 0.12, (t) => 0.05 * env(t, 0.002, 16) * sq(mtof(tones[k % 3] + 12 * ((k >> 2) % 2)), t), Math.sin(k) * 0.6);
    for (let k = 0; k < 4; k++) {
      s.add(b + k, 0.5, k % 2 ? snare(0.4, r) : kick(0.85));
      s.add(b + k + 0.5, 0.1, hat(0.07, r), 0.3);
    }
  });
  lowpass(padBus.l, 2000);
  lowpass(padBus.r, 2000);
  for (let i = 0; i < N; i++) {
    s.l[i] += padBus.l[i];
    s.r[i] += padBus.r[i];
  }
  const lead = [[0, 3, 76], [3, 1, 74], [4, 2, 72], [6, 2, 69], [8, 3, 67], [11, 1, 69], [12, 4, 71], [16, 3, 76], [19, 1, 79], [20, 2, 81], [22, 2, 79],
    [24, 3, 76], [27, 1, 74], [28, 4, 72], [32, 2, 72], [34, 2, 74], [36, 4, 71]];
  for (const [at, len, m] of lead) s.add(at, len * BEAT, (t) => 0.09 * Math.min(1, t / 0.02) * gate(t, len * BEAT, 0.1) * saw(mtof(m) * (1 + 0.004 * Math.sin(TAU * 5.5 * t)), t), 0.15);
  room(s, 0.35);
  return master16(s);
}

/** 2. Kettle Rain: lo-fi beats in the harbour café. */
function kettle() {
  const s = new Song(), r = rng(2);
  const prog = [[50, true, true], [55, false, true], [48, false, true], [57, true, true], [50, true, true], [55, false, true], [52, true, true], [57, false, true], [50, true, true], [57, false, true]];
  prog.forEach(([root, minor, sev], bar) => {
    const b = bar * 4;
    for (const [at, len] of [[0, 1.4], [1.5, 0.4], [2.5, 1.4]]) for (const m of chord(root, minor, sev)) s.add(b + at + 0.04, len * BEAT, ep(mtof(m), len * BEAT, 0.07), 0.2);
    s.add(b, 1.6, pluck(mtof(root - 24), 1.6, 0.4));
    s.add(b + 2.5, 1, pluck(mtof(root - 17), 1, 0.3));
    // lazy boom-bap
    s.add(b, 0.5, kick(0.8));
    s.add(b + 1.75, 0.5, kick(0.5));
    s.add(b + 1.02, 0.4, snare(0.35, r));
    s.add(b + 3.02, 0.4, snare(0.35, r));
    for (let k = 0; k < 8; k++) s.add(b + k / 2 + (k % 2) * 0.06, 0.1, hat(k % 2 ? 0.04 : 0.06, r), -0.3);
  });
  // rain and vinyl crackle
  for (let i = 0; i < N; i++) {
    const n = r() * 2 - 1;
    s.l[i] += 0.012 * n;
    s.r[i] += 0.012 * (r() * 2 - 1);
    if (r() < 0.0004) {
      s.l[i] += 0.15 * (r() - 0.5);
      s.r[i] += 0.15 * (r() - 0.5);
    }
  }
  lowpass(s.l, 6500);
  lowpass(s.r, 6500);
  room(s, 0.25);
  return master16(s);
}

/** 3. Gull Rock: piano and strings, a calm sea. */
function gullRock() {
  const s = new Song();
  const prog = [[48, false], [43, false], [45, true], [41, false], [48, false], [43, false], [41, false], [43, false], [45, true], [43, false]];
  prog.forEach(([root, minor], bar) => {
    const b = bar * 4;
    const c = chord(root, minor);
    for (const m of c) s.add(b, 4 * BEAT, pad(mtof(m + 12), 4 * BEAT, 0.035), (m % 2) * 0.8 - 0.4);
    const arp = [c[0], c[1], c[2], c[0] + 12, c[2], c[1], c[0] + 12, c[2]];
    arp.forEach((m, k) => s.add(b + k / 2, 2.5, piano(mtof(m + 12), 0.16), k % 2 ? 0.4 : -0.4));
  });
  const tune = [[0, 76], [2, 79], [3, 77], [4, 76], [6, 74], [8, 72], [10, 74], [11, 76], [12, 77], [14, 76], [16, 72], [18, 79], [20, 77], [22, 76], [24, 74], [26, 72], [28, 74], [32, 76], [34, 74], [36, 72]];
  for (const [at, m] of tune) s.add(at, 3, bell(mtof(m + 12), 0.1), 0.1);
  room(s, 0.55, 0.7);
  return master16(s);
}

/** 4. Night Signal: a jazz trio on the radio, brushed and swinging. */
function nightSignal() {
  const s = new Song(), r = rng(4);
  const sw = (x) => Math.floor(x) + (x % 1 ? 2 / 3 : 0);
  const prog = [[43, true], [36, false], [41, false], [38, false], [43, true], [36, false], [45, true], [38, false], [43, true], [36, false]];
  const walk = [[43, 46, 50, 49], [48, 52, 55, 54], [53, 52, 50, 48], [50, 54, 57, 44], [43, 46, 50, 49], [48, 46, 45, 44], [45, 48, 50, 51], [50, 47, 45, 42], [43, 46, 50, 49], [48, 46, 45, 42]];
  prog.forEach(([root, minor], bar) => {
    const b = bar * 4;
    for (const [at, len] of [[1.5, 0.4], [3, 0.8]]) for (const m of chord(root + 12, minor, true)) s.add(b + sw(at), len * BEAT + 0.2, ep(mtof(m), len * BEAT + 0.2, 0.05), 0.3);
    walk[bar].forEach((m, k) => s.add(b + k, BEAT * 0.95, pluck(mtof(m - 12), BEAT * 0.95, 0.38), -0.2));
    for (let k = 0; k < 4; k++) {
      s.add(b + k, 0.6, (t) => 0.05 * Math.exp(-t * 6) * ((r() * 2 - 1) * 0.5 + 0.3 * Math.sin(TAU * 3100 * t)), 0.5);
      if (k % 2) s.add(b + k + 2 / 3, 0.3, (t) => 0.03 * Math.exp(-t * 9) * (r() * 2 - 1), 0.5);
      s.add(b + k, 0.25, (t) => (k % 2 ? 0.07 : 0.04) * Math.sin(Math.PI * Math.min(1, t / 0.25)) * (r() * 2 - 1), -0.4);
    }
  });
  const mel = [[0, 1.5, 74], [1.5, 0.5, 77], [2, 2, 76], [4, 1, 74], [5, 1, 72], [6, 2, 70], [8, 3, 69], [11, 1, 72], [12, 1.5, 78], [13.5, 0.5, 76], [14, 2, 74],
    [16, 1.5, 70], [17.5, 0.5, 74], [18, 2, 77], [20, 1, 76], [21, 1, 74], [22, 1, 72], [23, 1, 70], [24, 2, 72], [26, 2, 78], [28, 2, 77], [30, 2, 76], [32, 1.5, 74], [33.5, 0.5, 72], [34, 2, 70], [36, 4, 67]];
  for (const [at, len, m] of mel) s.add(sw(at), len * BEAT + 0.3, (t) => 0.13 * env(t, 0.003, 1.2) * gate(t, len * BEAT + 0.3, 0.1) * (1 + 0.25 * Math.sin(TAU * 5.5 * t)) * Math.sin(TAU * mtof(m) * t), 0);
  room(s, 0.3);
  return master16(s);
}

export const SONGS = [
  ['COASTLINE DRIVE', 'NEON COAST FM', coastline],
  ['KETTLE RAIN', 'THE HARBOUR CAFE', kettle],
  ['GULL ROCK', 'ADA AND THE SEA', gullRock],
  ['NIGHT SIGNAL', 'THE MIDNIGHT TRIO', nightSignal],
];

/** TRACKS.TXT: one "TITLE|ARTIST" line per audio track. */
function trackList() {
  return new Uint8Array([...SONGS.map(([t, a]) => `${t}|${a}\n`).join('')].map((c) => c.charCodeAt(0)));
}

export function master(exe) {
  console.log('spindle: rendering the songs...');
  const audio = SONGS.map(([, , f]) => f());
  const { bin, cue, sectors } = buildDisc({ volume: 'SPINDLE', exe, files: [['TRACKS.TXT', trackList()]], audio, binName: 'spindle.bin' });
  console.log(`spindle: ${sectors} sectors (${(bin.length / 1048576).toFixed(1)} MB), ${SONGS.length} audio tracks of ${(N / SR).toFixed(1)} s`);
  return { bin, cue };
}

if (import.meta.url === `file://${process.argv[1]}` && process.argv[2] === '--wav') {
  const dir = process.argv[3] || '/tmp';
  for (const [title, , f] of SONGS) {
    const pcm = f(), out = Buffer.alloc(44 + pcm.length * 2);
    out.write('RIFF', 0);
    out.writeUInt32LE(36 + pcm.length * 2, 4);
    out.write('WAVEfmt ', 8);
    out.writeUInt32LE(16, 16);
    out.writeUInt16LE(1, 20);
    out.writeUInt16LE(2, 22);
    out.writeUInt32LE(SR, 24);
    out.writeUInt32LE(SR * 4, 28);
    out.writeUInt16LE(4, 32);
    out.writeUInt16LE(16, 34);
    out.write('data', 36);
    out.writeUInt32LE(pcm.length * 2, 40);
    Buffer.from(pcm.buffer).copy(out, 44);
    const file = `${dir}/${title.toLowerCase().replace(/[^a-z]+/g, '-')}.wav`;
    fs.writeFileSync(file, out);
    console.log(file);
  }
}
