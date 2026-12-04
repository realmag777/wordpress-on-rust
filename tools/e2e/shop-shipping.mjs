// E2E (shop stage 8): shipping. Zones in order ("Odesa" UA + 650*, "Ukraine" UA, rest of the world), flat rate
// "10 + [qty] * 2" and [fee percent="10" min_fee="2"], local pickup, free shipping "min amount OR coupon" in
// EUR and UAH, the cart calculator and the chosen rate, COD only for local pickup, the order's shipping line;
// a formula with an unknown token is refused.  usage: node tools/e2e/shop-shipping.mjs
import fs from 'node:fs';
import path from 'node:path';
import { checker, BS, root } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args, raw = false) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (raw) return j;
  if (j.error || j.result?.isError) throw new Error(`${name}: ${JSON.stringify(j.error || j.result.content)}`);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const t = checker('shop-shipping');
const num = (s) => parseFloat(String(s).replace(/[^\d,.-]/g, '').replace(/\s/g, '').replace(',', '.'));
const CASE = 18; const PHONES = 19;
await mcp('products.save', { id: PHONES, manage_stock: true, stock: 20 });

function guest(extra = '') {
  let cookie = '';
  const head = () => [cookie, extra].filter(Boolean).join('; ');
  const send = async (p, body) => {
    const r = await fetch(`${BS.url}${p}`, { method: body ? 'POST' : 'GET', redirect: 'manual', headers: { origin: BS.url, ...(body ? { 'content-type': 'application/x-www-form-urlencoded' } : {}), ...(head() ? { cookie: head() } : {}) }, body: body ? new URLSearchParams(body) : undefined });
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
  const cart = async (p = '/cart/') => {
    const h = await (await req(p)).text();
    const rates = [...h.matchAll(/<input type="radio" name="shipping_method"[^>]*value="([^"]+)"([^>]*)><label[^>]*>([^<:]*)(?::\s*<span class="amount">([^<]+)<\/span>)?/g)].map((m) => ({ id: m[1], checked: m[2].includes('checked'), label: m[3].trim(), cost: m[4] ? num(m[4]) : 0 }));
    const total = num((h.match(/class="order-total"[\s\S]*?<span class="amount">([^<]+)<\/span>/) || [])[1]);
    return { h, rates, total, cod: h.includes('payment_method_cod') };
  };
  return { req, cart };
}

// Zones (created for this test, removed at the end; leftovers of a failed run go first).
for (const z of (await mcp('shipping.zones', {})).zones.filter((z) => String(z.name).startsWith('E2E'))) await mcp('shipping.delete_zone', { id: z.id });
const zOdesa = await mcp('shipping.save_zone', { name: 'E2E Odesa', sort: 1, regions: 'UA, 650*', methods: [{ method_id: 'flat_rate', settings: { title: 'Courier', cost: '10 + [qty] * 2' } }, { method_id: 'local_pickup', settings: { title: 'Local pickup', cost: '' } }] });
const zUa = await mcp('shipping.save_zone', { name: 'E2E Ukraine', sort: 2, regions: 'UA', methods: [{ method_id: 'flat_rate', settings: { title: 'Nova Poshta', cost: '[fee percent="10" min_fee="2"]' } }, { method_id: 'free_shipping', settings: { title: 'Free shipping', requires: 'either', min_amount: '200' } }] });
const restBefore = (await mcp('shipping.zones', {})).zones.find((z) => z.id === 0).methods;
await mcp('shipping.save_zone', { id: 0, methods: [...restBefore.map((m) => ({ instance_id: m.instance_id, method_id: m.method_id, enabled: m.enabled, settings: m.settings })), { method_id: 'flat_rate', settings: { title: 'International', cost: '25' } }] });
const bad = await mcp('shipping.save_zone', { id: zUa.id, methods: [{ method_id: 'flat_rate', settings: { cost: '10 + [weight]' } }] }, true);
t.ok(bad.result?.isError && JSON.stringify(bad.result.content).includes('unknown placeholder'), 'formula with an unknown token → refused (422)');

// 1. UA without postcode → zone "Ukraine": fee 10 % of 39.80 = 3.98; free shipping not reached.
const g = guest();
await g.req('/shop/cart/add', { product_id: CASE, quantity: 2 });
let c = await g.cart();
t.ok(c.rates.length === 1 && c.rates[0].label === 'Nova Poshta' && Math.abs(c.rates[0].cost - 3.98) < 0.001 && Math.abs(c.total - 43.78) < 0.001, `UA: ${JSON.stringify(c.rates)} total ${c.total}`);
// 2. Calculator: postcode 65012 → "Odesa": 10 + 2 × 2 = 14.00, local pickup.
await g.req('/shop/cart/shipping', { calc_shipping: '1', calc_shipping_country: 'UA', calc_shipping_postcode: '65012' });
c = await g.cart();
t.ok(c.rates.length === 2 && Math.abs(c.rates.find((r) => r.label === 'Courier')?.cost - 14) < 0.001 && c.rates[0].checked && Math.abs(c.total - 53.8) < 0.001, `Odesa 65012: ${c.rates.map((r) => `${r.label} ${r.cost}`).join(', ')}, total ${c.total}`);
const pickup = c.rates.find((r) => r.label === 'Local pickup').id;
await g.req('/shop/cart/shipping', { shipping_method: pickup });
c = await g.cart();
t.ok(c.rates.find((r) => r.id === pickup).checked && Math.abs(c.total - 39.8) < 0.001, `chosen local pickup → total ${c.total}`);
// 3. Rest of the world.
await g.req('/shop/cart/shipping', { calc_shipping: '1', calc_shipping_country: 'PL', calc_shipping_postcode: '' });
c = await g.cart();
t.ok(c.rates.some((r) => r.label === 'International' && Math.abs(r.cost - 25) < 0.001), `PL → rest of the world: ${c.rates.map((r) => `${r.label} ${r.cost}`).join(', ')}`);

// 4. Free shipping by minimum amount (200 EUR) in EUR and in UAH.
const big = guest();
await big.req('/shop/cart/add', { product_id: CASE, quantity: 2 });
await big.req('/shop/cart/add', { product_id: PHONES, quantity: 2 });
c = await big.cart();
t.ok(c.rates.some((r) => r.label === 'Free shipping'), `EUR 217.80 ≥ 200 → free shipping offered (${c.rates.map((r) => r.label).join(', ')})`);
const bigUah = guest('bs_currency=UAH');
await bigUah.req('/shop/cart/add', { product_id: CASE, quantity: 2 });
await bigUah.req('/shop/cart/add', { product_id: PHONES, quantity: 2 });
c = await bigUah.cart();
const smallUah = guest('bs_currency=UAH');
await smallUah.req('/shop/cart/add', { product_id: CASE, quantity: 2 });
const s2 = await smallUah.cart();
t.ok(c.rates.some((r) => r.label === 'Free shipping') && c.h.includes('₴') && !s2.rates.some((r) => r.label === 'Free shipping'), 'UAH: free shipping for the big cart only (minimum converted)');
// 5. Free shipping by coupon.
await mcp('coupons.save', { code: 'E2E-FREESHIP', discount_type: 'fixed_cart', amount: '0', free_shipping: true });
await g.req('/shop/cart/shipping', { calc_shipping: '1', calc_shipping_country: 'UA', calc_shipping_postcode: '' });
await g.req('/shop/cart/coupon', { coupon_code: 'E2E-FREESHIP' });
c = await g.cart();
t.ok(c.rates.some((r) => r.label === 'Free shipping'), `free shipping coupon → ${c.rates.map((r) => r.label).join(', ')}`);
await g.req('/shop/cart/coupon', { remove_coupon: 'E2E-FREESHIP' });

// 6. COD only for local pickup; orders with their shipping line.
await mcp('settings.set', { group: 'shop_gateway_cod', key: 'enable_for_methods', value: ['local_pickup'] });
const o1 = guest();
await o1.req('/shop/cart/add', { product_id: CASE, quantity: 1 });
await o1.req('/shop/cart/shipping', { calc_shipping: '1', calc_shipping_country: 'UA', calc_shipping_postcode: '65012' });
let page = await o1.cart('/checkout/');
const courier = page.rates.find((r) => r.label === 'Courier').id;
const lp = page.rates.find((r) => r.label === 'Local pickup').id;
t.ok(page.rates.length === 2 && !page.cod, 'checkout with Courier chosen: no COD');
await o1.req('/shop/cart/shipping', { shipping_method: lp, from: 'checkout' });
page = await o1.cart('/checkout/');
t.ok(page.cod, 'checkout with Local pickup: COD offered');
const billing = { billing_first_name: 'Petro', billing_last_name: 'Bondar', billing_country: 'UA', billing_address_1: 'Deribasivska 1', billing_city: 'Odesa', billing_postcode: '65012', billing_phone: '+380480000000', billing_email: 'petro@example.com' };
let r = await o1.req('/shop/checkout', { ...billing, payment_method: 'bacs', shipping_method: courier });
let oid = Number(new URL(r.headers.get('location')).searchParams.get('order-received'));
let o = await mcp('orders.get', { id: oid });
const ship = o.items.find((i) => i.name === 'Courier');
t.ok(ship && Math.abs(Number(ship.total) - 12) < 0.001 && Math.abs(Number(o.total) - 31.9) < 0.001, `order #${oid}: Courier 10 + 1 × 2 = ${ship?.total}, total ${o.total}`);
const o2 = guest();
await o2.req('/shop/cart/add', { product_id: CASE, quantity: 1 });
r = await o2.req('/shop/checkout', { ...billing, payment_method: 'cod', shipping_method: courier });
t.ok(!(r.headers.get('location') || '').includes('order-received'), 'COD with Courier → refused');
r = await o2.req('/shop/checkout', { ...billing, payment_method: 'cod', shipping_method: lp });
oid = Number(new URL(r.headers.get('location')).searchParams.get('order-received'));
o = await mcp('orders.get', { id: oid });
t.ok(o.status === 'processing' && o.items.some((i) => i.name === 'Local pickup') && Math.abs(Number(o.total) - 19.9) < 0.001, `COD + local pickup → #${oid} ${o.status}, total ${o.total}`);

// Clean up: zones, the rest-of-world method, the COD setting.
await mcp('settings.set', { group: 'shop_gateway_cod', key: 'enable_for_methods', value: [] });
await mcp('shipping.delete_zone', { id: zOdesa.id });
await mcp('shipping.delete_zone', { id: zUa.id });
await mcp('shipping.save_zone', { id: 0, methods: restBefore.map((m) => ({ instance_id: m.instance_id, method_id: m.method_id, enabled: m.enabled, settings: m.settings })) });
await mcp('products.save', { id: PHONES, stock: 0 });
const left = (await mcp('shipping.zones', {})).zones;
t.ok(!left.some((z) => String(z.name).startsWith('E2E')) && left.find((z) => z.id === 0).methods.length === restBefore.length, 'zones cleaned up');
t.done();
