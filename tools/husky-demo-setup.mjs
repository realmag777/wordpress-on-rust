// Turns the imported HUSKY demo catalog (tools/import-wc-demo.mjs) into the HUSKY demo shop on
// WP Rust (tasks/0004-husky-demo-1to1.md): products become purchasable (simple, stock), a few become
// variable (Color x Size), term colors and images for the filter, the "locations" taxonomy, menus,
// sidebar widgets, the home page, shop settings. Idempotent: run it again after an import or a test run.
//
// usage: node tools/husky-demo-setup.mjs [--src http://127.0.0.1:8270] [--db husky-demo-db-1] [--only step,step]
// steps: settings, products, variable, terms, locations, authors, home, menus, filter, widgets
// Creates two author users (passwords in .dev-credentials: HUSKY_USER1_PASSWORD, HUSKY_USER2_PASSWORD).
// env: BS_MCP (http://127.0.0.1:8260/mcp), MCP_ADMIN_KEY (default: .dev-credentials)
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Z]:)/, '$1')), '..');
const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d; };
const SRC = opt('--src', 'http://127.0.0.1:8270').replace(/\/$/, '');
const DB = opt('--db', 'husky-demo-db-1');
const ONLY = (opt('--only', '') || '').split(',').filter(Boolean);
const want = (s) => !ONLY.length || ONLY.includes(s);
const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
const MCP = process.env.BS_MCP || 'http://127.0.0.1:8260/mcp';
const KEY = process.env.MCP_ADMIN_KEY || creds.MCP_ADMIN_KEY;
// HUSKY-only demo pages that are not rebuilt link to the original live demo.
const LIVE = 'https://demo.products-filter.com';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let rpcId = 0;
async function mcp(name, a = {}) {
  for (let attempt = 0; attempt < 30; attempt++) {
    try {
      const r = await fetch(MCP, { method: 'POST', headers: { authorization: `Bearer ${KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: ++rpcId, method: 'tools/call', params: { name, arguments: a } }) });
      if (r.status === 429) { await sleep(61000); continue; }
      const j = await r.json();
      if (j.error) throw new Error(`${name}: ${j.error.message}`);
      const res = j.result;
      if (res.isError) throw new Error(`${name}: ${res.content?.[0]?.text}`);
      const v = res.structuredContent ?? JSON.parse(res.content?.[0]?.text || 'null');
      return v && v.trust === 'untrusted_data' ? v.data : v;
    } catch (e) {
      // The site restarts after a structure change: retry while it comes back.
      if (/fetch failed|ECONNRESET|ECONNREFUSED|socket|Unexpected end/i.test(String(e.cause || e.message))) { await sleep(2000); continue; }
      throw e;
    }
  }
  throw new Error(`${name}: the site did not come back`);
}
const items = (v) => (Array.isArray(v) ? v : v?.items || []);

function sql(q) {
  const out = execFileSync('docker', ['exec', DB, 'mariadb', `-u${creds.HUSKY_DEMO_DB_USER || 'husky'}`, `-p${creds.HUSKY_DEMO_DB_PASSWORD || ''}`, creds.HUSKY_DEMO_DB_NAME || 'husky', '-N', '-B', '-e', q], { encoding: 'utf8', maxBuffer: 64 << 20 });
  return out.split('\n').filter(Boolean).map((l) => l.split('\t'));
}

async function allProducts() {
  const out = [];
  for (let page = 1; page < 20; page++) {
    const r = await mcp('content.find', { type: 'product', status: 'any', limit: 100, page });
    out.push(...items(r));
    if (items(r).length < 100) break;
  }
  return out;
}

async function termsOf(taxonomy) {
  return items(await mcp('taxonomy.list', { taxonomy }));
}

// Term fields for the filter. taxonomy.save replaces the whole term: pass its slug, parent and description on.
function termMeta(taxonomy, t, meta) {
  return mcp('taxonomy.save', { taxonomy, id: t.id, name: t.name, slug: t.slug, parent: t.parent_id || 0, description: t.description || '', meta });
}

async function upload(url, alt) {
  // A unique name per source file (2016/01/spring.jpg and 2022/06/spring.jpg are different images),
  // found again by that exact name on the next run.
  const parts = new URL(url).pathname.split('/');
  const name = `husky-${parts.slice(-3, -1).join('-')}-${parts.at(-1)}`.toLowerCase();
  const stem = name.replace(/\.[a-z]+$/, '');
  const found = items(await mcp('media.list', { search: stem, limit: 20 })).find((m) => new RegExp(`/${stem}\\.[a-z]+$`).test(m.url || ''));
  if (found) return found.id;
  const bin = Buffer.from(await (await fetch(url)).arrayBuffer());
  return (await mcp('media.upload', { filename: name, data_base64: bin.toString('base64'), alt })).id;
}

// A deterministic quantity 3..100 per product (the demo had no stock numbers; the filter has a Stock Quantity slider).
const qty = (slug) => 3 + ([...slug].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7) % 98);

async function main() {
  console.log(`target ${MCP}`);
  const products = await allProducts();
  const site = new URL(products.find((p) => p.url)?.url || MCP).origin;
  const demoSlugs = new Set(sql("SELECT post_name FROM wp_posts WHERE post_type = 'product' AND post_status = 'publish'").map(([s]) => s));

  if (want('settings')) {
    const set = (group, key, value) => mcp('settings.set', { group, key, value });
    await set('general', 'blogname', 'HUSKY Products Filter demo');
    await set('general', 'blogdescription', 'HUSKY Products Filter – flexible and easy professional filter for products in your woocommerce store [former WOOF]');
    await set('shop_products', 'per_page', 12);
    await set('shop_products', 'columns', 3);
    await set('shop_products', 'default_orderby', 'price');
    console.log('settings: site title, 12 per page, 3 columns, sorted by price');
  }

  if (want('products')) {
    // Demo products: simple and purchasable with stock; other catalog products (test data) leave the
    // shop list but stay findable by the product search (WooCommerce visibility "search").
    let n = 0, hidden = 0;
    const stock = new Map(sql("SELECT p.post_name, MAX(IF(m.meta_key='_stock_status', m.meta_value, NULL)), MAX(IF(m.meta_key='_backorders', m.meta_value, NULL)) FROM wp_posts p JOIN wp_postmeta m ON m.post_id = p.ID WHERE p.post_type = 'product' AND p.post_status = 'publish' GROUP BY p.ID").map(([s, st, bo]) => [s, { st, bo }]));
    for (const p of products) {
      if (demoSlugs.has(p.slug)) {
        const s = stock.get(p.slug) || { st: 'instock', bo: 'no' };
        const type = p.meta?.product_type === 'variable' ? 'variable' : 'simple';
        const input = { id: p.id, type, catalog_visibility: 'visible', backorders: s.bo === 'yes' ? 'notify' : 'no' };
        if (type === 'simple') Object.assign(input, { manage_stock: true, stock: s.st === 'outofstock' ? 0 : qty(p.slug), stock_status: s.st || 'instock' });
        await mcp('products.save', input);
        n++;
      } else if (p.status === 'publish' && !['hidden', 'search'].includes(p.meta?.catalog_visibility)) {
        await mcp('products.save', { id: p.id, catalog_visibility: 'search' });
        hidden++;
      }
    }
    console.log(`products: ${n} demo products purchasable with stock, ${hidden} other products moved out of the shop list (search only)`);
  }

  if (want('variable')) {
    // Four products with several colors and sizes become variable: every Color x Size at the product price.
    // A fixed list: the import makes every product simple again, and another choice would leave the
    // variations of the previous one behind.
    const VARIABLE = ['janasya-indian-womens-tunic-tops-crepe-kurti-set-with-dupatta-for-women', 'wrangler-riggs-workwear-mens-ripstop-carpenter-jean', 'wrangler-mens-20x-01-competition-relaxed-fit-jean', '2pack-adjustable-newsboy-hats-for-men-flat-cap-mens-irish-cabbie-gatsby-tweed-ivy'];
    const fresh = await allProducts();
    const cands = fresh.filter((p) => VARIABLE.includes(p.slug) && (p.terms?.pa_color || []).length >= 2 && (p.terms?.pa_size || []).length >= 2);
    // Other demo products are simple: drop variations left from an earlier choice.
    for (const p of fresh.filter((x) => demoSlugs.has(x.slug) && !VARIABLE.includes(x.slug))) {
      const left = (await mcp('variations.list', { product_id: p.id })).variations || [];
      for (const v of left) await mcp('variations.delete', { id: v.id });
      if (left.length || p.meta?.product_type === 'variable') {
        await mcp('products.save', { id: p.id, type: 'simple', variation_attributes: [] });
        console.log(`variable: ${p.title} is simple again (${left.length} variations removed)`);
      }
    }
    for (const p of cands) {
      const price = p.meta?.price?.amount || p.meta?.active_price?.amount;
      await mcp('products.save', { id: p.id, type: 'variable', variation_attributes: ['pa_color', 'pa_size'], manage_stock: false });
      const g = await mcp('variations.generate', { product_id: p.id });
      const vars = (await mcp('variations.list', { product_id: p.id })).variations || [];
      for (const v of vars) {
        if (!v.price && price) await mcp('variations.save', { id: v.id, product_id: p.id, price, manage_stock: true, stock: qty(String(v.title || v.id)) % 20 + 1 });
      }
      console.log(`variable: ${p.title} — ${g.total} variations (${p.terms.pa_color.length} colors x ${p.terms.pa_size.length} sizes)`);
    }
  }

  if (want('terms')) {
    // Swatches of the demo filter (woof_settings: colors, color images, term images).
    const colors = { black: '#000000', red: '#dd3333', white: '#ffffff', green: '#81d742', brown: '#964b00', orange: '#e86727', blue: '#0000ff', gray: '#adadad', purple: '#8224e3', maroon: '#800000', pink: '#ffc0cb', yellow: '#eeee22' };
    const colorImages = { 'mix-1': `${SRC}/wp-content/uploads/2016/01/summer.jpg`, 'mix-2': `${SRC}/wp-content/uploads/2016/01/autumn.jpg`, 'mix-3': `${SRC}/wp-content/uploads/2016/01/spring.jpg` };
    for (const t of await termsOf('pa_color')) {
      const meta = {};
      if (colors[t.slug]) meta.pf_color = colors[t.slug];
      if (colorImages[t.slug]) meta.pf_image = await upload(colorImages[t.slug], t.name);
      if (Object.keys(meta).length) await termMeta('pa_color', t, meta);
    }
    const seasons = { spring: 'spring', summer: 'summer', winter: 'winter', autumn: 'autumn' };
    for (const t of await termsOf('pa_season')) {
      const f = Object.keys(seasons).find((k) => t.slug.includes(k));
      if (f) await termMeta('pa_season', t, { pf_image: await upload(`${SRC}/wp-content/uploads/2022/06/${f}.jpg`, t.name) });
    }
    const brandFiles = { 'tommy-hilfiger': 'tommy', diesel: 'diesel', converse: 'converse', dockers: 'dockers', 'eddie-bauer': 'eddie', levis: 'levi', gucci: 'gucci', guess: 'guess', 'helly-hansen': 'helly', lacoste: 'lacoste' };
    for (const t of await termsOf('product_brand')) {
      if (brandFiles[t.slug]) await termMeta('product_brand', t, { pf_image_url: `/theme-assets/husky-storefront/img/brands/${brandFiles[t.slug]}.svg` });
    }
    // WooCommerce term order (termmeta "order") of the attributes -> pf_order.
    const order = sql("SELECT tt.taxonomy, t.slug, tm.meta_value FROM wp_terms t JOIN wp_term_taxonomy tt ON tt.term_id = t.term_id JOIN wp_termmeta tm ON tm.term_id = t.term_id AND tm.meta_key = 'order' WHERE tt.taxonomy LIKE 'pa\_%'");
    const byTax = new Map();
    for (const [tax, slug, o] of order) { if (!byTax.has(tax)) byTax.set(tax, new Map()); byTax.get(tax).set(slug, +o); }
    for (const [tax, m] of byTax) {
      for (const t of await termsOf(tax)) if (m.has(t.slug)) await termMeta(tax, t, { pf_order: m.get(t.slug) });
    }
    // Categories and seasons keep "order" 0 in WooCommerce, which breaks the ties its own way:
    // take the order shown by the demo filter (depth-first, so siblings keep their order).
    const page = await (await fetch(`${SRC}/shop/`)).text();
    for (const tax of ['product_cat', 'pa_season']) {
      const shown = [...page.matchAll(new RegExp(`data-tax="${tax}"[^>]*name="([^"]+)"`, 'g'))].map((m) => m[1]);
      for (const t of await termsOf(tax)) if (shown.includes(t.slug)) await termMeta(tax, t, { pf_order: shown.indexOf(t.slug) });
    }
    console.log('terms: color swatches, color/season images, brand logos, attribute order, category and season order');
  }

  if (want('locations')) {
    // The demo's hierarchical "locations" taxonomy (country > city > district) with the product links.
    const tl = await mcp('taxonomies.list');
    if (!tl.some((t) => t.id === 'locations')) {
      await mcp('taxonomies.save', { id: 'locations', label: 'Locations', singular: 'Location', hierarchical: true, object_types: ['product'], rewrite_slug: 'locations', public: true, show_admin_column: false, is_new: true });
      process.stdout.write('locations taxonomy created, waiting for the restart');
      for (let i = 0; i < 60; i++) {
        await sleep(1500);
        try { if ((await mcp('taxonomies.list')).some((t) => t.id === 'locations')) break; } catch { /* restarting */ }
        process.stdout.write('.');
      }
      console.log(' ok');
    }
    const rows = sql("SELECT t.term_id, t.name, t.slug, tt.parent FROM wp_terms t JOIN wp_term_taxonomy tt ON tt.term_id = t.term_id WHERE tt.taxonomy = 'locations'");
    const byId = new Map(rows.map(([id, name, slug, parent]) => [+id, { name, slug, parent: +parent }]));
    const depth = (r) => (r.parent && byId.has(r.parent) ? 1 + depth(byId.get(r.parent)) : 0);
    const have = new Map((await termsOf('locations')).map((t) => [t.slug, t.id]));
    const map = new Map();
    for (const [id, r] of [...byId].sort((a, b) => depth(a[1]) - depth(b[1]))) {
      const parent = r.parent ? map.get(r.parent) || 0 : 0;
      const tid = (await mcp('taxonomy.save', { taxonomy: 'locations', ...(have.get(r.slug) ? { id: have.get(r.slug) } : {}), name: r.name, slug: r.slug, parent })).id;
      map.set(id, tid);
    }
    const links = new Map();
    for (const [slug, term] of sql("SELECT p.post_name, tt.term_id FROM wp_term_relationships tr JOIN wp_term_taxonomy tt ON tt.term_taxonomy_id = tr.term_taxonomy_id JOIN wp_posts p ON p.ID = tr.object_id WHERE tt.taxonomy = 'locations' AND p.post_type = 'product'")) {
      if (!links.has(slug)) links.set(slug, []);
      if (map.get(+term)) links.get(slug).push(map.get(+term));
    }
    let linked = 0;
    for (const p of await allProducts()) {
      if (!links.has(p.slug)) continue;
      // Public content needs SEO fields (constitution 24.3): from the title and the short description.
      const text = (h) => String(h || '').replace(/<[^>]+>/g, ' ').replace(/&[a-z#0-9]+;/gi, ' ').replace(/\s+/g, ' ').trim();
      const cut = (t, n) => (t.length <= n ? t : t.slice(0, t.lastIndexOf(' ', n - 1) > n / 2 ? t.lastIndexOf(' ', n - 1) : n - 1) + '…');
      const meta = {};
      if (!p.meta?.seo_title) meta.seo_title = cut(text(p.title), 60);
      if (!p.meta?.seo_description) meta.seo_description = cut(text(p.excerpt || p.content || p.title), 155);
      await mcp('content.update', { id: p.id, terms: { locations: links.get(p.slug) }, ...(Object.keys(meta).length ? { meta } : {}) });
      linked++;
    }
    console.log(`locations: ${map.size} terms, ${linked} products linked`);
  }

  if (want('authors')) {
    // The demo's product authors: WordPress user 1 ("User 1", 45 products) and user 3 ("User 2", 3 products).
    const credFile = path.join(root, '.dev-credentials');
    const users = items(await mcp('users.list', { search: 'husky-user', limit: 20 }));
    const ids = {};
    for (const [n, wp] of [[1, 1], [2, 3]]) {
      const login = `husky-user${n}`;
      let u = users.find((x) => x.login === login);
      if (!u) {
        const key = `HUSKY_USER${n}_PASSWORD`;
        let pass = creds[key];
        if (!pass) {
          pass = [...crypto.getRandomValues(new Uint8Array(18))].map((b) => b.toString(36).padStart(2, '0')).join('').slice(0, 24);
          fs.appendFileSync(credFile, `
# HUSKY demo product authors (tools/husky-demo-setup.mjs, step authors), login husky-user${n}
${key}=${pass}
`);
        }
        u = { id: (await mcp('users.create', { login, email: `${login}@example.test`, role: 'author', password: pass, display_name: `User ${n}` })).id };
      }
      ids[wp] = u.id;
    }
    const byAuthor = new Map(sql("SELECT post_name, post_author FROM wp_posts WHERE post_type = 'product' AND post_status = 'publish'").map(([sl, a]) => [sl, +a]));
    let n = 0;
    for (const p of await allProducts()) {
      const target = ids[byAuthor.get(p.slug)];
      if (target && p.author?.id !== target) { await mcp('content.update', { id: p.id, author_id: target }); n++; }
    }
    console.log(`authors: User 1 = ${ids[1]}, User 2 = ${ids[3]}, ${n} products updated`);
  }

  let homeId;
  if (want('home') || want('menus')) {
    const html = `<ul class="woof-demo-sites-list">
<li><a href="https://demo-sd.products-filter.com/" title="Smart Designer woo products filter demo" target="_blank" rel="noopener"><strong style="color:red">&#x1f3a8; Smart Designer</strong> demo</a></li>
<li><a href="${site}/shop/" title="Basic woo products filter demo">HUSKY Basic demo</a></li>
<li><a href="${LIVE}/filter-front-builder-demo/" title="Filter front builder demo" target="_blank" rel="noopener">&#x1f3d7;&#xfe0f; HUSKY filter front builder – create custom filter <em>directly on site front</em></a></li>
<li><a href="https://turbo.products-filter.com/" title="Turbo woo products filter demo" target="_blank" rel="noopener">HUSKY Turbo demo ~24 000 products</a></li>
<li><a href="https://demo10k.products-filter.com/" title="10k woo products filter demo" target="_blank" rel="noopener">HUSKY 10k demo ~10 000 products</a></li>
<li><a href="${LIVE}/elementor/" title="Elementor and woo products filter demo" target="_blank" rel="noopener"><strong style="color:red">&#x1f9e9; Elementor</strong> &amp; HUSKY products filter</a></li>
<li><a href="${LIVE}/wpbakery-page-builder/" title="WPBakery Page Builder and woo products filter demo" target="_blank" rel="noopener">WPBakery Page Builder &amp; HUSKY products filter</a></li>
<li><a href="${LIVE}/demonstration-of-woot-and-woof-compatibility/" title="WooCommerce Products Tables and woo products filter demo" target="_blank" rel="noopener">WooCommerce Products Tables &amp; HUSKY products filter</a></li>
<li><a href="https://demo-divi.products-filter.com/" title="DIVI wordpress theme and woo products filter demo" target="_blank" rel="noopener"><strong style="color:red">DIVI</strong> wordpress theme &amp; HUSKY products filter</a></li>
<li><a href="https://demo-avada.products-filter.com/" title="Avada wordpress theme and woo products filter demo" target="_blank" rel="noopener">Avada wordpress theme &amp; HUSKY products filter</a></li>
<li><a href="https://demo-flatsome.products-filter.com/" title="Flatsome wordpress theme and woo products filter demo" target="_blank" rel="noopener">Flatsome wordpress theme &amp; HUSKY products filter</a></li>
<li><a href="https://demo-x.products-filter.com/" title="X wordpress theme and woo products filter demo" target="_blank" rel="noopener">X wordpress theme &amp; HUSKY products filter</a></li>
</ul>`;
    const found = items(await mcp('content.find', { type: 'page', slug: 'husky-demo', status: 'any', limit: 1 }))[0];
    const meta = { page_template: 'template-fullwidth', seo_title: 'HUSKY Products Filter demo on WP Rust', seo_description: 'Demo shop of the HUSKY products filter: categories, colors, brands, sizes, price and weight sliders, in stock and on sale filters, purchasable products with cart and checkout.' };
    homeId = found ? found.id : (await mcp('content.create', { type: 'page', title: 'HUSKY demo', slug: 'husky-demo', status: 'publish', content: html, meta })).id;
    if (found) await mcp('content.update', { id: homeId, content: html, status: 'publish', meta });
    if (want('home')) {
      await mcp('settings.set', { group: 'reading', key: 'show_on_front', value: 'page' });
      await mcp('settings.set', { group: 'reading', key: 'page_on_front', value: homeId });
      console.log(`home: page ${homeId} is the front page`);
      // Shop pages and the home page take no comments (WooCommerce creates them closed).
      const sp = (await mcp('settings.get', { group: 'shop_products' })) || {};
      for (const [id, title] of [[homeId, 'HUSKY demo'], [sp.cart_page_id, 'Cart'], [sp.checkout_page_id, 'Checkout'], [sp.myaccount_page_id, 'My account']]) {
        if (!id) continue;
        const pg = (await mcp('content.get', { id })) || {};
        const m = { comment_status: 'closed' };
        if (!pg.meta?.seo_title) m.seo_title = `${title} – HUSKY Products Filter demo`;
        if (!pg.meta?.seo_description) m.seo_description = `${title} of the HUSKY Products Filter demo shop on WP Rust: purchasable demo products, cart, checkout and customer account.`;
        await mcp('content.update', { id, meta: m });
      }
      console.log('home: comments closed on the home, cart, checkout and account pages');
    }
  }

  if (want('menus')) {
    const cats = await termsOf('product_cat');
    const cat = (slug) => cats.find((c) => c.slug === slug);
    let next = 1;
    const it = (title, url, extra = {}) => ({ id: next++, type: 'custom', object: 'custom', object_id: 0, parent: 0, title, url, target: '', attr_title: '', classes: '', xfn: '', description: '', ...extra });
    const term = (title, slug, extra = {}) => (cat(slug) ? { ...it(title, ''), type: 'taxonomy', object: 'product_cat', object_id: cat(slug).id, ...extra } : it(title, `${site}/shop/`, extra));
    const primary = [];
    const add = (item, parent) => { if (parent) item.parent = parent.id; primary.push(item); return item; };
    add(it('Home', `${site}/`));
    add(it('Builder', `${LIVE}/filter-front-builder-demo/`, { target: '_blank' }));
    add(it('Smart Designer', 'https://demo-sd.products-filter.com/', { target: '_blank' }));
    const demo = add(it('Demo pages', ''));
    const c1 = add(it('Сreatively', ''), demo);
    add(it('Filter front builder widget', `${LIVE}/filter-front-builder-demo/`, { classes: 'uil-cog', target: '_blank' }), c1);
    add(it('Filter front builder horizontal', `${LIVE}/filter-front-builder-demo-2/`, { classes: 'uil-cog', target: '_blank' }), c1);
    add(it('Hierarchy drop-down', `${site}/shop/?locations=ukraine`, { classes: 'uil-sitemap' }), c1);
    add(it('Color', `${site}/shop/?pa_color=blue`, { classes: 'uil-palette' }), c1);
    add(it('Images', `${site}/shop/?pa_season=summer`, { classes: 'uil-picture' }), c1);
    add(it('Width, height, length, weight', `${site}/shop/?weight_min=3&weight_max=8`, { classes: 'uil-ruler' }), c1);
    add(it('Quick Search', `${site}/?s=shirt&post_type=product`, { classes: 'uil-search-plus' }), c1);
    const c2 = add(it('Reach', ''), demo);
    add(it('Hidden search form', `${LIVE}/hidden-search-form/`, { classes: 'uil-eye-slash', target: '_blank' }), c2);
    add(it('Step by step filter 1', `${LIVE}/step-by-step-filter-1/`, { classes: 'uil-skip-forward', target: '_blank' }), c2);
    add(it('Step by step filter 2', `${LIVE}/step-by-step-filter-2/`, { classes: 'uil-skip-forward', target: '_blank' }), c2);
    add(it('Taxonomy range slider', `${site}/shop/?pa_tissue_density_range=d30,d40,d50,d60`, { classes: 'uil-arrows-merge' }), c2);
    add(it('Slideout', `${LIVE}/slideout/`, { classes: 'uil-fidget-spinner', target: '_blank' }), c2);
    add(it('HUSKY not-widget', `${LIVE}/woof-not-widget/`, { classes: 'uil-eye-slash', target: '_blank' }), c2);
    const c3 = add(it('More', ''), demo);
    add(it('Custom template and search form as 1 button', `${LIVE}/custom-template-and-search-form-as-1-button/`, { classes: 'uil-file-redo-alt', target: '_blank' }), c3);
    add(it('Template extension + HIDDEN search form', `${LIVE}/template-extension/`, { classes: 'uil-file-search-alt', target: '_blank' }), c3);
    add(it('Custom marketing link', `${site}/shop/?pa_season=spring&pa_size=xxl`, { classes: 'uil-megaphone' }), c3);
    add(it('WOOT Ajax Search', `${LIVE}/ajax-search-for-woocommerce/`, { classes: 'uil-game-structure', target: '_blank' }), c3);
    add(it('Taxonomy Chain Menu', `${LIVE}/taxonomy-chain-menu/`, { classes: 'uil-slider-h-range', target: '_blank' }), c3);
    const fa = add(it('Filter adaptation', ''));
    const fa1 = add(it('Dynamic recount in work', ''), fa);
    add(term('Level 1: Clothes', 'clothing'), fa1);
    add(term('Level 2: Man clothes', 'man'), fa1);
    add(term('Level 3: Man Pullover', 'pullover'), fa1);
    add(it('Brands', '', { classes: 'brands-menu' }));
    const more = add(it('More demo', ''));
    add(it('Smart Designer', 'https://demo-sd.products-filter.com/', { target: '_blank' }), add(it('Constructor', ''), more));
    add(it('10 000 products', 'https://demo10k.products-filter.com/', { target: '_blank' }), add(it('Perfomance', ''), more));
    add(it('Turbo Mode', 'https://turbo.products-filter.com/', { target: '_blank' }), add(it('Quick search', ''), more));
    add(it('Codex', 'https://products-filter.com/codex/', { target: '_blank' }));
    const compatible = [
      it('WOOT', `${LIVE}/demonstration-of-woot-and-woof-compatibility/`, { target: '_blank' }),
      it('Taxonomy Chain Menu', `${LIVE}/taxonomy-chain-menu/`, { target: '_blank' }),
      it('Elementor', `${LIVE}/elementor/`, { target: '_blank' }),
      it('WP Bakery Page Builder (Visual Composer)', `${LIVE}/wpbakery-page-builder/`, { target: '_blank' }),
      it('DIVI WordPress theme', 'https://demo-divi.products-filter.com/', { target: '_blank' }),
      it('Avada WordPress theme', 'https://demo-avada.products-filter.com/', { target: '_blank' }),
      it('Flatsome WordPress theme', 'https://demo-flatsome.products-filter.com/', { target: '_blank' }),
      it('X WordPress theme', 'https://demo-x.products-filter.com/', { target: '_blank' }),
      it('Make page builders and custom template filterable', 'https://products-filter.com/make-page-builders-and-custom-template-filterable/', { target: '_blank', classes: 'catemenu-button' }),
    ];
    const menus = [{ id: 9001, name: 'HUSKY main menu', auto_add: false, items: primary }, { id: 9002, name: 'Compatible', auto_add: false, items: compatible }];
    const cur = (await mcp('settings.get', { group: 'menus' })) || {};
    const others = cur.menus;
    const keep = (Array.isArray(others) ? others : []).filter((m) => ![9001, 9002].includes(m.id));
    await mcp('settings.set', { group: 'menus', key: 'menus', value: [...keep, ...menus] });
    const assign = cur.assign || {};
    await mcp('settings.set', { group: 'menus', key: 'assign', value: { ...(typeof assign === 'object' ? assign : {}), primary: 9001, compatible: 9002, mobile: 9001 } });
    const nid = cur.next_id || 1;
    if (nid < 10000) await mcp('settings.set', { group: 'menus', key: 'next_id', value: 10000 });
    console.log(`menus: main ${primary.length} items, compatible ${compatible.length} items`);
  }

  if (want('filter')) {
    // The demo's sidebar filter, in its order (woof_settings items_order) with its views.
    const tip = 'Here is any tooltip text if you need it!';
    const items = [
      { key: 'product_cat', source: 'tax', orderby: 'custom', view: 'checkbox', label: 'Product Categories', hierarchy: true, show_desc: true, toggle: 'opened', tooltip: tip, max_shown: 0 },
      { key: 'price', source: 'price', view: 'slider', label: 'Price Filter' },
      { key: 'pa_color', source: 'tax', orderby: 'custom', view: 'color', label: 'Product Color', toggle: 'opened', tooltip: tip, max_shown: 0 },
      { key: 'product_brand', source: 'tax', orderby: 'id', view: 'image', label: 'Brands (As SVG Images)', toggle: 'opened', max_shown: 0 },
      { key: 'pa_season', source: 'tax', orderby: 'custom', view: 'image', label: 'Product Season', toggle: 'opened', max_shown: 0 },
      { key: 'pa_collection', source: 'tax', orderby: 'custom', view: 'select', label: 'Product Collection', placeholder: 'Product Collection' },
      { key: 'locations', source: 'tax', orderby: 'id', view: 'hierarchy', label: 'The Locations (Hierarchy Drop-Down)', levels: ['Distributors Country', 'Distributors City', 'Distributors District'] },
      { key: 'pa_size', source: 'tax', orderby: 'custom', view: 'label', label: 'Product Size', toggle: 'opened', max_shown: 0 },
      { key: 'pa_tissue_density_range', source: 'tax', view: 'terms_slider', label: 'Tissue Density Range - Terms Range Slider' },
      { key: 'weight', source: 'meta', view: 'slider', label: 'Weight (Meta Field)', inputs: true, postfix: 'kg.' },
      { key: 'length', source: 'meta', view: 'slider', label: 'Length (Meta Field)', inputs: true, postfix: 'mm.' },
      { key: 'product_tag', source: 'tax', orderby: 'id', view: 'radio', label: 'Product Tags', toggle: 'opened', tooltip: tip, max_shown: 0 },
      { key: 'by_author', source: 'author', view: 'checkbox', label: 'Select A Product Author' },
      { key: 'instock', source: 'stock', view: 'toggle', label: 'In stock' },
      { key: 'onsale', source: 'sale', view: 'toggle', label: 'On sale', count: true },
      { key: 'stock', source: 'meta', view: 'slider', label: 'Stock Quantity' },
    ];
    const forms = (await mcp('product_filter.forms_list', {})).forms || [];
    const mine = forms.find((x) => x.name === 'HUSKY demo');
    const r = await mcp('product_filter.form_save', { ...(mine ? { id: mine.id } : {}), name: 'HUSKY demo', content_type: 'product', items });
    console.log(`filter: form ${r.id} (${items.length} sections)${(r.warnings || []).length ? ' warnings: ' + r.warnings.join('; ') : ''}`);
  }

  if (want('widgets')) {
    const forms = (await mcp('product_filter.forms_list', {})).forms || [];
    const form = forms.find((x) => x.name === 'HUSKY demo') || forms[0];
    const instances = {
      text: {
        2: { title: '', text: '<div class="woof-notice">WP Rust: Rust, MariaDB. Designed: as widget for a sidebar, and as shortcode!</div>', filter: false },
        3: { title: 'HUSKY Products Filter', text: form ? `[product_filter id="${form.id}"]` : '', filter: false },
        4: { title: '', text: '<p><a class="btn" href="https://pluginus.net/support/forum/woof-woocommerce-products-filter/" target="_blank" rel="noopener">Questions about the plugin?</a></p>', filter: false },
        5: { title: '', text: '<p style="text-align:center"><a class="btn" href="https://demo-sd.products-filter.com/" target="_blank" rel="noopener">Smart Designer Demo</a></p>', filter: false },
      },
    };
    await mcp('settings.set', { group: 'widgets', key: 'instances', value: instances });
    await mcp('settings.set', { group: 'widgets', key: 'sidebars', value: { sidebar: ['text-2', 'text-3', 'text-4', 'text-5'], footer: [], wp_inactive_widgets: [] } });
    console.log(`widgets: notice, filter form ${form ? form.id : '(none yet)'}, two buttons`);
  }
  console.log('done');
}
main().catch((e) => { console.error(e); process.exit(1); });
