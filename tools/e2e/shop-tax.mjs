// E2E (shop stage 9): taxes. Exclusive VAT 20 % on the cart and on shipping, a compound 1 % levy for
// postcodes 650*, tax lines per rate in the order; round per line vs at the subtotal (2.5 %: 3.28 vs 3.27);
// prices entered with tax → "(includes 3.32 VAT)"; shop display incl. tax with a suffix; CSV import on the
// Tax screen; taxes off → no tax lines.  usage: node tools/e2e/shop-tax.mjs
import fs from 'node:fs';
import path from 'node:path';
import { start, checker, sleep, BS, root } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.error || j.result?.isError) throw new Error(`${name}: ${JSON.stringify(j.error || j.result.content)}`);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const t = checker('shop-tax');
const num = (s) => parseFloat(String(s).replace(/[^\d,.-]/g, '').replace(',', '.'));
const CASE = 18; const PHONES = 19;
const setTax = (key, value) => mcp('settings.set', { group: 'shop_tax', key, value });
const billing = (pc) => ({ billing_first_name: 'Oksana', billing_last_name: 'Melnyk', billing_country: 'UA', billing_address_1: 'Shevchenka 5', billing_city: pc.startsWith('650') ? 'Odesa' : 'Kyiv', billing_postcode: pc, billing_phone: '+380440000000', billing_email: 'oksana@example.com' });
await mcp('products.save', { id: PHONES, manage_stock: true, stock: 20 });

function guest() {
  let cookie = '';
  const send = async (p, body) => {
    const r = await fetch(`${BS.url}${p}`, { method: body ? 'POST' : 'GET', redirect: 'manual', headers: { origin: BS.url, ...(body ? { 'content-type': 'application/x-www-form-urlencoded' } : {}), ...(cookie ? { cookie } : {}) }, body: body ? new URLSearchParams(body) : undefined });
    const m = (r.headers.get('set-cookie') || '').match(/bs_visitor=([0-9a-f]{64})/);
    if (m) cookie = `bs_visitor=${m[1]}`;
    return r;
  };
  // The rate limit of the shop routes is per address: suites run back to back wait for the next minute.
  const req = async (p, body) => {
    let r = await send(p, body);
    if (r.status === 429 && !String(body?.coupon_code || '').startsWith('X')) { await new Promise((ok) => setTimeout(ok, 61000)); r = await send(p, body); }
    return r;
  };
  const cart = async () => {
    const h = await (await req('/cart/')).text();
    const taxes = [...h.matchAll(/class="tax-rate tax-rate-\d+"><th>([^<]+)<\/th><td[^>]*><span class="amount">([^<]+)<\/span>/g)].map((m) => [m[1], num(m[2])]);
    const total = num((h.match(/class="order-total"[\s\S]*?<span class="amount">([^<]+)<\/span>/) || [])[1]);
    const includes = (h.match(/class="includes_tax">\(includes ([\s\S]*?)\)<\/small>/) || [])[1]?.replace(/<[^>]+>/g, '') || '';
    return { taxes, total, includes };
  };
  return { req, cart };
}

// Rates: standard VAT 20 % UA, compound levy 1 % for 650* (priority 2), reduced 7 %.
await mcp('tax.save_rates', { class: '', rates: [{ country: 'UA', rate: '20', name: 'VAT', priority: 1 }, { country: 'UA', postcodes: ['650*'], rate: '1', name: 'Odesa levy', priority: 2, compound: true, shipping: false }] });
await mcp('tax.save_rates', { class: 'reduced-rate', rates: [{ country: 'UA', rate: '7', name: 'Reduced VAT' }] });
await setTax('enabled', true);

// 1. Exclusive: case 19.90 × 2 = 39.80 → VAT 7.96; Odesa adds the compound levy on 47.76 → 0.48.
let g = guest();
await g.req('/shop/cart/add', { product_id: CASE, quantity: 2 });
let c = await g.cart();
t.ok(c.taxes.length === 1 && c.taxes[0][0] === 'VAT' && Math.abs(c.taxes[0][1] - 7.96) < 0.001 && Math.abs(c.total - 47.76) < 0.001, `exclusive VAT: ${JSON.stringify(c.taxes)} total ${c.total}`);
await g.req('/shop/cart/shipping', { calc_shipping: '1', calc_shipping_country: 'UA', calc_shipping_postcode: '65012' });
c = await g.cart();
t.ok(c.taxes.length === 2 && Math.abs(c.taxes[1][1] - 0.48) < 0.001 && Math.abs(c.total - 48.24) < 0.001, `compound levy for 650*: ${JSON.stringify(c.taxes)} total ${c.total}`);
let r = await g.req('/shop/checkout', { ...billing('65012'), payment_method: 'bacs' });
let oid = Number(new URL(r.headers.get('location')).searchParams.get('order-received'));
let o = await mcp('orders.get', { id: oid });
const names = o.items.filter((i) => ['VAT', 'Odesa levy'].includes(i.name)).map((i) => `${i.name} ${i.total}`);
t.ok(names.length === 2 && Math.abs(Number(o.total) - 48.24) < 0.001, `order #${oid} stores tax lines per rate: ${names.join(', ')}, total ${o.total}`);

// 2. Reduced class on the headphones: 89.00 × 7 % = 6.23.
await mcp('products.save', { id: PHONES, tax_class: 'reduced-rate' });
g = guest();
await g.req('/shop/cart/add', { product_id: PHONES, quantity: 1 });
c = await g.cart();
t.ok(c.taxes.length === 1 && c.taxes[0][0] === 'Reduced VAT' && Math.abs(c.taxes[0][1] - 6.23) < 0.001, `tax class reduced-rate: ${JSON.stringify(c.taxes)}`);
await mcp('products.save', { id: PHONES, tax_class: '' });

// 3. Round per line vs at the subtotal with 2.5 %: 0.4975 + 2.225 + 0.55.
await mcp('tax.save_rates', { class: '', rates: [{ country: 'UA', rate: '2.5', name: 'VAT' }] });
const teeId = Number((await (await fetch(`${BS.url}/product/classic-t-shirt/`)).text()).match(/data-product_id="(\d+)"/)?.[1] || 0);
g = guest();
await g.req('/shop/cart/add', { product_id: CASE, quantity: 1 });
await g.req('/shop/cart/add', { product_id: PHONES, quantity: 1 });
await g.req('/shop/cart/add', { product_id: teeId, attribute_pa_color: 'red', attribute_pa_size: 'l', quantity: 1 });
const perLine = (await g.cart()).taxes[0]?.[1];
await setTax('round_at_subtotal', true);
const atSub = (await g.cart()).taxes[0]?.[1];
await setTax('round_at_subtotal', false);
t.ok(perLine === 3.28 && atSub === 3.27, `rounding per line ${perLine} / at subtotal ${atSub}`);

// 4. Prices entered with tax: 19.90 contains 20 % VAT = 3.3166… → 3.32, the total stays 19.90.
await mcp('tax.save_rates', { class: '', rates: [{ country: 'UA', rate: '20', name: 'VAT' }] });
await setTax('prices_include_tax', true);
g = guest();
await g.req('/shop/cart/add', { product_id: CASE, quantity: 1 });
c = await g.cart();
t.ok(Math.abs(c.total - 19.9) < 0.001 && /3[.,]32/.test(c.includes) && /VAT/.test(c.includes) && c.taxes.length === 0, `inclusive: total ${c.total}, "(includes ${c.includes})"`);
await setTax('prices_include_tax', false);

// 5. Shop display incl. tax with a suffix (prices entered without tax): 19.90 × 1.2 = 23.88.
await setTax('display_shop', 'incl');
await setTax('price_suffix', 'incl. VAT');
const b = await start({ login: false });
await b.go(`${BS.url}/product/chehol-dlya-nova-x/?e=${Date.now()}`, 1500);
const shown = await b.evaluate(`document.querySelector('.summary .price').textContent.replace(/\\s+/g, ' ').trim()`);
t.ok(/23[.,]88/.test(shown) && shown.includes('incl. VAT'), `shop price incl. tax: ${shown}`);
b.close();
await setTax('display_shop', 'excl');
await setTax('price_suffix', '');
g = guest();
await g.req('/shop/cart/add', { product_id: CASE, quantity: 1 });
c = await g.cart();
t.ok(Math.abs(c.taxes[0]?.[1] - 3.98) < 0.001, 'cart maths unchanged by the display setting');

// 6. The Tax screen: CSV import.
const a = await start();
await a.go('plugin?page=shop-tax', 1800);
await a.evaluate(`document.querySelector('[name=csv]').value = 'Country code,State code,Postcode / ZIP,City,Rate %,Tax name,Priority,Compound,Shipping,Tax class\\nPL,,,,23,VAT PL,1,0,1,'; document.querySelector('#import-tax-rates').click()`);
await sleep(2000);
const rates = (await mcp('tax.rates', {})).rates.filter((x) => x.tax_class === '');
t.ok(rates.some((x) => x.country === 'PL' && Number(x.rate) === 23) && rates.some((x) => x.country === 'UA'), `CSV import added PL 23 % (${rates.length} standard rates)`);
t.ok((await a.evaluate('window.__errs.length')) === 0, 'no JS errors on the Tax screen');
a.close();

// 7. Taxes off → no tax lines.
await setTax('enabled', false);
g = guest();
await g.req('/shop/cart/add', { product_id: CASE, quantity: 1 });
r = await g.req('/shop/checkout', { ...billing('01001'), payment_method: 'bacs' });
oid = Number(new URL(r.headers.get('location')).searchParams.get('order-received'));
o = await mcp('orders.get', { id: oid });
t.ok(!o.items.some((i) => i.name.includes('VAT')) && Math.abs(Number(o.total) - 19.9) < 0.001, `taxes off: order #${oid} without tax lines, total ${o.total}`);

// Clean up.
await mcp('tax.save_rates', { class: '', rates: [] });
await mcp('tax.save_rates', { class: 'reduced-rate', rates: [] });
await mcp('products.save', { id: PHONES, stock: 0 });
t.done();
