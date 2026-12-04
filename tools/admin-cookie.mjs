// Logs in to the WP Rust admin and prints a Cookie header value, for curl checks:
//   curl -s -H "Cookie: $(node tools/admin-cookie.mjs)" http://127.0.0.1:8260/orbita-b700/users
// env: BS_URL (http://127.0.0.1:8260), BS_ADMIN (orbita-b700), BS_USER (admin), BS_PASS (ADMIN_PASSWORD from .dev-credentials)
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Z]:)/, '$1')), '..');
const credsFile = path.join(root, '.dev-credentials');
const creds = Object.fromEntries((fs.existsSync(credsFile) ? fs.readFileSync(credsFile, 'utf8') : '')
  .split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
const url = process.env.BS_URL || 'http://127.0.0.1:8260';
const admin = process.env.BS_ADMIN || 'orbita-b700';
const user = process.env.BS_USER || 'admin';
const pass = process.env.BS_PASS || creds.ADMIN_PASSWORD;

function request(u, { method = 'GET', headers = {}, body } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request(u, { method, headers }, (res) => { res.resume(); res.on('end', () => resolve(res)); });
    req.on('error', reject);
    if (body) req.write(body);
    req.end();
  });
}

const jar = new Map();
const keep = (r) => { for (const c of r.headers['set-cookie'] || []) { const [kv] = c.split(';'); const i = kv.indexOf('='); jar.set(kv.slice(0, i), kv.slice(i + 1)); } };
const loginUrl = `${url}/${admin}/login`;
keep(await request(loginUrl));
const body = new URLSearchParams({ log: user, pwd: pass, 'wp-submit': 'Log In' }).toString();
const r = await request(loginUrl, { method: 'POST', body, headers: { cookie: [...jar].map(([k, v]) => `${k}=${v}`).join('; '), 'content-type': 'application/x-www-form-urlencoded', 'content-length': Buffer.byteLength(body) } });
keep(r);
if (r.statusCode !== 302) { console.error(`login failed: HTTP ${r.statusCode}`); process.exit(1); }
process.stdout.write([...jar].map(([k, v]) => `${k}=${v}`).join('; '));
