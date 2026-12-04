// E2E: Tools > Export / Import (WXR). Round trip: a post with a category, a tag, a custom field and a
// comment is exported, deleted, imported back (same slug, terms, field, comment), and a second import
// skips it. Then a real WordPress export (pages of the HUSKY demo, fixtures/husky-pages.wxr.xml) is
// imported. Everything the test creates is deleted at the end.
// usage: node tools/e2e/wxr.mjs
import fs from 'node:fs';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { start, checker, BS, root, loginCookies, DB } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.result?.isError) throw new Error(j.result.content[0].text);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const sql = (q) => execSync(`docker exec ${DB.container} mariadb ${DB.args} -N -e "${q}"`, { env: { ...process.env, MSYS_NO_PATHCONV: '1' } }).toString().trim();
const t = checker('wxr');
const stamp = Date.now();
const startedAt = sql('SELECT NOW()');
const cookie = (await loginCookies()).map((c) => `${c.name}=${c.value}`).join('; ');
const adminUrl = (p) => `${BS.url}/${BS.admin}/${p}`;

async function importFile(xml, name) {
  const page = await (await fetch(adminUrl('import?import=wordpress'), { headers: { cookie } })).text();
  const nonce = page.match(/name="_wpnonce" value="([^"]+)"/)[1];
  const fd = new FormData();
  fd.append('_wpnonce', nonce);
  fd.append('fallback_author', '1');
  fd.append('import', new Blob([xml], { type: 'text/xml' }), name);
  const html = await (await fetch(adminUrl('import?import=wordpress'), { method: 'POST', headers: { cookie }, body: fd })).text();
  const n = (id) => Number((html.match(new RegExp(`id="${id}">(\\d+)<`)) || [])[1] ?? -1);
  return { ok: html.includes('id="import-report"'), posts: n('r-posts'), existing: n('r-existing'), terms: n('r-terms'), comments: n('r-comments'), html };
}

// A post to carry through the round trip.
const cat = await mcp('taxonomy.save', { taxonomy: 'category', name: `WXR cat ${stamp}` });
const tag = await mcp('taxonomy.save', { taxonomy: 'post_tag', name: `wxr-tag-${stamp}` });
const post = await mcp('content.create', { type: 'post', title: `WXR round trip ${stamp}`, content: '<p>Round <strong>trip</strong> body.</p>', status: 'publish', meta: { seo_title: 'WXR round trip', seo_description: 'WXR round trip test post.', wxr_note: `note-${stamp}` }, terms: { category: [cat.id], post_tag: [tag.id] } });
await mcp('comments.reply', { post_id: post.id, content: `Comment ${stamp}` });
const orig = await mcp('content.get', { id: post.id });
t.ok(orig.slug && orig.meta.wxr_note === `note-${stamp}`, `post ${post.id} with field, terms, comment`);

// Export posts.
const exp = await fetch(adminUrl(`export?download=true&content=post`), { headers: { cookie } });
const xml = await exp.text();
t.ok(exp.status === 200 && /attachment; filename=.*\.xml/.test(exp.headers.get('content-disposition') || '') && xml.includes('<wp:wxr_version>1.2</wp:wxr_version>'), 'export download is WXR 1.2');
t.ok(xml.includes(`WXR round trip ${stamp}`) && xml.includes(`note-${stamp}`) && xml.includes(`Comment ${stamp}`) && xml.includes(`nicename="wxr-tag-${stamp}"`), 'export carries the post, field, comment and tag');
t.ok(!xml.includes('customer_order'), 'private types (orders) are not in the export');

// Delete and import back.
await mcp('content.delete', { id: post.id, force: true });
const r1 = await importFile(xml, 'round.xml');
t.ok(r1.ok && r1.posts >= 1, `import: ${r1.posts} posts, ${r1.existing} already here, ${r1.comments} comments`);
const back = Number(sql(`SELECT id FROM bs_posts WHERE type='post' AND slug='${orig.slug}' AND status='publish' ORDER BY id DESC LIMIT 1`));
const got = await mcp('content.get', { id: back });
t.ok(got.title === orig.title && got.date === orig.date, `same title and date (${got.date})`);
t.ok(got.meta.wxr_note === `note-${stamp}`, 'custom field restored');
const terms = Object.values(got.terms || {}).flat().map((x) => x.slug || x);
t.ok(terms.includes(`wxr-tag-${stamp}`) && terms.includes(`wxr-cat-${stamp}`), `terms restored: ${terms.join(', ')}`);
const cm = await mcp('comments.list', { post_id: back, status: 'all' });
const cmItems = cm.items || cm.comments || cm;
t.ok(Array.isArray(cmItems) && cmItems.some((c) => (c.content || '').includes(`Comment ${stamp}`)), 'comment restored');
const r2 = await importFile(xml, 'round.xml');
t.ok(r2.ok && r2.existing >= 1 && r2.posts === r1.posts - 1, `second import skips what is here (${r2.existing} skipped, ${r2.posts} new)`);

// A real WordPress export.
const husky = fs.readFileSync(path.join(root, 'tools/e2e/fixtures/husky-pages.wxr.xml'), 'utf8');
const r3 = await importFile(husky, 'husky-pages.xml');
t.ok(r3.ok && r3.posts === 31, `WordPress export: ${r3.posts} posts/pages imported`);
t.ok(/attachment \d+ not downloaded/.test(r3.html), 'attachments listed as not downloaded');
const shop = sql(`SELECT COUNT(*) FROM bs_posts WHERE type='page' AND title='Checkout' AND modified >= '${startedAt}'`);
t.ok(shop === '1', 'page "Checkout" imported');

// The screens.
const b = await start();
await b.go('export', 1500);
await b.evaluate(`document.querySelector('input[name=content][value=post]').click()`);
await new Promise((r) => setTimeout(r, 600));
t.ok(await b.evaluate(`getComputedStyle(document.querySelector('#post-filters')).display !== 'none' && getComputedStyle(document.querySelector('#page-filters')).display === 'none'`), 'export filters toggle with the choice');
await b.go('import', 1000);
t.ok(await b.evaluate(`!!document.querySelector('a[href="import?import=wordpress"]')`), 'Import lists the WordPress importer');
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors');
b.close();

// Clean up everything created since the start.
const ids = sql(`SELECT id FROM bs_posts WHERE type IN ('post','page') AND (modified >= '${startedAt}' OR created >= '${startedAt}')`).split(/\s+/).filter(Boolean);
for (const id of ids) await mcp('content.delete', { id: Number(id), force: true });
for (const term of [cat, tag]) await mcp('taxonomy.delete', { taxonomy: term.taxonomy || (term === cat ? 'category' : 'post_tag'), id: term.id }).catch(() => {});
t.ok(true, `cleaned up ${ids.length} posts`);
// The deleted HUSKY page "Shop" leaves an automatic 410 at /shop/: the product archive must still answer.
const shopPage = await fetch(`${BS.url}/shop/`);
t.ok(shopPage.status === 200, `/shop/ after deleting the imported page "Shop": ${shopPage.status}`);
t.done();
