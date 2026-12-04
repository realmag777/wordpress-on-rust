// End-to-end helpers: a headless Edge/Chrome over CDP, logged in to the WP Rust admin.
// Scenarios (tools/e2e/*.mjs) import { start } and drive real admin pages with WordPress' own scripts.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

export const root = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Z]:)/, '$1')), '../..');
const credsFile = path.join(root, '.dev-credentials');
const creds = Object.fromEntries((fs.existsSync(credsFile) ? fs.readFileSync(credsFile, 'utf8') : '')
  .split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
const envFile = path.join(root, '.env');
const dsn = new URL(((fs.existsSync(envFile) ? fs.readFileSync(envFile, 'utf8') : '').match(/^DB_DSN=(.*)$/m) || [])[1]?.trim() || 'mysql://root@wprust-db:3306/wprust');
/** The dev database from DB_DSN in .env: `docker exec ${DB.container} mariadb ${DB.args} -N -e "..."`. */
export const DB = { container: dsn.hostname, args: `-u${decodeURIComponent(dsn.username)} -p${decodeURIComponent(dsn.password)} ${dsn.pathname.slice(1)}` };
export const BS = { url: process.env.BS_URL || 'http://127.0.0.1:8260', admin: process.env.BS_ADMIN || 'orbita-b700', user: process.env.BS_USER || 'admin', pass: process.env.BS_PASS || creds.ADMIN_PASSWORD };
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** One MCP tool call with the admin key (untrusted-data envelopes unwrapped). */
export async function mcp(name, args = {}) {
  const r = await fetch(`${BS.url}/mcp`, { method: 'POST', headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }) });
  const j = await r.json();
  if (j.error) throw new Error(`${name}: ${j.error.message}`);
  if (j.result?.isError) throw new Error(`${name}: ${j.result.content[0].text}`);
  const v = j.result.structuredContent ?? JSON.parse(j.result.content?.[0]?.text || 'null');
  return v && v.trust === 'untrusted_data' ? v.data : v;
}

/** Settings a test changes, put back when it ends: const restore = await keepSettings('menus', ['assign']). */
export async function keepSettings(group, keys) {
  const before = (await mcp('settings.get', { group })) || {};
  return async () => { for (const k of keys) if (k in before) await mcp('settings.set', { group, key: k, value: before[k] }); };
}

export function request(url, { method = 'GET', headers = {}, body } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request(url, { method, headers }, (res) => { const ch = []; res.on('data', (d) => ch.push(d)); res.on('end', () => { res.body = Buffer.concat(ch).toString('utf8'); resolve(res); }); });
    req.on('error', reject);
    if (body) req.write(body);
    req.end();
  });
}

/** Session cookies of the admin (CDP cookie objects). */
export async function loginCookies(site = BS) {
  const jar = new Map();
  const keep = (r) => { for (const c of r.headers['set-cookie'] || []) { const [kv] = c.split(';'); const i = kv.indexOf('='); jar.set(kv.slice(0, i), kv.slice(i + 1)); } };
  const loginUrl = `${site.url}/${site.admin}/login`;
  keep(await request(loginUrl));
  const body = new URLSearchParams({ log: site.user, pwd: site.pass, 'wp-submit': 'Log In' }).toString();
  const r = await request(loginUrl, { method: 'POST', body, headers: { cookie: [...jar].map(([k, v]) => `${k}=${v}`).join('; '), 'content-type': 'application/x-www-form-urlencoded', 'content-length': Buffer.byteLength(body) } });
  keep(r);
  if (r.statusCode !== 302) throw new Error(`login failed: HTTP ${r.statusCode}`);
  const host = new URL(site.url).hostname;
  return [...jar].map(([name, value]) => ({ name, value, domain: host, path: '/' }));
}

const browserPath = ['C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe', 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe', '/usr/bin/chromium', '/usr/bin/google-chrome'].find((p) => fs.existsSync(p));

/** Starts the browser; returns helpers. Every page records JS errors in window.__errs. */
export async function start({ login = true } = {}) {
  const port = 9300 + Math.floor(Math.random() * 500);
  // Profiles left by runs that crashed (an exception before close()) go after two hours.
  for (const d of fs.readdirSync(os.tmpdir()).filter((n) => n.startsWith('bs-e2e-'))) {
    try { const p = path.join(os.tmpdir(), d); if (Date.now() - fs.statSync(p).mtimeMs > 2 * 3600e3) fs.rmSync(p, { recursive: true, force: true }); } catch { /* in use */ }
  }
  const prof = fs.mkdtempSync(path.join(os.tmpdir(), 'bs-e2e-'));
  const proc = spawn(browserPath, ['--headless=new', '--disable-gpu', `--remote-debugging-port=${port}`, `--user-data-dir=${prof}`, '--window-size=1440,1000', 'about:blank'], { stdio: 'ignore' });
  let targets = [];
  for (let i = 0; i < 60 && !targets.length; i++) { try { targets = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).filter((t) => t.type === 'page'); } catch {} await sleep(200); }
  const ws = new WebSocket(targets[0].webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener('open', r));
  let id = 0; const pending = new Map();
  const dialogs = [];
  ws.addEventListener('message', (e) => {
    const m = JSON.parse(e.data);
    if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
    // Accept confirm() dialogs (Delete?) automatically.
    if (m.method === 'Page.javascriptDialogOpening') { dialogs.push(m.params.message); send('Page.handleJavaScriptDialog', { accept: true }); }
  });
  const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
  await send('Network.enable'); await send('Page.enable'); await send('Runtime.enable');
  await send('Page.addScriptToEvaluateOnNewDocument', { source: 'window.__errs=[];addEventListener("error",e=>__errs.push((e.message||"")+" @"+((e.filename||"").split("/").pop())+":"+e.lineno));' });
  if (login) for (const c of await loginCookies()) await send('Network.setCookie', c);
  const evaluate = async (expr) => {
    const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true });
    if (r.result?.exceptionDetails) throw new Error(`evaluate: ${r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text}`);
    return r.result?.result?.value;
  };
  const go = async (p, wait = 1500) => {
    const url = /^(https?|file|data):/.test(p) ? p : `${BS.url}/${BS.admin}/${p}`;
    await send('Page.navigate', { url });
    await sleep(wait);
  };
  /** Waits until the expression is truthy (or times out). */
  const until = async (expr, ms = 8000) => {
    for (let t = 0; t < ms; t += 200) { if (await evaluate(expr)) return true; await sleep(200); }
    return false;
  };
  const shot = async (file) => {
    const img = await send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(file, Buffer.from(img.result.data, 'base64'));
  };
  // The temporary browser profile (~50 MB) goes with the browser: runs must not fill the system disk.
  const close = () => {
    ws.close();
    proc.kill();
    const rm = (tries) => { try { fs.rmSync(prof, { recursive: true, force: true }); } catch { if (tries > 0) setTimeout(() => rm(tries - 1), 500); } };
    proc.once('exit', () => rm(10));
    setTimeout(() => rm(10), 1500);
  };
  // A failing script exits without close(): stop the browser and remove the profile anyway.
  const onCrash = (e) => { console.error(e); close(); setTimeout(() => process.exit(1), 2500); };
  process.once('uncaughtException', onCrash);
  process.once('unhandledRejection', onCrash);
  return { send, evaluate, go, until, shot, dialogs, close };
}

/** Tiny assertion collector for scenarios. */
export function checker(name) {
  const results = [];
  const ok = (cond, label) => { results.push([!!cond, label]); console.log(`${cond ? 'PASS' : 'FAIL'}  ${label}`); };
  const done = () => {
    const failed = results.filter(([c]) => !c).length;
    console.log(`\n${name}: ${results.length - failed}/${results.length} passed`);
    process.exitCode = failed ? 1 : 0;
  };
  return { ok, done };
}
