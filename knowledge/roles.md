# Plugin roles

| Role | Contract |
|---|---|
| `hooks` | Subscribes to actions/filters listed in plugin.json `hooks`; filters return a value of the declared payload type. |
| `price_stage` | Handles stages of the `price` pipeline (`stages`); receives and returns a PriceContext; the price stays in the base currency until currency_conversion. |
| `pipeline_stage` | Handles stages of `request`, `content_save` or plugin pipelines; receives and returns a JSON document. |
| `routes` | Front routes (`routes`): declared capability, input schema, allowed headers; the plugin gets validated input, never the raw request. |
| `rest_endpoint` | REST endpoints under /api/ (`rest`): input and output schemas, capability, rate limit; output not matching the schema is not sent. |
| `admin_page` | Admin screens (`admin_pages`) rendered inside the WordPress-like admin; capability and input schema declared. |
| `settings_page` | A settings screen built by the core from `settings_page` (typed settings, no code needed). |
| `cron_job` | Scheduler jobs (`cron`) with cron schedules; retries and run log by the core. |
| `mcp_tools` | MCP tools (`mcp_tools`): scope admin/executor/public, capability, readonly flag, input schema. |
| `content_type` | Content types (`content_types`), shown in the admin automatically. |
| `taxonomy` | Taxonomies (`taxonomies`). |
| `meta_fields` | Typed meta fields (`meta_fields`): every value in the column of its type. |
| `template_functions` | Functions callable from theme templates; return data (escaped) or {"html": ...} (sanitized). |
| `shortcode` | Shortcodes (`shortcodes`) with an attribute schema, text or html output. |
| `tables` | Own tables (`tables`) accessed through the structured table API only (no SQL). |
| `cache_backend` | Replaces the in-memory object cache store (reserved: the draft uses memory). |
| `mail_transport` | Delivers mails from the core queue (`mail.transport` in system.json names the plugin). |
| `telegram_bot` | Talks to Telegram through the core HTTP client (marker role). |
| `page_builder` | Reserved: page builders (constitution 9). |
| `builder_element` | Reserved: page builder elements (constitution 9). |
| `data_provider` | Reserved: external data providers. |

