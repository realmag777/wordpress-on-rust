// Imports the catalog of a WooCommerce site into WP Rust through the MCP admin tools:
// attributes (pa_*) with terms, product categories (with hierarchy), tags, brands, products
// (simple/external, prices, sale, SKU, weight/dimensions, images, attributes, upsells/cross-sells,
// featured, visibility, menu order). Idempotent: products are matched by slug.
//
// Source data: the public Store API (/wp-json/wc/store/v1) + the WordPress database through
// `docker exec <db container> mariadb` for what the Store API does not expose.
//
// usage: node tools/import-wc-demo.mjs [--src http://127.0.0.1:8270] [--db husky-demo-db-1] [--limit N]
// env: BS_MCP (http://127.0.0.1:8260/mcp), MCP_ADMIN_KEY (default: .dev-credentials)
// Prices: the amounts are kept, the currency is the WP Rust base currency (the price
// pipeline starts in the base currency).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Z]:)/, '$1')), '..');
const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d; };
const SRC = opt('--src', 'http://127.0.0.1:8270').replace(/\/$/, '');
const DB = opt('--db', 'husky-demo-db-1');
const LIMIT = +opt('--limit', '1000');
const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
const MCP = process.env.BS_MCP || 'http://127.0.0.1:8260/mcp';
const KEY = process.env.MCP_ADMIN_KEY || creds.MCP_ADMIN_KEY;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let rpcId = 0;
async function mcp(name, args = {}) {
  for (let attempt = 0; attempt < 5; attempt++) {
    try {
      const r = await fetch(MCP, { method: 'POST', headers: { authorization: `Bearer ${KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: ++rpcId, method: 'tools/call', params: { name, arguments: args } }) });
      const j = await r.json();
      if (j.error) throw new Error(`${name}: ${j.error.message}`);
      const res = j.result;
      if (res.isError) throw new Error(`${name}: ${res.content?.[0]?.text}`);
      const v = res.structuredContent ?? JSON.parse(res.content?.[0]?.text || 'null');
      return v && v.trust === 'untrusted_data' ? v.data : v;
    } catch (e) {
      // The site restarts after a new attribute: retry while it comes back.
      if (attempt < 4 && /fetch failed|ECONNRESET|ECONNREFUSED|socket/i.test(String(e.cause || e.message))) { await sleep(2000); continue; }
      throw e;
    }
  }
}

async function store(p) {
  const out = [];
  for (let page = 1; page < 50; page++) {
    const r = await fetch(`${SRC}/wp-json/wc/store/v1/${p}${p.includes('?') ? '&' : '?'}per_page=100&page=${page}`);
    if (!r.ok) break;
    const list = await r.json();
    out.push(...list);
    if (list.length < 100) break;
  }
  return out;
}

function sql(q) {
  const out = execFileSync('docker', ['exec', DB, 'mariadb', `-u${creds.HUSKY_DEMO_DB_USER || 'husky'}`, `-p${creds.HUSKY_DEMO_DB_PASSWORD || ''}`, creds.HUSKY_DEMO_DB_NAME || 'husky', '-N', '-B', '-e', q], { encoding: 'utf8', maxBuffer: 64 << 20 });
  return out.split('\n').filter(Boolean).map((l) => l.split('\t'));
}

const phpInts = (s) => [...String(s || '').matchAll(/i:\d+;i:(\d+);/g)].map((m) => +m[1]);
const decode = (s) => String(s || '').replace(/&#(\d+);/g, (_, n) => String.fromCodePoint(+n)).replace(/&amp;/g, '&').replace(/&quot;/g, '"').replace(/&#039;/g, "'").replace(/&lt;/g, '<').replace(/&gt;/g, '>');

async function main() {
  console.log(`source ${SRC}, target ${MCP}`);
  // ---- 1. attributes + terms
  const attrs = await store('products/attributes');
  const site = await mcp('taxonomies.list');
  const have = new Set(site.map((t) => t.id));
  let created = false;
  for (const a of attrs) {
    const name = a.taxonomy.replace(/^pa_/, '');
    const terms = (await store(`products/attributes/${a.id}/terms`)).map((t) => decode(t.name));
    const r = await mcp('attributes.save', { name, label: decode(a.name), terms });
    created ||= r.created;
    console.log(`attribute ${a.taxonomy}: ${terms.length} terms${r.created ? ' (new)' : ''}`);
  }
  if (created || attrs.some((a) => !have.has(a.taxonomy))) {
    process.stdout.write('waiting for the restart that registers the attributes');
    for (let i = 0; i < 60; i++) {
      await sleep(1500);
      try {
        const ids = new Set((await mcp('taxonomies.list')).map((t) => t.id));
        if (attrs.every((a) => ids.has(a.taxonomy))) break;
      } catch { /* restarting */ }
      process.stdout.write('.');
    }
    console.log(' ok');
    // Terms of the new taxonomies are added now that they exist.
    for (const a of attrs) {
      const terms = (await store(`products/attributes/${a.id}/terms`)).map((t) => decode(t.name));
      const r = await mcp('attributes.save', { name: a.taxonomy.replace(/^pa_/, ''), label: decode(a.name), terms });
      console.log(`attribute ${a.taxonomy}: +${r.terms} terms`);
    }
  }

  // ---- 2. categories (parents first), tags, brands
  const catMap = new Map();
  const cats = await store('products/categories');
  const byId = new Map(cats.map((c) => [c.id, c]));
  const depth = (c) => (c.parent && byId.has(c.parent) ? 1 + depth(byId.get(c.parent)) : 0);
  for (const c of [...cats].sort((a, b) => depth(a) - depth(b))) {
    if (c.slug === 'uncategorized') continue;
    const parent = c.parent ? catMap.get(c.parent) || 0 : 0;
    const r = await mcp('taxonomy.save', { taxonomy: 'product_cat', name: decode(c.name), slug: c.slug, parent, description: decode(c.description || '') }).catch(async (e) => {
      // Existing term: find it by slug.
      const list = await mcp('taxonomy.list', { taxonomy: 'product_cat' });
      const t = (list.items || list).find((x) => x.slug === c.slug);
      if (!t) throw e;
      return t;
    });
    catMap.set(c.id, r.id);
  }
  console.log(`categories: ${catMap.size}`);
  const tagMap = new Map();
  for (const t of await store('products/tags')) {
    const r = await mcp('taxonomy.save', { taxonomy: 'product_tag', name: decode(t.name), slug: t.slug }).catch(async () => (await mcp('taxonomy.list', { taxonomy: 'product_tag' })).find?.((x) => x.slug === t.slug) || { id: 0 });
    tagMap.set(t.id, r.id);
  }
  console.log(`tags: ${tagMap.size}`);
  // The demo's brand taxonomy (CPT UI "brand") becomes product_brand.
  const brandRows = sql("SELECT t.term_id, t.name, t.slug, tt.parent FROM wp_terms t JOIN wp_term_taxonomy tt ON tt.term_id = t.term_id WHERE tt.taxonomy IN ('brand','product_brand')");
  const brandMap = new Map();
  for (const [id, name, slug] of brandRows) {
    const r = await mcp('taxonomy.save', { taxonomy: 'product_brand', name: decode(name), slug }).catch(async () => (await mcp('taxonomy.list', { taxonomy: 'product_brand' })).find?.((x) => x.slug === slug) || { id: 0 });
    brandMap.set(+id, r.id);
  }
  console.log(`brands: ${brandMap.size}`);
  const productBrands = new Map();
  for (const [obj, term] of sql("SELECT tr.object_id, tt.term_id FROM wp_term_relationships tr JOIN wp_term_taxonomy tt ON tt.term_taxonomy_id = tr.term_taxonomy_id WHERE tt.taxonomy IN ('brand','product_brand')")) {
    if (!productBrands.has(+obj)) productBrands.set(+obj, []);
    if (brandMap.get(+term)) productBrands.get(+obj).push(brandMap.get(+term));
  }

  // ---- 3. products
  const products = (await store('products')).slice(0, LIMIT);
  const ids = products.map((p) => p.id).join(',');
  const meta = new Map();
  for (const [pid, k, v] of sql(`SELECT post_id, meta_key, meta_value FROM wp_postmeta WHERE post_id IN (${ids}) AND meta_key IN ('_weight','_length','_width','_height','_product_url','_button_text','_upsell_ids','_crosssell_ids','_sale_price_dates_from','_sale_price_dates_to','_stock_status')`)) {
    if (!meta.has(+pid)) meta.set(+pid, {});
    meta.get(+pid)[k] = v;
  }
  const order = new Map(sql(`SELECT ID, menu_order FROM wp_posts WHERE ID IN (${ids})`).map(([a, b]) => [+a, +b]));
  const vis = new Map();
  for (const [obj, slug] of sql(`SELECT tr.object_id, t.slug FROM wp_term_relationships tr JOIN wp_term_taxonomy tt ON tt.term_taxonomy_id = tr.term_taxonomy_id JOIN wp_terms t ON t.term_id = tt.term_id WHERE tt.taxonomy = 'product_visibility' AND tr.object_id IN (${ids})`)) {
    if (!vis.has(+obj)) vis.set(+obj, []);
    vis.get(+obj).push(slug);
  }
  // Attributes from the database: the Store API leaves out the ones not "visible on the product page",
  // which still count for filters. _product_attributes keeps their order and the visible flag.
  const attrTerms = new Map();
  for (const [obj, tax, name] of sql(`SELECT tr.object_id, tt.taxonomy, t.name FROM wp_term_relationships tr JOIN wp_term_taxonomy tt ON tt.term_taxonomy_id = tr.term_taxonomy_id JOIN wp_terms t ON t.term_id = tt.term_id WHERE tt.taxonomy LIKE 'pa\\_%' AND tr.object_id IN (${ids})`)) {
    const k = `${obj}|${tax}`;
    if (!attrTerms.has(k)) attrTerms.set(k, []);
    attrTerms.get(k).push(decode(name));
  }
  const attrList = new Map();
  for (const [pid, v] of sql(`SELECT post_id, meta_value FROM wp_postmeta WHERE post_id IN (${ids}) AND meta_key = '_product_attributes'`)) {
    attrList.set(+pid, [...v.matchAll(/s:\d+:"(pa_[a-z0-9_-]+)";a:\d+:\{.*?s:10:"is_visible";i:(\d);/g)].map((m) => ({ tax: m[1], visible: m[2] === '1' })));
  }
  const idMap = new Map();
  const minor = (p) => 10 ** (p.prices.currency_minor_unit ?? 2);
  const amount = (p, v) => (v === '' || v == null ? null : (Number(v) / minor(p)).toFixed(2));
  let n = 0;
  for (const p of products) {
    const m = meta.get(p.id) || {};
    const v = vis.get(p.id) || [];
    const existing = await mcp('content.find', { type: 'product', slug: p.slug, status: 'any', limit: 1 });
    const found = (existing.items || [])[0];
    let imageId;
    const img = p.images?.[0];
    if (img) {
      const prev = found?.meta?.thumbnail_id;
      if (prev) imageId = prev;
      else {
        const bin = Buffer.from(await (await fetch(img.src)).arrayBuffer());
        const r = await mcp('media.upload', { filename: path.basename(new URL(img.src).pathname), data_base64: bin.toString('base64'), alt: decode(img.alt || p.name).slice(0, 250) });
        imageId = r.id;
      }
    }
    const attributes = {};
    const hidden = [];
    for (const a of attrList.get(p.id) || []) {
      const terms = attrTerms.get(`${p.id}|${a.tax}`) || [];
      if (!terms.length) continue;
      attributes[a.tax] = terms;
      if (!a.visible) hidden.push(a.tax);
    }
    const input = {
      title: decode(p.name), slug: p.slug, status: 'publish', content: p.description, excerpt: p.short_description, type: p.type,
      price: amount(p, p.prices.regular_price), sku: p.sku || undefined,
      categories: (p.categories || []).map((c) => catMap.get(c.id)).filter(Boolean), tags: (p.tags || []).map((t) => tagMap.get(t.id)).filter(Boolean),
      brands: productBrands.get(p.id) || [], attributes, hidden_attributes: hidden, image_id: imageId, menu_order: order.get(p.id) || 0,
      featured: v.includes('featured'), catalog_visibility: v.includes('exclude-from-catalog') && v.includes('exclude-from-search') ? 'hidden' : v.includes('exclude-from-catalog') ? 'search' : v.includes('exclude-from-search') ? 'catalog' : 'visible',
      stock_status: m._stock_status || 'instock', reviews_allowed: true,
    };
    if (p.on_sale) input.sale_price = amount(p, p.prices.sale_price);
    if (m._sale_price_dates_from) input.sale_from = new Date(+m._sale_price_dates_from * 1000).toISOString().slice(0, 19).replace('T', ' ');
    if (m._sale_price_dates_to) input.sale_to = new Date(+m._sale_price_dates_to * 1000).toISOString().slice(0, 19).replace('T', ' ');
    for (const k of ['weight', 'length', 'width', 'height']) if (m['_' + k]) input[k] = m['_' + k];
    if (p.type === 'external') { input.product_url = m._product_url || ''; input.button_text = decode(m._button_text || ''); }
    if (found) input.id = found.id;
    for (const k of Object.keys(input)) if (input[k] === undefined || input[k] === null) delete input[k];
    const r = await mcp('products.save', input);
    idMap.set(p.id, r.id);
    n++;
    process.stdout.write(`\rproducts: ${n}/${products.length}`);
  }
  console.log('');
  // ---- 4. upsells / cross-sells (ids exist now)
  let linked = 0;
  for (const p of products) {
    const m = meta.get(p.id) || {};
    const up = phpInts(m._upsell_ids).map((i) => idMap.get(i)).filter(Boolean);
    const cross = phpInts(m._crosssell_ids).map((i) => idMap.get(i)).filter(Boolean);
    if (up.length || cross.length) {
      await mcp('products.save', { id: idMap.get(p.id), upsell_ids: up, cross_sell_ids: cross });
      linked++;
    }
  }
  console.log(`linked products: ${linked}`);

  // ---- 5. reviews (type review + rating), skipped when the same text of the same author exists
  const unescape = (s) => String(s || '').replace(/\\n/g, '\n').replace(/\\t/g, '\t').replace(/\\\\/g, '\\');
  const reviews = sql("SELECT c.comment_ID, c.comment_post_ID, c.comment_author, c.comment_author_email, c.comment_date_gmt, c.comment_content, c.comment_approved, IFNULL((SELECT meta_value FROM wp_commentmeta m WHERE m.comment_id = c.comment_ID AND m.meta_key = 'rating' LIMIT 1), ''), IFNULL((SELECT meta_value FROM wp_commentmeta m WHERE m.comment_id = c.comment_ID AND m.meta_key = 'verified' LIMIT 1), '') FROM wp_comments c WHERE c.comment_type = 'review' AND c.comment_approved IN ('0', '1') ORDER BY c.comment_ID");
  const existingByProduct = new Map();
  let added = 0, skipped = 0;
  for (const [, post, author, email, date, content, approved, rating, verified] of reviews) {
    const pid = idMap.get(+post);
    if (!pid || !(+rating >= 1 && +rating <= 5)) { skipped++; continue; }
    if (!existingByProduct.has(pid)) {
      const list = await mcp('comments.list', { post_id: pid, type: 'review', status: 'all', per_page: 100 });
      existingByProduct.set(pid, (list.items || []).map((c) => `${c.author}|${String(c.content).replace(/\s+/g, ' ').trim()}`));
    }
    const text = unescape(content);
    const sig = `${decode(author)}|${text.replace(/\s+/g, ' ').trim()}`;
    if (existingByProduct.get(pid).some((s) => s === sig || s.startsWith(`${decode(author)}|`) && s.includes(text.replace(/\s+/g, ' ').trim().slice(0, 40)))) { skipped++; continue; }
    await mcp('reviews.save', { product_id: pid, author: decode(author), email: email || '', content: text, rating: +rating, created: date, status: approved === '1' ? 'approved' : 'hold', verified: verified === '1' });
    existingByProduct.get(pid).push(sig);
    added++;
  }
  console.log(`reviews: ${added} added, ${skipped} skipped`);
  console.log(`done: ${idMap.size} products, ${catMap.size} categories, ${tagMap.size} tags, ${brandMap.size} brands, ${attrs.length} attributes`);
}
main().catch((e) => { console.error(e); process.exit(1); });
