# product-filter — a simplified HUSKY on the core query engine

Spec: `tasks/specs/product-filter.md`. Forms (table `forms`) are a content type + items
`{key, source, view, label, logic}`:

| source | URL | query | view |
|---|---|---|---|
| `tax` (any taxonomy of the type: product_cat, product_tag, product_brand, pa_*) | `pa_color=blue,red` (or repeated) | `TaxFilter` in / and / not_in, children included | checkbox, radio, select, color (term field `pf_color`), label |
| `price` | `min_price`, `max_price` in the visitor currency | `active_price` gte/lte in the base currency | range |
| `meta` (declared numbers: weight, length, width, height) | `weight_min`, `weight_max` | gte/lte | range |
| `stock`, `sale`, `featured` | `stock=1` … | stock_status ≠ outofstock, on_sale, featured | toggle |
| `search` | `q` | core search | text |

- The filter `query_spec` adds these to the **main archive query** of the type (core passes the URL params).
- `[product_filter id="1"]` (shortcode, output `form`) or `{{ product_filter(id=1) }}` renders on archives of the form's
  type (filtering them) and on single items of that type, e.g. a product page (counts of the whole catalog, the form
  goes to the archive with a page load; core ctx single_type), not on other pages: counts are core facets of the main query (disjunctive), min/max of ranges by two ordered queries,
  chips of the selection with remove links, Reset. Works without JavaScript (GET form); `filter.js` normalizes the URL,
  applies on change and swaps `#content` (setting `results_selector`) without a reload, with history.
- Admin: Products > Filters (list, edit rows, delete), Products > Filter settings.
- MCP: public `catalog.filter_schema` (keys, values with counts, ranges); executor `product_filter.forms_list`;
  admin `product_filter.form_save` / `form_delete`. Searching itself: the shop tool `catalog.filter`.

## Views and options (2026-10-27, the HUSKY demo)

| view | for | what |
|---|---|---|
| `checkbox` + `hierarchy: true` | hierarchical taxonomies | a tree, children open with a + button (open when something inside is chosen); `show_desc` prints term descriptions |
| `color` | tax | circles: term `pf_color`, or an image (`pf_image` media id / `pf_image_url` site path) |
| `image` | tax | tiles with `pf_image` / `pf_image_url` (brand SVGs of a theme: `/theme-assets/<theme>/...`) |
| `label` | tax | buttons with a count badge |
| `hierarchy` | hierarchical tax | chained drop-downs (`levels`: names of the levels); every level sends the parameter, the query keeps the deepest choice — works without JS |
| `terms_slider` | tax with ordered terms | a double slider over the terms in natural order (D10% … D100%); sends the slugs of the range |
| `slider` | price, numeric meta | double slider with value bubbles and a scale; `inputs: true` adds number fields; `step`, `prefix`, `postfix`; the full range sends nothing |
| `checkbox` | source `author` | authors of the listed items with counts; URL `by_author=1,3` -> core `authors` (author__in) |
| `toggle` + `count: true` | stock, sale, featured | prints how many products the flag leaves ("On sale (5)") |

Every section: `toggle: "opened" | "closed"` adds a collapse button to the title (a closed section with a selection
opens), `tooltip` an info mark with the text, `placeholder` the empty option of a select, `orderby` (name, id, count, slug, custom = term field `pf_order`) the
order of the values, `hide_empty` overrides the form setting for one section. The admin screen edits key, view,
label and logic and keeps the other options; MCP `product_filter.form_save` sets everything.
The look of a theme: CSS variables of `.pf-form` and the classes (`pf-item--<view>`, `pf-key--<key>`); the HUSKY look is in
`themes/husky-storefront/assets/css/husky.css`.

Not yet: SEO landing rules, AND counts, the HUSKY smart designer / front builder / step filter, autocomplete text search.
