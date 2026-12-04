// E2E: Quick Edit and Bulk Edit of the posts list with WordPress' inline-edit-post.js.
// usage: node tools/e2e/quick-edit.mjs
import { start, checker, sleep } from './lib.mjs';

const t = checker('quick-edit');
const b = await start();
const ready = `typeof inlineEditPost === 'object' && !!document.getElementById('inline-edit')`;
await b.go('edit', 1000);
t.ok(await b.until(ready, 10000), 'posts list with the Quick Edit form');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors (${await b.evaluate('window.__errs.join(" | ")')})`);
const ids = await b.evaluate(`[...document.querySelectorAll('#the-list tr[id^=post-]')].map(r => +r.id.slice(5))`);
t.ok(ids.length >= 2, `rows ${ids.join(',')}`);
const id = ids[0];
const original = await b.evaluate(`document.querySelector('#inline_${id} .post_title').textContent`);

// Quick Edit: change the title, save by ajax, the row is replaced.
await b.evaluate(`document.querySelector('#post-${id} .editinline').click()`);
t.ok(await b.until(`jQuery('#edit-${id}').is(':visible')`), 'Quick Edit opens under the row');
t.ok((await b.evaluate(`document.querySelector('#edit-${id} input[name=post_title]').value`)) === original, 'the form is filled from the row data');
const changed = original + ' (QE)';
await b.evaluate(`document.querySelector('#edit-${id} input[name=post_title]').value = ${JSON.stringify(changed)}; document.querySelector('#edit-${id} .save').click()`);
t.ok(await b.until(`!document.getElementById('edit-${id}') && (document.querySelector('#post-${id} .row-title')||{}).textContent === ${JSON.stringify(changed)}`), 'Update replaces the row with the new title');
await b.go('edit', 1500);
t.ok((await b.evaluate(`(document.querySelector('#post-${id} .row-title')||{}).textContent`)) === changed, 'title is stored');
// Back to the original title.
await b.evaluate(`document.querySelector('#post-${id} .editinline').click()`);
await b.until(`jQuery('#edit-${id}').is(':visible')`);
await b.evaluate(`document.querySelector('#edit-${id} input[name=post_title]').value = ${JSON.stringify(original)}; document.querySelector('#edit-${id} .save').click()`);
t.ok(await b.until(`(document.querySelector('#post-${id} .row-title')||{}).textContent === ${JSON.stringify(original)}`), 'second Quick Edit restores the title');

// Bulk Edit: close comments on two posts, then open them again.
const two = ids.slice(0, 2);
const bulk = async (value) => {
  await b.go('edit', 1500);
  await b.until(ready, 10000);
  await b.evaluate(`${JSON.stringify(two)}.forEach(i => document.getElementById('cb-select-' + i).checked = true); document.getElementById('bulk-action-selector-top').value = 'edit'; document.getElementById('doaction').click()`);
  const open = await b.until(`jQuery('#bulk-edit').is(':visible')`);
  await b.evaluate(`document.querySelector('#bulk-edit select[name=comment_status]').value = '${value}'; document.getElementById('bulk_edit').click()`);
  await b.until(`location.search.includes('updated=')`, 10000);
  return open;
};
t.ok(await bulk('closed'), 'Bulk Edit opens for the checked posts');
t.ok(await b.evaluate(`!!document.querySelector('.notice-success')`), 'notice after Bulk Edit');
t.ok((await b.evaluate(`${JSON.stringify(two)}.map(i => document.querySelector('#inline_' + i + ' .comment_status').textContent).join(',')`)) === 'closed,closed', 'comments closed on both posts');
await bulk('open');
t.ok((await b.evaluate(`${JSON.stringify(two)}.map(i => document.querySelector('#inline_' + i + ' .comment_status').textContent).join(',')`)) === 'open,open', 'comments open again');
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors at the end');

b.close();
t.done();
