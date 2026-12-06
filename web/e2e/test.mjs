// End-to-end tests of the browser UI, driven like a user would.
// Usage: npm run test:e2e   (builds the demo files first; DIST=dir to test another build)
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { start, testFile, openbios } from './harness.mjs';

const { url, browser, close } = await start(['--autoplay-policy=no-user-gesture-required']);
const context = await browser.newContext({ acceptDownloads: true });
const page = await context.newPage();
const errors = [];
page.on('console', m => { if (m.type() === 'error') errors.push(m.text()); });
page.on('pageerror', e => errors.push(String(e)));
page.on('dialog', d => d.accept());

let failed = 0;
const check = (cond, msg) => { console.log((cond ? 'PASS ' : 'FAIL ') + msg); if (!cond) failed++; };
const visible = (sel) => page.evaluate(s => !document.querySelector(s).classList.contains('hidden'), sel);
const text = (sel) => page.textContent(sel);
async function waitFor(fn, ms) {
  const end = Date.now() + ms;
  while (Date.now() < end) { if (await fn()) return true; await page.waitForTimeout(200); }
  return false;
}
const toastSeen = (re) => waitFor(async () => (await page.$$eval('.toast', ts => ts.map(t => t.textContent))).some(t => re.test(t)), 5000);

// Same expectations as ps1wasm_cli::testkit::DEMO_PIXELS
const EXPECT = [[300, 10, 0x000084], [160, 30, 0xF70000], [50, 214, 0x08F700], [270, 214, 0x0800F7], [12, 12, 0xFFFF00]];
const demoOnScreen = () => page.evaluate((expect) => {
  const c = document.querySelector('#screen');
  if (c.width !== 320 || c.height !== 240) return false;
  const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
  return expect.every(([x, y, rgb]) => {
    const i = (y * c.width + x) * 4;
    return ((d[i] << 16) | (d[i + 1] << 8) | d[i + 2]) === rgb;
  });
}, EXPECT);

// Simulate dropping files onto the page (real DragEvent + DataTransfer).
async function dropFiles(paths) {
  const files = paths.map(p => ({ name: path.basename(p), b64: fs.readFileSync(p).toString('base64') }));
  await page.evaluate((files) => {
    const dt = new DataTransfer();
    for (const f of files) {
      const bin = Uint8Array.from(atob(f.b64), c => c.charCodeAt(0));
      dt.items.add(new File([bin], f.name));
    }
    window.dispatchEvent(new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true }));
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }));
  }, files);
}

// ---------------------------------------------------------------- 1. first visit
await page.goto(url);
await page.waitForSelector('#start');
check(await visible('#start'), 'start card shown on first visit');
check(!(await visible('#toolbar')), 'toolbar hidden until a game runs');
check(await page.$eval('#start-btn', b => b.disabled), 'Start disabled without files');
check(/BIOS dump/.test(await text('#bios-status')), 'BIOS step explains what to provide');

// ---------------------------------------------------------------- 1b. built-in controller demo + keyboard
// 0xBBGGRR -> canvas RGB as the emulator renders it (5-bit expand)
const rgb15 = (c) => { const e = (v) => { v >>= 3; return (v << 3) | (v >> 2); }; return [e(c & 0xFF), e((c >> 8) & 0xFF), e((c >> 16) & 0xFF)]; };
const canvasPx = (x, y) => page.evaluate(([x, y]) => { const c = document.querySelector('#screen'); return Array.from(c.getContext('2d').getImageData(x, y, 1, 1).data.slice(0, 3)); }, [x, y]);
const CROSS = { x: 246, y: 117, on: 0xF09040, off: 0x482818 };
const START = { x: 171, y: 99, on: 0xE0E0E0, off: 0x404040 };
const isColor = async (b, which) => JSON.stringify(await canvasPx(b.x, b.y)) === JSON.stringify(rgb15(b[which]));
await page.click('#demo-btn');
check(await waitFor(() => isColor(CROSS, 'off'), 8000), '"Controller demo" runs the controller demo');
await page.keyboard.down('KeyX');
check(await waitFor(() => isColor(CROSS, 'on'), 2000), 'keyboard X lights ✕ in the controller demo');
await page.keyboard.up('KeyX');
check(await waitFor(() => isColor(CROSS, 'off'), 2000), 'releasing X turns ✕ off');
await page.keyboard.down('Enter');
check(await waitFor(() => isColor(START, 'on'), 2000), 'Enter lights Start');
await page.keyboard.up('Enter');
await page.click('#btn-eject');

// ---------------------------------------------------------------- 1c. Neon Coast 3D demo
// a textured 3D city has hundreds of distinct colours; a stuck/blank screen few
const colours = () => page.evaluate(() => {
  const c = document.querySelector('#screen');
  const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
  const s = new Set();
  for (let i = 0; i < d.length; i += 4 * 7) s.add((d[i] << 16) | (d[i + 1] << 8) | d[i + 2]);
  return s.size;
});
await page.click('#dream-btn');
check(await waitFor(async () => (await colours()) > 100, 20000), '"Keeper\'s Dream" draws its first scene');
await page.click('#btn-eject');
await page.click('#sea-btn');
check(await waitFor(async () => (await colours()) > 15, 15000), '"Albatross (2D)" draws its title');
await page.click('#btn-eject');
await page.click('#dive-btn');
check(await waitFor(async () => (await colours()) > 30, 20000), '"The Descent (3D)" draws its porthole');
await page.click('#btn-eject');
await page.click('#post-btn');
check(await waitFor(async () => (await colours()) > 100, 20000), '"Last Post (3D)" draws the dawn');
await page.click('#btn-eject');
await page.click('#city-btn');
check(await waitFor(async () => (await colours()) > 200, 15000), '"Neon Coast (3D)" renders the 3D city');
await page.click('#btn-eject');
await page.click('#synth-btn');
check(await waitFor(async () => (await colours()) > 150, 15000), '"Sound Lab (SPU)" draws its UI');
await page.click('#btn-eject');
await page.click('#mdec-btn');
check(await waitFor(async () => (await colours()) > 200, 15000), '"Picture Show (MDEC)" plays its video');
await page.click('#btn-eject');

// ---------------------------------------------------------------- 2. EXE without BIOS (file picker)
await page.setInputFiles('#game-input', testFile('demo.exe'));
check(await waitFor(demoOnScreen, 8000), 'EXE auto-starts without BIOS and renders the expected picture');
check(await visible('#toolbar') && !(await visible('#start')), 'toolbar shown, start card hidden while running');
await page.waitForTimeout(1200);
const fps = await text('#fps');
check(/\d+ fps/.test(fps), `fps indicator: ${fps}`);

// pause / resume via Esc
await page.keyboard.press('Escape');
check(await visible('#paused'), 'Esc pauses (overlay shown)');
await page.keyboard.press('Escape');
check(!(await visible('#paused')), 'Esc resumes');

// ---------------------------------------------------------------- 3. close, then BIOS + disc by drag & drop
await page.click('#btn-eject');
check(await visible('#start'), 'Close returns to the start card');
// bundled OpenBIOS button (+ its licence is served alongside)
await page.click('#openbios-btn');
check(await waitFor(async () => /bundled, MIT licence\) — OpenBIOS/.test(await text('#bios-status')), 5000), `"Use OpenBIOS" loads the bundled BIOS: "${await text('#bios-status')}"`);
const lic = await page.evaluate(async () => (await fetch('openbios/LICENSE.txt')).text());
check(/MIT License/.test(lic) && /PCSX-Redux authors/.test(lic), 'OpenBIOS licence text is served with the binary');
check(/OpenBIOS<\/a> © PCSX-Redux authors/.test(await page.$eval('footer', e => e.innerHTML)), 'footer credits OpenBIOS');
await dropFiles([openbios]);
check(await waitFor(async () => /OpenBIOS/.test(await text('#bios-status')), 5000), `dropped BIOS recognised: "${await text('#bios-status')}"`);
check(await page.$eval('#step-bios', e => e.classList.contains('done')), 'BIOS step marked done');
await dropFiles([testFile('demo.cue'), testFile('demo.bin')]);
check(await waitFor(async () => (await visible('#toolbar')), 8000), 'dropping .cue + .bin auto-starts the game');
check(await waitFor(demoOnScreen, 60000), 'disc booted through the BIOS and rendered');
// the same disc as .chd, .pbp and .bin.ecm (picked like any game)
for (const f of ['demo.chd', 'demo.pbp', 'demo.bin.ecm']) {
  await page.click('#btn-eject');
  await page.setInputFiles('#game-input', testFile(f));
  check(await waitFor(demoOnScreen, 60000), `${f} boots through the BIOS`);
}
// another disc while a disc game runs: a disc change, not a reboot
await dropFiles([testFile('demo.cue'), testFile('demo.bin')]);
check(await toastSeen(/Disc changed/), 'dropping a disc while one runs changes discs');
await page.waitForTimeout(2000);
check(await demoOnScreen(), 'the game keeps running through the disc change');

// ---------------------------------------------------------------- 4. save states
await page.click('#btn-save');
check(await toastSeen(/Saved to slot 1/), 'save state to slot 1');
await page.click('#btn-reset');
check(await waitFor(async () => !(await demoOnScreen()), 5000), 'reset clears the screen (BIOS restarting)');
await page.click('#btn-load');
check(await toastSeen(/Loaded slot 1/), 'load state from slot 1');
check(await waitFor(demoOnScreen, 2000), 'loaded state restores the game screen instantly (no reboot)');
await page.selectOption('#slot', '3');
await page.click('#btn-load');
check(await toastSeen(/empty/), 'empty slot reports clearly');
await page.selectOption('#slot', '1');
await page.keyboard.press('F5');
check(await toastSeen(/Saved to slot 1/), 'F5 quick-saves');

// ---------------------------------------------------------------- 5. analog button
const ledBefore = await page.$eval('#led', e => e.classList.contains('on'));
await page.click('#btn-analog');
check(await waitFor(async () => (await page.$eval('#led', e => e.classList.contains('on'))) !== ledBefore, 2000), 'Analog button toggles the LED');

// ---------------------------------------------------------------- 6. settings: key remap, memory cards
await page.click('#btn-settings');
check(await page.$eval('#settings', d => d.open), 'settings dialog opens');
const crossBtn = page.locator('#keymap tr', { hasText: 'Cross' }).locator('button');
await crossBtn.click();
check(/Press a key/.test(await crossBtn.textContent()), 'remap: waiting for a key');
await page.keyboard.press('KeyK');
check((await crossBtn.textContent()).trim() === 'K', `remap: Cross now on K ("${await crossBtn.textContent()}")`);
check(/K<\/kbd> ✕/.test(await page.$eval('#help', e => e.innerHTML)), 'controls help reflects the new binding');

const [dl] = await Promise.all([page.waitForEvent('download'), page.click('#mc1-export')]);
const cardPath = path.join(os.tmpdir(), 'psx-e2e-card.mcr');
await dl.saveAs(cardPath);
const card = fs.readFileSync(cardPath);
check(card.length === 131072 && card.subarray(0, 2).toString() === 'MC', `memory card export: ${card.length} bytes, MC header`);
await page.setInputFiles('#mc2-import', cardPath);
check(await toastSeen(/imported into slot 2/), 'memory card import into slot 2');
await page.click('#settings-close');

// ---------------------------------------------------------------- 7. return visit
await page.reload();
await page.waitForSelector('#start');
check(/remembered/.test(await text('#bios-status')), `BIOS remembered: "${await text('#bios-status')}"`);
check(await waitFor(() => visible('#continue'), 5000), 'Continue offered for the last game');
check(/demo\.cue/.test(await text('#continue-name')), `Continue names the game: ${await text('#continue-name')}`);
await page.click('#btn-settings-top'); // settings reachable before starting a game
const crossPersisted = (await page.locator('#keymap tr', { hasText: 'Cross' }).locator('button').textContent()).trim();
check(crossPersisted === 'K', `key binding persisted across reload ("${crossPersisted}")`);
await page.click('#settings-close');
// forgetting a remembered game must not crash (regression: RefCell borrow
// held across an await collided with the frame loop)
await page.click('#continue-forget');
check(await toastSeen(/Forgot the saved game/), 'forgetting the remembered game works');
await page.waitForTimeout(500);
check(!(await page.$$eval('.toast', ts => ts.some(t => /crashed/.test(t.textContent)))), 'no crash after forgetting');
await page.reload();
await page.waitForSelector('#start');
check(!(await visible('#continue')), 'Continue gone after forgetting');
// put it back for the remaining checks
await dropFiles([testFile('demo.cue'), testFile('demo.bin')]);
check(await waitFor(demoOnScreen, 60000), 'disc boots again after forgetting');
await page.click('#btn-eject');
await page.reload();
await page.waitForSelector('#start');
await waitFor(() => visible('#continue'), 5000);
await page.click('#continue-btn');
check(await waitFor(demoOnScreen, 60000), 'Continue boots the remembered game');
await page.click('#btn-load');
check(await toastSeen(/Loaded slot 1/), 'save state survives a reload (IndexedDB)');

// ---------------------------------------------------------------- 7b. remaining settings + card/BIOS actions
{
  const cls = (sel, c) => page.$eval(sel, (e, c) => e.classList.contains(c), c);
  const stored = () => page.evaluate(() => localStorage.getItem('psx-settings') ?? '');
  await page.click('#btn-settings');
  await page.check('#opt-smooth');
  check(await cls('#screen-wrap', 'smooth') && /smooth=1/.test(await stored()), 'smoothing setting applies and is saved');
  await page.selectOption('#opt-aspect', 'stretch');
  check(await cls('#screen-wrap', 'stretch') && /stretch=1/.test(await stored()), 'stretch setting applies and is saved');
  await page.selectOption('#opt-pad', 'digital');
  check(/dualshock=0/.test(await stored()), 'controller type saved');
  await page.selectOption('#opt-pad', 'guncon');
  check(/device=guncon/.test(await stored()) && await cls('#screen-wrap', 'aim'), 'lightgun selected: crosshair over the screen, saved');
  await page.selectOption('#opt-pad', 'mouse');
  check(/device=mouse/.test(await stored()) && !(await cls('#screen-wrap', 'aim')), 'mouse selected and saved');
  await page.selectOption('#opt-players', '4');
  check(/players=4/.test(await stored()), 'multitap (4 players) saved');
  await page.selectOption('#opt-players', '1');
  await page.selectOption('#opt-pad', 'dualshock');
  check(/device=pad/.test(await stored()), 'back to a pad');
  const crossKey = () => page.locator('#keymap tr', { hasText: 'Cross' }).locator('button').textContent();
  check((await crossKey()).trim() === 'K', 'custom binding before reset');
  await page.click('#keys-reset');
  check((await crossKey()).trim() === 'X' && await page.evaluate(() => localStorage.getItem('psx-keys') === null), 'reset restores default keys');
  await page.click('#mc1-format');   // confirm() is auto-accepted
  check(await toastSeen(/Memory card 1 formatted/), 'memory card format');
  await page.click('#settings-close');
  check(!(await page.$eval('#settings', d => d.open)), 'settings dialog closes');
  await page.$eval('#volume', e => { e.value = '30'; e.dispatchEvent(new Event('input')); });
  check(/volume=30/.test(await stored()), 'volume is saved');
  const touchBefore = await page.evaluate(() => document.body.classList.contains('touch-on'));
  await page.click('#btn-touch');
  check(await page.evaluate(() => document.body.classList.contains('touch-on')) !== touchBefore
    && (await page.evaluate(() => localStorage.getItem('psx-touch'))) === (touchBefore ? '0' : '1'), '🎮 toggles touch controls and remembers');
  await page.click('#btn-touch');
  // persisted across a reload
  await page.click('#btn-eject');
  await page.reload();
  await page.waitForSelector('#start');
  check(await page.isChecked('#opt-smooth') && await page.inputValue('#opt-aspect') === 'stretch' && await page.inputValue('#volume') === '30'
    && await cls('#screen-wrap', 'stretch'), 'settings restored after reload');
  // back to defaults
  await page.click('#btn-settings-top');
  await page.uncheck('#opt-smooth');
  await page.selectOption('#opt-aspect', '4:3');
  check(!(await cls('#screen-wrap', 'smooth')) && !(await cls('#screen-wrap', 'stretch')), 'settings switch back off');
  // forget the BIOS
  await page.click('#forget-bios');
  check(await toastSeen(/BIOS forgotten/) && await page.evaluate(() => localStorage.getItem('psx-bios') === null)
    && !(await cls('#step-bios', 'done')), 'forget BIOS clears it');
  await page.click('#settings-close');
  await page.reload();
  await page.waitForSelector('#start');
  check(!/remembered/.test(await text('#bios-status')), 'BIOS stays forgotten after reload');
}

// ---------------------------------------------------------------- 7c. disc demo (fresh visitor)
{
  const nctx = await browser.newContext();
  const n = await nctx.newPage();
  n.on('pageerror', e => errors.push('night signal: ' + e));
  await n.goto(url);
  await n.waitForSelector('#start');
  await n.click('#ns-btn');
  const room = async () => (await n.evaluate(() => {
    const c = document.querySelector('#screen');
    const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
    const s = new Set();
    for (let i = 0; i < d.length; i += 4 * 7) s.add((d[i] << 16) | (d[i + 1] << 8) | d[i + 2]);
    return s.size;
  })) > 300;
  let ok = false;
  for (let t = 0; t < 150 && !ok; t++) { await n.waitForTimeout(200); ok = await room(); }
  check(ok, '"Night Signal (CD)" boots its disc and draws the room');
  check(/OpenBIOS/.test(await n.textContent('#bios-status')), 'the disc demo boots through the bundled OpenBIOS');
  await n.click('#btn-eject');
  await n.click('#cd-btn');
  ok = false;
  for (let t = 0; t < 150 && !ok; t++) { await n.waitForTimeout(200); ok = await room(); }
  check(ok, '"Spindle (CD player)" boots its audio CD');
  await nctx.close();
}

// ---------------------------------------------------------------- 8. phone: touch controls
{
  const mctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 });
  const m = await mctx.newPage();
  m.on('pageerror', e => errors.push('mobile: ' + e));
  await m.goto(url);
  await m.waitForSelector('#start');
  const mvis = (sel) => m.evaluate(s => getComputedStyle(document.querySelector(s)).display !== 'none', sel);
  check(!(await mvis('#touch')), 'phone: touch controls hidden on the start screen');
  // start card (with a remembered game) fits inside the screen box, unclipped
  const fit = await m.evaluate(() => {
    document.querySelector('#continue').classList.remove('hidden');
    const w = document.querySelector('#screen-wrap').getBoundingClientRect();
    const c = document.querySelector('#start .card').getBoundingClientRect();
    document.querySelector('#continue').classList.add('hidden');
    return c.top >= w.top && c.bottom <= w.bottom;
  });
  check(fit, 'phone: start card fits, not clipped');
  check(await m.evaluate(() => getComputedStyle(document.querySelector('#city-btn')).touchAction) === 'manipulation', 'phone: no double-tap zoom (touch-action)');
  // a quick second tap is swallowed (iOS zooms on it despite touch-action)
  await m.evaluate(() => { window.__taps = []; window.addEventListener('touchend', e => window.__taps.push(e.defaultPrevented)); });
  await m.tap('.card h1');
  await m.tap('.card h1');
  check(JSON.stringify(await m.evaluate(() => window.__taps)) === '[false,true]', 'phone: quick second tap swallowed');
  // focusing a control with text under 16px makes iOS zoom in
  const small = await m.evaluate(() => [...document.querySelectorAll('select, input')].filter(e => parseFloat(getComputedStyle(e).fontSize) < 16).map(e => e.id));
  check(small.length === 0, `phone: form controls use >=16px text (${small.join(', ')})`);
  await m.click('#demo-btn');
  await m.waitForTimeout(1500);
  check(await mvis('#touch'), 'phone: touch controls shown automatically while running');
  const overflow = await m.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  check(overflow <= 0, `phone: no horizontal overflow (${overflow}px)`);
  const mpx = (x, y) => m.evaluate(([x, y]) => { const c = document.querySelector('#screen'); return Array.from(c.getContext('2d').getImageData(x, y, 1, 1).data.slice(0, 3)); }, [x, y]);
  const mIs = async (b, which) => JSON.stringify(await mpx(b.x, b.y)) === JSON.stringify(rgb15(b[which]));
  const crossBtn = m.locator('#touch [data-btn="16384"]');
  await crossBtn.dispatchEvent('pointerdown', { pointerId: 1, pointerType: 'touch', isPrimary: true });
  let ok = false;
  for (let t = 0; t < 20 && !ok; t++) { await m.waitForTimeout(100); ok = await mIs(CROSS, 'on'); }
  check(ok, 'phone: holding on-screen ✕ lights ✕ in the demo');
  await crossBtn.dispatchEvent('pointerup', { pointerId: 1, pointerType: 'touch', isPrimary: true });
  ok = false;
  for (let t = 0; t < 20 && !ok; t++) { await m.waitForTimeout(100); ok = await mIs(CROSS, 'off'); }
  check(ok, 'phone: releasing on-screen ✕ turns it off');
  // two fingers at once: Start + D-pad up
  const startBtn = m.locator('#touch [data-btn="8"]');
  await startBtn.dispatchEvent('pointerdown', { pointerId: 2, pointerType: 'touch' });
  await m.locator('#touch [data-btn="16"]').dispatchEvent('pointerdown', { pointerId: 3, pointerType: 'touch' });
  ok = false;
  for (let t = 0; t < 20 && !ok; t++) { await m.waitForTimeout(100); ok = (await mIs(START, 'on')) && JSON.stringify(await mpx(58, 73)) === JSON.stringify(rgb15(0xE0E0E0)); }
  check(ok, 'phone: multi-touch (Start + Up together)');
  await startBtn.dispatchEvent('pointerup', { pointerId: 2, pointerType: 'touch' });
  await m.locator('#touch [data-btn="16"]').dispatchEvent('pointerup', { pointerId: 3, pointerType: 'touch' });
  // analog mode shows on-screen sticks; dragging the left one moves the
  // controller demo's left-stick dot (box at 60,150; dot at box + value/4)
  check(!(await mvis('.tc-sticks')), 'phone: no sticks in digital mode');
  await m.click('#btn-analog');
  ok = false;
  for (let t = 0; t < 20 && !ok; t++) { await m.waitForTimeout(100); ok = await mvis('.tc-sticks'); }
  check(ok, 'phone: analog mode shows the sticks');
  const ls = m.locator('#touch [data-stick="0"]');
  const box = await ls.boundingBox();
  const ev = (x, y) => ({ pointerId: 4, pointerType: 'touch', clientX: box.x + x, clientY: box.y + y });
  await ls.dispatchEvent('pointerdown', ev(box.width / 2, box.height / 2));
  await ls.dispatchEvent('pointermove', ev(box.width * 2, box.height / 2)); // far right (clamped)
  const white = JSON.stringify(rgb15(0xFFFFFF));
  ok = false;
  for (let t = 0; t < 20 && !ok; t++) { await m.waitForTimeout(100); ok = JSON.stringify(await mpx(60 + 63 + 2, 150 + 32 + 2)) === white; }
  check(ok, 'phone: dragging the left stick moves it right');
  await ls.dispatchEvent('pointerup', ev(0, 0));
  ok = false;
  for (let t = 0; t < 20 && !ok; t++) { await m.waitForTimeout(100); ok = JSON.stringify(await mpx(60 + 32 + 2, 150 + 32 + 2)) === white; }
  check(ok, 'phone: releasing the stick centres it');
  await m.click('#btn-eject');
  const leftover = await m.evaluate(() => [document.body.classList.contains('analog'), document.querySelector('#led').classList.contains('on')]);
  check(JSON.stringify(leftover) === '[false,false]', `phone: closing the game clears analog mode (${leftover})`);
  await m.screenshot({ path: path.join(os.tmpdir(), 'ps1wasm-phone.png') });
  await mctx.close();
}

// ---------------------------------------------------------------- 9. phone landscape: handheld layout
for (const [w, h, expectNoOverlap] of [[844, 390, true], [667, 375, false]]) {
  const lctx = await browser.newContext({ viewport: { width: w, height: h }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 });
  const l = await lctx.newPage();
  l.on('pageerror', e => errors.push(`landscape ${w}: ` + e));
  await l.goto(url);
  await l.waitForSelector('#start');
  await l.click('#demo-btn');
  await l.waitForTimeout(1500);
  const box = (sel) => l.evaluate(s => { const r = document.querySelector(s).getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; }, sel);
  const disp = (sel) => l.evaluate(s => getComputedStyle(document.querySelector(s)).display, sel);
  const scr = await box('.screen-wrap');
  const tag = `landscape ${w}x${h}:`;
  check(scr.y >= -1 && scr.y + scr.h <= h + 1 && Math.abs(scr.h - h) <= 2, `${tag} game fills the full height (${Math.round(scr.w)}x${Math.round(scr.h)})`);
  const scroll = await l.evaluate(() => [document.documentElement.scrollHeight - innerHeight, document.documentElement.scrollWidth - innerWidth]);
  check(scroll[0] <= 1 && scroll[1] <= 1, `${tag} no scrolling (${scroll})`);
  check(await disp('header') === 'none' && await disp('#toolbar') === 'none', `${tag} header and toolbar folded away`);
  const dpad = await box('.tc-dpad'), face = await box('.tc-face');
  const inView = (r) => r.x >= -1 && r.y >= -1 && r.x + r.w <= w + 1 && r.y + r.h <= h + 1;
  check(inView(dpad) && inView(face), `${tag} D-pad and face buttons fully on screen`);
  if (expectNoOverlap) {
    check(dpad.x + dpad.w <= scr.x + 1 && face.x >= scr.x + scr.w - 1, `${tag} controls sit beside the picture, not over it`);
  }
  // press a button
  const lpx = (x, y) => l.evaluate(([x, y]) => { const c = document.querySelector('#screen'); return Array.from(c.getContext('2d').getImageData(x, y, 1, 1).data.slice(0, 3)); }, [x, y]);
  const cross = l.locator('#touch [data-btn="16384"]');
  await cross.dispatchEvent('pointerdown', { pointerId: 7, pointerType: 'touch' });
  let ok = false;
  for (let t = 0; t < 20 && !ok; t++) { await l.waitForTimeout(100); ok = JSON.stringify(await lpx(CROSS.x, CROSS.y)) === JSON.stringify(rgb15(CROSS.on)); }
  check(ok, `${tag} on-screen ✕ works`);
  await cross.dispatchEvent('pointerup', { pointerId: 7, pointerType: 'touch' });
  // menu
  await l.click('#btn-menu');
  check(await disp('#toolbar') === 'flex', `${tag} ⋯ opens the toolbar`);
  await l.click('#btn-pause');
  check(await disp('#toolbar') === 'none' && await l.evaluate(() => !document.querySelector('#paused').classList.contains('hidden')), `${tag} picking Pause closes the menu and pauses`);
  await l.click('#btn-menu');
  await l.click('#btn-pause');
  await l.waitForTimeout(400);
  await l.screenshot({ path: path.join(os.tmpdir(), `ps1wasm-landscape-${w}.png`) });
  // leaving the game restores the normal page
  await l.click('#btn-menu');
  await l.click('#btn-eject');
  check(await disp('header') !== 'none' && await l.evaluate(() => !document.querySelector('#start').classList.contains('hidden')), `${tag} closing the game restores the normal page`);
  await lctx.close();
}

check(errors.length === 0, `no console errors ${errors.length ? JSON.stringify(errors) : ''}`);
await close();
process.exit(failed ? 1 : 0);
