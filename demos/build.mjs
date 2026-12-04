// Builds every demo (Rust nightly, mipsel-sony-psx) and packs each ELF into
// a PS-X EXE in the demo's folder: demos/<name>/<name>.exe. Disc demos get
// a CD image instead (demos/<name>/<name>.bin + .cue, made by its master.mjs).
//   node demos/build.mjs                (needs: rustup toolchain nightly + rust-src)
//   FEATURES=neon-coast/perf node demos/build.mjs
import { execSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { master } from './night-signal/master.mjs';

const DEMOS = ['neon-coast', 'sound-lab', 'picture-show', 'albatross', 'descent', 'last-post', 'keepers-dream'];
const DISCS = { 'night-signal': master };
process.chdir(path.dirname(fileURLToPath(import.meta.url)));
const features = process.env.FEATURES ? ` --features ${process.env.FEATURES}` : '';
execSync(`cargo build --release --workspace${features}`, { stdio: 'inherit' });
for (const name of DEMOS) {
  const exe = elfToExe(fs.readFileSync(`target/mipsel-sony-psx/release/${name}.exe`));
  fs.writeFileSync(`${name}/${name}.exe`, exe);
  console.log(`demos/${name}/${name}.exe: ${exe.length} bytes`);
}
for (const [name, make] of Object.entries(DISCS)) {
  const { bin, cue } = make(elfToExe(fs.readFileSync(`target/mipsel-sony-psx/release/${name}.exe`)));
  fs.writeFileSync(`${name}/${name}.bin`, bin);
  fs.writeFileSync(`${name}/${name}.cue`, cue);
  console.log(`demos/${name}/${name}.bin: ${bin.length} bytes`);
}

function elfToExe(elf) {
  const u32 = (o) => elf.readUInt32LE(o);
  const u16 = (o) => elf.readUInt16LE(o);
  if (u32(0) !== 0x464c457f) throw new Error('not an ELF file');
  const entry = u32(0x18), phoff = u32(0x1c), phentsize = u16(0x2a), phnum = u16(0x2c);
  const segs = [];
  for (let i = 0; i < phnum; i++) {
    const p = phoff + i * phentsize;
    const [type, off, vaddr, , filesz] = [u32(p), u32(p + 4), u32(p + 8), u32(p + 12), u32(p + 16)];
    if (type === 1 && filesz > 0) segs.push({ off, vaddr, filesz });
  }
  const base = Math.min(...segs.map((s) => s.vaddr));
  const end = Math.max(...segs.map((s) => s.vaddr + s.filesz));
  const size = Math.ceil((end - base) / 2048) * 2048;
  const out = Buffer.alloc(0x800 + size);
  out.write('PS-X EXE', 0, 'ascii');
  out.writeUInt32LE(entry, 0x10);
  out.writeUInt32LE(base, 0x18);
  out.writeUInt32LE(size, 0x1c);
  out.writeUInt32LE(0x801fff00, 0x30);
  for (const s of segs) elf.copy(out, 0x800 + s.vaddr - base, s.off, s.off + s.filesz);
  return out;
}
