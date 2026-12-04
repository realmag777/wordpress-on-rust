# telegram-shop

## Task

A shop inside a Telegram bot. The owner keeps products and orders in the site admin
(the same screens as posts); buyers browse, put products into a cart and place orders
in Telegram. It is the Rust port of a Telegram shop engine written in Node.js (TDLib,
Redis, WooCommerce proxy; not included in this repository). Behaviour reference: `resources/ENGINE-SPEC.md`.

## Entities

- Content type `product` (public, archive `/shop/`), taxonomy `product_cat`.
  Typed meta: `price` and `sale_price` (money), `sku`, `manage_stock`, `stock`.
- Content type `shop_order` (not public). Typed meta: `order_status`
  (pending / processing / completed / cancelled), `order_total` (money), `order_items` (json),
  `customer_name`, `customer_phone`, `shipping_address`, `customer_comments`, `telegram_chat_id`.
- Per-chat state (cart, screen, checkout step) in a transient `tgshop_chat_<id>` with a one-year
  lifetime (the engine kept it in Redis with the same TTL).

## Scenarios (ported)

| Engine (ENGINE-SPEC) | Here |
|---|---|
| 4.2.1 `/start`, welcome s12 + main menu | yes |
| 4.4 category menu (2 per row, "see all", back) | yes (`cat:`, `catall:` callbacks) |
| 4.5 catalog screen, header s19, paging with wrap | yes (`page:next/prev`, `menu`) |
| 4.6 product card: title link, price/sale, stock, SKU, buy button states | yes (one message: photo + caption + button) |
| 4.11 cart: lines, ❌ 🔻 qty 🔺, line total, pay button with total | yes |
| 4.12 checkout | simplified: name → phone (contact button) → address → comment (skip) → confirm; payment on delivery |
| 4.14 confirmation s59 | yes, plus owner notification (Telegram chat and site admin mail) |
| 4.15 my orders | yes (last 10 orders, engine message format) |
| 4.16 search | free text = search by title/description |
| `/start product_<id>` deep link | yes |

Not ported yet (draft): favourites, variations and attribute chips, grouped/external/downloadable
products, coupons, shipping methods, online payment gates (PayPal, Stripe, LiqPay, CoinGate,
CryptoBot, Stars), multi-currency selection, support chat, booking, marketing discounts, B2B,
back-in-stock notifications, advertising, the "castling" screen cleanup, language chooser
(the language is the bot setting; strings exist for uk, en and ru).

## Roles and stages

- `routes`: `POST /telegram-shop/webhook` — public, only with the header
  `X-Telegram-Bot-Api-Secret-Token` equal to the secret setting (constant-time compare).
- `cron_job` `poll` every 5 s: `getUpdates` when there is no webhook (local sites).
- `mcp_tools`: `catalog.search`, `catalog.filter`, `catalog.product` (public, read-only, closed
  output schemas with `maxItems`: no stock numbers, no customer data); `orders.read` (executor,
  profile `support-bot`). Status changes come from the shop plugin (`orders.set_status`, order admin): the bot listens to `shop_order_status_changed` and messages the buyer.
- `admin_page` "Bot status" under Orders: token state, webhook / polling, connection check, latest orders.
- `settings_page` under Settings: token (secret), webhook secret (secret), API base, polling,
  language, owner chat id, products per screen, admin e-mail notifications.

## Security notes

- Telegram is reached only through the core HTTP client; `api.telegram.org` is in
  `security.http_allowlist` of system.json.
- Texts are sent with explicit entities, never with `parse_mode`. Markup is parsed on the raw text
  and only text fragments are decoded, so a buyer's name like `<a href='…'>` stays text in the
  owner's notification (the Node engine decoded first and was open to that).
- A shared contact is accepted only if it is the sender's own (`contact.user_id == from.id`).
- Group chats and bots are ignored.

## How to derive another plugin from this one

Keep `tg.rs` (Bot API + entities) and `lang.rs`; replace `shop.rs` with your data and
`bot.rs` with your scenarios. Declare every route, job and tool in plugin.json first.
