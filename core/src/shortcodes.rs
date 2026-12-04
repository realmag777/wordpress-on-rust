//! Shortcodes (constitution 8.6): WordPress syntax, handlers in plugins and in
//! the Rust part of themes, attributes validated by the core, output escaped
//! or sanitized by the core. A broken shortcode renders as nothing and logs a
//! warning; it never breaks the page.

use crate::app::App;
use crate::config::ShortcodeDecl;
use crate::users::User;
use serde_json::{json, Map, Value as Json};

const MAX_DEPTH: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Text(String),
    Code { name: String, attrs: Vec<(Option<String>, String)>, content: Option<Vec<Node>>, raw: String },
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Parses attributes like WordPress `shortcode_parse_atts`.
pub fn parse_attrs(s: &str) -> Vec<(Option<String>, String)> {
    let mut out = Vec::new();
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        if i >= c.len() {
            break;
        }
        // quoted positional value
        if c[i] == '"' || c[i] == '\'' {
            let q = c[i];
            let start = i + 1;
            let mut j = start;
            while j < c.len() && c[j] != q {
                j += 1;
            }
            out.push((None, c[start..j.min(c.len())].iter().collect()));
            i = j + 1;
            continue;
        }
        let start = i;
        while i < c.len() && !c[i].is_whitespace() && c[i] != '=' {
            i += 1;
        }
        let word: String = c[start..i].iter().collect();
        if i < c.len() && c[i] == '=' {
            i += 1;
            let val = if i < c.len() && (c[i] == '"' || c[i] == '\'') {
                let q = c[i];
                let vs = i + 1;
                let mut j = vs;
                while j < c.len() && c[j] != q {
                    j += 1;
                }
                i = j + 1;
                c[vs..j.min(c.len())].iter().collect()
            } else {
                let vs = i;
                while i < c.len() && !c[i].is_whitespace() {
                    i += 1;
                }
                c[vs..i].iter().collect()
            };
            out.push((Some(word.to_lowercase()), val));
        } else {
            out.push((None, word));
        }
    }
    out
}

/// Parses text into nodes. Only names for which `known(name)` returns
/// Some(encloses) are shortcodes; everything else stays text.
pub fn parse(text: &str, known: &dyn Fn(&str) -> Option<bool>, depth: usize) -> Vec<Node> {
    let mut nodes = Vec::new();
    let mut buf = String::new();
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != '[' {
            buf.push(bytes[i]);
            i += 1;
            continue;
        }
        // [[name]] escapes a shortcode.
        if i + 1 < bytes.len() && bytes[i + 1] == '[' {
            if let Some(end) = find_from(&bytes, i + 2, "]]") {
                let inner: String = bytes[i + 2..end].iter().collect();
                let name: String = inner.chars().take_while(|c| is_name_char(*c)).collect();
                if !name.is_empty() && known(&name).is_some() {
                    buf.push('[');
                    buf.push_str(&inner);
                    buf.push(']');
                    i = end + 2;
                    continue;
                }
            }
        }
        let name: String = bytes[i + 1..].iter().take_while(|c| is_name_char(**c)).collect();
        let after = i + 1 + name.chars().count();
        let Some(encloses) = (if name.is_empty() { None } else { known(&name) }) else {
            buf.push('[');
            i += 1;
            continue;
        };
        if after < bytes.len() && !(bytes[after].is_whitespace() || bytes[after] == ']' || bytes[after] == '/') {
            buf.push('[');
            i += 1;
            continue;
        }
        let Some(close) = find_tag_end(&bytes, after) else {
            buf.push('[');
            i += 1;
            continue;
        };
        let mut attr_src: String = bytes[after..close].iter().collect();
        let self_closing = attr_src.trim_end().ends_with('/');
        if self_closing {
            attr_src = attr_src.trim_end().trim_end_matches('/').to_string();
        }
        let mut end = close + 1;
        let mut content = None;
        if encloses && !self_closing {
            if let Some((cstart, cend, after_close)) = find_closing(&bytes, end, &name) {
                let inner: String = bytes[cstart..cend].iter().collect();
                content = Some(if depth < MAX_DEPTH { parse(&inner, known, depth + 1) } else { vec![Node::Text(inner)] });
                end = after_close;
            }
        }
        if !buf.is_empty() {
            nodes.push(Node::Text(std::mem::take(&mut buf)));
        }
        nodes.push(Node::Code { name: name.clone(), attrs: parse_attrs(&attr_src), content, raw: bytes[i..end].iter().collect() });
        i = end;
    }
    if !buf.is_empty() {
        nodes.push(Node::Text(buf));
    }
    nodes
}

fn find_from(b: &[char], from: usize, pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    (from..b.len().saturating_sub(p.len() - 1)).find(|&k| b[k..k + p.len()] == p[..])
}

/// End of the opening tag, honouring quotes.
fn find_tag_end(b: &[char], from: usize) -> Option<usize> {
    let mut q: Option<char> = None;
    for (k, &c) in b.iter().enumerate().skip(from) {
        match q {
            Some(x) if c == x => q = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => q = Some(c),
            None if c == '[' => return None,
            None if c == ']' => return Some(k),
            None => {}
        }
    }
    None
}

/// Finds the matching [/name], allowing nested [name] of the same name.
fn find_closing(b: &[char], from: usize, name: &str) -> Option<(usize, usize, usize)> {
    let open: Vec<char> = format!("[{name}").chars().collect();
    let close: Vec<char> = format!("[/{name}]").chars().collect();
    let mut depth = 0;
    let mut k = from;
    while k < b.len() {
        if b[k..].starts_with(&close) {
            if depth == 0 {
                return Some((from, k, k + close.len()));
            }
            depth -= 1;
            k += close.len();
            continue;
        }
        if b[k..].starts_with(&open) && b.get(k + open.len()).map(|c| !is_name_char(*c)).unwrap_or(false) {
            // nested opening tag of the same shortcode (not self-closing)
            if let Some(e) = find_tag_end(b, k + open.len()) {
                if b[e - 1] != '/' {
                    depth += 1;
                }
                k = e + 1;
                continue;
            }
        }
        k += 1;
    }
    None
}

/// Applies schema defaults and turns positional attributes into "0", "1"...
fn attrs_json(decl: &ShortcodeDecl, attrs: &[(Option<String>, String)]) -> Json {
    let mut m = Map::new();
    let mut pos = 0;
    for (k, v) in attrs {
        match k {
            Some(k) => {
                m.insert(k.clone(), Json::String(v.clone()));
            }
            None => {
                m.insert(pos.to_string(), Json::String(v.clone()));
                pos += 1;
            }
        }
    }
    if let Some(props) = decl.attributes.get("properties").and_then(|p| p.as_object()) {
        for (k, s) in props {
            if !m.contains_key(k) {
                if let Some(d) = s.get("default") {
                    m.insert(k.clone(), d.clone());
                }
            }
        }
    }
    Json::Object(m)
}

/// Renders every registered shortcode in `text`. `ctx` = {post_id, lang}.
/// Synchronous: call from a blocking context (see `hooks::blocking`).
pub fn render_sync(app: &App, text: &str, ctx: &Json, viewer: Option<&User>) -> String {
    if !text.contains('[') || app.plugins().shortcodes.is_empty() {
        return text.to_string();
    }
    let set = app.plugins();
    let known = |n: &str| set.shortcodes.get(n).map(|(_, d)| d.content);
    let nodes = parse(text, &known, 0);
    render_nodes(app, &nodes, ctx, viewer, 0)
}

fn render_nodes(app: &App, nodes: &[Node], ctx: &Json, viewer: Option<&User>, depth: usize) -> String {
    let mut out = String::new();
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Code { name, attrs, content, raw } => {
                // Request shortcodes wait for the page view (ctx.request) that knows the visitor; that
                // pass (request_only) leaves every other bracket text alone.
                let is_request = app.plugins().shortcodes.get(name).map(|(_, d)| d.request).unwrap_or(false);
                let pass = ctx["request"].as_bool().unwrap_or(false);
                if (is_request && !pass) || (!is_request && ctx["request_only"].as_bool().unwrap_or(false)) {
                    out.push_str(raw);
                    continue;
                }
                let inner = content.as_ref().map(|c| render_nodes(app, c, ctx, viewer, depth + 1));
                match render_one(app, name, attrs, inner.as_deref(), ctx, viewer) {
                    Ok(s) => out.push_str(&s),
                    Err(e) => {
                        app.log("warn", "shortcodes", &format!("[{name}] not rendered: {e} (source: {})", raw.chars().take(200).collect::<String>()));
                    }
                }
            }
        }
    }
    out
}

fn render_one(app: &App, name: &str, attrs: &[(Option<String>, String)], content: Option<&str>, ctx: &Json, viewer: Option<&User>) -> anyhow::Result<String> {
    let (plugin, decl) = app.plugins().shortcodes.get(name).cloned().ok_or_else(|| anyhow::anyhow!("unknown shortcode"))?;
    if let Some(cap) = &decl.capability {
        if !viewer.map(|u| app.user_can(u, cap)).unwrap_or(false) {
            return Ok(String::new());
        }
    }
    let raw = attrs_json(&decl, attrs);
    let valid = crate::security::validate_input(&decl.attributes, raw).map_err(|e| {
        crate::security::event(app, "validation_failed", "-", viewer.map(|u| u.id), &format!("shortcode [{name}]: {e}"));
        e
    })?;
    let mut c = ctx.clone();
    if let Some(u) = viewer {
        c["user_id"] = json!(u.id);
    }
    let out = app.plugins().call_sync(&plugin, "shortcode", &json!({"name": name, "attrs": valid, "content": content, "ctx": c}))?;
    let s = out.as_str().unwrap_or("").to_string();
    Ok(match decl.output.as_str() {
        "html" => crate::security::sanitize_html(&s),
        "form" => crate::security::sanitize_form_html(&s),
        _ => crate::util::html_escape(&s),
    })
}

pub async fn render(app: &App, text: &str, ctx: &Json, viewer: Option<&User>) -> String {
    if !text.contains('[') || app.plugins().shortcodes.is_empty() {
        return text.to_string();
    }
    crate::hooks::blocking(|| render_sync(app, text, ctx, viewer))
}

/// Removes the <p> wpautop puts around a shortcode standing alone in a paragraph.
pub fn unautop(html: &str) -> String {
    let re = regex::Regex::new(r"<p>([\s\S]*?)</p>").unwrap();
    let name = regex::Regex::new(r"^\[[a-z0-9_-]").unwrap();
    re.replace_all(html, |c: &regex::Captures| {
        let inner = c[1].trim();
        if name.is_match(inner) && inner.ends_with(']') && !inner.contains("<br") {
            inner.to_string()
        } else {
            c[0].to_string()
        }
    })
    .to_string()
}

/// Shortcode list for agents (MCP `shortcodes.list`, CLI `wprust shortcodes`).
pub fn list(app: &App) -> Json {
    let mut v: Vec<Json> = app
        .plugins()
        .shortcodes
        .iter()
        .map(|(n, (p, d))| json!({"name": n, "plugin": p, "description": d.description, "attributes": d.attributes, "content": d.content, "output": d.output, "capability": d.capability}))
        .collect();
    v.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Json::Array(v)
}

/// Shortcodes declared by manifests (works without loading the libraries; for the CLI).
pub fn declared(app_manifests: &[crate::config::PluginManifest]) -> Json {
    let mut v = Vec::new();
    for m in app_manifests {
        for d in &m.shortcodes {
            v.push(json!({"name": d.name, "plugin": m.id, "description": d.description, "attributes": d.attributes, "content": d.content, "output": d.output, "capability": d.capability}));
        }
    }
    Json::Array(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(n: &str) -> Option<bool> {
        match n {
            "latest_posts" => Some(false),
            "box" => Some(true),
            _ => None,
        }
    }

    #[test]
    fn attrs() {
        let a = parse_attrs(r#"type="news" count=5 'pos' flag"#);
        assert_eq!(a, vec![(Some("type".into()), "news".into()), (Some("count".into()), "5".into()), (None, "pos".into()), (None, "flag".into())]);
    }

    #[test]
    fn parse_self_closing_and_enclosing() {
        let n = parse(r#"A [latest_posts type="news" count="5"] B [box title="x"]in [box]deep[/box][/box] C [unknown] [[latest_posts]]"#, &known, 0);
        assert!(matches!(&n[1], Node::Code { name, .. } if name == "latest_posts"));
        match &n[3] {
            Node::Code { name, content: Some(c), .. } => {
                assert_eq!(name, "box");
                assert!(c.iter().any(|x| matches!(x, Node::Code { name, .. } if name == "box")));
            }
            other => panic!("{other:?}"),
        }
        match n.last().unwrap() {
            Node::Text(t) => assert!(t.contains("[unknown]") && t.contains("[latest_posts]")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unautop_standalone() {
        assert_eq!(unautop("<p>[latest_posts count=\"2\"]</p>\n<p>x [box]y[/box]</p>"), "[latest_posts count=\"2\"]\n<p>x [box]y[/box]</p>");
    }
}
