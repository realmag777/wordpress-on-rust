// E2E: Settings > Permalinks — "Available tags" buttons (WordPress common.js), a custom structure with
// %author%, a structure without the post name refused, the original structure restored.
// usage: node tools/e2e/permalinks.mjs
import { start, checker, BS, request } from './lib.mjs';

const t = checker('permalinks');
const b = await start();
await b.go('options-permalink', 2000);
const original = await b.evaluate(`document.querySelector('#permalink_structure').value`);
t.ok((await b.evaluate(`document.querySelectorAll('.available-structure-tags button').length`)) === 10, 'ten tag buttons');

// Clicking tags fills the custom field and selects "Custom Structure".
await b.evaluate(`(() => { const i = document.querySelector('#permalink_structure'); i.value = '/'; i.focus(); i.setSelectionRange(1, 1); })()`);
for (const tag of ['%author%', '%postname%']) {
  await b.evaluate(`[...document.querySelectorAll('.available-structure-tags button')].find((x) => x.textContent.trim() === '${tag}').click()`);
  await b.evaluate(`(() => { const i = document.querySelector('#permalink_structure'); i.setSelectionRange(i.value.length, i.value.length); })()`);
}
const filled = await b.evaluate(`document.querySelector('#permalink_structure').value`);
t.ok(filled.includes('%author%') && filled.includes('%postname%'), `buttons insert tags: ${filled}`);
t.ok(await b.evaluate(`document.querySelector('#custom_selection').checked`), 'custom structure selected by the click');
t.ok(await b.evaluate(`[...document.querySelectorAll('.available-structure-tags button')].find((x) => x.textContent.trim() === '%author%').classList.contains('active')`), 'used tag is marked active');

// Save /%author%/%postname%/ and open a post by its new link.
const save = async (structure) => {
  await b.evaluate(`document.querySelector('#custom_selection').checked = true; document.querySelector('#permalink_structure').value = ${JSON.stringify(structure)}; document.querySelector('#submit').click()`);
  await b.until(`location.search.includes('settings-updated') || location.search.includes('error')`, 10000);
};
await save('/%author%/%postname%/');
t.ok(await b.evaluate(`location.search.includes('settings-updated')`), 'author structure saved');
await b.go('edit', 1500);
const link = await b.evaluate(`(document.querySelector('#the-list .row-actions .view a')||{}).href`);
t.ok(/\/[^/]+\/[^/]+\/$/.test(new URL(link).pathname), `post link uses the author: ${link}`);
const page = await request(link);
t.ok(page.statusCode === 200, `the author link opens (${page.statusCode})`);

// A structure without %postname%/%post_id% is refused.
await b.go('options-permalink', 1500);
await save('/%year%/%monthnum%/');
t.ok(await b.evaluate(`location.search.includes('error') && document.querySelector('.notice-error') !== null`), 'structure without the post name refused');
await b.go('options-permalink', 1500);
t.ok((await b.evaluate(`document.querySelector('#permalink_structure').value`)) === '/%author%/%postname%/', 'refused structure not stored');

// Restore.
const known = ['', '/%year%/%monthnum%/%day%/%postname%/', '/%year%/%monthnum%/%postname%/', '/archives/%post_id%', '/%postname%/'];
if (known.includes(original)) {
  await b.evaluate(`document.querySelector('input[name=selection][value="${original}"]').checked = true; document.querySelector('#submit').click()`);
  await b.until(`location.search.includes('settings-updated')`, 10000);
} else {
  await save(original);
}
await b.go('options-permalink', 1500);
t.ok((await b.evaluate(`document.querySelector('#permalink_structure').value`)) === original, `restored ${original}`);
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors');
b.close();
void BS;
t.done();
