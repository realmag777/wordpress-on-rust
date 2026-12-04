---
name: wprust-git
description: How an agent works on a WP Rust site through git (law 14) — task file, branch, small commits, tags, DB snapshots, rollback; plugin histories in .bsgit. Use for every change of a site.
---

# Working through git

The site folder is a git repository. Every change by an agent:

1. **Task file** `tasks/<task-id>.md`: goal, plan as a table (step, status), decisions, what is left.
   Update it after every step (it is also the memory after a context loss: read it first).
2. **Branch** for anything bigger than a typo: `git switch -c task/<task-id>`.
3. **Snapshot before data changes**: `wprust snapshot create --label "<task-id> before X"`
   (also automatic before migrations in `wprust build`).
4. **Small commits** with a clear message (what and why), one logical change each; never commit
   `.env`, `.dev-credentials`, `uploads/`, `logs/`, `build/`, `target/`, `quarantine/`.
5. **Build and check** after each meaningful step (`wprust build`, the page in a browser, tests).
6. **Tag stable points**: `git tag -f <name>` (e.g. `telegram-shop-v1`); the owner can return to any tag.
7. **Rollback**: code `git checkout <tag>` + `wprust build`; data `wprust snapshot restore <id>`.
8. Merge to the main branch only when it works; report what changed with the commit list.

Plugin and theme sources have their own history in `plugins/<id>/.bsgit` (ignored by the site repo):
branch `upstream` = the author's reviewed versions, `local` = upstream + our commits (`security fix:`,
`security hardening`, local features). Use `git --git-dir=plugins/<id>/.bsgit --work-tree=plugins/<id> ...`,
or `wprust plugin fix <id> --message ...` for security commits. Never edit an installed plugin
without a commit there: the build records source hashes and a changed tree is not loaded.
