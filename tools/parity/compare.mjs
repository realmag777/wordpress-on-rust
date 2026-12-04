// Side-by-side parts of two screenshots (reference | WP Rust) for reading them at full size.
// usage: node tools/parity/compare.mjs <ref.png> <bs.png> <out-prefix> [--part 900] [--scale 1]
// writes <out-prefix>-1.png, -2.png … (each part: the same height band of both images).
import fs from 'node:fs';
import path from 'node:path';
import { start } from '../e2e/lib.mjs';

const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args.splice(i, 2)[1] : d; };
const part = +opt('--part', '900');
const scale = +opt('--scale', '1');
const [a, bImg, prefix] = args.map((p) => path.resolve(p));
const size = (f) => { const d = fs.readFileSync(f); return [d.readUInt32BE(16), d.readUInt32BE(20)]; };
const [wa, ha] = size(a);
const [wb, hb] = size(bImg);
const w = wa + wb + 30;
const h = Math.max(ha, hb);
const src = (f) => `data:image/png;base64,${fs.readFileSync(f).toString('base64')}`;
const html = `<!doctype html><html><body style="margin:0;background:#ddd"><div style="display:flex;gap:30px;align-items:flex-start;width:${w}px"><img src="${src(a)}" width="${wa}" height="${ha}"><img src="${src(bImg)}" width="${wb}" height="${hb}"></div></body></html>`;
const tmp = `${prefix}.compare.html`;
fs.writeFileSync(tmp, html);
const b = await start({ login: false });
await b.send('Emulation.setDeviceMetricsOverride', { width: w, height: part, deviceScaleFactor: 1, mobile: false });
await b.go(`file:///${tmp.replace(/\\/g, '/')}`, 800);
let n = 0;
for (let y = 0; y < h; y += part) {
  const { result } = await b.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true, clip: { x: 0, y, width: w, height: Math.min(part, h - y), scale } });
  fs.writeFileSync(`${prefix}-${++n}.png`, Buffer.from(result.data, 'base64'));
}
b.close();
fs.unlinkSync(tmp);
console.log(`${n} parts: ${prefix}-1..${n}.png`);
