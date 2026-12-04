// E2E: terms Quick Edit (inline-edit-tax.js, inline-save-tax), sortable columns, Privacy "Create".
// usage: node tools/e2e/terms.mjs
import { start, checker, sleep } from './lib.mjs';

const t = checker('terms');
const b = await start();
await b.go('edit-tags?taxonomy=category', 1500);
t.ok(await b.until(`typeof inlineEditTax === 'object'`, 10000), 'inline-edit-tax.js ready');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors (${await b.evaluate('window.__errs.join(" | ")')})`);
const id = await b.evaluate(`(() => { const r = [...document.querySelectorAll('#the-list tr[id^=tag-]')].find(r => !r.querySelector('.row-title').textContent.includes('Uncategorized')) || document.querySelector('#the-list tr[id^=tag-]'); return r ? +r.id.slice(4) : 0; })()`);
t.ok(id > 0, `a term row (${id})`);
const name = await b.evaluate(`document.querySelector('#inline_${id} .name').textContent`);
await b.evaluate(`document.querySelector('#tag-${id} .editinline').click()`);
t.ok(await b.until(`jQuery('#edit-${id}').is(':visible')`), 'Quick Edit opens');
t.ok((await b.evaluate(`document.querySelector('#edit-${id} input[name=name]').value`)) === name, 'filled with the name');
await b.evaluate(`document.querySelector('#edit-${id} input[name=name]').value = ${JSON.stringify(name + ' QE')}; document.querySelector('#edit-${id} .save').click()`);
t.ok(await b.until(`(document.querySelector('#tag-${id} .row-title')||{}).textContent?.trim().endsWith(${JSON.stringify(name + ' QE')})`), 'row updated by ajax');
await b.go('edit-tags?taxonomy=category', 1500);
t.ok((await b.evaluate(`document.querySelector('#inline_${id} .name').textContent`)) === name + ' QE', 'name stored');
await b.until(`typeof inlineEditTax === 'object'`, 10000);
await b.evaluate(`document.querySelector('#tag-${id} .editinline').click()`);
await b.until(`jQuery('#edit-${id}').is(':visible')`);
await b.evaluate(`document.querySelector('#edit-${id} input[name=name]').value = ${JSON.stringify(name)}; document.querySelector('#edit-${id} .save').click()`);
t.ok(await b.until(`(document.querySelector('#tag-${id} .row-title')||{}).textContent?.trim().endsWith(${JSON.stringify(name)})`), 'name restored');

// Sortable columns.
await b.go('edit-tags?taxonomy=category&orderby=name&order=desc', 1500);
const names = await b.evaluate(`[...document.querySelectorAll('#the-list .row-title')].map(a => a.textContent.trim())`);
t.ok(JSON.stringify(names) === JSON.stringify([...names].sort((a, c) => c.localeCompare(a))) && names.length > 0, `sorted by name desc (${names.join(' | ')})`);
await b.go('users?orderby=login&order=desc', 1500);
const logins = await b.evaluate(`[...document.querySelectorAll('#the-list .column-username strong a')].map(a => a.textContent.trim())`);
t.ok(JSON.stringify(logins) === JSON.stringify([...logins].sort((a, c) => c.localeCompare(a))), `users sorted by login desc (${logins.join(' | ')})`);

// Privacy: Create opens a draft policy page in the editor.
await b.go('options-privacy', 1500);
await b.evaluate(`document.getElementById('create-page').click()`);
t.ok(await b.until(`location.pathname.endsWith('/post') && location.search.includes('action=edit')`, 10000), 'Create opens the new page in the editor');
const pageId = await b.evaluate(`+new URLSearchParams(location.search).get('post')`);
await b.go('options-privacy', 1500);
t.ok((await b.evaluate(`document.getElementById('page_for_privacy_policy').value`)) === String(pageId), 'the new page is the policy page');

b.close();
t.done();
