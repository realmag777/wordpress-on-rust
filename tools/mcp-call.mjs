// Calls one MCP tool with the admin key from .dev-credentials and prints the result as JSON.
// usage: node tools/mcp-call.mjs users.delete '{"id":5}'
// env: BS_URL (http://127.0.0.1:8260)
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Z]:)/, '$1')), '..');
const creds = Object.fromEntries(fs.readFileSync(path.join(root, '.dev-credentials'), 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1).trim()]));
const [name, args = '{}'] = process.argv.slice(2);
const r = await fetch(`${process.env.BS_URL || 'http://127.0.0.1:8260'}/mcp`, {
  method: 'POST',
  headers: { authorization: `Bearer ${creds.MCP_ADMIN_KEY}`, 'content-type': 'application/json' },
  body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: JSON.parse(args) } }),
});
const j = await r.json();
console.log(JSON.stringify(j.result?.structuredContent ?? j.result ?? j.error, null, 1));
if (j.result?.isError || j.error) process.exitCode = 1;
