// E2E: Plugins screen — views, search, View details (PLUGIN.md), Deactivate/Activate (system.json, tests on
// activation), "Needs build" view. With --build also the real cycle: turn page-cache off, "Build and apply"
// (background build + graceful restart), check it is unloaded, turn it on and build again (~10 min).
// usage: node tools/e2e/plugins.mjs [--build]
import { execSync } from 'node:child_process';
import { start, checker, root, sleep } from './lib.mjs';

const withBuild = process.argv.includes('--build');
const t = checker('plugins');
const sysjson = () => execSync('git diff --stat -- system.json', { cwd: root }).toString().trim();
t.ok(sysjson() === '', 'system.json clean before the test');
const b = await start();
await b.go('plugins', 2000);
const views = await b.evaluate(`[...document.querySelectorAll('.subsubsub li')].map((l) => l.className).join(',')`);
t.ok(views.startsWith('all,active'), `views: ${views}`);
t.ok((await b.evaluate(`document.querySelectorAll('#the-list tr[data-plugin]:not(.plugin-update-tr)').length`)) >= 7, 'plugins listed');

await b.evaluate(`document.querySelector('#plugin-search-input').value = 'filter'; document.querySelector('#search-submit').click()`);
await b.until(`location.search.includes('s=filter')`, 8000);
const found = await b.evaluate(`[...document.querySelectorAll('#the-list tr[data-plugin]:not(.plugin-update-tr)')].map((r) => r.dataset.plugin).join(',')`);
t.ok(found === 'product-filter', `search "filter": ${found}`);

await b.go('plugins?details=bulk-editor', 1500);
t.ok(await b.evaluate(`document.querySelector('.plugin-readme').textContent.includes('simplified BEAR')`), 'View details shows PLUGIN.md');

// Deactivate page-cache: system.json changes, the row waits for a build.
await b.go('plugins', 1500);
await b.evaluate(`document.querySelector('#deactivate-page-cache').click()`);
await b.until(`location.search.includes('deactivated=')`, 15000);
t.ok(await b.evaluate(`(document.querySelector('.notice-success')||{}).textContent?.includes('takes effect after the build')`), 'deactivated notice');
t.ok(await b.evaluate(`!!document.querySelector('.subsubsub li.pending') && !!document.querySelector('tr.plugin-update-tr[data-slug="page-cache"]') && !!document.querySelector('#build-now')`), 'Needs build view, row message, Build and apply button');
t.ok(sysjson() !== '', 'system.json changed');

if (withBuild) {
  await b.evaluate(`document.querySelector('#build-now').click()`);
  await b.until(`location.search.includes('building=1') || !!document.querySelector('.spinner.is-active')`, 15000);
  t.ok(await b.evaluate(`document.body.textContent.includes('Build running')`), 'build started in the background');
  // The page refreshes itself every 10 s; wait for the result (the worker restarts after a good build).
  await b.until(`document.body.textContent.includes('Last build')`, 600000).catch(() => {});
  await sleep(8000);
  await b.go('plugins', 2000);
  t.ok(await b.evaluate(`(document.querySelector('.notice-success')||{}).textContent?.includes('finished')`), `build finished: ${await b.evaluate(`[...document.querySelectorAll('.notice')].map((n) => n.textContent.trim().slice(0, 120)).join(' / ')`)}`);
  t.ok(await b.evaluate(`!document.querySelector('tr.plugin-update-tr[data-slug="page-cache"]') && document.querySelector('tr[data-plugin="page-cache"]').classList.contains('inactive')`), 'page-cache is off and applied');
}

// Activate it again (its tests run first).
await b.evaluate(`document.querySelector('#activate-page-cache').click()`);
await b.until(`location.search.includes('activated=')`, 180000);
t.ok(await b.evaluate(`(document.querySelector('.notice-success')||{}).textContent?.includes('takes effect after the build')`), `activated notice ${await b.evaluate(`(document.querySelector('.notice-error')||{}).textContent || ''`)}`);
if (withBuild) {
  await b.evaluate(`document.querySelector('#build-now').click()`);
  await b.until(`document.body.textContent.includes('Build running')`, 15000);
  await sleep(20000);
  await b.until(`document.body.textContent.includes('Last build')`, 600000).catch(() => {});
  await sleep(8000);
  await b.go('plugins', 2000);
  t.ok(await b.evaluate(`!document.querySelector('tr.plugin-update-tr') && document.querySelector('tr[data-plugin="page-cache"]').classList.contains('active')`), 'page-cache back on after the second build');
} else {
  t.ok(await b.evaluate(`!document.querySelector('tr.plugin-update-tr[data-slug="page-cache"]')`), 'nothing waits for a build');
}
t.ok(sysjson() === '', `system.json back to the original ${sysjson()}`);
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);
b.close();
t.done();
