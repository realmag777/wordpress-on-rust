# bulk-editor — a simplified BEAR

Spec: `tasks/specs/bulk-editor.md`. Products > Bulk Edit:

- **Products** tab: a filter (search, category, status) and a grid of up to 50 products with inline cells
  (title, SKU, regular and sale price, stock status, featured). Save writes only the changed cells; every change
  goes to the history. "Export CSV" downloads the selection (`/bulk-editor/export.csv`, capability `edit_posts`).
- **Bulk edit** tab: field + action + value on the filtered products → **Preview** (count, before/after sample,
  skipped with reasons) → **Apply to N products** (refused if the selection changed since the preview).
  Fields: title, SKU (text: set/append/prepend/replace/clear with `{title} {id} {sku}`), regular/sale price (money:
  set, ± amount, ± percent, sale from regular −%, clear), stock and menu order (numbers), weight, stock status,
  visibility, status (set), manage stock and featured (bool), categories/tags/brands (add/remove/set by slug).
- **History** tab: batches with their author channel; **Roll back** puts the old values back.
- Writes go through the core `post.save` (content pipeline, cache, the shop recomputes `active_price`).
- MCP: `bulk.fields`, `bulk.preview` (dry run, count), `bulk.apply` (needs `confirm_count` from the preview),
  `bulk.rollback`, `bulk.history`.

Not yet: variations in the grid (inline cells), saved views, CSV import, column picker.

Variable products (2026-10-27): price and sale price operations go to their variations (a variable product has no
price of its own, as in WOOBE); the preview lists the variations ("Product — Color, Size") and the count is the
number of rows. Grouped products are skipped with a reason. Rollback restores the variations.
