// E2E: the Comments screen with WordPress' edit-comments.js — approve, reply, quick edit,
// trash + restore, the moderation bubble, and the front thread.
// usage: node tools/e2e/comments.mjs   (needs at least two comments on post 1, one of them pending)
import { start, checker, BS, sleep } from './lib.mjs';

const t = checker('comments');
const b = await start();
const rowClass = (id) => `((document.getElementById('comment-${id}')||{}).className||'')`;

await b.go('edit-comments?comment_status=all', 2500);
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors on edit-comments (${await b.evaluate('window.__errs.join(" | ")')})`);
const ids = await b.evaluate(`[...document.querySelectorAll('#the-comment-list tr[id^=comment-]')].map(r => +r.id.slice(8))`);
t.ok(ids.length >= 2, `list shows comments (${ids.join(',')})`);
const [first, second] = [Math.min(...ids), Math.max(...ids)];
const bubbleBefore = await b.evaluate(`+(document.querySelector('#menu-comments .pending-count')||{}).textContent||0`);

// Approve through dim-comment.
if ((await b.evaluate(rowClass(first))).includes('unapproved')) {
  await b.evaluate(`document.querySelector('#comment-${first} .approve a').click()`);
  t.ok(await b.until(`!${rowClass(first)}.includes('unapproved')`), 'Approve switches the row to approved without reload');
  await sleep(500);
  await b.go('edit-comments?comment_status=all', 2000);
  t.ok((await b.evaluate(rowClass(first))).includes('approved') && !(await b.evaluate(rowClass(first))).includes('unapproved'), 'approval is stored');
  const bubbleAfter = await b.evaluate(`+(document.querySelector('#menu-comments .pending-count')||{}).textContent||0`);
  t.ok(bubbleAfter === bubbleBefore - 1, `moderation bubble ${bubbleBefore} -> ${bubbleAfter}`);
}

// Reply inline (replyto-comment).
const before = await b.evaluate(`document.querySelectorAll('#the-comment-list tr[id^=comment-]').length`);
await b.evaluate(`document.querySelector('#comment-${first} .reply button').click()`);
t.ok(await b.until(`document.getElementById('replyrow') && document.getElementById('replyrow').style.display !== 'none'`), 'Reply opens the inline reply row');
await b.evaluate(`document.getElementById('replycontent').value = 'Admin reply from e2e ' + Date.now(); document.querySelector('#replysubmit .save').click()`);
t.ok(await b.until(`document.querySelectorAll('#the-comment-list tr[id^=comment-]').length > ${before}`), 'Submit Reply adds the new row');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors after reply (${await b.evaluate('window.__errs.join(" | ")')})`);

// Quick edit (edit-comment).
await b.go('edit-comments?comment_status=all', 2000);
await b.evaluate(`document.querySelector('#comment-${second} .quickedit button').click()`);
t.ok(await b.until(`document.getElementById('replyrow') && document.getElementById('replyrow').style.display !== 'none' && document.getElementById('edithead').style.display !== 'none'`), 'Quick Edit opens the editor with author fields');
const stamp = 'Edited by e2e ' + Date.now();
await b.evaluate(`document.getElementById('replycontent').value = ${JSON.stringify(stamp)}; document.querySelector('#replysubmit .save').click()`);
t.ok(await b.until(`(document.querySelector('#comment-${second} .column-comment')||{}).textContent?.includes(${JSON.stringify(stamp)})`), 'Quick Edit updates the row');
await b.go('edit-comments?comment_status=all', 2000);
t.ok(await b.evaluate(`(document.querySelector('#comment-${second} .column-comment')||{}).textContent?.includes(${JSON.stringify(stamp)})`), 'quick edit is stored');

// Trash with undo, then restore from the Trash view.
await b.evaluate(`document.querySelector('#comment-${second} .trash a').click()`);
t.ok(await b.until(`document.querySelector('#undo-${second}') || !document.getElementById('comment-${second}') || getComputedStyle(document.getElementById('comment-${second}')).display === 'none'`), 'Trash hides the row (undo offered)');
await sleep(800);
await b.go('edit-comments?comment_status=trash', 2000);
t.ok(await b.evaluate(`!!document.getElementById('comment-${second}')`), 'comment is in the Trash view');
await b.evaluate(`document.querySelector('#comment-${second} .untrash a').click()`);
await sleep(1500);
await b.go('edit-comments?comment_status=all', 2000);
t.ok(await b.evaluate(`!!document.getElementById('comment-${second}')`), 'Restore brings it back');

// Front: approved comments are shown in the thread.
await b.go(`${BS.url}/hello-world/`, 2000);
t.ok(await b.evaluate(`!!document.querySelector('#comment-${first} .comment-content')`), 'approved comment is on the front');
t.ok(await b.evaluate(`!!document.querySelector('#comments .children')`), 'the admin reply is nested under it');
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors on the front');

b.close();
t.done();
