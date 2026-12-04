//! Buyer scenarios (ENGINE-SPEC 4): start, categories, catalog with paging,
//! product cards, cart, checkout, "my orders". Texts and button labels follow
//! the engine (emoji + translation keys) so buyers see the same bot.

use crate::lang::{t, tf};
use crate::shop::{self, fmt, Chat, Product};
use crate::tg::{esc, inline_kb, reply_kb, Bot};
use wprust_sdk::{json, Host, Json, PResult};

pub struct Ctx<'a> {
    pub bot: Bot<'a>,
    pub host: &'a Host,
    pub chat: Chat,
}

fn per_page(host: &Host) -> u32 {
    host.setting("telegram_shop", "per_page").ok().and_then(|v| v.as_i64()).unwrap_or(2).clamp(1, 10) as u32
}

pub fn default_lang(host: &Host) -> String {
    host.setting("telegram_shop", "default_language").ok().and_then(|v| v.as_str().map(String::from)).filter(|l| ["en", "ru", "uk"].contains(&l.as_str())).unwrap_or_else(|| "en".into())
}

// --- menu texts (ENGINE-SPEC 3.5) -------------------------------------------

fn catalog_btn(l: &str) -> String {
    format!("📁 {}", t(l, "s1"))
}
fn cart_btn(l: &str, n: usize) -> String {
    if n > 0 {
        format!("🛍 {} ({n})", t(l, "s3"))
    } else {
        format!("🛍 {}", t(l, "s3"))
    }
}
fn orders_btn(l: &str) -> String {
    format!("📦 {}", t(l, "s5"))
}
fn back_to_cart_btn(l: &str) -> String {
    format!("↩ {}", t(l, "s36"))
}
fn skip_btn(l: &str) -> String {
    format!("{}: ⏭ {}", t(l, "s157"), t(l, "x_skip"))
}
fn pay_btn(l: &str, total: &str) -> String {
    format!("💸 {} {total}", t(l, "s72"))
}

impl<'a> Ctx<'a> {
    fn l(&self) -> String {
        self.chat.lang.clone()
    }

    fn main_menu(&self) -> Json {
        let l = self.l();
        reply_kb(&[vec![catalog_btn(&l), cart_btn(&l, self.chat.cart_lines())], vec![orders_btn(&l)]])
    }

    // --- entry points --------------------------------------------------------

    /// A text message from the buyer.
    pub fn on_text(&mut self, text: &str, contact_phone: Option<&str>) -> PResult<()> {
        let l = self.l();
        let text = text.trim();
        if text == "/start" || text.starts_with("/start ") {
            self.chat.step.clear();
            if let Some(id) = text.strip_prefix("/start product_").and_then(|x| x.parse::<i64>().ok()) {
                if let Some(p) = shop::product(self.host, id)? {
                    return self.card(&p);
                }
            }
            return self.start();
        }
        if text == "/clear" || text == catalog_btn(&l) {
            self.chat.step.clear();
            return self.categories(0, None);
        }
        if text == "/catalog" {
            self.chat.step.clear();
            return self.catalog(None, 1);
        }
        if text == "/cart" || text.starts_with(&cart_btn(&l, 0)) || text == back_to_cart_btn(&l) {
            self.chat.step.clear();
            return self.cart();
        }
        if text == "/orders" || text == orders_btn(&l) {
            self.chat.step.clear();
            return self.orders();
        }
        if text.starts_with(&format!("💸 {}", t(&l, "s72"))) {
            return self.checkout_begin();
        }
        if !self.chat.step.is_empty() {
            return self.checkout_input(text, contact_phone);
        }
        if text.starts_with('/') {
            return self.start();
        }
        // Free text = search by title or description (ENGINE-SPEC 4.16).
        if text.chars().count() < 3 {
            self.bot.send(self.chat.id, &format!("⚠ {}", tf(&l, "s10", &["3"])), None)?;
            return Ok(());
        }
        self.chat.screen = format!("search:{text}");
        self.list_products(None, Some(text), 1)
    }

    /// An inline button press.
    pub fn on_callback(&mut self, cb_id: &str, data: &str, message_id: i64) -> PResult<()> {
        let l = self.l();
        let (cmd, arg) = data.split_once(':').unwrap_or((data, ""));
        let id: i64 = arg.parse().unwrap_or(0);
        match cmd {
            "cat" => {
                self.bot.answer_callback(cb_id, "");
                if id > 0 && shop::categories(self.host, id)?.is_empty() {
                    self.chat.term = id;
                    return self.catalog(Some(id), 1);
                }
                self.categories(id, Some(message_id))
            }
            "catall" => {
                self.bot.answer_callback(cb_id, "");
                self.chat.term = id;
                self.catalog(Some(id), 1)
            }
            "page" => {
                self.bot.answer_callback(cb_id, &t(&l, "s93"));
                let next = if arg == "next" { self.chat.page + 1 } else { self.chat.page.saturating_sub(1) };
                let screen = self.chat.screen.clone();
                match screen.strip_prefix("search:") {
                    Some(q) => self.list_products(None, Some(q), next.max(1)),
                    None => self.list_products(if self.chat.term > 0 { Some(self.chat.term) } else { None }, None, next.max(1)),
                }
            }
            "menu" => {
                self.bot.answer_callback(cb_id, &t(&l, "s93"));
                let parent = shop::category_parent(self.host, self.chat.term);
                self.categories(parent, None)
            }
            "add" | "rm" => {
                if cmd == "add" {
                    self.chat.cart.entry(id).or_insert(1);
                    self.bot.answer_callback(cb_id, &t(&l, "s27"));
                } else {
                    self.chat.cart.remove(&id);
                    self.bot.answer_callback(cb_id, &t(&l, "s28"));
                }
                if let Some(p) = shop::product(self.host, id)? {
                    let _ = self.bot.edit_markup(self.chat.id, message_id, inline_kb(&[vec![self.buy_button(&p)]]));
                }
                // A reply keyboard can only change with a new message: the cart counter is refreshed here.
                self.bot.send(self.chat.id, &format!("🛍 {}", tf(&l, "s82", &[&format!("<strong>{}</strong>", self.chat.cart_lines()), &format!("<strong>{}</strong>", self.chat.cart_qty())])), Some(self.main_menu()))?;
                Ok(())
            }
            "inc" | "dec" | "del" => {
                let q = self.chat.cart.get(&id).copied().unwrap_or(0);
                match cmd {
                    "inc" => {
                        let p = shop::product(self.host, id)?;
                        let cap = p.as_ref().filter(|p| p.manage_stock).map(|p| p.stock).unwrap_or(i64::MAX);
                        if q + 1 <= cap {
                            self.chat.cart.insert(id, q + 1);
                        }
                        self.bot.answer_callback(cb_id, &t(&l, "s29"));
                    }
                    "dec" => {
                        if q - 1 < 1 {
                            self.bot.answer_callback(cb_id, &format!("⚠️ {}", tf(&l, "s148", &["1"])));
                            return Ok(());
                        }
                        self.chat.cart.insert(id, q - 1);
                        self.bot.answer_callback(cb_id, &t(&l, "s30"));
                    }
                    _ => {
                        self.chat.cart.remove(&id);
                        self.bot.answer_callback(cb_id, &t(&l, "s31"));
                        self.bot.delete(self.chat.id, message_id);
                        return self.cart();
                    }
                }
                if let Some(p) = shop::product(self.host, id)? {
                    let q = self.chat.cart.get(&id).copied().unwrap_or(0);
                    let (text, kb) = self.cart_line(&p, q);
                    let _ = self.bot.edit(self.chat.id, message_id, &text, Some(kb));
                }
                self.cart_header()
            }
            "confirm" => {
                self.bot.answer_callback(cb_id, &format!("⌛ {}", t(&l, "s64")));
                self.checkout_finish()
            }
            _ => {
                self.bot.answer_callback(cb_id, "");
                Ok(())
            }
        }
    }

    // --- screens ---------------------------------------------------------------

    fn start(&mut self) -> PResult<()> {
        let l = self.l();
        let name = if self.chat.name.is_empty() { "🙂".to_string() } else { esc(&self.chat.name) };
        self.bot.send(self.chat.id, &format!("👋 {}", tf(&l, "s12", &[&name])), Some(self.main_menu()))?;
        self.categories(0, None)
    }

    /// Category menu (ENGINE-SPEC 4.4); `edit` redraws an existing message.
    fn categories(&mut self, parent: i64, edit: Option<i64>) -> PResult<()> {
        let l = self.l();
        let cats = shop::categories(self.host, parent)?;
        if cats.is_empty() && parent == 0 {
            return self.catalog(None, 1);
        }
        let mut rows: Vec<Vec<(String, String)>> = cats.chunks(2).map(|c| c.iter().map(|(id, n)| (format!("📂 {n}"), format!("cat:{id}"))).collect()).collect();
        if parent > 0 {
            let name = shop::categories(self.host, shop::category_parent(self.host, parent))?.into_iter().find(|c| c.0 == parent).map(|c| c.1).unwrap_or_default();
            rows.push(vec![(format!("👁️ {}", tf(&l, "s206", &[&name])), format!("catall:{parent}"))]);
            rows.push(vec![("⬅️".into(), format!("cat:{}", shop::category_parent(self.host, parent)))]);
        }
        let text = format!("<strong>{}:</strong>", t(&l, "s71"));
        match edit {
            Some(mid) if mid > 0 => self.bot.edit(self.chat.id, mid, &text, Some(inline_kb(&rows))),
            _ => self.bot.send(self.chat.id, &text, Some(inline_kb(&rows))).map(|_| ()),
        }
    }

    fn catalog(&mut self, term: Option<i64>, page: u32) -> PResult<()> {
        self.chat.screen = "catalog".into();
        self.chat.term = term.unwrap_or(0);
        self.list_products(term, None, page)
    }

    /// Catalog screen (ENGINE-SPEC 4.5.2): header, product cards, paging buttons.
    fn list_products(&mut self, term: Option<i64>, search: Option<&str>, page: u32) -> PResult<()> {
        let l = self.l();
        let per = per_page(self.host);
        let (mut items, mut total, mut pages) = shop::products(self.host, term, search, page, per)?;
        let mut page = page;
        if items.is_empty() && page > 1 {
            // Paging wraps around like in the engine.
            page = 1;
            (items, total, pages) = shop::products(self.host, term, search, 1, per)?;
        }
        if total == 0 {
            self.bot.send(self.chat.id, &format!("⚠ {}", t(&l, "s17")), Some(self.main_menu()))?;
            return Ok(());
        }
        self.chat.page = page;
        let header = tf(&l, "s19", &[&format!("<strong>{total}</strong>"), &format!("<strong>{page}</strong>"), &format!("<strong>{}</strong>", pages.max(1))]);
        self.bot.send(self.chat.id, &header, Some(self.main_menu()))?;
        for p in &items {
            self.card(p)?;
        }
        let mut rows = Vec::new();
        if total > per as u64 {
            rows.push(vec![(format!("◀️ {}", t(&l, "s8")), "page:prev".to_string()), (format!("{} ▶️", t(&l, "s133")), "page:next".to_string())]);
        }
        rows.push(vec![(format!("⤴ \u{fe0f}{}", t(&l, "s132")), "menu".to_string())]);
        self.bot.send(self.chat.id, &header, Some(inline_kb(&rows)))?;
        Ok(())
    }

    /// Product card (ENGINE-SPEC 4.6): photo with caption and the buy button.
    fn card(&self, p: &Product) -> PResult<()> {
        let l = self.l();
        let mut c = format!("👉 <a href='{}'>{}</a>", esc(&p.url), esc(&p.title));
        if let Some(price) = &p.price {
            match (&p.sale, p.unit()) {
                (Some(_), Some(u)) if fmt(&u) != fmt(price) => {
                    c.push_str(&format!("\n\n🏷 <strong>{}:</strong> <s>{}</s> {}", t(&l, "s21"), fmt(price), fmt(&u)));
                }
                _ => c.push_str(&format!("\n\n🏷 <strong>{}:</strong> {}", t(&l, "s21"), fmt(price))),
            }
        }
        if p.manage_stock {
            c.push_str(&format!("\n\n📦 <strong>{}:</strong> {}", t(&l, "s196"), p.stock));
        }
        if !p.sku.is_empty() {
            c.push_str(&format!("\n\n📌\u{fe0f} <strong>{}:</strong> <em>{}</em>", t(&l, "s20"), esc(&p.sku)));
        }
        let desc = if p.excerpt.is_empty() { &p.description } else { &p.excerpt };
        if !desc.is_empty() {
            let short: String = desc.chars().take(600).collect();
            c.push_str(&format!("\n\n{}", esc(&short)));
        }
        self.bot.send_photo(self.chat.id, &p.image, &c, Some(inline_kb(&[vec![self.buy_button(p)]])))?;
        Ok(())
    }

    /// Buy button (ENGINE-SPEC 4.6.1).
    fn buy_button(&self, p: &Product) -> (String, String) {
        let l = self.l();
        if !p.in_stock() {
            return (format!("🚫 {} 🚫", t(&l, "s81")), "noop".into());
        }
        if self.chat.cart.contains_key(&p.id) {
            return (format!("🛍✨\u{fe0f} {} 👍✨", t(&l, "s25")), format!("rm:{}", p.id));
        }
        match p.unit() {
            Some(u) => (format!("🛍 {} {}", t(&l, "s24"), fmt(&u)), format!("add:{}", p.id)),
            None => (format!("🚫 {} 🚫", t(&l, "s81")), "noop".into()),
        }
    }

    // --- cart ------------------------------------------------------------------

    fn cart_line(&self, p: &Product, q: i64) -> (String, Json) {
        let l = self.l();
        let line = p.unit().and_then(|u| u.times(q).ok()).map(|m| fmt(&m)).unwrap_or_default();
        let text = format!("<strong>{}</strong>", esc(&p.title));
        let kb = inline_kb(&[
            vec![("❌".into(), format!("del:{}", p.id)), ("🔻".into(), format!("dec:{}", p.id)), (format!("{q} {}", t(&l, "s32")), "noop".into()), ("🔺".into(), format!("inc:{}", p.id))],
            vec![(format!("🛍 {}: {line}", t(&l, "s33")), "noop".into())],
        ]);
        (text, kb)
    }

    /// Cart header with the pay button in the reply keyboard (ENGINE-SPEC 4.11.2).
    fn cart_header(&mut self) -> PResult<()> {
        let l = self.l();
        let lines = shop::cart_products(self.host, &mut self.chat)?;
        if lines.is_empty() {
            self.bot.send(self.chat.id, &format!("🛍 {}", t(&l, "s34")), Some(self.main_menu()))?;
            return Ok(());
        }
        let total = shop::cart_total(&lines)?.map(|m| fmt(&m)).unwrap_or_default();
        let text = format!("🛍\u{fe0f} {}", tf(&l, "s82", &[&format!("<strong>{}</strong>", lines.len()), &format!("<strong>{}</strong>", self.chat.cart_qty())]));
        self.bot.send(self.chat.id, &text, Some(reply_kb(&[vec![pay_btn(&l, &total)], vec![catalog_btn(&l)]])))?;
        Ok(())
    }

    fn cart(&mut self) -> PResult<()> {
        self.chat.screen = "cart".into();
        let lines = shop::cart_products(self.host, &mut self.chat)?;
        self.cart_header()?;
        for (p, q) in &lines {
            let (text, kb) = self.cart_line(p, *q);
            self.bot.send(self.chat.id, &text, Some(kb))?;
        }
        Ok(())
    }

    // --- checkout ----------------------------------------------------------------

    fn checkout_begin(&mut self) -> PResult<()> {
        let lines = shop::cart_products(self.host, &mut self.chat)?;
        if lines.is_empty() {
            return self.cart();
        }
        self.chat.data.clear();
        if !self.chat.name.is_empty() {
            self.chat.data.insert("name".into(), self.chat.name.clone());
        }
        self.ask("name")
    }

    fn ask(&mut self, step: &str) -> PResult<()> {
        let l = self.l();
        self.chat.step = step.into();
        let back = vec![back_to_cart_btn(&l)];
        let (text, kb) = match step {
            "name" => {
                let mut rows = vec![];
                if let Some(n) = self.chat.data.get("name").filter(|n| !n.is_empty()) {
                    rows.push(vec![n.clone()]);
                }
                rows.push(back);
                (format!("👤 {}", t(&l, "x_name")), reply_kb(&rows))
            }
            "phone" => (
                format!("📞 {}", t(&l, "x_phone")),
                json!({"keyboard": [[{"text": format!("📞 {}", t(&l, "x_share_phone")), "request_contact": true}], [{"text": back_to_cart_btn(&l)}]], "resize_keyboard": true, "is_persistent": true}),
            ),
            "address" => (format!("🏠 {}", t(&l, "s38")), reply_kb(&[back])),
            _ => (format!("📝 {} (max. 1000)", t(&l, "s145")), reply_kb(&[vec![skip_btn(&l)], back])),
        };
        self.bot.send(self.chat.id, &text, Some(kb))?;
        Ok(())
    }

    fn checkout_input(&mut self, text: &str, contact_phone: Option<&str>) -> PResult<()> {
        let l = self.l();
        let step = self.chat.step.clone();
        match step.as_str() {
            "name" => {
                let name: String = text.chars().take(100).collect();
                self.chat.data.insert("name".into(), name.clone());
                self.chat.name = name;
                self.ask("phone")
            }
            "phone" => {
                let raw = contact_phone.unwrap_or(text);
                let digits = raw.chars().filter(|c| c.is_ascii_digit()).count();
                if !(6..=15).contains(&digits) || raw.chars().any(|c| !(c.is_ascii_digit() || " +-()".contains(c))) {
                    self.bot.send(self.chat.id, &format!("⚠️ {}", t(&l, "x_bad_phone")), None)?;
                    return Ok(());
                }
                self.chat.data.insert("phone".into(), raw.trim().to_string());
                self.ask("address")
            }
            "address" => {
                self.chat.data.insert("address".into(), text.chars().take(300).collect());
                self.ask("comments")
            }
            _ => {
                if text != skip_btn(&l) {
                    self.chat.data.insert("comments".into(), text.chars().take(1000).collect());
                }
                self.chat.step = "confirm".into();
                self.checkout_summary()
            }
        }
    }

    /// Confirmation screen (ENGINE-SPEC 4.12.3 confirm_and_pay), payment on delivery in this draft.
    fn checkout_summary(&mut self) -> PResult<()> {
        let l = self.l();
        let lines = shop::cart_products(self.host, &mut self.chat)?;
        let total = shop::cart_total(&lines)?.map(|m| fmt(&m)).unwrap_or_default();
        let mut s = format!("✔ {} {}\n\n<strong>{}:</strong>", t(&l, "s56"), tf(&l, "s80", &[&format!("<strong>{total}</strong>")]), t(&l, "x_summary"));
        for (p, q) in &lines {
            s.push_str(&format!("\n• {} × {q}", esc(&p.title)));
        }
        let d = |k: &str| esc(self.chat.data.get(k).map(String::as_str).unwrap_or("-"));
        s.push_str(&format!("\n\n👤 {}\n📞 {}\n🏠 <strong>{}:</strong> {}", d("name"), d("phone"), t(&l, "s68"), d("address")));
        if self.chat.data.contains_key("comments") {
            s.push_str(&format!("\n📝 {}", d("comments")));
        }
        self.bot.send(self.chat.id, &s, Some(reply_kb(&[vec![back_to_cart_btn(&l)]])))?;
        self.bot.send(self.chat.id, &format!("💡 {}", t(&l, "s41")), Some(inline_kb(&[vec![(format!("🚀 {} {total}", t(&l, "s63")), "confirm".into())]])))?;
        Ok(())
    }

    fn checkout_finish(&mut self) -> PResult<()> {
        let l = self.l();
        if self.chat.step != "confirm" {
            return self.cart();
        }
        let lines = shop::cart_products(self.host, &mut self.chat)?;
        if lines.is_empty() {
            return self.cart();
        }
        let (id, total) = match shop::create_order(self.host, &self.chat, &lines) {
            Ok(x) => x,
            Err(e) => {
                self.host.warn(&format!("order of chat {} not created: {e}", self.chat.id));
                self.bot.send(self.chat.id, &t(&l, "s66"), Some(self.main_menu()))?;
                return Ok(());
            }
        };
        self.chat.cart.clear();
        self.chat.step.clear();
        self.bot.send(self.chat.id, &format!("🏆 {}", tf(&l, "s59", &[&format!("<strong>#{id}</strong>")])), Some(self.main_menu()))?;
        notify_owner(self.host, &self.bot, id, &self.chat, &lines, &fmt(&total));
        Ok(())
    }

    // --- orders ------------------------------------------------------------------

    fn orders(&mut self) -> PResult<()> {
        let l = self.l();
        let list = shop::orders(self.host, Some(self.chat.id), None, 10, None)?;
        if list.is_empty() {
            self.bot.send(self.chat.id, &format!("⏳ {} 🛍\u{fe0f}", t(&l, "s122")), Some(self.main_menu()))?;
            return Ok(());
        }
        self.bot.send(self.chat.id, &format!("📦 {}", t(&l, "s9")), Some(self.main_menu()))?;
        for o in list.iter().rev() {
            self.bot.send(self.chat.id, &order_text(&l, o), None)?;
        }
        Ok(())
    }
}

/// Single order message (ENGINE-SPEC 4.15.2).
pub fn order_text(l: &str, o: &Json) -> String {
    let status = o["status"].as_str().unwrap_or("pending");
    let mut s = format!(
        "\n🆔 <strong>ID</strong>: {}\n\n{} <strong>{}</strong>: <em>{}</em>\n\n💵 <strong>{}</strong>: {}\n\n📅 <strong>{}</strong>: {}\n",
        o["id"],
        shop::status_icon(status),
        t(l, "s96"),
        t(l, &format!("x_{status}")),
        t(l, "s97"),
        o["total_display"].as_str().unwrap_or(""),
        t(l, "s98"),
        o["date"].as_str().unwrap_or("")
    );
    for it in o["items"].as_array().cloned().unwrap_or_default() {
        s.push_str(&format!("\n• {} × {}", esc(it["title"].as_str().unwrap_or("")), it["qty"]));
    }
    s
}

/// New order: message to the owner's chat and (optionally) a mail to the site admin.
fn notify_owner(host: &Host, bot: &Bot, id: i64, chat: &Chat, lines: &[(Product, i64)], total: &str) {
    let l = default_lang(host);
    let d = |k: &str| chat.data.get(k).cloned().unwrap_or_default();
    let mut text = format!("🛎 <strong>{}</strong>\n\n💵 {total}", tf(&l, "x_new_order", &[&format!("#{id}")]));
    for (p, q) in lines {
        text.push_str(&format!("\n• {} × {q}", esc(&p.title)));
    }
    text.push_str(&format!("\n\n👤 {}\n📞 {}\n🏠 {}\n📝 {}", esc(&d("name")), esc(&d("phone")), esc(&d("address")), esc(&d("comments"))));
    if let Some(owner) = host.setting("telegram_shop", "admin_chat_id").ok().and_then(|v| v.as_i64()).filter(|x| *x != 0) {
        if let Err(e) = bot.send(owner, &text, None) {
            host.warn(&format!("owner notification failed: {e}"));
        }
    }
    if host.setting("telegram_shop", "notify_email").ok().and_then(|v| v.as_bool()).unwrap_or(true) {
        let admin = host.setting("general", "admin_email").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        if !admin.is_empty() {
            let (plain, _) = crate::tg::to_entities(&text);
            if let Err(e) = host.mail(&admin, &format!("[Telegram Shop] {}", tf(&l, "x_new_order", &[&format!("#{id}")])), &plain) {
                host.warn(&format!("order mail failed: {e}"));
            }
        }
    }
}

/// Entry point for one Telegram update (webhook or polling).
pub fn handle_update(host: &Host, update: &Json) -> PResult<()> {
    let bot = Bot::new(host)?;
    shop::load_formats(host);
    let (from, chat_id) = if let Some(m) = update.get("message") {
        (&m["from"], m["chat"]["id"].as_i64().unwrap_or(0))
    } else if let Some(c) = update.get("callback_query") {
        (&c["from"], c["message"]["chat"]["id"].as_i64().unwrap_or(0))
    } else {
        return Ok(());
    };
    // Only private chats with people: groups and other bots are ignored.
    if chat_id <= 0 || from["is_bot"].as_bool() == Some(true) {
        return Ok(());
    }
    let mut chat = Chat::load(host, chat_id, &default_lang(host));
    if chat.name.is_empty() {
        chat.name = format!("{} {}", from["first_name"].as_str().unwrap_or(""), from["last_name"].as_str().unwrap_or("")).trim().chars().take(100).collect();
    }
    let mut ctx = Ctx { bot, host, chat };
    let r = if let Some(m) = update.get("message") {
        let phone = m["contact"]["phone_number"].as_str();
        // A shared contact must be the sender's own.
        let phone = phone.filter(|_| m["contact"]["user_id"].as_i64() == from["id"].as_i64());
        let text = m["text"].as_str().or(phone).unwrap_or("");
        ctx.on_text(text, phone)
    } else {
        let c = &update["callback_query"];
        ctx.on_callback(c["id"].as_str().unwrap_or(""), c["data"].as_str().unwrap_or(""), c["message"]["message_id"].as_i64().unwrap_or(0))
    };
    ctx.chat.save(host)?;
    r
}
