// Screenshots of the buying pages of WP Rust with a filled cart (the HUSKY demo reference sells
// Amazon links, so its cart and checkout are always empty): adds a product, then cart, checkout,
// my account. Saves tasks/parity/husky/flow-<page>-<desktop|mobile>.png.
// usage: node tools/parity/shop-flow.mjs [--product /product/<slug>/]
import fs from 'node:fs';
import path from 'node:path';
import { start, sleep, root } from '../e2e/lib.mjs';

const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d; };
const BS = process.env.BS_URL || 'http://127.0.0.1:8260';
const product = opt('--product', '/product/amazon-essentials-womens-tech-stretch-short-sleeve-crewneck-t-shirt/');
const out = path.resolve(root, 'tasks/parity/husky');
fs.mkdirSync(out, { recursive: true });
const b = await start({ login: false });
await b.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 1000, deviceScaleFactor: 1, mobile: false });
await b.go(BS + product, 2000);
await b.evaluate(`(() => { const q = document.querySelector('form.cart input.qty'); if (q) q.value = '2'; document.querySelector('form.cart button[type=submit]').click(); })()`);
await sleep(2500);
for (const [name, p] of [['cart', '/cart/'], ['checkout', '/checkout/'], ['account', '/my-account/']]) {
  for (const [dev, w, h, mobile] of [['desktop', 1440, 1000, false], ['mobile', 390, 844, true]]) {
    await b.send('Emulation.setDeviceMetricsOverride', { width: w, height: h, deviceScaleFactor: 1, mobile });
    await b.go(BS + p, 2000);
    const { result } = await b.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true });
    fs.writeFileSync(path.join(out, `flow-${name}-${dev}.png`), Buffer.from(result.data, 'base64'));
    console.log(`${name} ${dev}`);
  }
}
b.close();
