// Prints JS expressions evaluated on a front page (as a visitor), for layout debugging.
// usage: node tools/parity/eval.mjs <url> "<expr>" ["<expr>"...] [--width 1440]
import { start } from '../e2e/lib.mjs';

const args = process.argv.slice(2);
const wi = args.indexOf('--width');
const width = wi >= 0 ? +args.splice(wi, 2)[1] : 1440;
const [url, ...exprs] = args;
const b = await start({ login: false });
await b.send('Emulation.setDeviceMetricsOverride', { width, height: 1000, deviceScaleFactor: 1, mobile: width < 600 });
await b.go(url, 2500);
for (const e of exprs) {
  try {
    console.log(`${e}\n  => ${JSON.stringify(await b.evaluate(e))}`);
  } catch (err) {
    console.log(`${e}\n  !! ${err.message}`);
  }
}
b.close();
