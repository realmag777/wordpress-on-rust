// E2E (shop stage 4): the cart. Catalog views set no cookie; the first add sets bs_visitor; adding the same
// product twice merges the line; a variation line shows its attributes; quantities update, a line is removed
// and restored (Undo); sold individually, out of stock and the stock limit give WooCommerce messages; a
// forged price is ignored; a cross-origin post is refused; ajax add returns the count; an expired session
// is cleaned by the cron job; login merges the guest cart into the user's cart.
// usage: node tools/e2e/shop-cart.mjs   (needs the demo T-shirt of shop-variable.mjs and products 18, 19)
import fs from 'node:fs';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { start, checker, sleep, BS, root, loginCookies, DB } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.error || j.result?.isError) throw new Error(`${name}: ${JSON.stringify(j.error || j.result.content)}`);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const sql = (q) => execSync(`docker exec ${DB.container} mariadb ${DB.args} -N -e "${q}"`, { env: { ...process.env, MSYS_NO_PATHCONV: '1' } }).toString().trim();
const t = checker('shop-cart');
const num = (s) => parseFloat(String(s).replace(/[^\d,.]/g, '').replace(',', '.'));
const CASE = 18; const PHONES = 19;
const caseUrl = `${BS.url}/product/chehol-dlya-nova-x/`;

// No cookie for catalog views.
for (const u of [`${BS.url}/shop/`, caseUrl, `${BS.url}/cart/`]) {
  const r = await fetch(u);
  t.ok(!(r.headers.get('set-cookie') || '').includes('bs_visitor'), `no bs_visitor cookie on ${u.replace(BS.url, '')}`);
}

const b = await start({ login: false });
const cookies = async () => (await b.send('Network.getCookies', { urls: [BS.url] })).result.cookies;
const submitForm = async (sel) => { await b.evaluate(`document.querySelector('${sel}').requestSubmit()`); await sleep(2200); };

// 1. Add the case twice from its product page: one line, quantity 2, notice, header count.
await b.go(caseUrl, 1800);
await submitForm('form.cart');
t.ok((await cookies()).some((c) => c.name === 'bs_visitor' && c.httpOnly), 'first add sets the HttpOnly bs_visitor cookie');
t.ok(await b.evaluate(`!!document.querySelector('.woocommerce-message') && document.querySelector('.woocommerce-message').textContent.includes('has been added to your cart')`), 'success notice after add');
t.ok(await b.evaluate(`document.querySelector('.cart-contents .count').textContent.trim() === '1'`), 'header count 1');
await submitForm('form.cart');
// 2. A variation: Red / L of the T-shirt.
await b.go(`${BS.url}/product/classic-t-shirt/`, 1800);
await b.evaluate(`(() => { const f = document.querySelector('form.variations_form'); for (const [n, v] of [['attribute_pa_color', 'red'], ['attribute_pa_size', 'l']]) { const s = f.querySelector('[name=' + n + ']'); s.value = v; s.dispatchEvent(new Event('change', { bubbles: true })); } })()`);
await submitForm('form.variations_form');
await b.go(`${BS.url}/cart/`, 1800);
let cart = await b.evaluate(`({ rows: [...document.querySelectorAll('tr.cart_item')].map((tr) => ({ name: tr.querySelector('.product-name').textContent.trim(), qty: tr.querySelector('input.qty')?.value, sub: tr.querySelector('.product-subtotal').textContent.trim() })), total: document.querySelector('.order-total .amount')?.textContent.trim() })`);
const caseRow = cart.rows.find((r) => r.name.includes('Nova X'));
const teeRow = cart.rows.find((r) => r.name.includes('Classic T-shirt'));
t.ok(cart.rows.length === 2 && caseRow?.qty === '2', `same product twice → one line ×2: ${JSON.stringify(cart.rows)}`);
t.ok(teeRow && /Color: Red/.test(teeRow.name) && /Size: L/.test(teeRow.name), `variation line with attributes: ${teeRow?.name}`);
const expected = 2 * 19.9 + 22;
t.ok(Math.abs(num(cart.total) - expected) < 0.005, `total ${cart.total} = 2 × 19.90 + 22.00`);

// 3. Update the quantity, remove, undo.
await b.evaluate(`(() => { const q = [...document.querySelectorAll('tr.cart_item')].find((tr) => tr.textContent.includes('Nova X')).querySelector('input.qty'); q.value = '3'; document.querySelector('[name=update_cart]').click(); })()`);
await sleep(2200);
cart = await b.evaluate(`({ total: document.querySelector('.order-total .amount')?.textContent.trim(), msg: document.querySelector('.woocommerce-message')?.textContent })`);
t.ok(Math.abs(num(cart.total) - (3 * 19.9 + 22)) < 0.005 && /Cart updated/.test(cart.msg || ''), `update quantity → ${cart.total}`);
await b.evaluate(`[...document.querySelectorAll('tr.cart_item')].find((tr) => tr.textContent.includes('Classic T-shirt')).querySelector('button.remove').click()`);
await sleep(2200);
t.ok(await b.evaluate(`document.querySelectorAll('tr.cart_item').length === 1 && document.querySelector('.woocommerce-message').textContent.includes('removed') && !!document.querySelector('.restore-item')`), 'remove → notice with Undo');
await b.evaluate(`document.querySelector('.restore-item').click()`);
await sleep(2200);
t.ok(await b.evaluate(`document.querySelectorAll('tr.cart_item').length === 2`), 'Undo restores the line');

// 4. Validation messages. Products 19 (managed stock) gets 2 in stock, then sold individually.
const visitor = (await cookies()).find((c) => c.name === 'bs_visitor').value;
const post = (p, body, extra = {}) => fetch(`${BS.url}${p}`, { method: 'POST', redirect: 'manual', headers: { 'content-type': 'application/x-www-form-urlencoded', origin: BS.url, cookie: `bs_visitor=${visitor}`, ...extra }, body: new URLSearchParams(body) });
const lastNotice = async () => { await b.go(`${BS.url}/cart/`, 1500); return b.evaluate(`[...document.querySelectorAll('.woocommerce-error, .woocommerce-message')].map((n) => n.textContent.trim()).join(' | ')`); };
await mcp('products.save', { id: PHONES, manage_stock: true, stock: 2 });
await post('/shop/cart/add', { product_id: PHONES, quantity: 3 });
t.ok(/not enough stock \(2 remaining\)/.test(await lastNotice()), 'more than stock → WooCommerce message');
await mcp('products.save', { id: PHONES, stock: 0 });
await post('/shop/cart/add', { product_id: PHONES, quantity: 1 });
t.ok(/because the product is out of stock/.test(await lastNotice()), 'out of stock → message');
await mcp('products.save', { id: PHONES, stock: 5, sold_individually: true });
await post('/shop/cart/add', { product_id: PHONES, quantity: 4 });
await post('/shop/cart/add', { product_id: PHONES, quantity: 1 });
const n4 = await lastNotice();
t.ok(/You cannot add another/.test(n4), `sold individually: second add refused (${n4.slice(0, 80)})`);
t.ok(await b.evaluate(`[...document.querySelectorAll('tr.cart_item')].some((tr) => tr.textContent.includes('Echo') && tr.querySelector('.product-quantity').textContent.trim().startsWith('1'))`), 'sold individually line stays at 1');
await mcp('products.save', { id: PHONES, stock: 0, sold_individually: false });

// 5. A forged price is ignored; cross-origin is refused; ajax answers JSON.
const before = await b.evaluate(`document.querySelector('.order-total .amount').textContent.trim()`);
await post('/shop/cart/add', { product_id: CASE, quantity: 1, price: '0.01', line_total: '0.01' });
await b.go(`${BS.url}/cart/`, 1500);
const after = await b.evaluate(`document.querySelector('.order-total .amount').textContent.trim()`);
t.ok(Math.abs(num(after) - num(before) - 19.9) < 0.005, `forged price ignored: ${before} → ${after} (+19.90)`);
const evil = await post('/shop/cart/add', { product_id: CASE, quantity: 1 }, { origin: 'https://evil.example' });
t.ok(evil.status === 403, `cross-origin add → ${evil.status}`);
const ajax = await (await post('/shop/cart/add', { product_id: CASE, quantity: 1, ajax: '1' }, { accept: 'application/json' })).json();
t.ok(ajax.ok === true && ajax.count >= 6 && /added to your cart/.test(ajax.message), `ajax add: ${JSON.stringify({ ok: ajax.ok, count: ajax.count })}`);
const frag = await (await fetch(`${BS.url}/shop/cart/fragment`, { headers: { cookie: `bs_visitor=${visitor}` } })).json();
t.ok(frag.count === ajax.count, `fragment count ${frag.count}`);
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);

// 6. Login merges the guest cart into the user's cart.
const guestCount = frag.count;
for (const c of await loginCookies()) await b.send('Network.setCookie', c);
await b.go(`${BS.url}/cart/`, 2000);
const userCount = await b.evaluate(`[...document.querySelectorAll('tr.cart_item input.qty, tr.cart_item .product-quantity')].length`);
t.ok(userCount >= 2 && sql(`SELECT COUNT(*) FROM bsp_shop_sessions WHERE session_key='v:${visitor}'`) === '0', `login merged the guest cart (${guestCount} items), guest row gone`);
// Empty the user's cart again (the admin account is shared with other tests).
sql(`DELETE FROM bsp_shop_sessions WHERE session_key LIKE 'u:%'`);
b.close();

// 7. An expired guest session is removed by the cleanup job.
const g = await fetch(`${BS.url}/shop/cart/add`, { method: 'POST', redirect: 'manual', headers: { 'content-type': 'application/x-www-form-urlencoded', origin: BS.url }, body: new URLSearchParams({ product_id: CASE, quantity: 1 }) });
const gid = (g.headers.get('set-cookie') || '').match(/bs_visitor=([0-9a-f]{64})/)?.[1];
t.ok(!!gid && g.status === 303, `guest add without a cookie: ${g.status}, cookie set`);
sql(`UPDATE bsp_shop_sessions SET expires_at = NOW() - INTERVAL 1 HOUR WHERE session_key='v:${gid}'`);
const expiredCart = await (await fetch(`${BS.url}/shop/cart/fragment`, { headers: { cookie: `bs_visitor=${gid}` } })).json();
await mcp('cron.run', { job: 'shop.cleanup_sessions' });
t.ok(expiredCart.count === 0 && sql(`SELECT COUNT(*) FROM bsp_shop_sessions WHERE session_key='v:${gid}'`) === '0', 'expired session: empty cart, deleted by cleanup_sessions');
t.done();
