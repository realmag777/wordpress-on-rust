// Captures the contextual help ("Help" tab) of WordPress admin screens from a reference
// WordPress and stores it as WP Rust admin help (GPL-2.0-or-later, from WordPress).
// Dev-time tool:  node tools/capture-wp-help.mjs [http://127.0.0.1:8250] [admin] [admin]
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const [base = 'http://127.0.0.1:8250', user = 'admin', pass = 'admin'] = process.argv.slice(2);
const out = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Z]:)/, '$1')), '../core/admin/help');

// WP Rust pagenow -> WordPress screen
const SCREENS = {
  index: 'index.php', edit: 'edit.php', 'edit-page': 'edit.php?post_type=page', post: 'post-new.php', 'post-page': 'post-new.php?post_type=page',
  upload: 'upload.php', 'media-new': 'media-new.php', 'edit-tags': 'edit-tags.php?taxonomy=category', 'edit-tags-tag': 'edit-tags.php?taxonomy=post_tag',
  term: 'term.php?taxonomy=category&tag_ID=1', users: 'users.php', 'user-new': 'user-new.php', profile: 'profile.php',
  'options-general': 'options-general.php', 'options-writing': 'options-writing.php', 'options-reading': 'options-reading.php',
  'options-discussion': 'options-discussion.php', 'options-media': 'options-media.php', 'options-permalink': 'options-permalink.php',
  'options-privacy': 'options-privacy.php', themes: 'themes.php', 'nav-menus': 'nav-menus.php', widgets: 'widgets.php', plugins: 'plugins.php',
  tools: 'tools.php', 'edit-comments': 'edit-comments.php', export: 'export.php', import: 'import.php',
};

function request(url, { method = 'GET', headers = {}, body } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request(url, { method, headers }, (res) => { let t = ''; res.on('data', (d) => (t += d)); res.on('end', () => resolve({ res, t })); });
    req.on('error', reject);
    if (body) req.write(body);
    req.end();
  });
}

const body = new URLSearchParams({ log: user, pwd: pass, 'wp-submit': 'Log In', testcookie: '1' }).toString();
const { res } = await request(`${base}/wp-login.php`, { method: 'POST', body, headers: { cookie: 'wordpress_test_cookie=WP%20Cookie%20check', 'content-type': 'application/x-www-form-urlencoded', 'content-length': Buffer.byteLength(body) } });
const cookie = (res.headers['set-cookie'] || []).map((c) => c.split(';')[0]).join('; ');
fs.mkdirSync(out, { recursive: true });
for (const [name, wp] of Object.entries(SCREENS)) {
  const { t } = await request(`${base}/wp-admin/${wp}`, { headers: { cookie } });
  const start = t.indexOf('<div id="contextual-help-columns">');
  if (start < 0) { console.log(`${name}: no help`); continue; }
  // The block ends right before the closing of #contextual-help-wrap.
  const so = t.indexOf('<div id="screen-options-wrap"', start);
  const ml = t.indexOf('<div id="screen-meta-links"', start);
  const end = so > 0 ? so : ml;
  if (end < 0) { console.log(`${name}: help block has no end`); continue; }
  let html = t.slice(start, end);
  // Balance the block: the slice ends inside #contextual-help-wrap, so close what is open, drop what is extra.
  const opens = (html.match(/<div\b/g) || []).length;
  let closes = (html.match(/<\/div>/g) || []).length;
  while (closes > opens) { html = html.replace(/<\/div>\s*$/, ''); closes--; }
  html = html.trimEnd() + '</div>'.repeat(opens - closes);
  // WordPress documentation links become the site's knowledge library; the name becomes WP Rust.
  html = html.replace(/<div class="contextual-help-sidebar">[\s\S]*?<\/div>/, '<div class="contextual-help-sidebar"><p><strong>For more information:</strong></p><p><a href="__ADMIN__/tools?page=knowledge">WP Rust knowledge library</a></p></div>');
  html = html.replace(/https?:\/\/(wordpress\.org|developer\.wordpress\.org|codex\.wordpress\.org)[^"']*/g, '__ADMIN__/tools?page=knowledge');
  html = html.replace(/WordPress/g, 'WP Rust').replace(/\s+\n/g, '\n').replace(/\t+/g, '');
  fs.writeFileSync(path.join(out, `${name}.html`), `<!-- Captured from WordPress 7.1 admin help (GPL-2.0-or-later) -->\n${html.trim()}\n`);
  console.log(`${name}: ${html.length} bytes`);
}
