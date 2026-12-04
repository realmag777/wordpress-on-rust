// E2E: Tools > Site Health — status tests rendered by WordPress' site-health.js (score, counts, accordion,
// passed tests), the Info tab (sections, copy to clipboard text), the score saved for the Dashboard widget.
// usage: node tools/e2e/site-health.mjs
import { start, checker, sleep } from './lib.mjs';

const t = checker('site-health');
const b = await start();
await b.go('site-health', 2500);
t.ok(await b.evaluate(`[...document.querySelectorAll('#adminmenu a')].some((a) => a.getAttribute('href').endsWith('site-health'))`), 'Tools > Site Health in the menu');
await b.until(`!document.querySelector('.site-health-progress-wrapper').classList.contains('loading')`, 8000);
const label = await b.evaluate(`document.querySelector('.site-health-progress-label').textContent.trim()`);
t.ok(['Good', 'Should be improved'].includes(label), `score label: ${label}`);
const counts = await b.evaluate(`['critical','recommended','good'].map((k) => document.querySelector('#health-check-issues-' + k + ' .issue-count').textContent).join('/')`);
t.ok(Number(counts.split('/')[2]) >= 8, `critical/recommended/good: ${counts}`);
t.ok(await b.evaluate(`[...document.querySelectorAll('.health-check-accordion-trigger .title')].some((x) => x.textContent.includes('development mode'))`), 'dev mode reported (serve --dev)');
// Open one result.
await b.evaluate(`document.querySelector('#health-check-site-status-recommended .health-check-accordion-trigger').click()`);
await sleep(300);
t.ok(await b.evaluate(`!document.querySelector('#health-check-site-status-recommended .health-check-accordion-panel').hidden`), 'accordion opens a result');
await b.evaluate(`document.querySelector('.site-health-view-passed').click()`);
await sleep(300);
t.ok(await b.evaluate(`!document.querySelector('#health-check-issues-good').classList.contains('hidden')`), 'Passed tests shown');

// Info tab.
await b.go('site-health?tab=debug', 2500);
const sections = await b.evaluate(`[...document.querySelectorAll('#health-check-debug .health-check-accordion-trigger')].map((x) => x.id.replace('health-check-section-', '')).join(',')`);
t.ok(sections.includes('bs-core') && sections.includes('bs-database') && sections.includes('bs-plugins-active'), `info sections: ${sections}`);
t.ok(await b.evaluate(`document.querySelector('.copy-button').dataset.clipboardText.includes('### bs-core ###') && document.querySelector('.copy-button').dataset.clipboardText.includes('Server version')`), 'copy-to-clipboard text');
await b.evaluate(`document.querySelector('#health-check-section-bs-paths-sizes').click()`);
await sleep(300);
t.ok(await b.evaluate(`/uploads: size/.test(document.querySelector('#health-check-accordion-block-bs-paths-sizes').textContent)`), 'directory sizes listed');

// Dashboard widget shows the saved score.
await b.go('index', 2000);
const widget = await b.evaluate(`(document.querySelector('#dashboard_site_health .site-health-progress-label')||{}).textContent?.trim()`);
t.ok(widget === label, `dashboard widget: ${widget}`);
t.ok((await b.evaluate('window.__errs.length')) === 0, `no JS errors ${await b.evaluate('JSON.stringify(window.__errs)')}`);
b.close();
t.done();
