// Compares product ratings of WP Rust with the WooCommerce source (stage 2 acceptance):
// average_rating and review_count of every product, matched by slug.
// usage: node tools/check-wc-ratings.mjs [--src http://127.0.0.1:8270]
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Z]:)/, '$1')), '..');
const i = process.argv.indexOf('--src');
const SRC = (i > 0 ? process.argv[i + 1] : 'http://127.0.0.1:8270').replace(/\/$/, '');
const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch('http://127.0.0.1:8260/mcp', { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const v = (await r.json()).result.structuredContent;
  return v.trust === 'untrusted_data' ? v.data : v;
}
const wc = [];
for (let page = 1; page < 10; page++) {
  const list = await (await fetch(`${SRC}/wp-json/wc/store/v1/products?per_page=100&page=${page}`)).json();
  wc.push(...list);
  if (list.length < 100) break;
}
const bs = await mcp('content.find', { type: 'product', status: 'any', limit: 200 });
const bySlug = new Map((bs.items || []).map((p) => [p.slug, p]));
let same = 0, diff = 0;
for (const p of wc) {
  const b = bySlug.get(p.slug);
  const wAvg = Number(p.average_rating || 0).toFixed(2);
  const bAvg = Number(b?.meta?.average_rating || 0).toFixed(2);
  const wN = p.review_count || 0;
  const bN = Number(b?.meta?.review_count || 0);
  if (wAvg === bAvg && wN === bN) same++;
  else { diff++; console.log(`DIFF ${p.slug}: wc ${wAvg} (${wN}) vs bs ${bAvg} (${bN})`); }
}
console.log(`ratings: ${same} equal, ${diff} different`);
process.exitCode = diff ? 1 : 0;
