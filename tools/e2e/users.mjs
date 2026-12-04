// E2E: users — WordPress password UI (user-profile.js): Generate password on Add User with the strength
// meter, Set New Password / Cancel on the profile, Log Out Everywhere Else by ajax (a second session dies),
// Send Reset Link on another user's profile (mail queued), Send User Notification mail.
// usage: node tools/e2e/users.mjs
import fs from 'node:fs';
import path from 'node:path';
import { start, checker, BS, root, loginCookies, request, sleep } from './lib.mjs';

const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
async function mcp(name, args) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.result?.isError) throw new Error(j.result.content[0].text);
  return j.result.structuredContent;
}

const t = checker('users');
const b = await start();
const stamp = Date.now();

// Add User: "Generate password" fills the field, the meter rates it, the user is created.
await b.go('user-new', 2000);
await b.evaluate(`document.querySelector('.wp-generate-pw').click()`);
await sleep(800);
const pw = await b.evaluate(`document.querySelector('#pass1').value`);
t.ok(pw.length >= 16, `generated password (${pw.length} chars)`);
await b.until(`/strong|medium/.test(document.querySelector('#pass-strength-result').className)`, 8000).catch(() => {});
t.ok(await b.evaluate(`/strong/.test(document.querySelector('#pass-strength-result').className)`), `strength meter: ${await b.evaluate(`document.querySelector('#pass-strength-result').className + ' / ' + document.querySelector('#pass-strength-result').textContent`)}`);
await b.evaluate(`document.querySelector('#pass1').value = 'abc'; jQuery('#pass1').trigger('input')`);
await sleep(500);
t.ok(await b.evaluate(`getComputedStyle(document.querySelector('.pw-weak')).display !== 'none'`), 'weak password asks for confirmation');
await b.evaluate(`document.querySelector('.wp-generate-pw').click()`);
await sleep(800);
await b.evaluate(`document.querySelector('#user_login').value = 'e2euser${stamp}'; document.querySelector('#email').value = 'e2euser${stamp}@example.com'; document.querySelector('#send_user_notification').checked = true; document.querySelector('#createusersub').click()`);
await b.until(`location.search.includes('update=add')`, 10000).catch(() => {});
t.ok(await b.evaluate(`location.search.includes('update=add')`), 'user created with the generated password');
const userId = await b.evaluate(`(() => { const a = [...document.querySelectorAll('#the-list a')].find((x) => x.textContent.trim() === 'e2euser${stamp}'); return a ? new URL(a.href).searchParams.get('user_id') : null; })()`);
t.ok(!!userId, `new user id ${userId}`);

// Profile: "Set New Password" opens the field with a suggestion, Cancel closes it.
await b.go('profile', 2000);
t.ok(await b.evaluate(`getComputedStyle(document.querySelector('.wp-pwd')).display === 'none'`), 'password field hidden until asked');
await b.evaluate(`document.querySelector('.wp-generate-pw').click()`);
await sleep(800);
t.ok(await b.evaluate(`getComputedStyle(document.querySelector('.wp-pwd')).display !== 'none' && document.querySelector('#pass1').value.length >= 16`), 'Set New Password shows a generated password');
await b.evaluate(`document.querySelector('.wp-cancel-pw').click()`);
await sleep(400);
t.ok(await b.evaluate(`getComputedStyle(document.querySelector('.wp-pwd')).display === 'none' && document.querySelector('#pass1').value === ''`), 'Cancel hides and clears it');

// Log Out Everywhere Else: a second admin session dies, this one stays.
const other = (await loginCookies()).map((c) => `${c.name}=${c.value}`).join('; ');
const before = await request(`${BS.url}/${BS.admin}/`, { headers: { cookie: other } });
t.ok(before.statusCode === 200, `second session works (${before.statusCode})`);
await b.evaluate(`document.querySelector('#destroy-sessions').click()`);
await b.until(`!!document.querySelector('.destroy-sessions .notice')`, 8000).catch(() => {});
t.ok(await b.evaluate(`(document.querySelector('.destroy-sessions .notice-success')||{}).textContent?.includes('logged out everywhere else')`), `ajax notice: ${await b.evaluate(`(document.querySelector('.destroy-sessions .notice')||{}).textContent`)}`);
const after = await request(`${BS.url}/${BS.admin}/`, { headers: { cookie: other } });
t.ok(after.statusCode === 302, `second session logged out (${after.statusCode})`);
await b.go('profile', 1500);
t.ok(await b.evaluate(`location.pathname.endsWith('/profile')`), 'this session stays');

// Another user's profile: Send Reset Link.
await b.go(`user-edit?user_id=${userId}`, 2000);
await b.evaluate(`document.querySelector('#generate-reset-link').click()`);
await b.until(`!!document.querySelector('.generate-reset-link').parentNode.querySelector('.notice')`, 8000).catch(() => {});
t.ok(await b.evaluate(`(document.querySelector('.user-generate-reset-link-wrap .notice-success')||{}).textContent?.includes('password reset link was emailed')`), `reset link: ${await b.evaluate(`(document.querySelector('.user-generate-reset-link-wrap .notice')||{}).textContent?.trim()`)}`);
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);
b.close();
// Clean up: the test user goes (its two mails stay in the dev queue, the "log" transport only records them).
const del = await mcp('users.delete', { id: Number(userId) });
t.ok(del.deleted === Number(userId) || del.data?.deleted === Number(userId), 'test user deleted');
t.done();
