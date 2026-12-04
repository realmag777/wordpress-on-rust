// Builds admin-skins/<id>/ from the WordPress admin color schemes.
//
// Each compiled wp-admin/css/colors/<scheme>/colors.css is rewritten so every
// color literal becomes a CSS custom property declared once in :root. A skin is
// therefore "skin.css on CSS variables": change the :root block to recolor it.
// Variables that match the scheme's own SCSS variables get their names
// (--bs-base-color, --bs-highlight-color...), the rest are numbered.
// "fresh" is the look of the base admin CSS itself, so its skin.css is empty.
//
// Dev-time tool (Node), run once after updating the WordPress donor:
//   node tools/build-skins.mjs [resources/wordpress]

import fs from 'node:fs';
import path from 'node:path';

const src = process.argv[2] || 'resources/wordpress';
const colorsDir = path.join(src, 'wp-admin/css/colors');
const outDir = 'admin-skins';
const php = fs.readFileSync(path.join(src, 'wp-includes/general-template.php'), 'utf8');

// wp_admin_css_color( 'id', _x( 'Label', ... ), url|false, array( swatches ), array( icons ) )
const reg = /wp_admin_css_color\(\s*'([a-z]+)',\s*_x\(\s*'([^']+)'[^)]*\),\s*([^,]+),\s*array\(([^)]*)\),\s*array\(([^)]*)\)/g;
const schemes = [];
for (const m of php.matchAll(reg)) {
  const swatches = [...m[4].matchAll(/'(#[0-9a-fA-F]+)'/g)].map((x) => x[1]);
  const icons = Object.fromEntries([...m[5].matchAll(/'(\w+)'\s*=>\s*'(#[0-9a-fA-F]+)'/g)].map((x) => [x[1], x[2]]));
  schemes.push({ id: m[1], name: m[2], hasCss: !m[3].trim().startsWith('false'), colors: swatches, icons });
}
if (!schemes.length) throw new Error('no color schemes found in general-template.php');

// Color functions only when they contain no nested function: rgba(var(--x), .5) stays as is.
const colorRe = /#[0-9a-fA-F]{3,8}\b|rgba?\([^()]*\)|hsla?\([^()]*\)/g;
const norm = (c) => {
  c = c.toLowerCase().replace(/\s+/g, '');
  if (/^#[0-9a-f]{3}$/.test(c)) c = '#' + c.slice(1).split('').map((x) => x + x).join('');
  return c;
};

function schemeVars(id) {
  // Named SCSS variables of the scheme (only literal hex values).
  const scss = path.join(colorsDir, id, 'colors.scss');
  const out = {};
  if (!fs.existsSync(scss)) return out;
  for (const m of fs.readFileSync(scss, 'utf8').matchAll(/\$([a-z0-9-]+):\s*(#[0-9a-fA-F]{3,6})\b/g)) out[norm(m[2])] ??= m[1];
  return out;
}

fs.mkdirSync(outDir, { recursive: true });
for (const s of schemes) {
  const dir = path.join(outDir, s.id);
  fs.mkdirSync(dir, { recursive: true });
  let css = '';
  if (s.hasCss) {
    const raw = fs.readFileSync(path.join(colorsDir, s.id, 'colors.css'), 'utf8');
    const named = schemeVars(s.id);
    const vars = new Map();
    let n = 0;
    // Comments are kept verbatim (they mention ticket numbers like #56811).
    const body = raw.split(/(\/\*[\s\S]*?\*\/)/).map((part) => part.startsWith("/*") ? part : part.replace(colorRe, (lit) => {
      const k = norm(lit);
      if (!vars.has(k)) vars.set(k, named[k] ? `--bs-${named[k]}` : `--bs-color-${++n}`);
      return `var(${vars.get(k)})`;
    })).join("");
    const decl = [...vars.entries()].map(([v, name]) => `\t${name}: ${v};`).join('\n');
    css = `/*\n * WP Rust admin skin "${s.name}" (${s.id}).\n * Generated from the WordPress admin color scheme of the same name (GPL-2.0-or-later)\n * by tools/build-skins.mjs. Recolor the skin by changing the variables below.\n */\n:root {\n${decl}\n}\n\n${body}`;
  } else {
    css = `/*\n * WP Rust admin skin "${s.name}" (${s.id}).\n * This is the look of the base admin CSS itself: no overrides are needed.\n */\n:root {\n}\n`;
  }
  fs.writeFileSync(path.join(dir, 'skin.css'), css);
  fs.writeFileSync(path.join(dir, 'skin.json'), JSON.stringify({ id: s.id, name: s.name, colors: s.colors, icons: s.icons }, null, 2) + '\n');
  console.log(`${s.id}: ${s.name}, ${s.hasCss ? 'variables' : 'base look'}`);
}
