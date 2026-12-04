//! Telegram Bot API through the core HTTP client, and the engine's HTML-subset
//! to entities converter (ENGINE-SPEC 3.2): texts are sent with explicit
//! entities, never with parse_mode, so `<` and `&` in product texts are safe.

use wprust_sdk::{json, Host, Json, PResult};

/// Named entities decoded before parsing (ENGINE-SPEC 3.2, step 1).
const NAMED: &[(&str, &str)] = &[
    ("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#34;", "\""), ("&apos;", "'"), ("&#39;", "'"),
    ("&ndash;", "–"), ("&mdash;", "—"), ("&hellip;", "…"), ("&laquo;", "«"), ("&raquo;", "»"), ("&copy;", "©"),
    ("&reg;", "®"), ("&trade;", "™"), ("&euro;", "€"), ("&pound;", "£"), ("&yen;", "¥"), ("&cent;", "¢"),
    ("&deg;", "°"), ("&plusmn;", "±"), ("&times;", "×"), ("&divide;", "÷"), ("&bull;", "•"), ("&middot;", "·"),
    ("&sect;", "§"), ("&para;", "¶"), ("&lsquo;", "'"), ("&rsquo;", "'"), ("&ldquo;", "\""), ("&rdquo;", "\""),
    ("&minus;", "−"), ("&amp;", "&"),
];

fn decode_entities(s: &str) -> String {
    let mut out = s.to_string();
    for (k, v) in NAMED {
        out = out.replace(k, v);
    }
    // Numeric entities &#NNN; and &#xHH;
    let mut res = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(i) = rest.find("&#") {
        res.push_str(&rest[..i]);
        let tail = &rest[i + 2..];
        let end = tail.find(';').filter(|e| *e <= 8);
        let parsed = end.and_then(|e| {
            let body = &tail[..e];
            let code = match body.strip_prefix('x').or_else(|| body.strip_prefix('X')) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => body.parse::<u32>().ok(),
            };
            code.and_then(char::from_u32).map(|c| (c, e))
        });
        match parsed {
            Some((c, e)) => {
                res.push(c);
                rest = &tail[e + 1..];
            }
            None => {
                res.push_str("&#");
                rest = tail;
            }
        }
    }
    res.push_str(rest);
    res
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

const TAGS: [(&str, &str); 6] = [("strong", "bold"), ("em", "italic"), ("u", "underline"), ("s", "strikethrough"), ("code", "code"), ("pre", "pre")];

/// HTML subset (`<strong> <em> <u> <s> <code> <pre> <a href='…'>`) to plain text + entities.
/// Tags are recognised on the raw text and entities are decoded only inside text fragments,
/// so escaped user input (`&lt;a href=…&gt;`) stays text. (The Node engine decoded first,
/// which let a buyer's name inject links into the owner's notifications.)
/// Unbalanced markup: the decoded text is sent with no entities, as the engine does.
pub fn to_entities(html: &str) -> (String, Vec<Json>) {
    let fallback = || (decode_entities(html), vec![]);
    let mut text = String::new();
    let mut entities = Vec::new();
    // (kind, start offset in UTF-16 units, url)
    let mut open: Vec<(&str, usize, Option<String>)> = Vec::new();
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        text.push_str(&decode_entities(&rest[..lt]));
        let tail = &rest[lt..];
        let Some(gt) = tail.find('>') else { break };
        let tag = &tail[1..gt];
        let mut known = false;
        if let Some(name) = tag.strip_prefix('/') {
            let kind = if name == "a" { Some("text_link") } else { TAGS.iter().find(|t| t.0 == name).map(|t| t.1) };
            if let Some(kind) = kind {
                known = true;
                match open.pop() {
                    Some((k, start, url)) if k == kind => {
                        let length = utf16_len(&text) - start;
                        if length > 0 {
                            let mut e = json!({"type": kind, "offset": start, "length": length});
                            if let Some(u) = url {
                                e["url"] = json!(u);
                            }
                            entities.push(e);
                        }
                    }
                    _ => return fallback(),
                }
            }
        } else if let Some(t) = TAGS.iter().find(|t| t.0 == tag) {
            known = true;
            open.push((t.1, utf16_len(&text), None));
        } else if let Some(attr) = tag.strip_prefix("a href='").and_then(|x| x.strip_suffix('\'')) {
            let url = decode_entities(attr);
            if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("tg://")) {
                return fallback();
            }
            known = true;
            open.push(("text_link", utf16_len(&text), Some(url)));
        }
        if known {
            rest = &tail[gt + 1..];
        } else {
            // Not a tag of the subset: keep it as literal text.
            text.push('<');
            rest = &tail[1..];
        }
    }
    text.push_str(&decode_entities(rest));
    if !open.is_empty() {
        return fallback();
    }
    entities.sort_by_key(|e| e["offset"].as_u64().unwrap_or(0));
    (text, entities)
}

/// Escapes text that goes inside the HTML subset (product titles, user input).
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Reply keyboard (ENGINE-SPEC 3.1: resize, persistent).
pub fn reply_kb(rows: &[Vec<String>]) -> Json {
    json!({"keyboard": rows.iter().map(|r| r.iter().map(|t| json!({"text": t})).collect::<Vec<_>>()).collect::<Vec<_>>(),
           "resize_keyboard": true, "is_persistent": true})
}

/// Inline keyboard from (text, callback_data) pairs; an empty data means a URL button is not used here.
pub fn inline_kb(rows: &[Vec<(String, String)>]) -> Json {
    json!({"inline_keyboard": rows.iter().filter(|r| !r.is_empty()).map(|r| r.iter().map(|(t, d)| json!({"text": t, "callback_data": d})).collect::<Vec<_>>()).collect::<Vec<_>>()})
}

pub struct Bot<'a> {
    pub host: &'a Host,
    base: String,
    token: String,
}

impl<'a> Bot<'a> {
    pub fn new(host: &'a Host) -> PResult<Bot<'a>> {
        let token = host.setting("telegram_shop", "bot_token")?.as_str().unwrap_or("").trim().to_string();
        if token.is_empty() {
            return Err("telegram_shop.bot_token is not set".into());
        }
        let base = host.setting("telegram_shop", "api_base")?.as_str().unwrap_or("https://api.telegram.org").trim_end_matches('/').to_string();
        Ok(Bot { host, base, token })
    }

    /// One Bot API call; returns `result` or the API error description.
    pub fn api(&self, method: &str, body: &Json) -> PResult<Json> {
        let url = format!("{}/bot{}/{method}", self.base, self.token);
        let r = self.host.http("POST", &url, &json!({"content-type": "application/json"}), Some(&body.to_string()))?;
        let v: Json = serde_json::from_str(&r.body).map_err(|_| format!("telegram {method}: HTTP {}", r.status))?;
        if v["ok"].as_bool() == Some(true) {
            Ok(v["result"].clone())
        } else {
            Err(format!("telegram {method}: {}", v["description"].as_str().unwrap_or("error")))
        }
    }

    pub fn send(&self, chat: i64, html: &str, markup: Option<Json>) -> PResult<i64> {
        if html.trim().is_empty() {
            return Ok(0);
        }
        let (text, entities) = to_entities(html);
        let mut body = json!({"chat_id": chat, "text": text, "entities": entities, "link_preview_options": {"is_disabled": true}});
        if let Some(m) = markup {
            body["reply_markup"] = m;
        }
        Ok(self.api("sendMessage", &body)?["message_id"].as_i64().unwrap_or(0))
    }

    pub fn edit(&self, chat: i64, message_id: i64, html: &str, markup: Option<Json>) -> PResult<()> {
        let (text, entities) = to_entities(html);
        let mut body = json!({"chat_id": chat, "message_id": message_id, "text": text, "entities": entities});
        if let Some(m) = markup {
            body["reply_markup"] = m;
        }
        self.api("editMessageText", &body).map(|_| ())
    }

    /// A photo with a caption; falls back to a text message when Telegram cannot fetch the image
    /// (for example a site on localhost).
    pub fn send_photo(&self, chat: i64, photo_url: &str, caption_html: &str, markup: Option<Json>) -> PResult<i64> {
        if photo_url.starts_with("https://") {
            let (caption, entities) = to_entities(caption_html);
            let mut body = json!({"chat_id": chat, "photo": photo_url, "caption": caption, "caption_entities": entities});
            if let Some(m) = markup.clone() {
                body["reply_markup"] = m;
            }
            if let Ok(r) = self.api("sendPhoto", &body) {
                return Ok(r["message_id"].as_i64().unwrap_or(0));
            }
        }
        self.send(chat, caption_html, markup)
    }

    pub fn edit_markup(&self, chat: i64, message_id: i64, markup: Json) -> PResult<()> {
        self.api("editMessageReplyMarkup", &json!({"chat_id": chat, "message_id": message_id, "reply_markup": markup})).map(|_| ())
    }

    pub fn answer_callback(&self, id: &str, text: &str) {
        let _ = self.api("answerCallbackQuery", &json!({"callback_query_id": id, "text": text}));
    }

    pub fn delete(&self, chat: i64, message_id: i64) {
        if message_id > 0 {
            let _ = self.api("deleteMessage", &json!({"chat_id": chat, "message_id": message_id}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_in_utf16_units() {
        let (t, e) = to_entities("👋 Hello <strong>and</strong> welcome, <em>Ross</em>!");
        assert_eq!(t, "👋 Hello and welcome, Ross!");
        // 👋 is two UTF-16 units.
        assert_eq!(e[0], json!({"type": "bold", "offset": 9, "length": 3}));
        assert_eq!(e[1]["type"], "italic");
    }

    #[test]
    fn links_and_entities_decoding() {
        let (t, e) = to_entities("👉 <a href='https://x.test/p'>Tom &amp; Jerry</a> &lt;3");
        assert_eq!(t, "👉 Tom & Jerry <3");
        assert_eq!(e[0]["url"], "https://x.test/p");
        assert_eq!(e[0]["length"], 11);
    }

    #[test]
    fn broken_markup_is_sent_verbatim() {
        let (t, e) = to_entities("<strong>no close");
        assert_eq!(t, "<strong>no close");
        assert!(e.is_empty());
    }

    #[test]
    fn escaping_user_text() {
        assert_eq!(esc("a<b>&c"), "a&lt;b&gt;&amp;c");
        let (t, e) = to_entities(&format!("<strong>{}</strong>", esc("<script>")));
        assert_eq!(t, "<script>");
        assert_eq!(e.len(), 1);
    }

    #[test]
    fn escaped_input_cannot_inject_links() {
        let name = esc("<a href='https://evil.test'>pay here</a>");
        let (t, e) = to_entities(&format!("New order from <strong>{name}</strong>"));
        assert_eq!(t, "New order from <a href='https://evil.test'>pay here</a>");
        assert_eq!(e.len(), 1);
        assert_eq!(e[0]["type"], "bold");
    }

    #[test]
    fn nested_tags() {
        let (t, e) = to_entities("<strong>a <em>b</em></strong>");
        assert_eq!(t, "a b");
        assert_eq!(e[0], json!({"type": "bold", "offset": 0, "length": 3}));
        assert_eq!(e[1], json!({"type": "italic", "offset": 2, "length": 1}));
    }
}
