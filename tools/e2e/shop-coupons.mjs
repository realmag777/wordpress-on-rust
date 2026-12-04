// E2E (shop stage 7): coupons on a 3-line cart (case 19.90 × 2, headphones 89.00, T-shirt Red/L 22.00 =
// 150.80): percent 10 % = 15.08 (per line, half-down), fixed cart 10.00 split by weight, fixed product
// 3.00 × qty = 12.00, sequential vs not; WooCommerce messages (unknown, expired, minimum spend, not yours,
// usage limit, individual use); usage limit 1 with two simultaneous checkouts → one order; the apply
// route is rate limited (429); the order stores coupon lines and the discounted total; cancel gives the
// use back.  usage: node tools/e2e/shop-coupons.mjs
import fs from 'node:fs';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { checker, BS, root, DB } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.error || j.result?.isError) throw new Error(`${name}: ${JSON.stringify(j.error || j.result.content)}`);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const sql = (q) => execSync(`docker exec ${DB.container} mariadb ${DB.args} -N -e "${q}"`, { env: { ...process.env, MSYS_NO_PATHCONV: '1' } }).toString().trim();
const t = checker('shop-coupons');
const num = (s) => parseFloat(String(s).replace(/[^\d,.-]/g, '').replace(',', '.'));
const CASE = 18; const PHONES = 19;
const tee = Number(sql(`SELECT id FROM bs_posts WHERE type='product' AND slug='classic-t-shirt'`));
const billing = (email) => ({ billing_first_name: 'Iryna', billing_last_name: 'Shevchenko', billing_country: 'UA', billing_address_1: 'Sadova 3', billing_city: 'Odesa', billing_postcode: '65000', billing_phone: '+380482000000', billing_email: email });
await mcp('products.save', { id: PHONES, manage_stock: true, stock: 20, sold_individually: false });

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
  const page = async (p) => (await req(p)).text();
  const totals = async () => {
    const h = await page('/cart/');
    const pick = (cls) => (h.match(new RegExp(`class="${cls}"[\\s\\S]*?<span class="amount">([^<]+)</span>`)) || [])[1];
    const coupons = [...h.matchAll(/class="cart-discount coupon-([a-z0-9-]+)"[\s\S]*?<span class="amount">([^<]+)<\/span>/g)].map((m) => [m[1], num(m[2])]);
    const notices = [...h.matchAll(/class="woocommerce-(?:error|message)"[^>]*>([\s\S]*?)<\/div>/g)].map((m) => m[1].replace(/<[^>]+>/g, '').trim());
    return { subtotal: num(pick('cart-subtotal')), total: num(pick('order-total')), coupons, notices };
  };
  return { req, page, totals, get cookie() { return cookie; } };
}
async function fill(g) {
  await g.req('/shop/cart/add', { product_id: CASE, quantity: 2 });
  await g.req('/shop/cart/add', { product_id: PHONES, quantity: 1 });
  await g.req('/shop/cart/add', { product_id: tee, attribute_pa_color: 'red', attribute_pa_size: 'l', quantity: 1 });
}
const apply = (g, code) => g.req('/shop/cart/coupon', { coupon_code: code });

// Coupons (idempotent by code).
const coupon = (c) => mcp('coupons.save', c);
await coupon({ code: 'E2E-P10', discount_type: 'percent', amount: '10' });
await coupon({ code: 'E2E-F10', discount_type: 'fixed_cart', amount: '10' });
await coupon({ code: 'E2E-FP3', discount_type: 'fixed_product', amount: '3' });
await coupon({ code: 'E2E-OLD', discount_type: 'percent', amount: '5', date_expires: '2020-01-01 00:00:00' });
await coupon({ code: 'E2E-MIN', discount_type: 'percent', amount: '5', minimum_amount: '500' });
await coupon({ code: 'E2E-MINE', discount_type: 'percent', amount: '5', email_restrictions: ['*@example.com'] });
await coupon({ code: 'E2E-SOLO', discount_type: 'percent', amount: '5', individual_use: true });
const once = await coupon({ code: `E2E-ONCE-${Date.now().toString(36)}`, discount_type: 'fixed_cart', amount: '5', usage_limit: 1 });

// 1. Totals of each type.
let g = guest();
await fill(g);
let tt = await g.totals();
t.ok(Math.abs(tt.subtotal - 150.8) < 0.001, `subtotal ${tt.subtotal}`);
await apply(g, 'e2e-p10');
tt = await g.totals();
t.ok(tt.coupons.length === 1 && Math.abs(tt.coupons[0][1] - 15.08) < 0.001 && Math.abs(tt.total - 135.72) < 0.001, `percent 10 % (code in lower case): −${tt.coupons[0]?.[1]} → ${tt.total}`);
await g.req('/shop/cart/coupon', { remove_coupon: 'e2e-p10' });
await apply(g, 'E2E-F10');
tt = await g.totals();
t.ok(Math.abs(tt.coupons[0]?.[1] - 10) < 0.001 && Math.abs(tt.total - 140.8) < 0.001, `fixed cart 10.00 → ${tt.total}`);
await g.req('/shop/cart/coupon', { remove_coupon: 'E2E-F10' });
await apply(g, 'E2E-FP3');
tt = await g.totals();
t.ok(Math.abs(tt.coupons[0]?.[1] - 12) < 0.001 && Math.abs(tt.total - 138.8) < 0.001, `fixed product 3.00 × 4 items → −${tt.coupons[0]?.[1]}`);
await g.req('/shop/cart/coupon', { remove_coupon: 'E2E-FP3' });

// 2. Sequential: F10 first, then P10 — off: P10 on the full price, on: on what is left.
await apply(g, 'E2E-F10');
await apply(g, 'E2E-P10');
tt = await g.totals();
const off = tt.coupons.reduce((s, c) => s + c[1], 0);
await mcp('settings.set', { group: 'shop_general', key: 'calc_discounts_sequentially', value: true });
tt = await g.totals();
const on = tt.coupons.reduce((s, c) => s + c[1], 0);
await mcp('settings.set', { group: 'shop_general', key: 'calc_discounts_sequentially', value: false });
t.ok(Math.abs(off - 25.08) < 0.001 && Math.abs(on - 24.08) <= 0.02, `sequential off ${off.toFixed(2)} / on ${on.toFixed(2)}`);

// 3. Messages.
const msg = async (code) => { await apply(g, code); return (await g.totals()).notices.join(' | '); };
t.ok(/does not exist/.test(await msg('NO-SUCH-CODE')), 'unknown code → "does not exist"');
t.ok(/already applied/.test(await msg('E2E-P10')), 'same code twice → "already applied"');
t.ok(/has expired/.test(await msg('E2E-OLD')), 'expired → "This coupon has expired."');
t.ok(/minimum spend for this coupon is/.test(await msg('E2E-MIN')), 'minimum spend → message');
await apply(g, 'E2E-SOLO');
tt = await g.totals();
t.ok(tt.coupons.length === 1 && tt.coupons[0][0] === 'e2e-solo', `individual use replaces the other coupons: ${tt.coupons.map((c) => c[0]).join(',')}`);
t.ok(/cannot be used in conjunction/.test(await msg('E2E-P10')), 'another coupon next to an individual-use one → refused');
await g.req('/shop/cart/coupon', { remove_coupon: 'E2E-SOLO' });

// 4. Email restriction at checkout; then the order with coupon lines.
const h = guest();
await fill(h);
await apply(h, 'E2E-MINE');
let r = await h.req('/shop/checkout', { ...billing('iryna@other.org'), payment_method: 'bacs' });
t.ok(!(r.headers.get('location') || '').includes('order-received') && /is not yours/.test((await h.totals()).notices.join(' ')), 'email restriction: other address refused');
await h.req('/shop/cart/coupon', { remove_coupon: 'E2E-MINE' });
await apply(h, 'E2E-P10');
r = await h.req('/shop/checkout', { ...billing('iryna@example.com'), payment_method: 'bacs' });
const oid = Number(new URL(r.headers.get('location')).searchParams.get('order-received'));
const o = await mcp('orders.get', { id: oid });
const coupItems = o.items.filter((i) => i.name.toLowerCase() === 'e2e-p10');
t.ok(oid > 0 && Math.abs(Number(o.total) - 135.72) < 0.001 && coupItems.length === 1, `order #${oid}: total ${o.total} with the coupon line`);

// 5. Usage limit 1, two simultaneous checkouts.
const used = () => Number(sql(`SELECT COALESCE(v_int,0) FROM bs_meta WHERE object_type='post' AND object_id=${once.id} AND meta_key='usage_count'`) || 0);
const g1 = guest(); const g2 = guest();
await fill(g1); await fill(g2);
await apply(g1, once.code); await apply(g2, once.code);
const [r1, r2] = await Promise.all([g1.req('/shop/checkout', { ...billing('one@example.com'), payment_method: 'bacs' }), g2.req('/shop/checkout', { ...billing('two@example.com'), payment_method: 'bacs' })]);
const placed = [r1, r2].filter((x) => (x.headers.get('location') || '').includes('order-received='));
t.ok(placed.length === 1 && used() === 1, `usage limit 1: ${placed.length} order, usage_count ${used()}`);
const onceOrder = Number(new URL(placed[0].headers.get('location')).searchParams.get('order-received'));
await mcp('orders.set_status', { id: onceOrder, status: 'cancelled' });
t.ok(used() === 0, `cancel gives the use back: usage_count ${used()}`);

// 6. Rate limit of the apply route.
const z = guest();
await z.req('/shop/cart/add', { product_id: CASE, quantity: 1 });
const codes = [];
for (let i = 0; i < 12; i++) codes.push((await z.req('/shop/cart/coupon', { coupon_code: `X${i}` })).status);
t.ok(codes.includes(429), `apply rate limit: ${codes.join(',')}`);

await mcp('products.save', { id: PHONES, stock: 0 });
t.done();
