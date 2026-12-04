---
name: wprust-security-patch
description: Close a vulnerability in an installed WP Rust plugin yourself (constitution 26.8–26.9) — from an advisory, the vulnerability check, an author fix or a report; minimal fix, security commit, build, owner notice, safe mode. Use when woken as the maintenance agent or given a vulnerability report.
---

# Self-patching a plugin

Triggers: job `core.vuln_check` (RustSec advisories of plugin dependencies, new commits on a tracked
branch) → security event + owner mail + webhook to `maintenance_agent` with a 24 h executor key
(profile `security-maintainer`); or a report given to you by the owner.

## Steps

1. Read the report: plugin, advisory/finding, affected code. `wprust plugin threat-model <id>`, the last
   review in `reviews/`, the plugin history: `git --git-dir=plugins/<id>/.bsgit log --oneline`.
2. Find the vulnerable place in the stored sources (`plugins/<id>/`). Reproduce it if possible (a test or
   a request against the dev instance).
3. Fix:
   - author fixed it upstream → take exactly the fixing change (cherry-pick the diff) on top of `local`;
   - dependency advisory → minimal version bump in `Cargo.toml`, `cargo update -p <crate>`;
   - no fix → the smallest change in our code; do not refactor, do not break local commits.
4. Add or extend a test that fails without the fix.
5. Commit in the plugin history: `wprust plugin fix <id> --message "security fix: <what, CWE>"`.
6. `wprust build` (checks, tests, load; a failed build keeps the old version running).
7. Verify on the running site (the exploit request now fails, the normal scenario works).
8. Tell the owner in plain words: what was found, what was changed, that the site works. Confirmation is
   needed first only if behaviour or permissions change (`security.auto_patch: false` → always ask first).
9. Cannot fix, or sources damaged → put the plugin into safe mode (add the id to `security.safe_mode`,
   rebuild), explain the options to the owner.

Example in this repo: `plugins/my-orders` history — `security fix: quick order price comes from the
product, not from the buyer (CWE-602)` after a report; then two `security hardening` commits for the 404
oracle. Updates later keep these commits (the update pipeline checks they are still in effect).
