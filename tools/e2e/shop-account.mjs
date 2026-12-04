// E2E (shop stage 6): order admin, refunds, My Account. A customer logs in on the site (staff accounts
// are refused there), orders, sees the order in My Account; another customer gets "Invalid order" for it,
// exactly like for a missing id; a partial refund with restock adds stock and mails "partially refunded",
// an amount over the rest is refused (422), the second refund sets "refunded"; addresses need a same-origin
// post; bulk "mark completed" adds one status change per order; the Orders screen filters and searches.
// usage: node tools/e2e/shop-account.mjs   (customers of .dev-credentials, products 18 and 19)
import fs from 'node:fs';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { start, checker, sleep, BS, root, DB } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args, raw = false) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (raw) return j;
  if (j.error || j.result?.isError) throw new Error(`${name}: ${JSON.stringify(j.error || j.result.content)}`);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const sql = (q) => execSync(`docker exec ${DB.container} mariadb ${DB.args} -N -e "${q}"`, { env: { ...process.env, MSYS_NO_PATHCONV: '1' } }).toString().trim();
const t = checker('shop-account');
const CASE = 18; const PHONES = 19;
const stock = () => Number(sql(`SELECT v_int FROM bs_meta WHERE object_type='post' AND object_id=${PHONES} AND meta_key='stock' AND lang IS NULL`));
const lastMail = () => Number(sql('SELECT COALESCE(MAX(id),0) FROM bs_mail_queue'));
const mails = (since) => sql(`SELECT subject FROM bs_mail_queue WHERE id > ${since} ORDER BY id`).split('\n').filter(Boolean);
const account = `${BS.url}/my-account/`;
await mcp('products.save', { id: PHONES, manage_stock: true, stock: 5, sold_individually: false });

async function customerLogin(b, user, pass) {
  await b.go(account, 1500);
  await b.evaluate(`(() => { document.querySelector('#username').value = ${JSON.stringify(user)}; document.querySelector('#password').value = ${JSON.stringify(pass)}; document.querySelector('form.woocommerce-form-login').requestSubmit(); })()`);
  await sleep(2200);
}

// 1. Staff cannot log in on the site; the customer can.
const s = await start({ login: false });
await customerLogin(s, creds.ADMIN_USER, creds.ADMIN_PASSWORD);
t.ok(await s.evaluate(`location.search.includes('login=failed') && document.querySelector('.woocommerce-error')?.textContent.includes('incorrect')`), 'administrator refused by the site login (same message as a wrong password)');
s.close();
const a = await start({ login: false });
await customerLogin(a, creds.CUSTOMER_A_USER, creds.CUSTOMER_A_PASSWORD);
t.ok(await a.evaluate(`!!document.querySelector('.woocommerce-MyAccount-navigation') && document.querySelector('.woocommerce-MyAccount-content').textContent.includes('Hello')`), 'customer A logged in: dashboard');
t.ok(!(await a.evaluate(`document.documentElement.outerHTML.includes('${BS.admin}')`)), 'the admin address is not on the account page');

// 2. Saved billing address, then checkout prefilled.
await a.go(`${account}?view=edit-address&type=billing`, 1500);
await a.evaluate(`(() => { const v = { billing_first_name: 'Olena', billing_last_name: 'Koval', billing_country: 'UA', billing_address_1: 'Khreshchatyk 2', billing_city: 'Kyiv', billing_postcode: '01001', billing_phone: '+380441234567', billing_email: 'olena@example.com' }; for (const [k, x] of Object.entries(v)) document.querySelector('[name=' + k + ']').value = x; document.querySelector('[name=save_address]').click(); })()`);
await sleep(2000);
t.ok(await a.evaluate(`document.querySelector('.woocommerce-message')?.textContent.includes('Address changed successfully') && document.body.textContent.includes('Khreshchatyk 2')`), 'billing address saved');
const cross = await fetch(`${BS.url}/shop/account/address`, { method: 'POST', redirect: 'manual', headers: { 'content-type': 'application/x-www-form-urlencoded', origin: 'https://evil.example' }, body: 'type=billing&billing_first_name=X' });
t.ok(cross.status === 403, `cross-origin address change → ${cross.status}`);
for (const [p, q] of [[PHONES, 2], [CASE, 1]]) {
  await a.go(`${BS.url}/?p=${p}`, 1500);
  await a.evaluate(`(() => { const q = document.querySelector('form.cart input.qty'); if (q) q.value = '${q}'; document.querySelector('form.cart').requestSubmit(); })()`);
  await sleep(2000);
}
await a.go(`${BS.url}/checkout/`, 2000);
t.ok(await a.evaluate(`document.querySelector('#billing_address_1').value === 'Khreshchatyk 2'`), 'checkout prefilled from the saved address');
await a.evaluate(`document.querySelector('#payment_method_cheque').checked = true; document.querySelector('#place_order').click()`);
await sleep(3000);
const orderId = Number(new URL(await a.evaluate('location.href')).searchParams.get('order-received'));
let o = await mcp('orders.get', { id: orderId });
t.ok(orderId > 0 && o.status === 'on-hold' && stock() === 3, `customer order #${orderId}: ${o.status}, headphones stock ${stock()}`);

// 3. My Account: orders list and the order view.
await a.go(`${account}?view=orders`, 1500);
t.ok(await a.evaluate(`[...document.querySelectorAll('.woocommerce-orders-table__cell-order-number a')].some((x) => x.textContent.trim() === '#${orderId}')`), 'order in My Account > Orders');
await a.go(`${account}?view=view-order&order=${orderId}`, 1500);
t.ok(await a.evaluate(`document.querySelector('.order-number')?.textContent === '${orderId}' && document.querySelectorAll('.order_item').length === 2`), 'view-order shows the order');

// 4. Customer B: someone else's order = a missing order.
const bb = await start({ login: false });
await customerLogin(bb, creds.CUSTOMER_B_USER, creds.CUSTOMER_B_PASSWORD);
await bb.go(`${account}?view=view-order&order=${orderId}`, 1500);
const theirs = await bb.evaluate(`document.querySelector('.woocommerce-MyAccount-content').innerHTML`);
await bb.go(`${account}?view=view-order&order=999999`, 1500);
const missing = await bb.evaluate(`document.querySelector('.woocommerce-MyAccount-content').innerHTML`);
t.ok(theirs === missing && theirs.includes('Invalid order') && !theirs.includes('Khreshchatyk'), 'customer B: A\'s order answers exactly like a missing one');
bb.close();

// 5. Refunds on the admin Orders screen.
const adm = await start();
await adm.go(`plugin?page=shop-orders&action=edit&id=${orderId}`, 2000);
t.ok(await adm.evaluate(`document.querySelectorAll('#order_line_items tr.item').length === 2 && !!document.querySelector('#do-manual-refund')`), 'admin order edit: 2 items, refund box');
let mark = lastMail();
await adm.evaluate(`(() => { const rows = [...document.querySelectorAll('.refund-items tbody tr')]; const r = rows.find((tr) => tr.textContent.includes('Echo')); r.querySelector('input[type=number]').value = '1'; document.querySelector('#refund_reason').value = 'Damaged box'; document.querySelector('#do-manual-refund').click(); })()`);
await sleep(2500);
o = await mcp('orders.get', { id: orderId });
const refunds = Number(sql(`SELECT COUNT(*) FROM bsp_shop_refunds WHERE order_id=${orderId}`));
t.ok(stock() === 4 && refunds === 1 && o.status === 'on-hold', `partial refund 1 of 2 with restock: stock ${stock()}, ${refunds} refund row, status ${o.status}`);
t.ok(mails(mark).some((x) => x.includes('partially refunded')) && o.notes.some((n) => n.note.includes('Refunded') && n.note.includes('Damaged box')), 'mail "partially refunded" + note');
const over = await mcp('orders.refund', { id: orderId, amount: '1000.00' }, true);
t.ok(over.result?.isError && JSON.stringify(over.result.content).includes('Invalid refund amount'), 'refund over the rest → 422');
mark = lastMail();
const items = (await mcp('orders.get', { id: orderId })).items;
const rest = await mcp('orders.refund', { id: orderId, lines: items.map((i) => ({ item_id: i.id, qty: i.name.includes('Echo') ? 1 : 1 })), reason: 'Customer returned the rest', restock: true });
o = await mcp('orders.get', { id: orderId });
t.ok(rest.status === 'refunded' && o.status === 'refunded' && Number(rest.remaining) === 0 && stock() === 5, `second refund for the rest → ${o.status}, stock ${stock()}`);
t.ok(mails(mark).some((x) => x.includes('has been refunded')), 'mail "has been refunded"');
a.go(`${account}?view=view-order&order=${orderId}`, 1500);
await sleep(1600);
t.ok(await a.evaluate(`document.querySelector('.order-status')?.textContent === 'Refunded' && document.body.textContent.includes('Refund:')`), 'customer sees Refunded with the refund line');

// 6. Bulk "mark completed": one status change per order.
const g = async () => {
  const r0 = await fetch(`${BS.url}/shop/cart/add`, { method: 'POST', redirect: 'manual', headers: { 'content-type': 'application/x-www-form-urlencoded', origin: BS.url }, body: `product_id=${CASE}&quantity=1` });
  const cookie = (r0.headers.get('set-cookie') || '').match(/bs_visitor=[0-9a-f]{64}/)[0];
  const r = await fetch(`${BS.url}/shop/checkout`, { method: 'POST', redirect: 'manual', headers: { 'content-type': 'application/x-www-form-urlencoded', origin: BS.url, cookie }, body: new URLSearchParams({ billing_first_name: 'Bulk', billing_last_name: 'Test', billing_country: 'UA', billing_address_1: 'Street 1', billing_city: 'Lviv', billing_postcode: '79000', billing_phone: '+380321', billing_email: 'bulk@example.com', payment_method: 'bacs' }) });
  return Number(new URL(r.headers.get('location')).searchParams.get('order-received'));
};
const ids = [await g(), await g()];
await adm.go('plugin?page=shop-orders&status=on-hold', 2000);
t.ok(await adm.evaluate(`document.querySelector('.subsubsub .current')?.textContent.includes('On hold') && ${JSON.stringify(ids)}.every((id) => !!document.querySelector('#order-' + id))`), 'Orders screen: On hold view lists the new orders');
await adm.evaluate(`(() => { for (const id of ${JSON.stringify(ids)}) document.querySelector('#cb-select-' + id).checked = true; document.querySelector('#bulk-action-selector-top').value = 'mark_completed'; document.querySelector('#doaction').click(); })()`);
await sleep(2500);
const notesOk = (await Promise.all(ids.map((id) => mcp('orders.get', { id })))).every((x) => x.status === 'completed' && x.notes.filter((n) => n.note.includes('bulk edit')).length === 1);
t.ok(notesOk, `bulk mark completed: ${ids.join(', ')} completed, one bulk note each`);
await adm.go('plugin?page=shop-orders&s=bulk%40example.com', 2000);
t.ok(await adm.evaluate(`${JSON.stringify(ids)}.every((id) => !!document.querySelector('#order-' + id)) && !document.querySelector('#order-${orderId}')`), 'search by billing email');

// 7. Account details: display name.
await a.go(`${account}?view=edit-account`, 1500);
await a.evaluate(`document.querySelector('#account_first_name').value = 'Olena'; document.querySelector('#account_last_name').value = 'Koval'; document.querySelector('#account_display_name').value = 'Olena K.'; document.querySelector('[name=save_account_details]').click()`);
await sleep(2000);
t.ok(await a.evaluate(`document.querySelector('.woocommerce-message')?.textContent.includes('Account details changed successfully')`), 'account details saved');
t.ok((await a.evaluate('window.__errs.length')) === 0 && (await adm.evaluate('window.__errs.length')) === 0, 'no JS errors');
// Log out on the site.
await a.go(account, 1200);
await a.evaluate(`document.querySelector('.woocommerce-MyAccount-navigation-link--customer-logout button').click()`);
await sleep(1800);
t.ok(await a.evaluate(`!!document.querySelector('form.woocommerce-form-login') && document.body.textContent.includes('logged out')`), 'log out → login form');
a.close();
adm.close();
await mcp('products.save', { id: PHONES, stock: 0 });
t.done();
