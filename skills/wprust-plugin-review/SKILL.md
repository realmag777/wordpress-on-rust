---
name: wprust-plugin-review
description: Review and install third-party plugin or theme code through the WP Rust pipeline (constitution 26) — quarantine, automatic checks, the review file, owner confirmation, hardening, update review. Use whenever code from outside the site is installed or updated.
---

# Installing someone else's code

Only open sources, pinned by an exact commit (40 hex). Never binaries. Use with `wprust-security-review`.

## Pipeline

1. `wprust plugin install <git-url> --commit <sha> [--track <branch>]` (or a local folder: it gets a
   deterministic snapshot commit). The code goes to `quarantine/<id>@<commit>/`, automatic checks run
   (`AUTO-CHECKS.json`), and a review stub appears in `reviews/<id>@<commit>.md` with the threat model.
   Status `awaiting_review`.
2. Read ALL the code (every file, `Cargo.toml`, build scripts, assets/JS). Fill the review:
   ```
   Verdict: approve | reject | approve_with_owner
   Stage 1: clean | malicious | sanitized
   Stage 2: clean | hardened | open
   ```
   plus "What the plugin does", Stage 1 and Stage 2 tables (finding, file:line, class, decision), owner summary in plain words.
3. Run the command again. Outcomes: `rejected` (verdict reject or Stage 1 malicious), `blocked_by_checks`
   (blocking automatic findings), `awaiting_owner` (sensitive permissions, new MCP tools, verdict
   approve_with_owner, or hosts missing from the allowlist) — show `the_plugin_will` to the owner in plain
   words and rerun with `--owner-confirmed` only after an explicit "yes" in chat.
4. Stage 2 findings are closed before the first build: one patch per finding, first line =
   `security hardening: …`, applied with `--hardening <file.patch>` (repeatable). Store patches next to the
   review: `reviews/<id>@<commit>.hardening-N.patch`. The pipeline refuses a patch that changes nothing.
5. On success: sources in `plugins/<id>/` with history in `.bsgit` (`upstream` = author, `local` = ours),
   system.json entry with the review file and its sha256, release build; any failure rolls everything back.
6. Sensitive permissions (orders, customers, users, payments, external hosts, write MCP tools): ask a
   second agent for an independent review without showing yours → `<id>@<commit>.second.md`; write
   `<id>@<commit>.comparison.md`; a disagreement in verdicts goes to the owner.

## Automatic checks (signals, not a verdict)

Blocking: binaries, build scripts, proc-macros, `unsafe`/FFI, std fs/net/process/env, SQL clients,
URLs not in `permissions.http`, URLs assembled from pieces, registrations not in plugin.json, `eval`/
`new Function` in JS. Warnings: encoded blobs, time-dependent logic, cookies/beacons in JS, unusual files.
A clean automatic result never replaces reading the code: logic bombs and IDOR pass every tool.

## Updates (no trust by history)

`wprust plugin update <id> --source <url|dir> --commit <sha>`: new code in quarantine, the stub lists
added/changed/removed files, new hosts and tools, and our commits to re-apply. Review the WHOLE new code
(the author account may be compromised), then rerun. The merge keeps our commits; the pipeline refuses the
update if any line our commits added disappears (a closed hole could be back) — decide whether the author
fixed it differently. New permissions → owner confirmation.

## Removal

`wprust plugin remove <id>`: switched off, sources moved to `quarantine/removed/`, data stays.

Examples: `reviews/leaky-orders@…` (rejected backdoor), `reviews/my-orders@…` (+ `.second`, `.comparison`,
hardening patch), `tests/plugins-src/`.
