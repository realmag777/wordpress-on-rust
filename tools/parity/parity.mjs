// WordPress parity check: the same admin screens of WP Rust and of a reference WordPress,
// screenshots side by side + a structural diff (what WordPress has and WP Rust lacks).
//
// usage (host, needs Microsoft Edge or Chrome):
//   node tools/parity/parity.mjs [--only name1,name2] [--out tasks/parity]
// env: BS_URL (http://127.0.0.1:8260), BS_ADMIN (orbita-b700), BS_USER, BS_PASS,
//      WP_URL (http://127.0.0.1:8250), WP_USER (admin), WP_PASS (admin)
// BS_PASS defaults to ADMIN_PASSWORD from .dev-credentials.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Z]:)/, '$1')), '../..');
const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d; };
const outDir = path.resolve(root, opt('--out', 'tasks/parity'));
const only = (opt('--only', '') || '').split(',').filter(Boolean);
const creds = Object.fromEntries((fs.existsSync(path.join(root, '.dev-credentials')) ? fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8') : '')
  .split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
const BS = { url: process.env.BS_URL || 'http://127.0.0.1:8260', admin: process.env.BS_ADMIN || 'orbita-b700', user: process.env.BS_USER || 'admin', pass: process.env.BS_PASS || creds.ADMIN_PASSWORD };
const WP = { url: process.env.WP_URL || 'http://127.0.0.1:8250', user: process.env.WP_USER || 'admin', pass: process.env.WP_PASS || 'admin' };

// name, WP Rust screen, WordPress screen
const PAIRS = [
  ['dashboard', '', 'index.php'],
  ['posts', 'edit', 'edit.php'],
  ['post-new', 'post-new', 'post-new.php'],
  ['pages', 'edit?post_type=page', 'edit.php?post_type=page'],
  ['page-new', 'post-new?post_type=page', 'post-new.php?post_type=page'],
  ['media', 'upload?mode=list', 'upload.php?mode=list'],
  ['media-new', 'media-new', 'media-new.php'],
  ['categories', 'edit-tags?taxonomy=category', 'edit-tags.php?taxonomy=category'],
  ['tags', 'edit-tags?taxonomy=post_tag', 'edit-tags.php?taxonomy=post_tag'],
  ['users', 'users', 'users.php'],
  ['user-new', 'user-new', 'user-new.php'],
  ['profile', 'profile', 'profile.php'],
  ['options-general', 'options-general', 'options-general.php'],
  ['options-writing', 'options-writing', 'options-writing.php'],
  ['options-reading', 'options-reading', 'options-reading.php'],
  ['options-discussion', 'options-discussion', 'options-discussion.php'],
  ['options-media', 'options-media', 'options-media.php'],
  ['options-permalink', 'options-permalink', 'options-permalink.php'],
  ['options-privacy', 'options-privacy', 'options-privacy.php'],
  ['themes', 'themes', 'themes.php'],
  ['nav-menus', 'nav-menus', 'nav-menus.php'],
  ['widgets', 'widgets', 'widgets.php'],
  ['plugins', 'plugins', 'plugins.php'],
  ['tools', 'tools', 'tools.php'],
  ['comments', 'edit-comments', 'edit-comments.php'],
];

// Structural fingerprint of an admin screen (runs in the page).
const PROBE = `(() => {
  const t = (s) => [...document.querySelectorAll(s)].map(e => (e.innerText || e.value || '').trim().replace(/\\s+/g, ' ')).filter(Boolean);
  const ids = (s) => [...document.querySelectorAll(s)].map(e => e.id).filter(Boolean);
  const names = (s) => [...new Set([...document.querySelectorAll(s)].map(e => e.name).filter(Boolean))];
  const http = (performance.getEntriesByType('navigation')[0] || {}).responseStatus || 0;
  return {
    status: http,
    title: document.title.replace(/‹.*$/, '').trim(),
    h1: t('.wrap h1, .wrap h2.wp-heading-inline').slice(0, 2),
    actions: t('.wrap .page-title-action'),
    screenMeta: ids('#screen-meta-links button'),
    views: t('.subsubsub li a').map(s => s.replace(/\\s*\\(\\d+\\)$/, '')),
    tablenav: names('.tablenav select, .tablenav input'),
    columns: ids('table.wp-list-table thead th, table.wp-list-table thead td'),
    footColumns: [...document.querySelectorAll('table.wp-list-table tfoot th a')].length,
    postboxes: ids('.postbox'),
    fields: names('#wpbody form input, #wpbody form select, #wpbody form textarea'),
    buttons: t('#wpbody input[type=submit], #wpbody button.button, #wpbody .button-primary').slice(0, 40),
    menu: t('#adminmenu > li > a .wp-menu-name').map(s => s.replace(/\\s*\\d+$/, '')),
    submenu: t('#adminmenu li.wp-has-current-submenu .wp-submenu li a, #adminmenu li.current .wp-submenu li a'),
    toolbar: ids('#wpadminbar li'),
    jsErrors: (window.__errs || []).slice(0, 5),
  };
})()`;

// Plain http requests: fetch() does not send a Cookie header, which the WordPress login needs.
function request(url, { method = 'GET', headers = {}, body } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request(url, { method, headers }, (res) => { res.resume(); res.on('end', () => resolve(res)); });
    req.on('error', reject);
    if (body) req.write(body);
    req.end();
  });
}

async function login(site, isWp) {
  const loginUrl = isWp ? `${site.url}/wp-login.php` : `${site.url}/${site.admin}/login`;
  const jar = new Map();
  const keep = (r) => { for (const c of r.headers['set-cookie'] || []) { const [kv] = c.split(';'); const i = kv.indexOf('='); jar.set(kv.slice(0, i), kv.slice(i + 1)); } };
  keep(await request(loginUrl));
  if (isWp) jar.set('wordpress_test_cookie', 'WP%20Cookie%20check');
  const body = new URLSearchParams({ log: site.user, pwd: site.pass, 'wp-submit': 'Log In', testcookie: '1' }).toString();
  const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
  const r = await request(loginUrl, { method: 'POST', body, headers: { cookie, 'content-type': 'application/x-www-form-urlencoded', 'content-length': Buffer.byteLength(body) } });
  keep(r);
  if (r.statusCode !== 302) throw new Error(`login failed at ${loginUrl}: HTTP ${r.statusCode}`);
  const host = new URL(site.url).hostname;
  return [...jar].map(([name, value]) => ({ name, value, domain: host, path: '/' }));
}

const browserPath = ['C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe', 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe', '/usr/bin/chromium', '/usr/bin/google-chrome'].find((p) => fs.existsSync(p));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function browser() {
  const port = 9300 + Math.floor(Math.random() * 500);
  const prof = path.join(outDir, '.profile');
  const proc = spawn(browserPath, ['--headless=new', '--disable-gpu', `--remote-debugging-port=${port}`, `--user-data-dir=${prof}`, '--window-size=1440,1000', 'about:blank'], { stdio: 'ignore' });
  let targets = [];
  for (let i = 0; i < 60 && !targets.length; i++) { try { targets = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).filter((t) => t.type === 'page'); } catch {} await sleep(200); }
  const ws = new WebSocket(targets[0].webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener('open', r));
  let id = 0; const pending = new Map();
  ws.addEventListener('message', (e) => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } });
  const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
  await send('Network.enable'); await send('Page.enable'); await send('Runtime.enable');
  await send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 1000, deviceScaleFactor: 1, mobile: false });
  // Catch JS errors of the page from the first script on.
  await send('Page.addScriptToEvaluateOnNewDocument', { source: 'window.__errs=[];addEventListener("error",e=>__errs.push((e.message||"")+" @"+((e.filename||"").split("/").pop())+":"+e.lineno));' });
  return { send, close: () => { ws.close(); proc.kill(); } };
}

const diff = (a = [], b = []) => ({ missing: b.filter((x) => !a.includes(x)), extra: a.filter((x) => !b.includes(x)) });

async function main() {
  fs.mkdirSync(outDir, { recursive: true });
  const b = await browser();
  for (const c of [...(await login(BS, false)), ...(await login(WP, true))]) await b.send('Network.setCookie', c);
  const rows = [];
  const report = ['# WordPress parity report', '', `WP Rust ${BS.url}/${BS.admin} vs WordPress ${WP.url}/wp-admin — ${new Date().toISOString()}`, ''];
  for (const [name, bsPath, wpPath] of PAIRS) {
    if (only.length && !only.includes(name)) continue;
    const shot = async (url, file) => {
      await b.send('Page.navigate', { url });
      await sleep(3000);
      const ev = await b.send('Runtime.evaluate', { expression: PROBE, returnByValue: true });
      const img = await b.send('Page.captureScreenshot', { format: 'png' });
      fs.writeFileSync(path.join(outDir, file), Buffer.from(img.result.data, 'base64'));
      return ev.result.result.value || {};
    };
    const bs = await shot(`${BS.url}/${BS.admin}/${bsPath}`, `${name}.bs.png`);
    const wp = await shot(`${WP.url}/wp-admin/${wpPath}`, `${name}.wp.png`);
    const keys = ['actions', 'screenMeta', 'views', 'tablenav', 'columns', 'postboxes', 'fields', 'buttons', 'submenu'];
    const issues = [];
    if (bs.status >= 400 || !bs.title) issues.push(`WP Rust screen missing (HTTP ${bs.status})`);
    if ((bs.jsErrors || []).length) issues.push(`JS errors: ${bs.jsErrors.join(' | ')}`);
    if ((wp.footColumns || 0) > (bs.footColumns || 0)) issues.push(`sortable links in table footer: wp ${wp.footColumns}, bs ${bs.footColumns}`);
    for (const k of keys) {
      const d = diff(bs[k], wp[k]);
      if (d.missing.length) issues.push(`${k} missing: ${d.missing.join(', ')}`);
      if (d.extra.length) issues.push(`${k} extra: ${d.extra.join(', ')}`);
    }
    rows.push({ name, issues: issues.length });
    report.push(`## ${name}  (${issues.length} differences)`, '', `![bs](${name}.bs.png) ![wp](${name}.wp.png)`, '', ...issues.map((i) => `- ${i}`), '');
    console.log(`${name.padEnd(20)} ${issues.length} differences`);
  }
  b.close();
  report.splice(3, 0, '| screen | differences |', '|---|---|', ...rows.map((r) => `| ${r.name} | ${r.issues} |`), '');
  fs.writeFileSync(path.join(outDir, 'REPORT.md'), report.join('\n'));
  console.log(`report: ${path.join(outDir, 'REPORT.md')}`);
}
main().catch((e) => { console.error(e); process.exit(1); });
