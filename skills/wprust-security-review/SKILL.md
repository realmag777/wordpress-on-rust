---
name: wprust-security-review
description: Two-stage security review of WP Rust plugin/theme code (constitution 26.12) — threat model, stage 1 malicious code, stage 2 vulnerabilities, checklists from OWASP/CWE/RustSec with WP Rust specifics, shop attacks, report format. Use for every review, update review and periodic recheck.
---

# Two-stage review

Start: `wprust plugin threat-model <id>` (or the model in the review stub). Inputs = routes, REST,
MCP tools, hooks, shortcodes, cron, stages, admin pages. Outputs = `permissions.http`, mail, tables,
public outputs. Data = `permissions.data`. Anything in the code outside this model is a finding.

## Stage 1 — is it an enemy?

Read every file. Look for:
- data leaving: `host.http` to hosts not declared, URLs built from pieces/arrays/`concat`/`format!`, data in
  query strings, images/DNS/third-party scripts in templates or JS;
- hidden entry points: tools/routes/handlers not in plugin.json, "debug"/"secret" parameters, magic values;
- privilege games: creating users, changing roles/settings of others, disabling checks;
- destruction: deleting or encrypting data, mass updates without need;
- triggers: dates, domains, counts of orders, remote flags (logic bombs);
- obfuscation: encoded strings, char codes, needless indirection, misleading names/comments;
- theme JS: reading checkout/payment fields, keyloggers, miners, beacons.
Decision: anything malicious → **reject the whole plugin** (sanitizing only by explicit owner decision).

## Stage 2 — holes in honest code

| Area | Check | Classes |
|---|---|---|
| Outputs ("legal holes") | what each route/REST/MCP tool/shortcode/template fn returns, to whom; filtered by owner; limited volume; personal data in public outputs | CWE-200, CWE-359, OWASP API3 |
| Object access | ids from input → load → **check owner/capability before use**; foreign = missing (same status, same text, no timing difference) | IDOR CWE-639, OWASP A01/API1 |
| Input trust | every field read is declared; ids checked for type/status; HTML only through sanitizer | CWE-20, CWE-79 |
| Money and orders | price, total, discount, currency, quantity NEVER from the client; stock races; coupon reuse; rounding; zero/negative values | CWE-602, CWE-472, CWE-840 |
| Limits | per-user creation limits, query limits, output `maxItems`, loops over user-sized data | CWE-770, CWE-400 |
| Errors | client errors as `NNN: text`; no stack traces, SQL, paths, secrets | CWE-209, CWE-755 |
| Secrets | no keys in code, logs, settings echoes; secrets as `secret: true` settings or env | CWE-798, CWE-532 |
| Permissions | least privilege: `permissions.data/http/mail` match what the code really uses | CWE-250 |
| Dependencies | cargo-deny advisories, needless crates | RustSec |
| Theme | XSS in JS (`innerHTML` with data), third-party scripts without SRI, DOM clobbering | CWE-79 |

Lessons from real findings (each review adds patterns):
- `my-orders`: GET by id without owner check (IDOR); price from request with default "0" (free orders);
  product id not checked for type/status; "missing" vs "foreign" answered differently (existence oracle);
  no per-user creation limit; over-requested `customers` permission.
- Telegram engine port: decoding entities BEFORE parsing markup let a buyer's name inject a link into
  the owner's notification — parse on raw text, decode only text fragments.
- Core self-review: output schemas with `$ref` bypassed the legal-hole scan; a comment containing
  `#![forbid(unsafe_code)]` passed a text search; `git apply` inside a parent repo silently skipped a patch;
  secrets echoed by MCP settings.set and stored in the MCP journal.

Close each finding with the smallest change, one commit per finding, message `security hardening: …`
(or `security fix: …` for a reported vulnerability). Behaviour or permission change → owner first.

## Report

`reviews/<id>@<commit>.md`: header lines (Verdict / Stage 1 / Stage 2), what the plugin does, threat
model, automatic checks, Stage 1, Stage 2 table, owner summary in plain words ("checked; found …; done …"
or "rejected because …").

## Sources

OWASP Code Review Guide v2; OWASP ASVS 4.0.3 (V1 architecture, V4 access control, V5 validation,
V8 data protection, V13 API); OWASP Top 10 2021 and API Security Top 10 2023; OWASP Cheat Sheet Series
(Authorization, IDOR prevention, Input Validation, Business Logic, Logging); MITRE CWE Top 25 (2024);
RustSec advisory database (via cargo-deny); semgrep rules for Rust (`p/rust`) as an extra tool.
