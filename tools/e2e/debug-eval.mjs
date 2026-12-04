// Debug helper: opens an admin screen and prints the value of JS expressions (one per argument).
// usage: node tools/e2e/debug-eval.mjs "edit-comments" "typeof theList" "ajaxurl"
import { start } from './lib.mjs';

const [page, ...exprs] = process.argv.slice(2);
const b = await start();
await b.go(page, 2500);
for (const e of exprs) {
  try {
    console.log(`${e}\n  => ${JSON.stringify(await b.evaluate(e))}`);
  } catch (err) {
    console.log(`${e}\n  !! ${err.message}`);
  }
}
console.log('errors:', JSON.stringify(await b.evaluate('window.__errs')));
b.close();
