// E2E: Appearance > Widgets on WordPress' widgets.js — add widgets with the chooser and by dragging,
// edit and save their forms (admin-ajax save-widget), reorder (widgets-order), Inactive Widgets and
// "Clear Inactive Widgets", delete; the front page renders them with WordPress classes.
// usage: node tools/e2e/widgets.mjs
import { start, checker, sleep, BS } from './lib.mjs';

const t = checker('widgets');
const b = await start();
const ids = (area) => b.evaluate(`[...document.querySelectorAll('#${area} > .widget')].map((w) => w.querySelector('.widget-id').value)`);
// A page with the sidebar in any theme (the husky-storefront home page is full width).
const front = async () => { await b.go(`${BS.url}/shop/?e2e=${Date.now()}`, 1500); };

await b.go('widgets', 2500);
t.ok(await b.evaluate(`typeof wpWidgets === 'object' && document.querySelectorAll('#widget-list > .widget').length === 10`), 'widgets.js loaded, 10 available widgets');
t.ok(await b.evaluate(`!!document.querySelector('#sidebar.widgets-sortables') && !!document.querySelector('#footer.widgets-sortables') && !!document.querySelector('#wp_inactive_widgets')`), 'Sidebar, Footer and Inactive Widgets areas');
const before = await ids('sidebar');

// 1. Recent Posts → Sidebar with the chooser (click the widget, pick the area, Add Widget).
await b.evaluate(`document.querySelector('#widget-list > .widget[id$="_recent-posts-__i__"] .widget-top').click()`);
await sleep(500);
await b.evaluate(`[...document.querySelectorAll('.widgets-chooser-sidebars li')].find((li) => li.textContent.trim() === 'Sidebar').querySelector('button').click(); document.querySelector('.widgets-chooser-add').click()`);
t.ok(await b.until(`[...document.querySelectorAll('#sidebar > .widget .widget-id')].some((i) => /^recent-posts-\\d+$/.test(i.value))`), 'chooser adds Recent Posts to the Sidebar');
const rp = await b.evaluate(`[...document.querySelectorAll('#sidebar > .widget .widget-id')].map((i) => i.value).find((v) => /^recent-posts-\\d+$/.test(v))`);
await sleep(800);
// Fill the form and Save.
await b.evaluate(`(() => { const w = [...document.querySelectorAll('#sidebar > .widget')].find((x) => x.querySelector('.widget-id').value === '${rp}'); if (!w.classList.contains('open')) w.querySelector('.widget-top').click();
  const n = '${rp}'.split('-').pop(); const q = (f) => w.querySelector('[name="widget-recent-posts[' + n + '][' + f + ']"]');
  q('title').value = 'E2E Latest'; q('number').value = '3'; q('show_date').checked = true; jQuery(q('title')).trigger('change'); w.querySelector('.widget-control-save').click(); })()`);
t.ok(await b.until(`(() => { const w = [...document.querySelectorAll('#sidebar > .widget')].find((x) => x.querySelector('.widget-id').value === '${rp}'); return w.querySelector('.widget-control-save').value === 'Saved' && w.querySelector('.in-widget-title').textContent.includes('E2E Latest'); })()`), 'Save: form saved, title shown in the widget bar');

// 2. Text → Sidebar by dragging it (jQuery UI draggable → sortable, real mouse events).
const from = await b.evaluate(`(() => { const r = document.querySelector('#widget-list > .widget[id$="_text-__i__"] .widget-top').getBoundingClientRect(); return { x: r.left + 40, y: r.top + r.height / 2 }; })()`);
const to = await b.evaluate(`(() => { const r = document.querySelector('#sidebar').getBoundingClientRect(); return { x: r.left + 60, y: r.bottom - 20 }; })()`);
const mouse = (type, x, y) => b.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1 });
await mouse('mousePressed', from.x, from.y);
for (let i = 1; i <= 20; i++) { await mouse('mouseMoved', from.x + (to.x - from.x) * i / 20, from.y + (to.y - from.y) * i / 20); await sleep(25); }
await mouse('mouseReleased', to.x, to.y);
t.ok(await b.until(`[...document.querySelectorAll('#sidebar > .widget .widget-id')].some((i) => /^text-\\d+$/.test(i.value) && !${JSON.stringify(before)}.includes(i.value))`), 'drag adds Text to the Sidebar');
const tx = await b.evaluate(`[...document.querySelectorAll('#sidebar > .widget .widget-id')].map((i) => i.value).find((v) => /^text-\\d+$/.test(v) && !${JSON.stringify(before)}.includes(v))`);
await sleep(800);
await b.evaluate(`(() => { const w = [...document.querySelectorAll('#sidebar > .widget')].find((x) => x.querySelector('.widget-id').value === '${tx}'); if (!w.classList.contains('open')) w.querySelector('.widget-top').click();
  const n = '${tx}'.split('-').pop(); const q = (f) => w.querySelector('[name="widget-text[' + n + '][' + f + ']"]');
  q('title').value = 'E2E Text'; q('text').value = 'Hello <strong>widgets</strong><script>window.__xss=1<\\/script>'; jQuery(q('text')).trigger('change'); w.querySelector('.widget-control-save').click(); })()`);
t.ok(await b.until(`[...document.querySelectorAll('#sidebar > .widget')].find((x) => x.querySelector('.widget-id').value === '${tx}').querySelector('.widget-control-save').value === 'Saved'`), 'Text widget saved');

// 3. Search → Footer with the chooser.
await b.evaluate(`document.querySelector('#widget-list > .widget[id$="_search-__i__"] .widget-top').click()`);
await sleep(500);
await b.evaluate(`[...document.querySelectorAll('.widgets-chooser-sidebars li')].find((li) => li.textContent.trim() === 'Footer').querySelector('button').click(); document.querySelector('.widgets-chooser-add').click()`);
t.ok(await b.until(`[...document.querySelectorAll('#footer > .widget .widget-id')].some((i) => /^search-\\d+$/.test(i.value))`), 'Search added to the Footer');
await sleep(1200);

// Reload: layout and settings persisted.
await b.go('widgets', 2500);
const after = await ids('sidebar');
t.ok(after.includes(rp) && after.includes(tx) && after.length === before.length + 2, `persisted sidebar: ${after.join(',')}`);
t.ok(await b.evaluate(`document.querySelector('[name="widget-recent-posts[${rp.split('-').pop()}][number]"]').value === '3' && document.querySelector('[name="widget-recent-posts[${rp.split('-').pop()}][show_date]"]').checked`), 'persisted Recent Posts settings');

// Front page.
await front();
const fr = await b.evaluate(`(() => { const rp = document.querySelector('#${rp}'); const tx = document.querySelector('#${tx}'); return {
  rpTitle: rp?.querySelector('.widget-title')?.textContent, rpClass: rp?.className, rpItems: rp?.querySelectorAll('li').length, rpDate: !!rp?.querySelector('.post-date'),
  txHtml: tx?.querySelector('.textwidget')?.innerHTML, xss: !!window.__xss, search: !!document.querySelector('.site-footer .widget_search form.search-form input[name=s]') }; })()`);
t.ok(fr.rpTitle === 'E2E Latest' && fr.rpClass === 'widget widget_recent_entries' && fr.rpItems > 0 && fr.rpItems <= 3 && fr.rpDate, `front: Recent Posts ${JSON.stringify({ t: fr.rpTitle, c: fr.rpClass, n: fr.rpItems, d: fr.rpDate })}`);
t.ok(fr.txHtml?.includes('<strong>widgets</strong>') && !fr.txHtml.includes('<script') && !fr.xss, `front: Text sanitized ${fr.txHtml}`);
t.ok(fr.search, 'front: Search form in the footer');

// Reorder: Text before Recent Posts (DOM order + widgets.js saveOrder, as a sortable drop does).
await b.go('widgets', 2500);
await b.evaluate(`(() => { const w = (id) => [...document.querySelectorAll('#sidebar > .widget')].find((x) => x.querySelector('.widget-id').value === id); w('${rp}').before(w('${tx}')); wpWidgets.saveOrder('sidebar'); })()`);
await sleep(1200);
await front();
t.ok(await b.evaluate(`(() => { const s = [...document.querySelectorAll('.sidebar > section.widget, #secondary > .widget')].map((x) => x.id); return s.indexOf('${tx}') > -1 && s.indexOf('${tx}') < s.indexOf('${rp}'); })()`), 'reorder shows on the front');

// Inactive Widgets: move Recent Posts there, then Clear Inactive Widgets.
await b.go('widgets', 2500);
await b.evaluate(`(() => { const w = [...document.querySelectorAll('#sidebar > .widget')].find((x) => x.querySelector('.widget-id').value === '${rp}'); document.querySelector('#wp_inactive_widgets').append(w); wpWidgets.saveOrder(); })()`);
await sleep(1200);
await b.go('widgets', 2500);
t.ok((await ids('wp_inactive_widgets')).includes(rp) && !(await b.evaluate(`document.querySelector('#inactive-widgets-control-remove').disabled`)), 'moved to Inactive Widgets, Clear enabled');
await front();
t.ok(await b.evaluate(`!document.querySelector('#${rp}')`), 'inactive widget not on the front');
await b.go('widgets', 2500);
await b.evaluate(`document.querySelector('#inactive-widgets-control-remove').click()`);
await sleep(1500);
await b.go('widgets', 2500);
t.ok((await ids('wp_inactive_widgets')).length === 0, 'Clear Inactive Widgets');

// Delete the Text and Search widgets (Delete link in their forms).
for (const [area, re] of [['sidebar', `'${tx}'`], ['footer', `[...document.querySelectorAll('#footer > .widget .widget-id')].map((i) => i.value).find((v) => /^search-/.test(v))`]]) {
  await b.evaluate(`(() => { const id = ${re}; const w = [...document.querySelectorAll('#${area} > .widget')].find((x) => x.querySelector('.widget-id').value === id); w.closest('.widgets-holder-wrap').classList.remove('closed'); w.querySelector('.widget-top').click(); setTimeout(() => w.querySelector('.widget-control-remove').click(), 400); })()`);
  await sleep(1800);
}
await b.go('widgets', 2500);
t.ok(JSON.stringify(await ids('sidebar')) === JSON.stringify(before) && !(await ids('footer')).some((v) => /^search-/.test(v)), 'deleted: areas back to the start');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);
b.close();
t.done();
