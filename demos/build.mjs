// Builds every demo (Rust nightly, mipsel-sony-psx) and packs each ELF into
// a PS-X EXE in the demo's folder: demos/<name>/<name>.exe. Disc demos'
// programs go on their CD images, made from these by discs.mjs.
//   node demos/build.mjs                (needs: rustup toolchain nightly + rust-src)
//   FEATURES=neon-coast/perf node demos/build.mjs
import { execSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { DISCS } from './discs.mjs';

const DEMOS = ['neon-coast'];
process.chdir(path.dirname(fileURLToPath(import.meta.url)));
const features = process.env.FEATURES ? ` --features ${process.env.FEATURES}` : '';
execSync(`cargo build --release --workspace${features}`, { stdio: 'inherit' });
for (const name of DEMOS) {
  const exe = elfToExe(fs.readFileSync(`target/mipsel-sony-psx/release/${name}.exe`));
  fs.writeFileSync(`${name}/${name}.exe`, exe);
  console.log(`demos/${name}/${name}.exe: ${exe.length} bytes`);
}
// Gull Rock's chapter and extra data goes on its disc as files: copy the
// build's output (the newest) next to its master
{
  const root = 'target/mipsel-sony-psx/release/build/gull-rock';
  const outs = fs.readdirSync(root).map((d) => path.join(root, d, 'out')).filter((d) => fs.existsSync(path.join(d, 'show_data.bin')));
  const out = outs.sort((a, b) => fs.statSync(path.join(b, 'show_data.bin')).mtimeMs - fs.statSync(path.join(a, 'show_data.bin')).mtimeMs)[0];
  fs.mkdirSync('gull-rock/disc', { recursive: true });
  for (const [from, to] of [['sea_sounds.bin', 'sea.spu'], ['dive_sounds.bin', 'dive.spu'], ['post_sounds.bin', 'post.spu'], ['dream_data.bin', 'dream.dat'], ['show_data.bin', 'show.dat']]) {
    fs.copyFileSync(path.join(out, from), `gull-rock/disc/${to}`);
  }
}
for (const name of Object.keys(DISCS)) {
  const exe = elfToExe(fs.readFileSync(`target/mipsel-sony-psx/release/${name}.exe`));
  fs.writeFileSync(`${name}/${name}.exe`, exe);
  console.log(`demos/${name}/${name}.exe: ${exe.length} bytes (on its disc: node demos/discs.mjs OUT_DIR)`);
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
