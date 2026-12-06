// Masters the disc demos from their committed programs (demos/<name>/<name>.exe):
//   node demos/discs.mjs OUT_DIR      -> OUT_DIR/<name>.bin + .cue
// The site build runs this (tools/copy-static.mjs), so the images aren't kept
// in git; the emulator's tests make them the same way.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { master as nightSignal } from './night-signal/master.mjs';
import { master as spindle } from './spindle/master.mjs';

export const DISCS = { 'night-signal': nightSignal, spindle };
const here = path.dirname(fileURLToPath(import.meta.url));

export function masterAll(outDir) {
  fs.mkdirSync(outDir, { recursive: true });
  for (const [name, make] of Object.entries(DISCS)) {
    const { bin, cue } = make(fs.readFileSync(path.join(here, name, `${name}.exe`)));
    fs.writeFileSync(path.join(outDir, `${name}.bin`), bin);
    fs.writeFileSync(path.join(outDir, `${name}.cue`), cue);
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  masterAll(process.argv[2] || '.');
}
