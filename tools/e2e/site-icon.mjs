// E2E: Settings > General > Site Icon — WordPress site-icon.js + the media modal cropper: an 800x600 image
// is chosen, cropped to 512x512 by ajax crop-image, saved; the front and the admin print <link rel="icon">
// with real 32x32 / 180 / 192 / 270 files; "Remove Site Icon" takes them away.
// usage: node tools/e2e/site-icon.mjs
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { start, checker, BS, root, request, sleep } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.result?.isError) throw new Error(j.result.content[0].text);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}

// A w x h RGB PNG with a diagonal gradient (no image library needed).
function png(w, h) {
  const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
  const crc = (buf) => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
  const chunk = (type, data) => { const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const td = Buffer.concat([Buffer.from(type), data]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([len, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const o = y * (w * 3 + 1) + 1 + x * 3; raw[o] = (x * 255 / w) | 0; raw[o + 1] = (y * 255 / h) | 0; raw[o + 2] = 160; }
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}
const sizeOf = (buf) => [buf.readUInt32BE(16), buf.readUInt32BE(20)];
async function fetchBuf(url) { const r = await fetch(url); return { status: r.status, buf: Buffer.from(await r.arrayBuffer()) }; }

const t = checker('site-icon');
const up = await mcp('media.upload', { filename: 'e2e-icon-source.png', data_base64: png(800, 600).toString('base64'), alt: 'E2E icon source' });
const srcId = up.id;
t.ok(srcId > 0, `source image uploaded (${srcId})`);

const b = await start();
await b.go('options-general', 2500);
await b.evaluate(`document.querySelector('#choose-from-library-button').click()`);
// Like WordPress, a user who never opened the library starts on "Upload files".
await b.until(`!!document.querySelector('.media-modal #menu-item-browse')`, 10000);
await b.evaluate(`document.querySelector('.media-modal #menu-item-browse').click()`);
await b.until(`!!document.querySelector('.media-modal li.attachment[data-id="${srcId}"]')`, 15000);
await b.evaluate(`document.querySelector('.media-modal li.attachment[data-id="${srcId}"]').click()`);
await sleep(500);
await b.evaluate(`document.querySelector('.media-modal .media-button-select').click()`);
await b.until(`!!document.querySelector('.media-modal .crop-content img') && document.querySelector('.media-modal .crop-content img').complete && !!document.querySelector('.imgareaselect-selection')`, 15000);
t.ok(true, 'cropper opened with a selection');
await b.evaluate(`document.querySelector('.media-modal .media-toolbar .media-button-insert, .media-modal .media-toolbar .button-primary').click()`);
await b.until(`document.querySelector('#site_icon_hidden_field').value !== '0' && document.querySelector('#site_icon_hidden_field').value !== ''`, 20000);
const cropId = Number(await b.evaluate(`document.querySelector('#site_icon_hidden_field').value`));
t.ok(cropId > 0 && cropId !== srcId, `cropped attachment ${cropId}`);
t.ok(await b.evaluate(`!document.querySelector('#site-icon-preview').classList.contains('hidden') && !document.querySelector('#js-remove-site-icon').classList.contains('hidden')`), 'preview and Remove button shown');
// The preview shows the URL of the cropped file (site-icon.js switchToUpdate).
const cropUrl = await b.evaluate(`document.querySelector("#app-icon-preview").src`);
const cf = await fetchBuf(cropUrl);
t.ok(cf.status === 200 && sizeOf(cf.buf).join('x') === '512x512', `cropped file 512x512 (${sizeOf(cf.buf).join('x')})`);

await b.evaluate(`document.querySelector('#submit').click()`);
await b.until(`location.search.includes('settings-updated')`, 15000);
const front = await request(`${BS.url}/`);
const icon32 = (front.body.match(/<link rel="icon" href="([^"]+)" sizes="32x32">/) || [])[1];
t.ok(!!icon32 && /<link rel="apple-touch-icon" href="[^"]+">/.test(front.body) && /msapplication-TileImage/.test(front.body), 'front head has icon, apple-touch-icon, tile');
const f32 = await fetchBuf(icon32);
t.ok(f32.status === 200 && sizeOf(f32.buf).join('x') === '32x32', `32x32 file served (${f32.status}, ${sizeOf(f32.buf).join('x')})`);
t.ok(await b.evaluate(`!!document.querySelector('head link[rel=icon][sizes="192x192"]')`), 'admin head has the icon');
await b.go('options-general', 1500);
t.ok(await b.evaluate(`document.querySelector('#site_icon_hidden_field').value === '${cropId}' && document.querySelector('#choose-from-library-button').textContent.trim() === 'Change Site Icon'`), 'saved icon shown on reload');

// Remove the icon.
await b.evaluate(`document.querySelector('#js-remove-site-icon').click()`);
await sleep(300);
await b.evaluate(`document.querySelector('#submit').click()`);
await b.until(`location.search.includes('settings-updated')`, 15000);
const front2 = await request(`${BS.url}/`);
t.ok(!/rel="icon"/.test(front2.body), 'icon removed from the front');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);
b.close();
for (const id of [srcId, cropId]) await mcp('content.delete', { id, force: true });
// Deleting an attachment removes its files too (the original and every size).
const gone = await Promise.all([cropUrl, icon32].map(async (u) => (await fetch(u)).status));
t.ok(gone.every((s) => s === 404), `files of deleted attachments are gone (${gone.join(', ')})`);
t.done();
