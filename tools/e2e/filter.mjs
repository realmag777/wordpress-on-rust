// E2E: product filter on the shop — the form in the sidebar, a color click filters without reload
// (URL changes, fewer products, chips), price range in EUR and in UAH, Reset, GET without JS,
// on product pages (leads to the shop), not on the cart or news pages.
// usage: node tools/e2e/filter.mjs [--shots dir]
import fs from 'node:fs';
import { start, checker, BS, sleep } from './lib.mjs';

const shotsDir = (() => { const i = process.argv.indexOf('--shots'); return i > 0 ? process.argv[i + 1] : ''; })();
const t = checker('filter');
const b = await start({ login: false });
const found = `(() => { const m = ((document.querySelector('.woocommerce-result-count')||{}).textContent||'').match(/of (\\d+)|all (\\d+)|single/); return m ? (m[1] ? +m[1] : m[2] ? +m[2] : 1) : 0; })()`;

await b.go(`${BS.url}/shop/`, 2500);
t.ok(await b.evaluate(`!!document.querySelector('aside form.pf-form, #secondary form.pf-form')`), 'filter form in the shop sidebar');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors (${await b.evaluate('window.__errs.join(" | ")')})`);
const total = await b.evaluate(found);
t.ok(total >= 48, `all products: ${total}`);
t.ok(await b.evaluate(`document.querySelectorAll('.pf-item--color .pf-color').length > 2 && document.querySelectorAll('.pf-item--label .pf-label').length > 2`), 'color swatches and size labels');
if (shotsDir) { fs.mkdirSync(shotsDir, { recursive: true }); await b.shot(`${shotsDir}/filter-shop.png`); }

// Color click: no full reload (a marker on window survives), URL with pa_color, fewer products, chip.
await b.evaluate(`window.__marker = 42; document.querySelector('.pf-item--color .pf-color input').click()`);
t.ok(await b.until(`location.search.includes('pa_color=')`, 8000), 'URL gets pa_color');
await b.until(`!document.documentElement.classList.contains('pf-loading')`, 8000);
await sleep(500);
const afterColor = await b.evaluate(found);
t.ok((await b.evaluate('window.__marker')) === 42, 'results replaced without reloading the page');
t.ok(afterColor > 0 && afterColor < total, `color narrows the list: ${afterColor} of ${total}`);
t.ok(await b.evaluate(`!!document.querySelector('.pf-chips .pf-chip')`), 'a chip of the selection');
const colorUrl = await b.evaluate('location.href');
if (shotsDir) await b.shot(`${shotsDir}/filter-color.png`);

// Back button restores the full list.
await b.evaluate('history.back()');
await b.until(`!location.search.includes('pa_color=')`, 8000);
await sleep(1500);
t.ok((await b.evaluate(found)) === total, 'back restores all products');

// Same URL without JavaScript (plain GET) gives the same count.
const html = await (await fetch(colorUrl)).text();
const m = html.match(/of (\d+) results|all (\d+) results|single result/);
const getCount = m ? (m[1] ? +m[1] : m[2] ? +m[2] : 1) : 0;
t.ok(getCount === afterColor, `GET without JS: ${getCount}`);

// Price range in EUR.
await b.go(`${BS.url}/shop/?min_price=20&max_price=40&orderby=price`, 2000);
const prices = await b.evaluate(`[...document.querySelectorAll('ul.products .price')].map(p => parseFloat((p.querySelector('ins .amount') || p.querySelector('.amount')).textContent.replace(/[^0-9.,]/g, '').replace(',', '.')))`);
t.ok(prices.length > 0 && prices.every((p) => p >= 20 && p <= 40), `price 20–40 €: ${prices.slice(0, 6).join(', ')}`);
t.ok(await b.evaluate(`document.querySelector('form.pf-form input[name=min_price]').value === '20'`), 'range fields keep the values');
// The same range in UAH: bounds are converted to the base currency.
const inUah = await (await fetch(`${BS.url}/shop/?min_price=1000&max_price=2000&currency=UAH`)).text();
const grid = inUah.slice(inUah.indexOf('<ul class="products'));
// Shown price of each product: the sale price (<ins>) when there is one.
const uahPrices = [...grid.matchAll(/<span class="price">([\s\S]*?)<\/span><\/span>/g)].map((x) => {
  const amounts = [...x[1].matchAll(/class="amount">([^<]*)/g)].map((a) => a[1]);
  return parseFloat(amounts[amounts.length - 1].replace(/&nbsp;|\s|\u00a0|\u20b4/g, '').replace(',', '.'));
});
t.ok(uahPrices.length > 0 && uahPrices.every((p) => p >= 990 && p <= 2010), `price 1000–2000 ₴: ${uahPrices.slice(0, 5).join(', ')}`);

// Reset.
await b.go(`${BS.url}/shop/?pa_color=${encodeURIComponent(colorUrl.split('pa_color=')[1].split('&')[0])}`, 2000);
await b.evaluate(`document.querySelector('.pf-chips .pf-reset').click()`);
t.ok(await b.until(`!location.search.includes('pa_color')`, 8000), 'Reset clears the filter');

// A chosen term is drawn checked: themes that draw their own boxes (appearance: none) must not paint
// the checked box like an empty one.
await b.go(`${BS.url}/shop/`, 1500);
const tree = await b.evaluate(`(() => {
  const top = [...document.querySelectorAll('.pf-key--product_cat .pf-tree > li')];
  const parent = top.map((li) => li.querySelector('.pf-children > li.pf-has-children')).find(Boolean) || top.find((li) => li.classList.contains('pf-has-children'));
  const kids = [...parent.querySelectorAll(':scope > .pf-children > li > label input')].map((i) => i.value);
  const leaf = [...document.querySelectorAll('.pf-key--product_cat li:not(.pf-has-children) > label input')].map((i) => i.value)[0];
  return { parent: parent.querySelector('input').value, kids, leaf };
})()`);
await b.go(`${BS.url}/shop/?product_cat=${tree.leaf}`, 1500);
const box = await b.evaluate(`(() => {
  const on = document.querySelector('.pf-key--product_cat input[type=checkbox]:checked');
  const off = document.querySelector('.pf-key--product_cat input[type=checkbox]:not(:checked)');
  const cs = (e) => getComputedStyle(e);
  return { found: !!on, custom: on && cs(on).appearance === 'none', on: on && cs(on).backgroundColor, off: off && cs(off).backgroundColor };
})()`);
t.ok(box.found && (!box.custom || box.on !== box.off), `the chosen category is drawn checked (${box.on} vs ${box.off})`);

// Category pages adapt the form (HUSKY): the category section lists the subcategories, a category without
// children has none, and the other sections show only values with products in the category.
await b.go(`${BS.url}/product-category/${tree.parent}/`, 1500);
const sub = await b.evaluate(`[...document.querySelectorAll('.pf-key--product_cat input[name=product_cat]')].map((i) => i.value)`);
t.ok(sub.length > 0 && sub.every((s) => tree.kids.includes(s)) && !sub.includes(tree.parent), `${tree.parent}: the section lists its subcategories (${sub.join(', ')})`);
await b.go(`${BS.url}/product-category/${tree.leaf}/`, 1500);
const leafPage = await b.evaluate(`({ cat: !!document.querySelector('.pf-key--product_cat'), empty: document.querySelectorAll('form.pf-form .pf-empty').length, counts: [...document.querySelectorAll('.pf-item--color .pf-count')].map((c) => +c.textContent), found: ${found} })`);
t.ok(!leafPage.cat, `${tree.leaf}: no category section on a category without children`);
t.ok(leafPage.empty === 0 && leafPage.counts.every((n) => n > 0 && n <= leafPage.found), `${tree.leaf}: colors counted inside the category (${leafPage.counts.join(', ')} of ${leafPage.found})`);

// On a product page the form leads to the shop; not on the cart page.
const productUrl = await b.evaluate(`document.querySelector('ul.products li.product a').href`);
await b.go(productUrl, 1500);
t.ok(await b.evaluate(`(() => { const f = document.querySelector('form.pf-form'); return !!f && new URL(f.action, location.href).pathname === '/shop/'; })()`), 'product page: the form goes to the shop');
await b.go(`${BS.url}/cart/`, 1500);
t.ok(await b.evaluate(`!document.querySelector('form.pf-form')`), 'no filter form on the cart page');
// Not on news pages.
await b.go(`${BS.url}/news/`, 1500);
t.ok(await b.evaluate(`!document.querySelector('form.pf-form')`), 'no filter form outside the shop');

b.close();
t.done();
