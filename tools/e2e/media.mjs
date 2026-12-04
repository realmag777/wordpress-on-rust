// E2E: Media Library (list) — type filter "Images", Search Media button, sortable columns (header + footer),
// Attach through the WordPress find-posts dialog (ajax find_posts), Detach, Unattached filter, Copy URL.
// usage: node tools/e2e/media.mjs
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { start, checker, BS, root, sleep } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.result?.isError) throw new Error(j.result.content[0].text);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
function png(w, h, shade) {
  const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
  const crc = (buf) => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
  const chunk = (type, data) => { const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const td = Buffer.concat([Buffer.from(type), data]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([len, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  const raw = Buffer.alloc((w * 3 + 1) * h, shade);
  for (let y = 0; y < h; y++) raw[y * (w * 3 + 1)] = 0;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

const t = checker('media');
const stamp = Date.now();
const a = await mcp('media.upload', { filename: `zz-e2e-media-a-${stamp}.png`, data_base64: png(40, 30, 90).toString('base64'), alt: 'E2E A' });
const bId = (await mcp('media.upload', { filename: `aa-e2e-media-b-${stamp}.png`, data_base64: png(40, 30, 200).toString('base64'), alt: 'E2E B' })).id;
t.ok(a.id > 0 && bId > 0, `two images uploaded (${a.id}, ${bId})`);

const b = await start();
await b.go('upload?mode=list', 2000);
t.ok(await b.evaluate(`[...document.querySelectorAll('#attachment-filter option')].some((o) => o.value === 'post_mime_type:image') && !!document.querySelector('#search-submit')`), 'Images filter and Search Media button');
t.ok((await b.evaluate(`document.querySelectorAll('thead th.sortable a, thead th.sorted a').length`)) === 4 && (await b.evaluate(`document.querySelectorAll('tfoot th.sortable a, tfoot th.sorted a').length`)) === 4, 'four sortable columns in header and footer');

// Search Media button.
await b.evaluate(`document.querySelector('#media-search-input').value = 'e2e-media-'; document.querySelector('#search-submit').click()`);
await b.until(`location.search.includes('s=e2e-media-')`, 8000);
t.ok((await b.evaluate(`document.querySelectorAll('#the-list tr:not(.no-items)').length`)) === 2, 'search finds the two test images');

// Sort by title ascending: "aa-" first, then "zz-".
await b.evaluate(`document.querySelector('thead th.column-title a').click()`);
await b.until(`location.search.includes('orderby=title')`, 8000);
const order = await b.evaluate(`[...document.querySelectorAll('#the-list tr')].map((r) => r.id).join(',')`);
t.ok(order === `post-${bId},post-${a.id}`, `title ascending: ${order}`);

// Attach image A through the dialog.
await b.evaluate(`[...document.querySelectorAll('#post-${a.id} .column-parent a')].find((x) => x.textContent.trim() === 'Attach').click()`);
await b.until(`getComputedStyle(document.querySelector('#find-posts')).display !== 'none'`, 5000);
await b.evaluate(`document.querySelector('#find-posts-search').click()`);
await b.until(`document.querySelectorAll('#find-posts-response input[name=found_post_id]').length > 0`, 8000);
const parentId = await b.evaluate(`document.querySelector('#find-posts-response input[name=found_post_id]').value`);
const parentTitle = await b.evaluate(`document.querySelector('#find-posts-response label').textContent`);
t.ok(Number(parentId) > 0, `dialog lists content (first: ${parentTitle})`);
await b.evaluate(`document.querySelector('#find-posts-response input[name=found_post_id]').click(); document.querySelector('#find-posts-submit').click()`);
await b.until(`location.search.includes('attached=')`, 8000);
t.ok(await b.evaluate(`(document.querySelector('.notice-success')||{}).textContent?.includes('Media file attached')`), 'attached notice');
const att = await mcp('content.get', { id: a.id });
t.ok(String(att.parent_id) === String(parentId), `stored parent ${att.parent_id}`);

// Unattached filter no longer shows A, shows B.
await b.go(`upload?mode=list&attachment-filter=detached&s=e2e-media-`, 1500);
const det = await b.evaluate(`[...document.querySelectorAll('#the-list tr')].map((r) => r.id).join(',')`);
t.ok(det === `post-${bId}`, `Unattached filter: ${det}`);
t.ok(await b.evaluate(`[...document.querySelectorAll('#bulk-action-selector-top option')].some((o) => o.value === 'attach')`), 'bulk Attach offered on Unattached');

// Detach A.
await b.go(`upload?mode=list&s=e2e-media-`, 1500);
await b.evaluate(`document.querySelector('#post-${a.id} .detach-from-parent').click()`);
await b.until(`location.search.includes('detach=')`, 8000);
t.ok(await b.evaluate(`(document.querySelector('.notice-success')||{}).textContent?.includes('Media file detached')`), 'detached notice');
t.ok(String((await mcp('content.get', { id: a.id })).parent_id) === '0', 'parent cleared');
t.ok(await b.evaluate(`!!document.querySelector('#post-${a.id} .copy-attachment-url[data-clipboard-text]')`), 'Copy URL button');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);
b.close();
for (const id of [a.id, bId]) await mcp('content.delete', { id, force: true });
await sleep(10);
t.done();
