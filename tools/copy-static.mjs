// Copies the static page (and its assets, e.g. openbios/) into dist/ after
// wasm-pack has built dist/pkg.
import fs from 'node:fs';
fs.mkdirSync('dist', { recursive: true });
fs.cpSync('web/static', 'dist', { recursive: true });
// standalone demo programs (prebuilt; see demos/)
fs.mkdirSync('dist/demos', { recursive: true });
for (const name of ['neon-coast', 'sound-lab', 'picture-show']) {
  fs.copyFileSync(`demos/${name}/${name}.exe`, `dist/demos/${name}.exe`);
}
// disc demos: their CD images are mastered from the committed programs
const { masterAll } = await import('../demos/discs.mjs');
masterAll('dist/demos');
// wasm-pack drops its own .gitignore into the output; Pages doesn't need it
fs.rmSync('dist/pkg/.gitignore', { force: true });
// cache-busting: the wasm and its loader get content-hashed names, so a
// browser never pairs a cached old program with a new page (or the reverse)
const { createHash } = await import('node:crypto');
const wasmBytes = fs.readFileSync('dist/pkg/ps1wasm_web_bg.wasm');
const js = fs.readFileSync('dist/pkg/ps1wasm_web.js', 'utf8');
const hash = createHash('sha256').update(wasmBytes).update(js).digest('hex').slice(0, 10);
const wasmName = `ps1wasm_web_bg-${hash}.wasm`, jsName = `ps1wasm_web-${hash}.js`;
if (!js.includes("'ps1wasm_web_bg.wasm'")) throw new Error('copy-static: the wasm loader changed; update the renaming');
fs.writeFileSync(`dist/pkg/${jsName}`, js.replace("'ps1wasm_web_bg.wasm'", `'${wasmName}'`));
fs.renameSync('dist/pkg/ps1wasm_web_bg.wasm', `dist/pkg/${wasmName}`);
fs.rmSync('dist/pkg/ps1wasm_web.js');
const page = fs.readFileSync('dist/index.html', 'utf8');
if (!page.includes("'./pkg/ps1wasm_web.js'")) throw new Error('copy-static: index.html no longer imports ./pkg/ps1wasm_web.js');
fs.writeFileSync('dist/index.html', page.replace("'./pkg/ps1wasm_web.js'", `'./pkg/${jsName}'`));
const wasm = wasmBytes.length;
console.log(`dist/ ready (${(wasm / 1024).toFixed(0)} KB wasm). Run: npm run serve`);
