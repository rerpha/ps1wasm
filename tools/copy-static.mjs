// Copies the static page (and its assets, e.g. openbios/) into dist/ after
// wasm-pack has built dist/pkg.
import fs from 'node:fs';
fs.mkdirSync('dist', { recursive: true });
fs.cpSync('web/static', 'dist', { recursive: true });
// standalone demo programs (prebuilt; see demos/)
fs.mkdirSync('dist/demos', { recursive: true });
for (const name of ['neon-coast', 'sound-lab', 'picture-show', 'albatross', 'descent', 'last-post', 'keepers-dream']) {
  fs.copyFileSync(`demos/${name}/${name}.exe`, `dist/demos/${name}.exe`);
}
for (const name of ['night-signal']) {
  for (const ext of ['cue', 'bin']) fs.copyFileSync(`demos/${name}/${name}.${ext}`, `dist/demos/${name}.${ext}`);
}
// wasm-pack drops its own .gitignore into the output; Pages doesn't need it
fs.rmSync('dist/pkg/.gitignore', { force: true });
const wasm = fs.statSync('dist/pkg/ps1wasm_web_bg.wasm').size;
console.log(`dist/ ready (${(wasm / 1024).toFixed(0)} KB wasm). Run: npm run serve`);
