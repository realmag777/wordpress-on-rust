// Front parity with the HUSKY demo (WordPress + Storefront child): the same paths on the reference site
// and on WP Rust, full-page screenshots at desktop and mobile width, saved side by side.
// usage: node tools/parity/front.mjs [--only shop,product] [--side ref|bs|both] [--out tasks/parity/husky]
//        [--el "#secondary"] (only that element, desktop, saved as <name>-el-<side>.png)
// env: REF_URL (http://127.0.0.1:8270), BS_URL (http://127.0.0.1:8260)
import fs from 'node:fs';
import path from 'node:path';
import { start, sleep, root } from '../e2e/lib.mjs';

const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d; };
const out = path.resolve(root, opt('--out', 'tasks/parity/husky'));
const only = (opt('--only', '') || '').split(',').filter(Boolean);
const side = opt('--side', 'both');
const el = opt('--el', '');
const REF = process.env.REF_URL || 'http://127.0.0.1:8270';
const BS = process.env.BS_URL || 'http://127.0.0.1:8260';

export const PAGES = [
  ['home', '/'],
  ['shop', '/shop/'],
  ['shop-page2', '/shop/page/2/'],
  ['category', '/product-category/clothing/'],
  ['product', '/product/amazon-essentials-womens-tech-stretch-short-sleeve-crewneck-t-shirt/'],
  ['product2', '/product/2pack-adjustable-newsboy-hats-for-men-flat-cap-mens-irish-cabbie-gatsby-tweed-ivy/'],
  ['search', '/?s=shirt&post_type=product'],
  ['cart', '/cart/'],
  ['checkout', '/checkout/'],
  ['account', '/my-account/'],
  ['color', '/color/black/'],
];

fs.mkdirSync(out, { recursive: true });
const b = await start({ login: false });
for (const [name, p] of PAGES.filter(([n]) => !only.length || only.includes(n))) {
  for (const [label, base] of [['ref', REF], ['bs', BS]].filter(([l]) => side === 'both' || side === l)) {
    for (const [dev, w, h, mobile] of el ? [['el', 1440, 1000, false]] : [['desktop', 1440, 1000, false], ['mobile', 390, 844, true]]) {
      await b.send('Emulation.setDeviceMetricsOverride', { width: w, height: h, deviceScaleFactor: 1, mobile });
      await b.go(base + p, label === 'ref' ? 6000 : 2000);
      await sleep(500);
      let clip;
      if (el) {
        const r = await b.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(el)}); if (!e) return null; e.querySelectorAll('img[loading=lazy]').forEach((i) => { i.loading = 'eager'; }); const r = e.getBoundingClientRect(); return { x: r.x + scrollX, y: r.y + scrollY, width: r.width, height: Math.min(r.height, 6000) }; })()`);
        if (!r) { console.log(`${name} ${label}: no ${el}`); continue; }
        await sleep(800);
        clip = { ...r, scale: 1 };
      }
      const { result } = await b.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true, ...(clip ? { clip } : {}) });
      fs.writeFileSync(path.join(out, `${name}-${dev}-${label}.png`), Buffer.from(result.data, 'base64'));
      console.log(`${name} ${dev} ${label}`);
    }
  }
}
b.close();
