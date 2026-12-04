//! Shortcodes of the theme. To add one: declare it in theme.json (`rust.shortcodes`,
//! with the attribute schema), register it here, rebuild. The core validates
//! the attributes and sanitizes the HTML (constitution 8.6).

use crate::esc;
use wprust_sdk::prelude::*;

pub fn register(r: &mut Registrar) {
    // [latest_posts type="news" count="5" title="Latest news" category="world"]
    r.shortcode("latest_posts", |host, attrs, _content, ctx| {
        let ptype = attrs["type"].as_str().unwrap_or("news").to_string();
        let count = attrs["count"].as_i64().unwrap_or(5).clamp(1, 20) as u32;
        let mut spec = QuerySpec {
            types: Some(wprust_sdk::types::query::OneOrMany::One(ptype)),
            limit: Some(count),
            order: Some("date_desc".into()),
            lang: ctx["lang"].as_str().map(String::from),
            ..Default::default()
        };
        if let Some(cat) = attrs["category"].as_str() {
            spec.tax = vec![TaxFilter { taxonomy: "category".into(), terms: vec![json!(cat)], op: Default::default(), include_children: true, keep_in_facets: false }];
        }
        let exclude = ctx["post_id"].as_i64();
        if let Some(id) = exclude {
            spec.exclude = Some(vec![id]);
        }
        let result = host.query(&spec)?;
        let mut html = String::from("<div class=\"latest-posts-wrap\">");
        if let Some(t) = attrs["title"].as_str().filter(|t| !t.is_empty()) {
            html.push_str(&format!("<h3 class=\"latest-posts-title\">{}</h3>", esc(t)));
        }
        if result.items.is_empty() {
            html.push_str(&format!("<p class=\"latest-posts-empty\">{}</p></div>", esc(&host.t("Nothing published yet.", "news-basic", None))));
            return Ok(html);
        }
        html.push_str("<ul class=\"latest-posts\">");
        for p in &result.items {
            html.push_str(&format!(
                "<li><a href=\"{}\">{}</a> <time datetime=\"{}\">{}</time></li>",
                esc(p["url"].as_str().unwrap_or("")),
                esc(p["title_raw"].as_str().unwrap_or("")),
                esc(p["date"].as_str().unwrap_or("")),
                esc(p["date_display"].as_str().unwrap_or(""))
            ));
        }
        html.push_str("</ul></div>");
        Ok(html)
    });
}

#[cfg(test)]
mod tests {
    use wprust_sdk::{build_runtime, json, Host};

    #[test]
    fn latest_posts_renders_a_list() {
        let host = Host::mock(|method, _payload| match method {
            "query" => Ok(json!({"items": [{"url": "http://x/news/a/", "title_raw": "A <b>", "date": "2026-10-01 10:00:00", "date_display": "October 1, 2026"}], "total": 1, "page": 1, "pages": 1, "per_page": 5, "facets": {}})),
            _ => Ok(json!("min read")),
        });
        let rt = build_runtime(crate::Theme, host).unwrap();
        let out = rt.dispatch("shortcode", &json!({"name": "latest_posts", "attrs": {"type": "news", "count": 5, "title": "Latest"}, "ctx": {}})).unwrap();
        let html = out.as_str().unwrap();
        assert!(html.contains("<ul class=\"latest-posts\">"));
        assert!(html.contains("A &lt;b&gt;"));
        assert!(html.contains("Latest"));
    }

    #[test]
    fn reading_time_counts_words() {
        let host = Host::mock(|_, _| Ok(json!("min read")));
        let words = "word ".repeat(450);
        assert_eq!(crate::reading_time(&host, &json!({"content_raw": words})), "3 min read");
    }
}
