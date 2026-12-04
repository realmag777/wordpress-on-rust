// E2E: Settings > Discussion — "Break comments into pages" (2 top-level per page, last page by default,
// ?cpage=N links, older/newer order) and the comment cookies opt-in (a guest comment with consent sets the
// cookies, the form is refilled by JS; without consent the cookies are cleared). Settings are restored.
// usage: node tools/e2e/discussion.mjs
import fs from 'node:fs';
import path from 'node:path';
import { start, checker, BS, root, request, sleep } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.result?.isError) throw new Error(j.result.content[0].text);
  const v = j.result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const t = checker('discussion');
const stamp = Date.now();
const post = await mcp('content.create', { type: 'post', title: `E2E paging ${stamp}`, content: '<p>Comment paging test.</p>', status: 'publish', meta: { seo_title: 'E2E paging', seo_description: 'Comment paging test post.' } });
const postId = post.id;
for (let i = 1; i <= 5; i++) {
  await mcp('comments.reply', { post_id: postId, content: `Top comment ${i}` });
  await sleep(1100); // distinct created seconds keep the order unambiguous
}
const url = (await mcp('content.get', { id: postId })).url;
t.ok(!!url, `post with 5 comments: ${url}`);

const b = await start();
// Settings: pages of 2, last page by default.
await b.go('options-discussion', 1500);
const before = await b.evaluate(`JSON.stringify({p: document.querySelector('#page_comments').checked, n: document.querySelector('#comments_per_page').value, d: document.querySelector('#default_comments_page').value, o: document.querySelector('#comment_order').value})`);
await b.evaluate(`document.querySelector('#page_comments').checked = true; document.querySelector('#comments_per_page').value = '2'; document.querySelector('#default_comments_page').value = 'newest'; document.querySelector('#comment_order').value = 'asc'; document.querySelector('#submit').click()`);
await b.until(`location.search.includes('settings-updated')`, 8000);
t.ok(await b.evaluate(`document.querySelector('#page_comments').checked && document.querySelector('#comments_per_page').value === '2'`), 'paging settings saved');

const texts = (html) => [...html.matchAll(/<div class="comment-content"><p>(Top comment \d)<\/p>/g)].map((m) => m[1].slice(-1)).join('');
const p0 = await request(url);
t.ok(texts(p0.body) === '5', `default = last page: ${texts(p0.body)}`);
t.ok(/class="navigation comments-pagination"/.test(p0.body) && /aria-current="page" class="page-numbers current">3</.test(p0.body), 'pagination nav, page 3 current');
const p1 = await request(`${url}?cpage=1`);
t.ok(texts(p1.body) === '12', `page 1: ${texts(p1.body)}`);
const p2 = await request(`${url}?cpage=2`);
t.ok(texts(p2.body) === '34' && /class="next page-numbers" href="[^"]*#comments"/.test(p2.body) && /cpage=1#comments/.test(p2.body), `page 2: ${texts(p2.body)} with prev/next`);

// Newer at the top of each page; first page by default.
await b.go('options-discussion', 1500);
await b.evaluate(`document.querySelector('#default_comments_page').value = 'oldest'; document.querySelector('#comment_order').value = 'desc'; document.querySelector('#submit').click()`);
await b.until(`location.search.includes('settings-updated')`, 8000);
const q0 = await request(url);
t.ok(texts(q0.body) === '21', `first page by default, newer first: ${texts(q0.body)}`);

// Cookies opt-in: a guest posts with consent.
const g = await start({ login: false });
await g.go(url, 1500);
t.ok(await g.evaluate(`!!document.querySelector('#wp-comment-cookies-consent')`), 'consent checkbox on the form');
await sleep(2200); // the form token must be at least 2 s old
await g.evaluate(`document.querySelector('#comment').value = 'Guest with consent ${stamp}'; document.querySelector('#author').value = 'Olga Tester'; document.querySelector('#email').value = 'olga.e2e@example.com'; document.querySelector('#url').value = 'https://example.com/olga'; document.querySelector('#wp-comment-cookies-consent').checked = true; document.querySelector('#submit').click()`);
await g.until(`location.hash.startsWith('#comment-')`, 10000);
t.ok(await g.evaluate(`document.cookie.includes('bs_comment_author=Olga')`), `cookies set: ${await g.evaluate('document.cookie')}`);
t.ok(await g.evaluate(`location.search.includes('cpage=3') || location.search.includes('unapproved')`), `redirect to the comment page: ${await g.evaluate('location.href')}`);
await g.go(url, 1500);
t.ok(await g.evaluate(`document.querySelector('#author').value === 'Olga Tester' && document.querySelector('#email').value === 'olga.e2e@example.com' && document.querySelector('#wp-comment-cookies-consent').checked`), 'form refilled from the cookies');
// Without consent the cookies go.
await sleep(2200);
await g.evaluate(`document.querySelector('#comment').value = 'Guest without consent ${stamp}'; document.querySelector('#wp-comment-cookies-consent').checked = false; document.querySelector('#submit').click()`);
await g.until(`location.hash.startsWith('#comment-')`, 10000);
t.ok(await g.evaluate(`!document.cookie.includes('bs_comment_author')`), 'cookies cleared without consent');
t.ok((await g.evaluate('window.__errs.length')) === 0, 'no JS errors on the front');
g.close();

// Restore the settings.
const bf = JSON.parse(before);
await b.go('options-discussion', 1500);
await b.evaluate(`document.querySelector('#page_comments').checked = ${bf.p}; document.querySelector('#comments_per_page').value = '${bf.n}'; document.querySelector('#default_comments_page').value = '${bf.d}'; document.querySelector('#comment_order').value = '${bf.o}'; document.querySelector('#submit').click()`);
await b.until(`location.search.includes('settings-updated')`, 8000);
t.ok((await b.evaluate('window.__errs.length')) === 0, 'no JS errors in the admin');
b.close();
await mcp('content.delete', { id: postId, force: true });
t.done();
