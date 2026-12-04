---
name: wprust-derive
description: Make a new WP Rust plugin in the image of an existing one using its PLUGIN.md — e.g. a booking bot from the Telegram shop. Use when the owner asks for "something like X but for Y".
---

# Deriving a plugin

Every plugin has `PLUGIN.md` with: task, entities, scenarios, roles and stages, what is not done, and
"how to derive another plugin from this one". That section is the starting point.

## Steps

1. Read the base plugin: `PLUGIN.md`, `plugin.json`, the code, the tests. Write down what is reusable
   (infrastructure) and what is domain (entities, scenarios).
2. Describe the new plugin in plain words with the owner: task, entities, scenarios, who uses it, money,
   personal data, outside services. Agree before coding.
3. Create a new plugin (`wprust plugin new <id>`), copy the reusable modules, keep their tests.
   Never edit the base plugin to serve two purposes.
4. Replace the domain: content types, typed meta, settings, routes/tools, scenarios. Update `permissions`.
5. Tests for the new scenarios first (mock host), then code; run the full user flow in tests.
6. `PLUGIN.md` of the new plugin with its own "how to derive" section.
7. Build, check live, review with `wprust-security-review` (Stage 2 at least) before enabling.

## Example: from telegram-shop to a booking bot

| telegram-shop | booking bot |
|---|---|
| `tg.rs` (Bot API, HTML-subset → entities, keyboards), `lang.rs` | keep as is |
| `shop.rs`: product, cart, order, money | `booking.rs`: service (price, duration), slot (time, capacity), booking (status) |
| `bot.rs`: catalog → card → cart → checkout (name, phone, address) | services → calendar of free slots → confirm (name, phone) → reminder |
| table `chats` (state) | same |
| webhook route + polling cron | same + cron `reminders` (send 24 h before) |
| `catalog.*` public MCP tools | `services.list`, `slots.free` (public, no personal data) |
| `orders.read` executor tool | `bookings.read` |

Watch for: double booking (re-check the slot when confirming), time zones (`cron.timezone`),
cancellation rules, personal data in public outputs.
