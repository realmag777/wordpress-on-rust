//! Rust part of the News Basic theme (constitution 8.4). It lives in the
//! theme folder and is loaded together with the theme. Shortcodes are kept
//! in their own module so the agent can add new ones on the owner's request.
#![forbid(unsafe_code)]

pub mod shortcodes;

use wprust_sdk::prelude::*;

#[derive(Default)]
pub struct Theme;

impl wprust_sdk::Plugin for Theme {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        shortcodes::register(r);
        r.template_fn("reading_time", |host, args, _kwargs| {
            let post = args.first().cloned().unwrap_or(Json::Null);
            Ok(Json::String(reading_time(host, &post)))
        });
        Ok(())
    }
}

/// "3 min read" from the words of the post content (200 words per minute).
pub fn reading_time(host: &Host, post: &Json) -> String {
    let text = post["content_raw"].as_str().or(post["content"].as_str()).unwrap_or("");
    let words = strip_tags(text).split_whitespace().count();
    let minutes = words.div_ceil(200).max(1);
    format!("{minutes} {}", host.t("min read", "news-basic", post["lang"].as_str()))
}

pub fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => {
                tag = false;
                out.push(' ');
            }
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

wprust_sdk::export_plugin!(Theme);
