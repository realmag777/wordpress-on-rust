// E2E: Appearance > Menus on WordPress' nav-menu.js — create a menu, add pages and a custom link from the
// boxes, nest an item by dragging it right, assign the Primary location, check the nested menu on the
// front page, rename an item, Manage Locations, quick search, delete the menu.
// usage: node tools/e2e/menus.mjs
import { start, checker, sleep, BS, keepSettings } from './lib.mjs';

const t = checker('menus');
const b = await start();
const NAME = 'E2E Main ' + Date.now().toString(36);
// The site's own menu assignment comes back at the end.
const restore = await keepSettings('menus', ['assign']);
// Top items and dropdowns of the header in any theme (news-basic: #primary-menu .sub-menu; husky-storefront: #headmenu3 .dropdown2lvl).
const TOP = '#primary-menu > li, #headmenu3 > li';
const SUB = '.sub-menu, .dropdown2lvl';

// Create a menu.
await b.go('nav-menus?action=edit&menu=0', 2000);
t.ok(await b.evaluate(`typeof wpNavMenu === 'object' && document.querySelectorAll('#side-sortables .accordion-section').length >= 3`), 'nav-menu.js loaded, add-items boxes rendered');
await b.evaluate(`document.querySelector('#menu-name').value = ${JSON.stringify(NAME)}; document.querySelector('#save_menu_footer, #save_menu_header').click()`);
await sleep(2000);
const menuId = Number(await b.evaluate(`new URLSearchParams(location.search).get('menu')`));
t.ok(menuId > 0 && (await b.evaluate(`document.querySelector('.notice-success') !== null`)), `menu created (id ${menuId})`);

// Add two pages from the Pages box (Most Recent tab).
const pages = await b.evaluate(`[...document.querySelectorAll('#pagechecklist-most-recent .menu-item-checkbox')].slice(0, 2).map((c) => (c.checked = true, c.closest('label').textContent.trim()))`);
await b.evaluate(`document.querySelector('#submit-posttype-page').click()`);
t.ok(await b.until(`document.querySelectorAll('#menu-to-edit > li.menu-item').length === ${pages.length}`), `pages added via ajax: ${pages.join(', ')}`);

// Add a custom link.
await b.evaluate(`document.querySelector('#custom-menu-item-url').value = 'https://example.com/e2e-link'; document.querySelector('#custom-menu-item-name').value = 'E2E Link'; document.querySelector('#submit-customlinkdiv').click()`);
t.ok(await b.until(`document.querySelectorAll('#menu-to-edit > li.menu-item').length === ${pages.length + 1}`), 'custom link added');

// Drag the custom link right, under the item above it (jQuery UI sortable, real mouse events).
const box = await b.evaluate(`(() => { const h = [...document.querySelectorAll('#menu-to-edit > li.menu-item')].pop().querySelector('.menu-item-handle'); h.scrollIntoView({ block: 'center' }); const r = h.getBoundingClientRect(); return { x: r.left + 60, y: r.top + r.height / 2 }; })()`);
const mouse = (type, x, y) => b.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1 });
await mouse('mousePressed', box.x, box.y);
for (let i = 1; i <= 12; i++) { await mouse('mouseMoved', box.x + i * 5, box.y); await sleep(30); }
await mouse('mouseReleased', box.x + 60, box.y);
await sleep(500);
t.ok(await b.evaluate(`[...document.querySelectorAll('#menu-to-edit > li.menu-item')].pop().classList.contains('menu-item-depth-1')`), 'drag right makes a sub-item');

// Rename the first page item (Navigation Label) and tick the Primary location.
await b.evaluate(`(() => { const li = document.querySelector('#menu-to-edit > li.menu-item'); li.querySelector('.item-edit').click(); li.querySelector('.edit-menu-item-title').value = 'E2E Renamed'; })()`);
const hasPrimary = await b.evaluate(`!!document.querySelector('#locations-primary')`);
t.ok(hasPrimary, 'Primary location under Menu Settings');
await b.evaluate(`document.querySelector('#locations-primary').checked = true; document.querySelector('#save_menu_footer').click()`);
await sleep(2500);
t.ok(await b.evaluate(`location.search.includes('updated=1') && document.querySelectorAll('#menu-to-edit > li.menu-item').length === ${pages.length + 1}`), 'saved: items kept');
t.ok(await b.evaluate(`document.querySelectorAll('#menu-to-edit > li.menu-item-depth-1').length === 1 && document.querySelector('#menu-to-edit > li .menu-item-title').textContent === 'E2E Renamed'`), 'saved: nesting and label kept');
t.ok(await b.evaluate(`document.querySelector('#locations-primary').checked`), 'saved: Primary location ticked');

// Front page: nested menu in the header.
await b.go(`${BS.url}/?e2e=${Date.now()}`, 1500);
const front = await b.evaluate(`(() => { const top = [...document.querySelectorAll('${TOP}')]; const parent = top.find((li) => li.querySelector(':scope > :is(${SUB})')); const a = parent?.querySelector(':scope > :is(${SUB}) a[href]'); return { first: top[0]?.querySelector('a').textContent.trim(), parent: !!parent, sub: a?.textContent.trim(), href: a?.getAttribute('href') }; })()`);
t.ok(front.first === 'E2E Renamed', `front: first item label ${front.first}`);
t.ok(front.parent && front.sub === 'E2E Link' && front.href === 'https://example.com/e2e-link', `front: sub-menu ${JSON.stringify(front)}`);
t.ok(await b.evaluate(`(() => { const li = [...document.querySelectorAll('${TOP}')].find((x) => x.querySelector(':scope > :is(${SUB})')); li.dispatchEvent(new MouseEvent('mouseover', { bubbles: true })); return getComputedStyle(li.querySelector(':scope > :is(${SUB})')).position === 'absolute'; })()`), 'front: sub-menu styled as a dropdown');

// Manage Locations shows the assignment.
await b.go('nav-menus?action=locations', 1500);
t.ok(await b.evaluate(`document.querySelector('#locations-primary').value === '${menuId}'`), 'Manage Locations: Primary → the new menu');

// Quick search in the Pages box.
await b.go(`nav-menus?action=edit&menu=${menuId}`, 2000);
const word = pages[0].split(/\s+/)[0];
await b.evaluate(`(() => { document.querySelector('#posttype-page-tabs a[href*="search"]')?.click(); const i = document.querySelector('#quick-search-posttype-page'); i.value = ${JSON.stringify(word)}; jQuery(i).trigger('input'); })()`);
t.ok(await b.until(`[...document.querySelectorAll('#page-search-checklist li')].some((li) => li.textContent.includes(${JSON.stringify(word)}))`), `quick search finds "${word}"`);

// Delete the menu (confirm accepted by the harness).
await b.evaluate(`document.querySelector('.menu-delete').click()`);
await sleep(2000);
t.ok(await b.evaluate(`location.search.includes('deleted=1') && ![...document.querySelectorAll('#select-menu-to-edit option, .manage-menus')].some((o) => o.textContent.includes(${JSON.stringify(NAME)}))`), 'menu deleted');
await b.go(`${BS.url}/?e2e=${Date.now()}`, 1500);
t.ok(await b.evaluate(`![...document.querySelectorAll('${TOP}')].some((li) => li.textContent.includes('E2E Renamed'))`), 'front: falls back to the default menu');
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);
await restore();
b.close();
t.done();
