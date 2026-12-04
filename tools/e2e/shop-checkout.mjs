// E2E (shop stage 5): checkout. A guest pays by cheque → on-hold, stock reduced once, admin + customer
// mails queued, thank-you page with the instructions; COD → processing; two concurrent checkouts for the
// last unit → exactly one order; status set twice reduces stock once, cancel restores it; order-received
// without the key is refused, another visitor needs the billing email; order total = sum of its items;
// an unpaid pending order is cancelled by the cron job and its stock released.
// usage: node tools/e2e/shop-checkout.mjs   (products 18 = unmanaged case, 19 = managed headphones)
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
const t = checker('shop-checkout');
const CASE = 18; const PHONES = 19;
const stock = () => Number(sql(`SELECT v_int FROM bs_meta WHERE object_type='post' AND object_id=${PHONES} AND meta_key='stock' AND lang IS NULL`));
const mails = (since) => sql(`SELECT subject FROM bs_mail_queue WHERE id > ${since} ORDER BY id`).split('\n').filter(Boolean);
const lastMail = () => Number(sql('SELECT COALESCE(MAX(id),0) FROM bs_mail_queue'));
const billing = (email) => ({ billing_first_name: 'Olena', billing_last_name: 'Koval', billing_country: 'UA', billing_address_1: 'Khreshchatyk 1', billing_city: 'Kyiv', billing_postcode: '01001', billing_phone: '+380 44 123 4567', billing_email: email });

// A guest session over plain HTTP (same origin), cookie kept by hand.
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
  return { req, get cookie() { return cookie; } };
}

await mcp('products.save', { id: PHONES, manage_stock: true, stock: 3, sold_individually: false });

// 1. Cheque checkout in the browser: form, thank-you page.
const b = await start({ login: false });
await b.go(`${BS.url}/product/chehol-dlya-nova-x/`, 1800);
await b.evaluate(`document.querySelector('form.cart').requestSubmit()`);
await sleep(2000);
await b.go(`${BS.url}/product/naushniki-echo/`, 1800);
await b.evaluate(`document.querySelector('form.cart').requestSubmit()`);
await sleep(2000);
await b.go(`${BS.url}/checkout/`, 2000);
t.ok(await b.evaluate(`!!document.querySelector('form.checkout #billing_first_name') && document.querySelectorAll('.wc_payment_methods input[name=payment_method]').length === 3`), 'checkout form with billing fields and 3 offline gateways');
// Empty submit → WooCommerce errors, form kept.
await b.evaluate(`document.querySelector('#place_order').click()`);
await sleep(2200);
t.ok(await b.evaluate(`document.querySelector('.woocommerce-error')?.textContent.includes('Billing First name is a required field')`), 'missing fields → "is a required field"');
const mark = lastMail();
await b.evaluate(`(() => { const v = ${JSON.stringify(billing('olena@example.com'))}; for (const [k, x] of Object.entries(v)) document.querySelector('[name=' + k + ']').value = x; document.querySelector('#payment_method_cheque').checked = true; document.querySelector('#place_order').click(); })()`);
await sleep(3000);
const url = await b.evaluate('location.href');
const orderId = Number(new URL(url).searchParams.get('order-received'));
const key = new URL(url).searchParams.get('key');
t.ok(orderId > 0 && /^bso_[0-9a-f]{24}$/.test(key || ''), `order placed: #${orderId}`);
t.ok(await b.evaluate(`document.querySelector('.woocommerce-thankyou-order-received')?.textContent.includes('Thank you. Your order has been received.') && document.querySelector('.gateway-instructions')?.textContent.includes('Please send a check')`), 'thank-you page with the cheque instructions');
let o = await mcp('orders.get', { id: orderId });
t.ok(o.status === 'on-hold' && o.payment_method === 'cheque' && o.stock_reduced, `cheque → ${o.status}, stock reduced`);
t.ok(stock() === 2, `headphones stock 3 → ${stock()}`);
const sum = o.items.reduce((s, i) => s + Number(i.total), 0);
t.ok(Math.abs(sum - Number(o.total)) < 0.001 && Math.abs(Number(o.total) - (19.9 + 89)) < 0.001, `total ${o.total} = sum of items ${sum.toFixed(2)}`);
const m1 = mails(mark);
t.ok(m1.some((s) => s.includes(`New order #${orderId}`)) && m1.some((s) => s.includes('order has been received')), `mails: ${m1.join(' | ')}`);
t.ok(await b.evaluate(`document.querySelector('.cart-contents .count').textContent.trim() === '0'`), 'cart emptied');
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors');

// 2. Status twice to processing → stock once; cancel → back.
await mcp('orders.set_status', { id: orderId, status: 'processing' });
await mcp('orders.set_status', { id: orderId, status: 'completed' });
await mcp('orders.set_status', { id: orderId, status: 'processing' });
t.ok(stock() === 2, `on-hold → processing → completed → processing: stock still ${stock()}`);
await mcp('orders.set_status', { id: orderId, status: 'cancelled' });
t.ok(stock() === 3 && !(await mcp('orders.get', { id: orderId })).stock_reduced, `cancelled → stock restored to ${stock()}`);

// 3. Order-received access: no key, other visitor, email check.
const bad = await (await fetch(`${BS.url}/checkout/?order-received=${orderId}`)).text();
t.ok(bad.includes('this order is invalid') && !bad.includes('Khreshchatyk'), 'order-received without key → refused, no address shown');
const other = guest();
await other.req('/shop/cart/add', { product_id: CASE, quantity: 1 });
const otherPage = await (await fetch(`${BS.url}/checkout/?order-received=${orderId}&key=${key}`, { headers: { cookie: other.cookie } })).text();
t.ok(otherPage.includes('verify the email address') && !otherPage.includes('Khreshchatyk'), 'another visitor with the key → email form');
await other.req('/shop/order/verify-email', { order_id: orderId, key, email: 'wrong@example.com' });
const wrong = await (await fetch(`${BS.url}/checkout/?order-received=${orderId}&key=${key}`, { headers: { cookie: other.cookie } })).text();
t.ok(wrong.includes('unable to verify') && !wrong.includes('Khreshchatyk'), 'wrong email → refused');
await other.req('/shop/order/verify-email', { order_id: orderId, key, email: 'OLENA@example.com' });
const ok = await (await fetch(`${BS.url}/checkout/?order-received=${orderId}&key=${key}`, { headers: { cookie: other.cookie } })).text();
t.ok(ok.includes('Khreshchatyk') && ok.includes('Order number'), 'billing email (any case) → order shown');

// 4. COD → processing.
const g = guest();
await g.req('/shop/cart/add', { product_id: CASE, quantity: 2 });
let r = await g.req('/shop/checkout', { ...billing('cod@example.com'), payment_method: 'cod' });
const codId = Number(new URL(r.headers.get('location')).searchParams.get('order-received'));
t.ok(codId > 0 && (await mcp('orders.get', { id: codId })).status === 'processing', `COD → processing (#${codId})`);

// 5. Two concurrent checkouts for the last unit.
await mcp('products.save', { id: PHONES, stock: 1 });
const g1 = guest(); const g2 = guest();
await g1.req('/shop/cart/add', { product_id: PHONES, quantity: 1 });
await g2.req('/shop/cart/add', { product_id: PHONES, quantity: 1 });
const [r1, r2] = await Promise.all([g1.req('/shop/checkout', { ...billing('a@example.com'), payment_method: 'bacs' }), g2.req('/shop/checkout', { ...billing('b@example.com'), payment_method: 'bacs' })]);
const placed = [r1, r2].filter((x) => (x.headers.get('location') || '').includes('order-received='));
t.ok(placed.length === 1 && stock() === 0, `last unit: ${placed.length} order placed, stock ${stock()}`);
const loser = [g1, g2][[r1, r2].findIndex((x) => !(x.headers.get('location') || '').includes('order-received='))];
const loserPage = await (await fetch(`${BS.url}/checkout/`, { headers: { cookie: loser.cookie } })).text();
t.ok(/do not have enough .*in stock/.test(loserPage), 'the other buyer gets "not enough in stock"');
const lastId = Number(new URL(placed[0].headers.get('location')).searchParams.get('order-received'));

// 6. Unpaid pending order cancelled by the cron job (made pending 2 hours ago).
sql(`UPDATE bs_meta SET v_string='pending' WHERE object_type='post' AND object_id=${lastId} AND meta_key='order_status'`);
sql(`UPDATE bs_posts SET created = NOW() - INTERVAL 2 HOUR WHERE id=${lastId}`);
await mcp('cron.run', { job: 'shop.cancel_unpaid' });
o = await mcp('orders.get', { id: lastId });
t.ok(o.status === 'cancelled' && stock() === 1 && o.notes.some((n) => n.note.includes('time limit reached')), `unpaid pending → ${o.status}, stock released to ${stock()}`);

// Restore the demo product.
await mcp('products.save', { id: PHONES, stock: 0 });
b.close();
t.done();
