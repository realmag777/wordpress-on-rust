// E2E: bulk editor — MCP preview/apply/rollback of +10% prices in a category, the admin grid (inline
// title edit, history, rollback through the screen), bulk tab preview + apply, CSV export.
// usage: node tools/e2e/bulk.mjs
import fs from 'node:fs';
import path from 'node:path';
import { start, checker, BS, root, loginCookies, request, sleep } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.result?.isError) throw new Error(j.result.content[0].text);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const t = checker('bulk');

// MCP: +10% on the "hat" category.
const filter = { category: 'hat' };
const op = { field: 'price', action: 'increase_percent', value: '10' };
const pre = await mcp('bulk.preview', { filter, op });
t.ok(pre.count > 0 && pre.changed === pre.count, `preview: ${pre.count} products`);
const s0 = pre.sample[0];
t.ok(Number(s0.after.amount) === Math.round(Number(s0.before.amount) * 110) / 100, `sample ${s0.before.amount} -> ${s0.after.amount}`);
let refused = false;
try { await mcp('bulk.apply', { filter, op, confirm_count: pre.count + 1 }); } catch { refused = true; }
t.ok(refused, 'a wrong confirm_count is refused');
const done = await mcp('bulk.apply', { filter, op, confirm_count: pre.count });
t.ok(done.changed === pre.count && done.batch_id > 0, `applied: ${done.changed} (batch ${done.batch_id})`);
const p = await mcp('content.get', { id: s0.id });
t.ok(p.meta.price.amount === s0.after.amount && p.meta.active_price.amount === (p.meta.on_sale ? p.meta.sale_price.amount : s0.after.amount), `stored price ${p.meta.price.amount}, active ${p.meta.active_price.amount}`);
const rb = await mcp('bulk.rollback', { batch_id: done.batch_id });
const p2 = await mcp('content.get', { id: s0.id });
t.ok(rb.restored === pre.count && p2.meta.price.amount === s0.before.amount, `rollback restores ${p2.meta.price.amount}`);

// Admin grid: inline title edit, then roll it back on the History tab.
const b = await start();
await b.go('plugin?page=bulk-editor&tab=grid&f_category=hat', 2000);
t.ok((await b.evaluate(`document.querySelectorAll('input[name^="c_"][name$="_title"]').length`)) > 0, 'grid with inline cells');
const titleInput = await b.evaluate(`document.querySelector('input[name^="c_"][name$="_title"]').name`);
const oldTitle = await b.evaluate(`document.querySelector('input[name="${titleInput}"]').value`);
await b.evaluate(`document.querySelector('input[name="${titleInput}"]').value = ${JSON.stringify(oldTitle + ' (edited)')}; document.querySelector('form [type=submit].button-primary').click()`);
await b.until(`(document.querySelector('.notice')||{}).textContent?.includes('cells saved')`, 10000);
t.ok(await b.evaluate(`(document.querySelector('.notice')||{}).textContent.includes('1 cells saved')`), `one cell saved (${await b.evaluate(`(document.querySelector('.notice')||{}).textContent.trim()`)})`);
await b.go('plugin?page=bulk-editor&tab=history', 1500);
await b.evaluate(`document.querySelector('form button.button').click()`);
await b.until(`(document.querySelector('.notice')||{}).textContent?.includes('rolled back')`, 10000);
await b.go('plugin?page=bulk-editor&tab=grid&f_category=hat', 1500);
t.ok((await b.evaluate(`document.querySelector('input[name="${titleInput}"]').value`)) === oldTitle, 'History rollback restores the title');

// Bulk tab: preview then apply "featured = yes" on the category, then roll back by MCP.
await b.go('plugin?page=bulk-editor&tab=bulk&f_category=hat', 1500);
await b.evaluate(`document.querySelector('select[name=field]').value = 'featured'; document.querySelector('select[name=action]').value = 'set'; document.querySelector('input[name=value]').value = '1'; document.querySelector('input[name=do][value=preview]').form.submit()`);
await b.until(`!!document.querySelector('input[name=do][value=apply]')`, 10000);
t.ok(await b.evaluate(`document.body.textContent.includes('Preview') && !!document.querySelector('input[name=confirm_count]')`), 'preview on the screen');
await b.evaluate(`document.querySelector('input[name=do][value=apply]').form.submit()`);
await b.until(`(document.querySelector('.notice')||{}).textContent?.includes('Applied')`, 10000);
t.ok(await b.evaluate(`(document.querySelector('.notice')||{}).textContent.includes('Applied')`), 'applied from the screen');
const hist = await mcp('bulk.history', { limit: 1 });
await mcp('bulk.rollback', { batch_id: hist.batches[0].id });
t.ok(hist.batches[0].label.startsWith('featured set'), `history: ${hist.batches[0].label}`);
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors');
b.close();

// CSV export with the admin session.
const cookie = (await loginCookies()).map((c) => `${c.name}=${c.value}`).join('; ');
const csv = await request(`${BS.url}/bulk-editor/export.csv?category=hat`, { headers: { cookie } });
// One CSV row per product (the preview counts the variations of variable products as rows).
const inCat = (await mcp('content.find', { type: 'product', status: 'any', tax: [{ taxonomy: 'product_cat', terms: ['hat'] }], limit: 100 })).total;
t.ok(csv.statusCode === 200 && csv.body.startsWith('id,title,sku') && csv.body.trim().split('\n').length === inCat + 1, `CSV: ${csv.body.trim().split('\n').length - 1} rows of ${inCat} products`);
const anon = await request(`${BS.url}/bulk-editor/export.csv`);
t.ok(anon.statusCode === 401 || anon.statusCode === 403, `CSV needs a login (${anon.statusCode})`);
await sleep(10);
t.done();
