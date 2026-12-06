// Disc mastering for the demos (build-time, Node): raw 2352-byte sectors
// with real EDC/ECC, an ISO 9660 file system with SYSTEM.CNF, optional
// interleaved XA streams, and CD-DA audio tracks after the data track.
//   import { buildDisc } from '../shared/disc.mjs';
//   buildDisc({ volume, exe, files, streams, audio, binName }) -> { bin, cue, lba }

const EDC = new Uint32Array(256).map((_, i) => {
  let e = i;
  for (let j = 0; j < 8; j++) e = (e >>> 1) ^ (e & 1 ? 0xd8018001 : 0);
  return e >>> 0;
});
export const edc = (buf, from, to) => {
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
export const msf = (frames) => `${String(Math.floor(frames / 4500)).padStart(2, '0')}:${String(Math.floor(frames / 75) % 60).padStart(2, '0')}:${String(frames % 75).padStart(2, '0')}`;

/** A raw Mode 2 sector: Form 1 (2048 data bytes, EDC + ECC) or Form 2
 *  (2324, EDC) depending on the submode byte. */
export function sector(lba, sub, data) {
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
    s.fill(0, 12, 16); // Mode 2 ECC takes the header as zero
    eccBlock(s, 86, 24, 2, 86, 0x81c);
    eccBlock(s, 52, 43, 86, 88, 0x8c8);
    s.set(hdr, 12);
  }
  return s;
}

const both16 = (v) => [v & 255, v >> 8, v >> 8, v & 255];
const both32 = (v) => [v & 255, (v >> 8) & 255, (v >> 16) & 255, v >>> 24, v >>> 24, (v >> 16) & 255, (v >> 8) & 255, v & 255];
const ascii = (s) => [...s].map((c) => c.charCodeAt(0));
function dirRecord(name, lba, size, dir) {
  const r = [0, 0, ...both32(lba), ...both32(size), 126, 1, 1, 0, 0, 0, 0, dir ? 2 : 0, 0, 0, ...both16(1), name.length, ...name];
  if (r.length % 2) r.push(0);
  r[0] = r.length;
  return r;
}

/**
 * Master a disc. `files`: [[NAME, bytes]] (Form 1, PSX.EXE and SYSTEM.CNF
 * are added from `exe`); `streams`: [{ name, sectors }] where `sectors` is
 * an array of { sub, data } (Form 1 or 2 by the submode: XA audio, markers),
 * placed after the files; `audio`: CD-DA tracks as interleaved stereo Int16Arrays
 * (whole sectors), after the data track with the standard 2 s pregap.
 * Returns the bin, its cue sheet and each file's LBA.
 */
export function buildDisc({ volume, exe, files = [], streams = [], audio = [], binName }) {
  const cnf = new Uint8Array(ascii('BOOT = cdrom:\\PSX.EXE;1\r\nTCB = 4\r\nEVENT = 10\r\nSTACK = 801FFF00\r\n'));
  const all = [['SYSTEM.CNF', cnf], ...files, ['PSX.EXE', exe]];
  let lba = 21;
  const placed = all.map(([name, data]) => {
    const f = { name, data, lba, size: data.length };
    lba += Math.max(1, Math.ceil(data.length / 2048));
    return f;
  });
  const formOneEnd = lba;
  for (const s of streams) {
    placed.push({ name: s.name, lba, size: s.sectors.length * 2048, stream: s });
    lba += s.sectors.length;
  }
  const dataSectors = lba;

  const user = new Uint8Array(formOneEnd * 2048);
  const root = [...dirRecord([0], 20, 2048, true), ...dirRecord([1], 20, 2048, true)];
  for (const f of [...placed].sort((a, b) => (a.name < b.name ? -1 : 1))) root.push(...dirRecord(ascii(f.name + ';1'), f.lba, f.size, false));
  if (root.length > 2048) throw new Error('root directory needs more than one sector');
  user.set(root, 20 * 2048);
  for (const f of placed) if (f.data) user.set(f.data, f.lba * 2048);
  user.set([1, 0, 20, 0, 0, 0, 1, 0, 0, 0], 18 * 2048);
  user.set([1, 0, 0, 0, 0, 20, 0, 1, 0, 0], 19 * 2048);
  const pvd = user.subarray(16 * 2048, 17 * 2048);
  pvd.set([1, ...ascii('CD001'), 1]);
  pvd.fill(32, 8, 72);
  pvd.set(ascii('PLAYSTATION'), 8);
  pvd.set(ascii(volume), 40);
  pvd.set(both32(dataSectors), 80);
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

  const pregap = audio.length ? 150 : 0;
  const audioSectors = audio.map((a) => a.length / (2352 / 2));
  const total = dataSectors + pregap + audioSectors.reduce((s, n) => s + n, 0);
  const bin = new Uint8Array(total * 2352);
  for (let i = 0; i < formOneEnd; i++) {
    const last = i === 20 || placed.some((f) => f.data && i === f.lba + Math.max(1, Math.ceil(f.size / 2048)) - 1);
    const sub = [0, 0, (i === 16 ? 0x01 : 0) | (i === 17 ? 0x81 : 0) | 0x08 | (last ? 0x81 : 0), 0];
    bin.set(sector(i, sub, user.subarray(i * 2048, i * 2048 + 2048)), i * 2352);
  }
  for (const f of placed) {
    if (f.stream) f.stream.sectors.forEach(({ sub, data }, k) => bin.set(sector(f.lba + k, sub, data), (f.lba + k) * 2352));
  }
  // audio: little-endian 16-bit stereo, straight after the pregap
  let at = dataSectors + pregap;
  const starts = [];
  for (const a of audio) {
    starts.push(at);
    const bytes = new Uint8Array(a.buffer, a.byteOffset, a.length * 2);
    bin.set(bytes, at * 2352);
    at += a.length / (2352 / 2);
  }
  let cue = `FILE "${binName}" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n`;
  starts.forEach((s, k) => {
    cue += `  TRACK ${String(k + 2).padStart(2, '0')} AUDIO\n`;
    if (k === 0) cue += `    INDEX 00 ${msf(dataSectors)}\n`;
    cue += `    INDEX 01 ${msf(s)}\n`;
  });
  const lbaOf = Object.fromEntries(placed.map((f) => [f.name, f.lba]));
  return { bin, cue, lba: lbaOf, sectors: total };
}
