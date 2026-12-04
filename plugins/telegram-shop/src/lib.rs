//! telegram-shop: a shop inside a Telegram bot. Products and orders are content of the
//! shop plugin (types `product` and `shop_order`, its typed meta and categories);
//! the bot talks to Telegram through the Bot API via the core HTTP client
//! (webhook route or polling job). Port of the WP Rust Telegram engine,
//! first draft: see PLUGIN.md for what is ported and what is not yet.
#![forbid(unsafe_code)]

pub mod bot;
pub mod lang;
pub mod shop;
pub mod tg;

use wprust_sdk::prelude::*;

#[derive(Default)]
pub struct Plugin;

/// Constant-time comparison of the webhook secret.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn setting_str(host: &Host, key: &str) -> String {
    host.setting("telegram_shop", key).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The polling job: getUpdates when the site has no public webhook.
fn poll(host: &Host) -> PResult<String> {
    let use_polling = host.setting("telegram_shop", "use_polling").ok().and_then(|v| v.as_bool()).unwrap_or(true);
    if !use_polling || !setting_str(host, "webhook_secret").is_empty() || setting_str(host, "bot_token").is_empty() {
        return Ok("skipped".into());
    }
    let bot = tg::Bot::new(host)?;
    let offset = host.transient_get("tgshop_offset")?.and_then(|v| v.as_i64()).unwrap_or(0);
    let updates = bot.api("getUpdates", &json!({"offset": offset, "timeout": 0, "limit": 50, "allowed_updates": ["message", "callback_query"]}))?;
    let list = updates.as_array().cloned().unwrap_or_default();
    let mut next = offset;
    for u in &list {
        next = next.max(u["update_id"].as_i64().unwrap_or(0) + 1);
        if let Err(e) = bot::handle_update(host, u) {
            host.warn(&format!("update {}: {e}", u["update_id"]));
        }
    }
    host.transient_set("tgshop_offset", &json!(next), 30 * 86400)?;
    Ok(format!("{} updates", list.len()))
}

fn status_page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let action = req.input["action"].as_str().unwrap_or("");
    let site = host.site()?;
    let hook_url = format!("{}/telegram-shop/webhook", site["url"].as_str().unwrap_or("").trim_end_matches('/'));
    let mut notice = None;
    let token_set = !setting_str(host, "bot_token").is_empty();
    if req.method == "POST" && token_set {
        let bot = tg::Bot::new(host)?;
        let r = match action {
            "set_webhook" => {
                let secret = setting_str(host, "webhook_secret");
                if secret.is_empty() || !hook_url.starts_with("https://") {
                    Err("a webhook needs a public https:// site address and a webhook secret in the settings".to_string())
                } else {
                    bot.api("setWebhook", &json!({"url": hook_url, "secret_token": secret, "allowed_updates": ["message", "callback_query"]})).map(|_| "Webhook set.".to_string())
                }
            }
            "delete_webhook" => bot.api("deleteWebhook", &json!({})).map(|_| "Webhook removed, polling can be used.".to_string()),
            _ => bot.api("getMe", &json!({})).map(|me| format!("Connected: @{}", me["username"].as_str().unwrap_or("?"))),
        };
        notice = Some(match r {
            Ok(m) => m,
            Err(e) => format!("Error: {e}"),
        });
    }
    let orders = shop::orders(host, None, None, 10, None).unwrap_or_default();
    let mut rows = String::new();
    for o in &orders {
        rows.push_str(&format!(
            "<tr><td>#{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            o["id"],
            esc_html(o["date"].as_str().unwrap_or("")),
            esc_html(o["status"].as_str().unwrap_or("")),
            esc_html(o["total_display"].as_str().unwrap_or("")),
            esc_html(o["customer_name"].as_str().unwrap_or(""))
        ));
    }
    if rows.is_empty() {
        rows = "<tr><td colspan=\"5\">—</td></tr>".into();
    }
    let mode = if !setting_str(host, "webhook_secret").is_empty() { "webhook" } else { "polling (every 5 s)" };
    let form = |action: &str, label: &str| {
        format!(
            "<form method=\"post\" style=\"display:inline-block;margin-right:6px\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{}\"><input type=\"hidden\" name=\"action\" value=\"{action}\"><button type=\"submit\" class=\"button\">{label}</button></form>",
            esc_html(&req.nonce)
        )
    };
    let html = format!(
        "<table class=\"form-table\"><tr><th>Bot token</th><td>{}</td></tr><tr><th>Updates</th><td>{mode}</td></tr><tr><th>Webhook URL</th><td><code>{}</code></td></tr></table>\
         <p>{}{}{}</p><p><a href=\"options-general?page=telegram-shop\">Settings</a></p>\
         <h2>Latest orders</h2><table class=\"widefat striped\"><thead><tr><th>Order</th><th>Date</th><th>Status</th><th>Total</th><th>Customer</th></tr></thead><tbody>{rows}</tbody></table>",
        if token_set { "set" } else { "<strong>not set</strong>" },
        esc_html(&hook_url),
        form("check", "Check connection"),
        form("set_webhook", "Set webhook"),
        form("delete_webhook", "Use polling")
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.route("webhook", "POST", "/telegram-shop/webhook", |host, req| {
            let secret = setting_str(host, "webhook_secret");
            let given = req.headers.get("x-telegram-bot-api-secret-token").cloned().unwrap_or_default();
            if secret.is_empty() || !same_secret(&secret, &given) {
                return Ok(Response::text(403, "forbidden"));
            }
            if let Err(e) = bot::handle_update(host, &req.input) {
                host.warn(&format!("update {}: {e}", req.input["update_id"]));
            }
            // Telegram retries non-2xx answers: errors are logged, the update is acknowledged.
            Ok(Response::json(&json!({"ok": true})))
        });
        r.cron("poll", poll);
        r.mcp_tool("orders.read", |host, input, _| {
            let limit = input["limit"].as_u64().unwrap_or(20).clamp(1, 20) as u32;
            let list = shop::orders(host, None, input["status"].as_str(), limit, input["id"].as_i64())?;
            Ok(json!({"orders": list}))
        });
        // Status changes belong to the shop plugin (MCP orders.set_status, order admin): the buyer of a
        // Telegram order gets a message when the shop reports the change.
        r.action("shop_order_status_changed", |host, p| {
            let id = p["order_id"].as_i64().unwrap_or(0);
            let status = p["to"].as_str().unwrap_or("");
            if !shop::STATUSES.contains(&status) {
                return Ok(());
            }
            let Some(o) = shop::orders(host, None, None, 1, Some(id))?.into_iter().next() else { return Ok(()) };
            if let (Some(chat), Ok(b)) = (o["chat_id"].as_i64(), tg::Bot::new(host)) {
                let l = shop::Chat::load(host, chat, &bot::default_lang(host)).lang;
                let text = format!("{} {}", shop::status_icon(status), lang::tf(&l, "x_status_changed", &[&format!("<strong>#{id}</strong>"), &format!("<em>{}</em>", lang::t(&l, &format!("x_{status}")))]));
                if let Err(e) = b.send(chat, &text, None) {
                    host.warn(&format!("order #{id}: status message not sent: {e}"));
                }
            }
            Ok(())
        });
        r.admin_page(
            AdminPage {
                id: "telegram-shop-status".into(),
                title: "Telegram Shop status".into(),
                menu_title: "Bot status".into(),
                parent: Some("plugin?page=shop-orders".into()),
                capability: "manage_options".into(),
                icon: None,
                position: None,
            },
            status_page,
        );
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);
