// E2E (shop stage 3): a variable T-shirt Color × Size (6 variations) and a grouped bundle — price range,
// the variable form (price/stock/SKU per choice, unavailable combinations disabled), a variation without
// price not purchasable, parent stock from the variations, the grouped children list, the admin page.
// Demo data stays on the site (products "Classic T-shirt" and "Nova X bundle").
// usage: node tools/e2e/shop-variable.mjs
import fs from 'node:fs';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { start, checker, sleep, BS, root, DB } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.error || j.result?.isError) throw new Error(`${name}: ${JSON.stringify(j.error || j.result.content)}`);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const sql = (q) => execSync(`docker exec ${DB.container} mariadb ${DB.args} -N -e "${q}"`, { env: { ...process.env, MSYS_NO_PATHCONV: '1' } }).toString().trim();
const metaOf = (id, key) => sql(`SELECT COALESCE(v_string, v_json, CAST(v_int AS CHAR), CAST(v_bool AS CHAR), CAST(v_decimal AS CHAR)) FROM bs_meta WHERE object_type='post' AND object_id=${id} AND meta_key='${key}' AND lang IS NULL`);
const t = checker('shop-variable');

// --- the variable product (created once, kept as demo data)
let tee = Number(sql(`SELECT id FROM bs_posts WHERE type='product' AND slug='classic-t-shirt' LIMIT 1`) || 0);
if (!tee) {
  tee = (await mcp('products.save', { title: 'Classic T-shirt', slug: 'classic-t-shirt', type: 'variable', content: '<p>Soft cotton T-shirt in two colours and three sizes.</p>', excerpt: 'Choose a colour and a size.', categories: ['Clothing'], attributes: { pa_color: ['Red', 'Blue'], pa_size: ['S', 'M', 'L'] }, variation_attributes: ['pa_color', 'pa_size'], sku: 'TEE' })).id;
}
const gen = await mcp('variations.generate', { product_id: tee });
t.ok(gen.total === 6, `generate: ${gen.created} created, ${gen.total} variations (Color × Size)`);
const plan = { 'red|s': ['20.00', 'instock'], 'red|m': ['20.00', 'instock'], 'red|l': ['22.00', 'instock'], 'blue|s': ['25.00', 'instock'], 'blue|m': ['', 'instock'], 'blue|l': ['25.00', 'outofstock'] };
let vars = (await mcp('variations.list', { product_id: tee })).variations;
for (const v of vars) {
  const key = `${v.attributes.pa_color}|${v.attributes.pa_size}`;
  const [price, stock] = plan[key];
  await mcp('variations.save', { id: v.id, price, sale_price: '', stock_status: stock, sku: `TEE-${key.replace('|', '-').toUpperCase()}`, status: 'publish' });
}
vars = (await mcp('variations.list', { product_id: tee })).variations;
const blueM = vars.find((v) => v.attributes.pa_color === 'blue' && v.attributes.pa_size === 'm');
t.ok(vars.length === 6 && blueM && !blueM.price, 'variations priced (Blue/M has no price)');
t.ok(metaOf(tee, 'min_price').startsWith('20') && metaOf(tee, 'max_price').startsWith('25') && metaOf(tee, 'stock_status') === 'instock', `parent min/max ${metaOf(tee, 'min_price')} / ${metaOf(tee, 'max_price')}, ${metaOf(tee, 'stock_status')}`);

const b = await start({ login: false });
await b.go(`${BS.url}/product/classic-t-shirt/`, 2000);
const range = await b.evaluate(`document.querySelector('.summary .price').textContent.replace(/\\s+/g, ' ').trim()`);
t.ok(/20[.,]00.*–.*25[.,]00/.test(range), `price range on the product page: ${range}`);
t.ok(await b.evaluate(`document.querySelectorAll('form.variations_form .variations select').length === 2 && document.querySelector('.single_add_to_cart_button').classList.contains('disabled')`), 'two selects, button disabled before a choice');
const pick = (c, s) => b.evaluate(`(() => { const f = document.querySelector('form.variations_form'); const a = f.querySelector('[name=attribute_pa_color]'), z = f.querySelector('[name=attribute_pa_size]'); a.value = '${c}'; a.dispatchEvent(new Event('change', { bubbles: true })); z.value = '${s}'; z.dispatchEvent(new Event('change', { bubbles: true })); return { price: f.querySelector('.single_variation .price')?.textContent.trim() || '', stock: f.querySelector('.single_variation .stock')?.textContent.trim() || '', id: f.querySelector('.variation_id').value, disabled: f.querySelector('.single_add_to_cart_button').classList.contains('disabled'), sku: document.querySelector('.product_meta .sku')?.textContent }; })()`);
let r = await pick('red', 'l');
t.ok(/22[.,]00/.test(r.price) && r.id !== '0' && !r.disabled && r.sku === 'TEE-RED-L', `Red/L: ${JSON.stringify(r)}`);
r = await pick('blue', 'l');
t.ok(/out of stock/i.test(r.stock) && r.id === '0' && r.disabled, `Blue/L out of stock: ${JSON.stringify(r)}`);
t.ok(await b.evaluate(`(() => { const z = document.querySelector('[name=attribute_pa_size]'); return [...z.options].find((o) => o.value === 'm').disabled && ![...z.options].find((o) => o.value === 's').disabled; })()`), 'Blue: size M (no price) disabled, S available');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);

// Loop button on the product search.
// Test products are out of the shop list (catalog visibility "search"): the product search lists them.
await b.go(`${BS.url}/?s=Classic+T-shirt&post_type=product`, 1500);
t.ok(await b.evaluate(`[...document.querySelectorAll('li.product a.button')].some((a) => a.textContent.trim() === 'Select options' && a.href.includes('classic-t-shirt'))`), 'loop: "Select options" button');

// Parent stock follows the variations.
for (const v of vars) await mcp('variations.save', { id: v.id, stock_status: 'outofstock' });
t.ok(metaOf(tee, 'stock_status') === 'outofstock', `all variations out of stock → parent ${metaOf(tee, 'stock_status')}`);
for (const v of vars) {
  const key = `${v.attributes.pa_color}|${v.attributes.pa_size}`;
  await mcp('variations.save', { id: v.id, stock_status: plan[key][1] });
}
t.ok(metaOf(tee, 'stock_status') === 'instock', 'restored → parent instock');

// --- grouped product with three simple children
const kids = sql(`SELECT id FROM bs_posts WHERE type='product' AND status='publish' AND id IN (17,18,19)`).split(/\s+/).filter(Boolean).map(Number);
let bundle = Number(sql(`SELECT id FROM bs_posts WHERE type='product' AND slug='nova-x-bundle' LIMIT 1`) || 0);
bundle = (await mcp('products.save', { ...(bundle ? { id: bundle } : { title: 'Nova X bundle', slug: 'nova-x-bundle', content: '<p>Phone, case and headphones.</p>' }), type: 'grouped', children: kids })).id;
await b.go(`${BS.url}/product/nova-x-bundle/`, 2000);
const g = await b.evaluate(`({ rows: document.querySelectorAll('.group_table tr').length, qty: document.querySelectorAll('.group_table input.qty').length, price: document.querySelector('.summary .price')?.textContent.replace(/\\s+/g, ' ').trim() })`);
t.ok(g.rows === kids.length && g.qty >= 1, `grouped: ${g.rows} children, ${g.qty} quantity inputs`);
t.ok(/–/.test(g.price || ''), `grouped price range: ${g.price}`);
b.close();

// --- admin page
const a = await start();
await a.go(`plugin?page=shop-variations&product=${tee}`, 2000);
t.ok(await a.evaluate(`document.querySelectorAll('tr.woocommerce_variation').length === 6 && !!document.querySelector('#generate-variations')`), 'admin: 6 variation rows, Generate button');
await a.evaluate(`(() => { const row = [...document.querySelectorAll('tr.woocommerce_variation')].find((tr) => tr.querySelector('[name="sku[]"]').value === 'TEE-RED-S'); row.querySelector('[name="price[]"]').value = '19.50'; document.querySelector('#save-variations').click(); })()`);
await sleep(2500);
t.ok(await a.evaluate(`document.body.textContent.includes('6 variations saved.')`), 'admin: Save changes');
const redS = (await mcp('variations.list', { product_id: tee })).variations.find((v) => v.sku === 'TEE-RED-S');
t.ok(Number(redS?.price?.amount) === 19.5, `admin edit stored: ${JSON.stringify(redS?.price)}`);
await mcp('variations.save', { id: redS.id, price: '20.00' });
t.ok((await a.evaluate('window.__errs.length')) === 0, 'no JS errors in the admin');
a.close();
t.done();
