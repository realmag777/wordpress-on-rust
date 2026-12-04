# currency-switcher — a simplified FOX on top of the core currencies

Spec: `tasks/specs/currency-switcher.md`. The core keeps the currency list, base, formats, rounding, ECB rates,
the visitor currency (`?currency=` sets the cookie `bs_currency`) and the Currencies screen. This plugin adds:

- **Switcher**: shortcode `[currency_switcher view="dropdown|links|flags" flags="1"]`, template function
  `currency_switcher(view=...)`, data function `currencies()`. Only currencies with a real rate (core `rate_ready`)
  and not in `hidden_currencies`. Links work without JavaScript; `switcher.js` keeps the choice in the cookie,
  cleans the address, and with `detect_on_first_visit = browser` picks the currency of the browser region once.
  `[current_currency format="{flag} {code}"]`.
- **Rates**: per currency `rate_sources` = `ecb` (core job) | `nbu` | `privatbank` | `manual`. NBU and Privatbank
  give UAH per unit; rates go through UAH (`base → X = uah_per[base] / uah_per[X]`). Floor/ceiling clamp, a jump over
  `max_jump_percent` is rejected (old rate kept, logged). Hourly job `fetch_rates` (only due currencies), screen
  Settings > Currency rates (preview / apply / log), MCP `currency_switcher.rates_fetch` (dry run by default) and
  `currency_switcher.rate_log`. Rates are written through the core (`currency.set_rate`, source `plugin:currency-switcher`),
  the core ECB job then leaves those currencies alone; the action `currency_rates_updated` flushes cached pages.
- **Fixed prices**: product meta `fixed_prices` `{"UAH": {"regular": money, "sale": money}}`; stage
  `price.currency_conversion` uses them for that currency (the shop sale window still applies), the core does not
  round them. MCP `currency_switcher.fixed_prices_set`.
- **Endings**: `price_endings` `{"UAH": {"step": "10", "ending": "9", "mode": "up"}}` on `price.rounding`
  (1 234.56 → 1 239; EUR `{1, 0.99}` 12.10 → 12.99); not on fixed prices; by default not on base prices.
- Public MCP: `catalog.currencies`, `catalog.prices`.

Needs `bank.gov.ua` and `api.privatbank.ua` in `security.http_allowlist` of system.json.

Not yet: geo detection (needs a country from the core), statistics, payment/shipping rules per currency.
