// E2E: product reviews — stars in the shop, the review form, rating required, moderation, the
// product rating recount after approval (MCP comments.moderate), inert <script> in a review.
// usage: node tools/e2e/reviews.mjs
import fs from 'node:fs';
import path from 'node:path';
import { start, checker, BS, root, sleep } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const v = (await r.json()).result.structuredContent;
  return v && v.trust === 'untrusted_data' ? v.data : v;
}
const t = checker('reviews');
const b = await start({ login: false });

await b.go(`${BS.url}/shop/?orderby=rating`, 2000);
t.ok(await b.evaluate(`!!document.querySelector('ul.products li.product .star-rating')`), 'stars in the shop grid');
const first = await b.evaluate(`document.querySelector('ul.products li.product a.woocommerce-loop-product__link').href`);
await b.go(first, 2000);
t.ok(await b.evaluate(`!!document.querySelector('.summary .star-rating') && document.querySelectorAll('#reviews .commentlist li.review').length > 0`), 'rated product: stars and its reviews');

// A product without reviews: the form.
await b.go(`${BS.url}/shop/?orderby=price`, 1500);
const url = await b.evaluate(`[...document.querySelectorAll('ul.products li.product')].find(li => !li.querySelector('.star-rating')).querySelector('a').href`);
await b.go(url, 2000);
t.ok(await b.evaluate(`!!document.querySelector('#review_form #commentform input[name=rating]')`), 'review form with the rating stars');
const token = await b.evaluate(`document.querySelector('#commentform input[name=bs_token]').value`);
const postId = await b.evaluate(`document.querySelector('#commentform input[name=comment_post_ID]').value`);
await sleep(2500);
const post = (fields) => fetch(`${BS.url}/comment-post`, { method: 'POST', redirect: 'manual', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: new URLSearchParams({ comment_post_ID: postId, bs_token: token, author: 'E2E Reviewer', email: 'e2e.reviewer@example.com', ...fields }).toString() });
let r = await post({ comment: 'Nice product, no stars given' });
t.ok(r.status === 400 && (await r.text()).includes('select a rating'), 'without a rating the review is refused');
const stamp = Date.now();
r = await post({ comment: `Great quality ${stamp} <script>alert(1)</script>`, rating: '4' });
t.ok(r.status === 303 && (r.headers.get('location') || '').includes('unapproved='), 'with a rating it waits for moderation');
await b.go(r.headers.get('location'), 2000);
t.ok(await b.evaluate(`!!document.querySelector('.woocommerce-review__awaiting-approval')`), 'the author sees "awaiting approval"');
t.ok(await b.evaluate(`!document.querySelector('#reviews script') && document.body.innerHTML.indexOf('alert(1)</script>') < 0`), 'the <script> in the text is inert');

// Approve through MCP: the product rating is recounted.
const list = await mcp('comments.list', { post_id: +postId, type: 'review', status: 'hold' });
const mine = (list.items || []).find((c) => String(c.content).includes(String(stamp)));
t.ok(!!mine && mine.type === 'review', 'stored as a review');
await mcp('comments.moderate', { id: mine.id, action: 'approve' });
const p = await mcp('content.get', { id: +postId });
t.ok(Number(p.meta.average_rating) === 4 && Number(p.meta.review_count) === 1, `rating recounted: ${p.meta.average_rating} (${p.meta.review_count})`);
await b.go(url, 2000);
t.ok(await b.evaluate(`!!document.querySelector('.summary .star-rating.stars-8')`), 'product page shows 4 stars');
// Clean up: delete the test review, the rating goes back to none.
await mcp('comments.moderate', { id: mine.id, action: 'delete' });
const p2 = await mcp('content.get', { id: +postId });
t.ok(Number(p2.meta.review_count) === 0, 'after deleting the review the count is 0 again');

b.close();
t.done();
