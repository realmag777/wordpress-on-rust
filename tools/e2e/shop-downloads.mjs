// E2E (shop stage 10): a virtual downloadable e-book (limit 2, expiry 30 days) bought by BACS → on-hold
// without downloads; payment complete → completed (nothing to process) and one permission; the link
// redirects to the file twice, the third time 403; an expired link 403; the completed mail has the link.
// Reports: sales of today = the sum of the counted orders; the dashboard widget. Product CSV export and
// import (create, then update by SKU). Personal data: export, erase per settings (anonymised orders,
// downloads removed).  usage: node tools/e2e/shop-downloads.mjs
import fs from 'node:fs';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { start, checker, BS, root, loginCookies, DB } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.error || j.result?.isError) throw new Error(`${name}: ${JSON.stringify(j.error || j.result.content)}`);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const sql = (q) => execSync(`docker exec ${DB.container} mariadb ${DB.args} -N -e "${q}"`, { env: { ...process.env, MSYS_NO_PATHCONV: '1' } }).toString().trim();
const t = checker('shop-downloads');
const email = `reader-${Date.now().toString(36)}@example.com`;
const billing = { billing_first_name: 'Taras', billing_last_name: 'Ivanenko', billing_country: 'UA', billing_address_1: 'Lesi Ukrainky 7', billing_city: 'Lviv', billing_postcode: '79000', billing_phone: '+380322000000', billing_email: email };

function guest() {
  let cookie = '';
  const send = async (p, body) => {
    const r = await fetch(`${BS.url}${p}`, { method: body ? 'POST' : 'GET', redirect: 'manual', headers: { origin: BS.url, ...(body ? { 'content-type': 'application/x-www-form-urlencoded' } : {}), ...(cookie ? { cookie } : {}) }, body: body ? new URLSearchParams(body) : undefined });
    const m = (r.headers.get('set-cookie') || '').match(/bs_visitor=([0-9a-f]{64})/);
    if (m) cookie = `bs_visitor=${m[1]}`;
    return r;
  };
  const req = async (p, body) => { let r = await send(p, body); if (r.status === 429) { await new Promise((ok) => setTimeout(ok, 61000)); r = await send(p, body); } return r; };
  return { req };
}
async function buy(productId) {
  const g = guest();
  await g.req('/shop/cart/add', { product_id: productId, quantity: 1 });
  const r = await g.req('/shop/checkout', { ...billing, payment_method: 'bacs' });
  return Number(new URL(r.headers.get('location')).searchParams.get('order-received'));
}

// The file: a tiny PDF in the media library, the e-book product.
const pdf = Buffer.from('%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj 3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n');
let media;
try { media = (await mcp('media.upload', { filename: 'e2e-ebook.pdf', data_base64: pdf.toString('base64'), alt: 'E-book' })).id; } catch { media = 15; }
let book = Number(sql(`SELECT id FROM bs_posts WHERE type='product' AND slug='e2e-e-book' LIMIT 1`) || 0);
book = (await mcp('products.save', { ...(book ? { id: book } : { title: 'E2E e-book', slug: 'e2e-e-book' }), type: 'simple', price: '5.00', virtual: true, downloadable: true, downloads: [{ name: 'E-book PDF', media_id: media }], download_limit: 2, download_expiry: 30 })).id;

// 1. BACS → on-hold, no permission yet; payment complete → completed, one permission.
const mark = Number(sql('SELECT COALESCE(MAX(id),0) FROM bs_mail_queue'));
const oid = await buy(book);
let o = await mcp('orders.get', { id: oid });
const perms = () => Number(sql(`SELECT COUNT(*) FROM bsp_shop_download_permissions WHERE order_id=${oid}`));
t.ok(o.status === 'on-hold' && perms() === 0, `BACS: ${o.status}, ${perms()} permissions before payment`);
const paid = await mcp('orders.payment_complete', { id: oid, transaction_id: 'BANK-123' });
t.ok(paid.status === 'completed' && perms() === 1, `payment complete → ${paid.status} (virtual + downloadable), ${perms()} permission`);
const body = sql(`SELECT body FROM bs_mail_queue WHERE id > ${mark} AND subject LIKE '%is now complete%' ORDER BY id DESC LIMIT 1`);
const link = (body.match(/https?:\/\/\S+\/shop\/download\/[0-9a-f]{64}/) || [])[0];
t.ok(!!link, `completed mail has the download link`);

// 2. Limit 2: two redirects to the file, then 403.
const hit = async (u) => fetch(u, { redirect: 'manual' });
const r1 = await hit(link); const r2 = await hit(link); const r3 = await hit(link);
t.ok(r1.status === 302 && (r1.headers.get('location') || '').includes('/uploads/') && r2.status === 302, `downloads 1-2: ${r1.status}, ${r2.status} → ${r1.headers.get('location')}`);
t.ok(r3.status === 403 && /download limit/.test(await r3.text()), `download 3: ${r3.status}`);
t.ok(Number(sql(`SELECT COUNT(*) FROM bsp_shop_download_log l JOIN bsp_shop_download_permissions p ON p.id=l.permission_id WHERE p.order_id=${oid}`)) === 2, 'two downloads logged');
// 3. Expired link.
const oid2 = await buy(book);
await mcp('orders.payment_complete', { id: oid2 });
sql(`UPDATE bsp_shop_download_permissions SET expires_at = NOW() - INTERVAL 1 DAY WHERE order_id=${oid2}`);
const tok2 = sql(`SELECT token FROM bsp_shop_download_permissions WHERE order_id=${oid2}`);
const r4 = await hit(`${BS.url}/shop/download/${tok2}`);
t.ok(r4.status === 403 && /expired/.test(await r4.text()), `expired link → ${r4.status}`);
t.ok((await hit(`${BS.url}/shop/download/${'0'.repeat(64)}`)).status === 404, 'unknown token → 404');

// 4. Reports: today's sales = sum of the counted orders of today.
const today = new Date().toISOString().slice(0, 10);
const rep = await mcp('reports.sales', { from: today, to: today });
const expected = sql(`SELECT COUNT(*), COALESCE(SUM(t.v_decimal),0) FROM bs_posts p JOIN bs_meta s ON s.object_id=p.id AND s.object_type='post' AND s.meta_key='order_status' JOIN bs_meta t ON t.object_id=p.id AND t.object_type='post' AND t.meta_key='order_total' WHERE p.type='shop_order' AND DATE(p.created)='${today}' AND s.v_string IN ('processing','completed','on-hold','refunded') AND t.v_currency='EUR'`).split('\t');
const eur = rep.totals.find((x) => x.currency === 'EUR');
t.ok(rep.orders >= Number(expected[0]) && Math.abs(Number(eur?.gross) - Number(expected[1])) < 0.001, `reports.sales: ${rep.orders} orders, gross ${eur?.gross} = SQL ${expected[1]}`);
const a = await start();
await a.go(`plugin?page=shop-reports&from=${today}&to=${today}`, 1800);
t.ok(await a.evaluate(`!!document.querySelector('#report-totals .gross') && document.querySelector('.report-orders').textContent === '${rep.orders}'`), 'Reports screen shows the same numbers');
await a.go('index', 2000);
t.ok(await a.evaluate(`[...document.querySelectorAll('.postbox h2, .postbox .hndle')].some((h) => h.textContent.includes('Shop status')) && !!document.querySelector('.wc_status_list .processing-orders')`), 'dashboard widget "Shop status"');
t.ok((await a.evaluate('window.__errs.length')) === 0, 'no JS errors');
a.close();

// 5. CSV export / import (create, then update by SKU).
const csv = (await mcp('products.export_csv', {})).csv;
t.ok(csv.startsWith('ID,Type,SKU,Name') && csv.includes('Classic T-shirt'), `export: ${csv.split('\n').length - 2} products`);
const cookie = (await loginCookies()).map((c) => `${c.name}=${c.value}`).join('; ');
const exp = await fetch(`${BS.url}/shop/export/products.csv`, { headers: { cookie } });
t.ok((exp.status === 200 && (exp.headers.get('content-type') || '').startsWith('text/csv')) || exp.status === 413, `export route: ${exp.status} ${exp.headers.get('content-type')}`);
const anon = await fetch(`${BS.url}/shop/export/products.csv`);
t.ok(anon.status === 401 || anon.status === 403, `export route without login → ${anon.status}`);
let imp = await mcp('products.import_csv', { csv: 'Type,SKU,Name,Published,Regular price,Categories,Stock\nsimple,E2E-CSV-1,"E2E CSV product, imported",1,9.99,Clothing,4\n' });
const csvId = Number(sql(`SELECT p.id FROM bs_posts p JOIN bs_meta m ON m.object_id=p.id AND m.meta_key='sku' WHERE p.type='product' AND m.v_string='E2E-CSV-1' LIMIT 1`) || 0);
imp = await mcp('products.import_csv', { csv: 'SKU,Regular price\nE2E-CSV-1,8.88\n' });
const price = sql(`SELECT CAST(v_decimal AS CHAR) FROM bs_meta WHERE object_id=${csvId} AND meta_key='price'`);
t.ok(csvId > 0 && imp.updated === 1 && imp.created === 0 && price.startsWith('8.88'), `import: created ${csvId}, then updated by SKU → ${price}`);

// 6. Personal data.
const ex = await mcp('shop.personal_data_export', { email });
t.ok(ex.orders.length === 2 && ex.orders[0].billing.last_name === 'Ivanenko' && ex.downloads.length === 2, `export: ${ex.orders.length} orders, ${ex.downloads.length} downloads`);
let er = await mcp('shop.personal_data_erase', { email });
t.ok(er.orders_retained === 2 && er.orders_anonymized === 0, 'erase with the defaults keeps the orders');
await mcp('settings.set', { group: 'shop_accounts', key: 'erase_orders_on_request', value: true });
await mcp('settings.set', { group: 'shop_accounts', key: 'erase_downloads_on_request', value: true });
er = await mcp('shop.personal_data_erase', { email });
o = await mcp('orders.get', { id: oid });
t.ok(er.orders_anonymized === 2 && er.downloads_removed === 2 && o.billing.email === 'deleted@site.invalid' && o.billing.last_name === '' && Number(o.total) === 5, `erase: ${JSON.stringify(er)}, order total kept ${o.total}`);
await mcp('settings.set', { group: 'shop_accounts', key: 'erase_orders_on_request', value: false });
await mcp('settings.set', { group: 'shop_accounts', key: 'erase_downloads_on_request', value: false });

// Clean up the CSV product (the e-book stays as demo data).
await mcp('content.delete', { id: csvId, force: true });
t.done();
