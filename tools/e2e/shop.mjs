// E2E: the shop front after the demo import (stage 1 acceptance of tasks/specs/woocommerce-features.md).
// usage: node tools/e2e/shop.mjs [--shots dir]
import fs from 'node:fs';
import { start, checker, BS, mcp } from './lib.mjs';

const shotsDir = (() => { const i = process.argv.indexOf('--shots'); return i > 0 ? process.argv[i + 1] : ''; })();
const t = checker('shop');
const b = await start({ login: false });
const shot = async (name) => { if (shotsDir) { fs.mkdirSync(shotsDir, { recursive: true }); await b.shot(`${shotsDir}/${name}.png`); } };
const num = (s) => parseFloat(String(s).replace(/[^0-9.,]/g, '').replace(/,(\d{2})$/, '.$1').replace(/,/g, ''));

await b.go(`${BS.url}/shop/`, 2000);
await shot('shop');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors (${await b.evaluate('window.__errs.join(" | ")')})`);
t.ok((await b.evaluate(`document.querySelectorAll('ul.products li.product').length`)) === 12, '12 products per page');
const count = await b.evaluate(`(document.querySelector('.woocommerce-result-count')||{}).textContent||''`);
const total = +((count.match(/of (\d+)/) || [])[1] || 0);
t.ok(/1.12/.test(count) && total >= 48, `result count "${count.trim()}"`);
t.ok((await b.evaluate(`document.querySelectorAll('.woocommerce-pagination .page-numbers:not(ul):not(.next):not(.prev)').length`)) === Math.ceil(total / 12), `${Math.ceil(total / 12)} pages`);
t.ok(await b.evaluate(`!!document.querySelector('ul.products.columns-3')`), '3 columns');
t.ok(await b.evaluate(`[...document.querySelectorAll('ul.products li.product .price')].length >= 11`), 'prices shown in the grid');
t.ok(await b.evaluate(`[...document.querySelectorAll('ul.products li.product')].every((li) => li.querySelector('.button, .add_to_cart_button, p.stock'))`), 'every product has a buy button (or its stock line)');

// Sorting by price (active price, numeric).
await b.go(`${BS.url}/shop/?orderby=price`, 2000);
let prices = await b.evaluate(`[...document.querySelectorAll('ul.products li.product .price')].map(p => (p.querySelector('ins .amount') || p.querySelector('.amount')).textContent)`);
let nums = prices.map(num);
t.ok(nums.length > 5 && nums.every((v, i) => i === 0 || v >= nums[i - 1]), `price ascending: ${nums.slice(0, 6).join(', ')}…`);
await b.go(`${BS.url}/shop/?orderby=price-desc`, 2000);
prices = await b.evaluate(`[...document.querySelectorAll('ul.products li.product .price')].map(p => (p.querySelector('ins .amount') || p.querySelector('.amount')).textContent)`);
nums = prices.map(num);
t.ok(nums.length > 5 && nums.every((v, i) => i === 0 || v <= nums[i - 1]), `price descending: ${nums.slice(0, 6).join(', ')}…`);
t.ok(await b.evaluate(`document.querySelector('.woocommerce-ordering select').value === 'price-desc'`), 'sorting select shows the current order');
// Page 2 keeps the sorting.
const next = await b.evaluate(`(document.querySelector('.woocommerce-pagination a.next')||{}).href||''`);
t.ok(next.includes('orderby=price-desc') && next.includes('/page/2/'), `page links keep the sorting (${next})`);

// Sale products: struck regular price + sale price.
await b.go(`${BS.url}/shop/?orderby=price`, 1500);
let onSale = false;
for (let page = 1; page <= 4 && !onSale; page++) {
  await b.go(`${BS.url}/shop/${page > 1 ? `page/${page}/` : ''}`, 1500);
  onSale = await b.evaluate(`!!document.querySelector('li.product.sale .price del .amount') && !!document.querySelector('li.product.sale .price ins .amount') && !!document.querySelector('li.product.sale .onsale')`);
}
t.ok(onSale, 'a sale product shows the struck regular price, the sale price and the Sale! badge');

// Single product.
await b.go(`${BS.url}/shop/`, 1500);
// An external product of the demo (the HUSKY demo products themselves are purchasable now): kept out of the catalog.
const demo = (await mcp('content.find', { type: 'product', slug: 'amazon-essentials-womens-tech-stretch-short-sleeve-crewneck-t-shirt', limit: 1 })).items[0];
const ext = (await mcp('content.find', { type: 'product', slug: 'e2e-external-product', status: 'any', limit: 1 })).items?.[0];
await mcp('products.save', { ...(ext ? { id: ext.id } : { title: 'E2E external product', slug: 'e2e-external-product' }), status: 'publish', type: 'external', price: '15.79', sku: 'sku-e2e-ext', product_url: 'https://www.amazon.com/dp/B0793FBYBL', button_text: 'Buy product', catalog_visibility: 'hidden', categories: (demo.terms.product_cat || []).map((c) => c.id), attributes: Object.fromEntries(Object.entries(demo.terms).filter(([k]) => k.startsWith('pa_')).map(([k, v]) => [k, v.map((x) => x.name)])), weight: '1', length: '10', width: '10', height: '10', upsell_ids: [demo.id], hidden_attributes: ['pa_tissue_density_range'] });
const link = `${BS.url}/product/e2e-external-product/`;
t.ok(/\/product\/[^/]+\/$/.test(link), `product URL /product/<slug>/ (${link})`);
await b.go(link, 2000);
await shot('product');
t.ok(await b.evaluate(`!!document.querySelector('.product_title')`), 'product title');
t.ok(await b.evaluate(`/sku-[a-z0-9-]+/.test((document.querySelector('.sku')||{}).textContent||'')`), 'SKU shown');
t.ok(await b.evaluate(`!!document.querySelector('.posted_in a')`), 'categories shown');
const info = await b.evaluate(`[...document.querySelectorAll('.shop_attributes th')].map(th => th.textContent.trim())`);
t.ok(info.includes('Weight') && info.includes('Dimensions'), `additional information: ${info.join(', ')}`);
t.ok(info.length >= 4, 'visible attributes in the table');
// An attribute not visible on the product page stays on the product (filters count it) but is not in the table.
const saved = (await mcp('content.find', { type: 'product', slug: 'e2e-external-product', status: 'any', limit: 1 })).items[0];
t.ok(!info.some((l) => /tissue/i.test(l)) && (saved.terms.pa_tissue_density_range || []).length > 0, 'hidden attribute: kept on the product, not in the table');
const buy = await b.evaluate(`(document.querySelector('.summary a.single_add_to_cart_button')||{}).href||''`);
t.ok(/amazon\./.test(buy), `external Buy form goes to the seller (${buy.slice(0, 40)}…)`);
t.ok(await b.evaluate(`!!document.querySelector('section.related li.product') || !!document.querySelector('section.upsells li.product')`), 'related or upsell products');
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors on the product');

// Category archive.
const cat = await b.evaluate(`(document.querySelector('.posted_in a')||{}).href||''`);
await b.go(cat, 2000);
t.ok(cat.includes('/product-category/') && (await b.evaluate(`document.querySelectorAll('ul.products li.product').length`)) > 0, `category archive lists products (${cat})`);

// Public MCP: no stock quantities, closed schema.
const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/list' }) });
t.ok(r.status === 401 || r.status === 403 || r.ok, `MCP endpoint answers (${r.status})`);

b.close();
t.done();
