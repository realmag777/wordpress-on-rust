// E2E: create a taxonomy and a content type from Settings, wait for the graceful restart,
// use them (menu, terms, editor box, front archive), then delete both.
// usage: node tools/e2e/structure.mjs
import { start, checker, BS, sleep } from './lib.mjs';

const t = checker('structure');
const b = await start();
const tax = 'e2ebrand', type = 'e2eevent';

const submit = async (page, fields, checks = {}) => {
  await b.go(page, 1500);
  await b.evaluate(`(() => {
    const f = document.querySelector('form.validate');
    const set = ${JSON.stringify(fields)};
    for (const [k, v] of Object.entries(set)) { const el = f.querySelector('[name="' + k + '"]'); if (el.type === 'checkbox') el.checked = !!v; else el.value = v; }
    const checks = ${JSON.stringify(checks)};
    for (const [name, values] of Object.entries(checks)) f.querySelectorAll('[name="' + name + '"]').forEach(cb => cb.checked = values.includes(cb.value));
    f.querySelector('#submit').click();
  })()`);
  await b.until(`location.search.includes('message=') || !!document.querySelector('.notice-error')`, 10000);
};
// Waits until the new worker serves the item (menu link present).
const appliedMenu = async (href) => {
  for (let i = 0; i < 30; i++) {
    await b.go('index', 1000);
    if (await b.evaluate(`!!document.querySelector('#adminmenu a[href$="${href}"]')`)) return true;
    await sleep(1000);
  }
  return false;
};

// 1. Taxonomy.
await submit('taxonomies', { id: tax, label: 'E2E Brands', singular: 'E2E Brand', hierarchical: false, public: true, show_admin_column: true }, { 'object_types[]': ['post'] });
t.ok(await b.evaluate(`location.search.includes('message=added')`), `taxonomy saved (${await b.evaluate(`(document.querySelector('.notice-error')||{}).textContent||''`)})`);
t.ok(await appliedMenu(`edit-tags?taxonomy=${tax}`), 'after the restart the taxonomy is in the Posts menu');
// Bad key is refused with a message.
await submit('taxonomies', { id: 'category', label: 'X' }, { 'object_types[]': ['post'] });
t.ok(await b.evaluate(`(document.querySelector('.notice-error')||{}).textContent.includes('reserved')`), 'reserved key refused');

// Terms of the new taxonomy and its box in the editor.
await b.go(`edit-tags?taxonomy=${tax}`, 1500);
t.ok(await b.evaluate(`!!document.getElementById('tag-name')`), 'terms screen of the new taxonomy');
await b.go('post?post=1&action=edit', 1500);
t.ok(await b.until(`!!document.getElementById('tagsdiv-${tax}')`, 10000), 'editor shows the new taxonomy box');

// 2. Content type using the taxonomy.
await submit('content-types', { id: type, label: 'E2E Events', singular: 'E2E Event', public: true, has_archive: true, rewrite_slug: 'e2e-events', menu_position: 26 }, { 'supports[]': ['title', 'editor'], 'taxonomies[]': [tax] });
t.ok(await b.evaluate(`location.search.includes('message=added')`), `content type saved (${await b.evaluate(`(document.querySelector('.notice-error')||{}).textContent||''`)})`);
t.ok(await appliedMenu(`edit?post_type=${type}`), 'after the restart the type has its menu');
await b.go(`post-new?post_type=${type}`, 2000);
t.ok(await b.until(`!!document.getElementById('title') && !!document.getElementById('tagsdiv-${tax}')`, 10000), 'Add E2E Event screen with the taxonomy box');
await b.evaluate(`document.getElementById('title').value = 'E2E event one'; document.getElementById('publish').click()`);
await b.until(`location.search.includes('message=')`, 10000);
await b.go(`${BS.url}/e2e-events/`, 1500);
t.ok(await b.evaluate(`document.body.textContent.includes('E2E event one')`), 'front archive /e2e-events/ lists the item');

// 3. Clean up: trash the event, delete the type and the taxonomy (with its terms).
await b.go(`edit?post_type=${type}`, 1500);
const ids = await b.evaluate(`[...document.querySelectorAll('#the-list tr[id^=post-]')].map(r => +r.id.slice(5))`);
for (const id of ids) {
  await b.evaluate(`location.href = document.querySelector('#post-${id} .trash a').href`);
  await sleep(1200);
}
await b.go(`content-types?edit=${type}`, 1500);
await b.evaluate(`window.confirm = () => true; document.querySelector('input[name=action][value=delete]').form.submit()`);
await b.until(`location.search.includes('message=deleted')`, 10000);
await b.go(`taxonomies?edit=${tax}`, 1500);
await b.evaluate(`window.confirm = () => true; const f = document.querySelector('input[name=action][value=delete]').form; f.querySelector('[name=delete_terms]').checked = true; f.submit()`);
t.ok(await b.until(`location.search.includes('message=deleted')`, 10000), 'deleted');
let gone = false;
for (let i = 0; i < 30 && !gone; i++) {
  await b.go('index', 1000);
  gone = await b.evaluate(`!document.querySelector('#adminmenu a[href$="edit?post_type=${type}"]') && !document.querySelector('#adminmenu a[href$="edit-tags?taxonomy=${tax}"]')`);
  if (!gone) await sleep(1000);
}
t.ok(gone, 'after the restart both are gone from the menu');
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors');

b.close();
t.done();
