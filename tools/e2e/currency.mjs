// E2E: currency switcher — the switcher lists ready currencies, a click switches the prices to UAH
// (cookie), psychological endings, a fixed UAH price of one product, a hidden currency, MCP dry run.
// usage: node tools/e2e/currency.mjs
import fs from 'node:fs';
import path from 'node:path';
import { start, checker, BS, root } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.result?.isError) throw new Error(j.result.content[0].text);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const num = (s) => parseFloat(String(s).replace(/[^\d,.]/g, '').replace(/\s/g, '').replace(',', '.'));
const t = checker('currency');
const b = await start({ login: false });

await b.go(`${BS.url}/shop/`, 2000);
const codes = await b.evaluate(`[...document.querySelectorAll('.currency-switcher .cs-list a')].map(a => a.textContent.trim())`);
t.ok(codes.some((c) => c.includes('EUR')) && codes.some((c) => c.includes('UAH')), `switcher lists ${codes.join(', ')}`);
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors');
// Click UAH: cookie set, prices in hryvnias, address without ?currency.
await b.evaluate(`document.querySelector('.currency-switcher').setAttribute('open', ''); [...document.querySelectorAll('.currency-switcher .cs-list a')].find(a => a.href.includes('UAH')).click()`);
await b.until(`document.querySelector('ul.products .amount') && document.querySelector('ul.products .amount').textContent.includes('₴')`, 8000);
t.ok(await b.evaluate(`document.querySelector('ul.products .amount').textContent.includes('₴')`), 'prices are in UAH after the click');
t.ok(await b.evaluate(`document.cookie.includes('bs_currency=UAH') && !location.search.includes('currency=')`), 'cookie bs_currency=UAH, clean address');
t.ok(await b.evaluate(`document.querySelector('.currency-switcher summary').textContent.includes('UAH')`), 'the switcher shows UAH');

// Endings: UAH prices end with 9.
await mcp('settings.set', { group: 'currency_switcher', key: 'price_endings', value: { UAH: { step: '10', ending: '9', mode: 'up' } } });
await b.go(`${BS.url}/shop/`, 2000);
const uah = await b.evaluate(`[...document.querySelectorAll('ul.products .price')].map(p => (p.querySelector('ins .amount') || p.querySelector('.amount')).textContent)`);
t.ok(uah.length > 3 && uah.every((p) => /9(,00)?\s*₴/.test(p.replace(/ /g, ' '))), `UAH endings …9: ${uah.slice(0, 4).join(' | ')}`);

// Fixed UAH price for one product.
const productUrl = await b.evaluate(`document.querySelector('ul.products li.product a.woocommerce-loop-product__link').href`);
const slug = productUrl.split('/').filter(Boolean).pop();
const found = await mcp('content.find', { type: 'product', slug, limit: 1 });
const pid = found.items[0].id;
await mcp('currency_switcher.fixed_prices_set', { id: pid, currency: 'UAH', regular: '777' });
await b.go(productUrl, 2000);
const fixed = await b.evaluate(`(document.querySelector('.summary .price .amount')||{}).textContent||''`);
t.ok(fixed.replace(/ /g, ' ').startsWith('777'), `fixed price 777 ₴ shown as entered (no ending): ${fixed}`);
await mcp('currency_switcher.fixed_prices_set', { id: pid, currency: 'UAH', regular: null });
await b.go(productUrl, 2000);
t.ok(!(await b.evaluate(`(document.querySelector('.summary .price .amount')||{}).textContent||''`)).startsWith('777'), 'without the fixed price the converted price is back');

// Back to EUR; endings off; a hidden currency is not offered.
await mcp('settings.set', { group: 'currency_switcher', key: 'price_endings', value: {} });
await mcp('settings.set', { group: 'currency_switcher', key: 'hidden_currencies', value: ['UAH'] });
await b.evaluate(`document.cookie = 'bs_currency=EUR; path=/'`);
await b.go(`${BS.url}/shop/`, 2000);
t.ok(await b.evaluate(`!document.querySelector('.currency-switcher')`), 'with UAH hidden only one currency is left: no switcher');
await mcp('settings.set', { group: 'currency_switcher', key: 'hidden_currencies', value: [] });

// MCP: dry run and the public currencies list.
const dry = await mcp('currency_switcher.rates_fetch', {});
t.ok(dry.results?.[0]?.code === 'UAH' && dry.results[0].status === 'ok', `NBU dry run: ${dry.results?.[0]?.new_rate}`);
const pub = await mcp('catalog.currencies', {});
t.ok(pub.base === 'EUR' && pub.currencies.length === 2, 'catalog.currencies: EUR base, 2 currencies');

b.close();
t.done();
