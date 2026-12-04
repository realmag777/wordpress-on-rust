// Captures the pieces of the WordPress classic editor that WordPress prints
// from PHP at runtime (media modal templates, link dialog, l10n objects,
// TinyMCE translations) from a reference page and stores them as static
// admin assets of WP Rust (GPL-2.0-or-later, from WordPress).
//
// Usage (dev-time, Node):
//   node tools/capture-wp-editor.mjs <post-edit.html saved from a reference WordPress>
// The page must be fetched with a desktop browser User-Agent (TinyMCE enabled).

import fs from 'node:fs';

const src = process.argv[2];
if (!src) throw new Error('usage: node tools/capture-wp-editor.mjs <post-edit.html>');
const s = fs.readFileSync(src, 'utf8');
const origin = (s.match(/https?:\/\/[^/"']+(?=\/wp-includes\/)/) || [''])[0];
const out = 'core/admin/assets/wprust';
fs.mkdirSync(out, { recursive: true });

// Admin URLs become __ADMIN__ (replaced by the admin path at runtime), includes go to /bs-assets.
const fix = (t) => t
  .split(origin + '/wp-admin/upload.php').join('__ADMIN__/upload')
  .split(origin + '/wp-admin/post.php').join('__ADMIN__/post')
  .split(origin + '/wp-admin/').join('__ADMIN__/')
  .split(origin + '/wp-includes/').join('/bs-assets/wp-includes/')
  .split('/wp-admin/admin-ajax.php').join('__ADMIN__/ajax')
  .split('/wp-includes/').join('/bs-assets/wp-includes/')
  .split('/bs-assets/bs-assets/').join('/bs-assets/')
  .split('WordPress').join('WP Rust');

// 1. Underscore templates of the media modal.
const tmpls = [...s.matchAll(/<script type="text\/html" id="tmpl-[^"]+">[\s\S]*?<\/script>/g)].map((m) => m[0]);
fs.writeFileSync(`${out}/media-templates.html`, fix(tmpls.join('\n')) + '\n');

// 2. Link dialog.
const a = s.indexOf('<div id="wp-link-backdrop"');
const b = s.indexOf('</form>', s.indexOf('<form id="wp-link"')) + 7;
const dialog = s.slice(a, b) + '\n</div>\n';
fs.writeFileSync(`${out}/wplink-dialog.html`, fix(dialog).replace(/value="[0-9a-f]{10}"/, 'value="__LINK_NONCE__"'));

// 3. Static l10n objects (dynamic settings are printed by the core).
const keep = ['wp-ajax-response-js-extra', 'quicktags-js-extra', 'word-count-js-extra', 'thickbox-js-extra', 'mediaelement-js-extra', 'media-views-js-extra', 'mce-view-js-extra', 'wplink-js-extra'];
let js = '// Captured from WordPress (GPL-2.0-or-later) by tools/capture-wp-editor.mjs.\n';
for (const m of s.matchAll(/<script id="([^"]+)"(?![^>]*src)[^>]*>([\s\S]*?)<\/script>/g)) {
  if (keep.includes(m[1])) js += `/* ${m[1]} */\n` + m[2].replace(/\/\/# sourceURL=.*\n?/, '').trim() + '\n';
}
const plup = s.match(/var pluploadL10n = \{[\s\S]*?\};/);
if (plup) js += '/* plupload l10n */\n' + plup[0] + '\n';
fs.writeFileSync(`${out}/editor-l10n.js`, fix(js));

// 4. TinyMCE translations.
const ti = s.indexOf('tinymce.addI18n');
fs.writeFileSync(`${out}/tinymce-i18n.js`, s.slice(ti, s.indexOf('</script>', ti)));

console.log(`captured ${tmpls.length} media templates, link dialog, l10n (${js.length} bytes) from ${origin}`);
