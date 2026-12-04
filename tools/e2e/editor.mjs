// E2E: editor boxes with WordPress' own scripts — Screen Options toggles, Custom Fields (add-meta /
// delete-meta), Discussion (comments closed on the front), Comments box "Add Comment".
// usage: node tools/e2e/editor.mjs [post id, default 1]
import { start, checker, BS, sleep } from './lib.mjs';

const postId = +(process.argv[2] || 1);
const t = checker('editor');
const b = await start();
const edit = `post?post=${postId}&action=edit`;
const ready = `typeof commentReply === 'object' && typeof postboxes === 'object'`;

await b.go(edit, 1000);
t.ok(await b.until(ready, 15000), 'editor scripts ready');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors (${await b.evaluate('window.__errs.join(" | ")')})`);
for (const box of ['postcustom', 'commentstatusdiv', 'commentsdiv', 'slugdiv']) {
  t.ok(await b.evaluate(`!!document.getElementById('${box}')`), `box ${box} exists`);
}
// Screen Options: show the hidden boxes (saved by ajax hidden-columns... like WordPress).
for (const box of ['postcustom', 'commentstatusdiv', 'commentsdiv']) {
  await b.evaluate(`(() => { const i = document.querySelector('#adv-settings input[value=${box}]'); if (i && !i.checked) i.click(); })()`);
}
t.ok(await b.until(`jQuery('#postcustom').is(':visible') && jQuery('#commentstatusdiv').is(':visible')`), 'Screen Options shows hidden boxes');
await sleep(800);
await b.go(edit, 1000);
await b.until(ready, 15000);
t.ok(await b.evaluate(`jQuery('#postcustom').is(':visible')`), 'shown boxes stay shown after reload');

// Custom Fields.
const key = 'e2e_field_' + Date.now();
await b.evaluate(`document.getElementById('metakeyinput').value = '${key}'; document.getElementById('metavalue').value = 'first value'; document.getElementById('newmeta-submit').click()`);
t.ok(await b.until(`[...document.querySelectorAll('#the-list input[name$="[key]"]')].some(i => i.value === '${key}')`), 'Add Custom Field adds a row');
await b.go(edit, 1000);
await b.until(ready, 15000);
const mid = await b.evaluate(`(() => { const i = [...document.querySelectorAll('#the-list input[name$="[key]"]')].find(i => i.value === '${key}'); return i ? +i.id.split('-')[1] : 0; })()`);
t.ok(mid > 0, `custom field stored (meta id ${mid})`);
await b.evaluate(`document.getElementById('meta-${mid}-value').value = 'second value'; document.getElementById('meta-${mid}-submit').click()`);
await sleep(1500);
await b.go(edit, 1000);
await b.until(ready, 15000);
t.ok((await b.evaluate(`(document.getElementById('meta-${mid}-value')||{}).value`)) === 'second value', 'Update changes the value');
await b.evaluate(`document.querySelector('#meta-${mid} .deletemeta').click()`);
t.ok(await b.until(`!document.getElementById('meta-${mid}') || getComputedStyle(document.getElementById('meta-${mid}')).display === 'none'`), 'Delete removes the row');
await sleep(1000);
await b.go(edit, 1000);
await b.until(ready, 15000);
t.ok(await b.evaluate(`!document.getElementById('meta-${mid}')`), 'deleted field is gone after reload');

// Comments box: Add Comment.
const rowsBefore = await b.evaluate(`document.querySelectorAll('#commentsdiv #the-comment-list tr').length`);
await b.evaluate(`document.querySelector('#add-new-comment button').click()`);
t.ok(await b.until(`jQuery('#replyrow').is(':visible')`), 'Add Comment opens the reply row');
await b.evaluate(`document.getElementById('replycontent').value = 'Comment added from the editor ' + Date.now(); document.querySelector('#replysubmit .save').click()`);
t.ok(await b.until(`document.querySelectorAll('#commentsdiv #the-comment-list tr').length > ${rowsBefore}`), 'the new comment appears in the box');

// Discussion: close comments, check the front, open again.
const setDiscussion = async (open) => {
  await b.go(edit, 1000);
  await b.until(ready, 15000);
  await b.evaluate(`document.getElementById('comment_status').checked = ${open}; document.getElementById('publish').click()`);
  await b.until(`location.search.includes('message=')`, 15000);
};
await setDiscussion(false);
await b.go(`${BS.url}/?p=${postId}`, 2000);
t.ok(await b.evaluate(`!document.getElementById('respond')`), 'closed: no comment form on the front');
t.ok(await b.evaluate(`!!document.querySelector('#comments .comment')`), 'closed: existing comments still shown');
await setDiscussion(true);
await b.go(`${BS.url}/?p=${postId}`, 2000);
t.ok(await b.evaluate(`!!document.getElementById('respond')`), 'open again: the form is back');

b.close();
t.done();
