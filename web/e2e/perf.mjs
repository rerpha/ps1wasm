// Browser performance check: worst-case CPU load (cached ALU loop) and the
// demos: Neon Coast (GTE + heavy GPU load), Picture Show (MDEC, 24-bit hi-res),
// and Gull Rock (CD streaming).
import { start, testFile } from './harness.mjs';
const { url, browser, close } = await start();
const page = await browser.newPage();
await page.goto(url);
await page.setInputFiles('#game-input', testFile('alu-bench.exe'));
await page.waitForTimeout(6000);
console.log('worst case (cached ALU loop):', await page.textContent('#fps'));
await page.click('#btn-eject');
await page.click('#city-btn');
await page.waitForTimeout(3000);
await page.keyboard.press('Enter');
await page.keyboard.down('KeyX');
await page.waitForTimeout(6000);
console.log('Neon Coast (driving):', await page.textContent('#fps'));
await page.keyboard.up('KeyX');
await page.click('#btn-eject');
await page.click('#mdec-btn');
await page.waitForTimeout(5000);
console.log('Picture Show (video):', await page.textContent('#fps'));
await page.keyboard.press('KeyX'); // gallery: 640x480 24-bit
await page.waitForTimeout(4000);
console.log('Picture Show (24-bit gallery):', await page.textContent('#fps'));
await page.click('#btn-eject');
await page.click('#rock-btn');
await page.waitForTimeout(12000);
await page.keyboard.press('KeyX');
await page.waitForTimeout(1500);
await page.keyboard.press('KeyX');
await page.waitForTimeout(8000);
console.log('Gull Rock (XA stream):', await page.textContent('#fps'));
await close();
