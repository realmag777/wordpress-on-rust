//! Settings screens: General, Reading, Media, Permalinks (options-*.php),
//! settings pages built from plugin declarations, and the currencies page.

use super::screens::{require, Ctx, Out, Screen, R};
use crate::util::html_escape as e;
use anyhow::anyhow;
use serde_json::{json, Value as Json};

pub async fn core(c: &Ctx<'_>, screen: &str) -> R {
    require(c, "manage_options")?;
    let app = c.app;
    let reg = &app.reg;
    let st = &app.settings;
    if c.post() {
        let set = |g: &'static str, k: &'static str, v: Json| async move { st.set(app.db(), reg, g, k, &v).await };
        match screen {
            "options-general" => {
                set("general", "blogname", json!(c.f("blogname"))).await?;
                set("general", "blogdescription", json!(c.f("blogdescription"))).await?;
                set("general", "admin_email", json!(c.f("new_admin_email"))).await?;
                set("general", "users_can_register", json!(c.form.contains_key("users_can_register"))).await?;
                set("general", "default_role", json!(c.f("default_role"))).await?;
                set("general", "timezone_string", json!(c.f("timezone_string"))).await?;
                let df = if c.f("date_format") == "\\c\\u\\s\\t\\o\\m" { c.f("date_format_custom") } else { c.f("date_format") };
                let tf = if c.f("time_format") == "\\c\\u\\s\\t\\o\\m" { c.f("time_format_custom") } else { c.f("time_format") };
                set("general", "date_format", json!(df)).await?;
                set("general", "time_format", json!(tf)).await?;
                set("general", "start_of_week", json!(c.f("start_of_week"))).await?;
                // Site Icon: the square sizes are made once when the icon changes.
                let icon = c.f("site_icon").parse::<i64>().unwrap_or(0);
                let had = st.get(reg, "general", "site_icon").as_i64().unwrap_or(0);
                let made = st.get(reg, "general", "site_icon_sizes").as_object().is_some_and(|m| !m.is_empty());
                if icon != had || (icon > 0 && !made) {
                    let sizes = if icon > 0 {
                        match crate::media::square_sizes(app, icon, &[32, 180, 192, 270]).await {
                            Ok(m) => Json::Object(m),
                            Err(err) => {
                                app.log("warn", "admin", &format!("site icon sizes: {err:#}"));
                                json!({})
                            }
                        }
                    } else {
                        json!({})
                    };
                    set("general", "site_icon", json!(icon)).await?;
                    set("general", "site_icon_sizes", sizes).await?;
                }
                // Site language lives in system.json (the single source of truth).
                let lang = c.f("WPLANG");
                if !lang.is_empty() && lang != app.cfg().locale_for(&app.cfg().site.default_language) {
                    let code = lang.split('_').next().unwrap_or("en").to_string();
                    app.update_cfg(|cfg| {
                        if !cfg.site.languages.contains(&code) {
                            cfg.site.languages.push(code.clone());
                        }
                        cfg.site.default_language = code.clone();
                        if lang.contains('_') {
                            cfg.site.locales.insert(code.clone(), lang.clone());
                        }
                        Ok(())
                    })?;
                }
            }
            "options-reading" => {
                set("reading", "show_on_front", json!(c.f("show_on_front"))).await?;
                set("reading", "page_on_front", json!(c.f("page_on_front"))).await?;
                set("reading", "page_for_posts", json!(c.f("page_for_posts"))).await?;
                set("reading", "posts_per_page", json!(c.f("posts_per_page"))).await?;
                set("reading", "posts_per_rss", json!(c.f("posts_per_rss"))).await?;
                set("reading", "rss_use_excerpt", json!(c.f("rss_use_excerpt") == "1")).await?;
                set("reading", "blog_public", json!(!c.form.contains_key("blog_public"))).await?;
            }
            "options-media" => {
                set("media", "uploads_use_yearmonth_folders", json!(c.form.contains_key("uploads_use_yearmonth_folders"))).await?;
                // Image sizes are part of system.json (constitution 7.10).
                let n = |k: &str| c.f(k).trim().parse::<u32>().unwrap_or(0);
                let (tw, th, mw, mh, lw, lh) = (n("thumbnail_size_w"), n("thumbnail_size_h"), n("medium_size_w"), n("medium_size_h"), n("large_size_w"), n("large_size_h"));
                let crop = c.form.contains_key("thumbnail_crop");
                app.update_cfg(|cfg| {
                    cfg.media.image_sizes.insert("thumbnail".into(), (tw, th, crop));
                    cfg.media.image_sizes.insert("medium".into(), (mw, mh, false));
                    cfg.media.image_sizes.insert("large".into(), (lw, lh, false));
                    Ok(())
                })?;
            }
            "options-writing" => {
                set("writing", "default_category", json!(c.f("default_category").parse::<i64>().unwrap_or(0))).await?;
            }
            "options-privacy" if c.f("action") == "create-privacy-page" => {
                // "Create": a draft Privacy Policy page, set as the policy page, opened in the editor (like WordPress).
                let body = format!("<h2>{}</h2><p>{}: {}.</p><h2>{}</h2><p>{}</p><h2>{}</h2><p>{}</p>", c.t("Who we are"), c.t("Our website address is"), app.site_url(), c.t("Comments"), c.t("When visitors leave comments on the site we collect the data shown in the comments form, and also the visitor’s IP address and browser user agent string to help spam detection."), c.t("Media"), c.t("If you upload images to the website, you should avoid uploading images with embedded location data (EXIF GPS) included."));
                let id = crate::content::save(app, crate::content::PostInput { ptype: Some("page".into()), status: Some("draft".into()), title: Some(c.t("Privacy Policy")), content: Some(body), author_id: Some(c.user.id), ..Default::default() }, Some(&c.user)).await?;
                set("privacy", "page_for_privacy_policy", json!(id)).await?;
                return Ok(Out::Redirect(format!("post?post={id}&action=edit")));
            }
            "options-privacy" => {
                set("privacy", "page_for_privacy_policy", json!(c.f("page_for_privacy_policy").parse::<i64>().unwrap_or(0))).await?;
            }
            "options-permalink" => {
                let mut s = c.f("selection");
                if s == "custom" {
                    s = c.f("permalink_structure").trim().to_string();
                    // Our router finds a post by its name or id, so a custom structure must contain one of them.
                    let known = ["%year%", "%monthnum%", "%day%", "%hour%", "%minute%", "%second%", "%post_id%", "%postname%", "%category%", "%author%"];
                    let unknown = regex::Regex::new(r"%[a-z_]+%").expect("static regex").find_iter(&s).any(|m| !known.contains(&m.as_str()));
                    if s.is_empty() || unknown || !(s.contains("%postname%") || s.contains("%post_id%")) {
                        return Ok(Out::Redirect("options-permalink?error=structure".into()));
                    }
                }
                if !s.is_empty() && !s.starts_with('/') {
                    s = format!("/{s}");
                }
                set("permalinks", "permalink_structure", json!(s)).await?;
                set("permalinks", "category_base", json!(crate::util::slugify(&c.f("category_base")))).await?;
                set("permalinks", "tag_base", json!(crate::util::slugify(&c.f("tag_base")))).await?;
            }
            _ => {}
        }
        return Ok(Out::Redirect(format!("{screen}?settings-updated=true")));
    }
    let g = |grp: &str, k: &str| st.get(reg, grp, k);
    let (title, template, sub) = match screen {
        "options-general" => (c.t("General Settings"), "options-general.html", "options-general"),
        "options-reading" => (c.t("Reading Settings"), "options-reading.html", "options-reading"),
        "options-media" => (c.t("Media Settings"), "options-media.html", "options-media"),
        "options-writing" => (c.t("Writing Settings"), "options-writing.html", "options-writing"),
        "options-privacy" => (c.t("Privacy"), "options-privacy.html", "options-privacy"),
        _ => (c.t("Permalink Settings"), "options-permalink.html", "options-permalink"),
    };
    let pages = crate::query::run(app, &wprust_types::query::QuerySpec { types: Some(wprust_types::query::OneOrMany::One("page".into())), status: if screen == "options-privacy" { Some(wprust_types::query::OneOrMany::Many(vec!["publish".into(), "draft".into()])) } else { None }, limit: Some(500), order: Some("title_asc".into()), ..Default::default() }).await?;
    let sizes = app.cfg().media.image_sizes.clone();
    let size = |n: &str| sizes.get(n).cloned().unwrap_or((0, 0, false));
    let mut tz: Vec<&str> = chrono_tz::TZ_VARIANTS.iter().map(|t| t.name()).collect();
    tz.sort();
    let now = crate::util::now();
    let date_formats: Vec<Json> = ["F j, Y", "Y-m-d", "m/d/Y", "d/m/Y"].iter().map(|f| json!({"f": f, "example": crate::i18n::format_date(&now, f)})).collect();
    let time_formats: Vec<Json> = ["g:i a", "g:i A", "H:i"].iter().map(|f| json!({"f": f, "example": crate::i18n::format_date(&now, f)})).collect();
    let structure = st.get_str(reg, "permalinks", "permalink_structure");
    let site = app.site_url();
    let names = app.roles.read().map(|r| r.names()).unwrap_or_default();
    let mut langs = vec![json!({"id": "en_US", "name": "English (United States)"})];
    for l in crate::i18n::I18n::available_locales(&app.paths.languages()) {
        if l != "en_US" {
            langs.push(json!({"id": l, "name": l}));
        }
    }
    let vars = json!({
        "s": {
            "blogname": g("general", "blogname"), "blogdescription": g("general", "blogdescription"), "admin_email": g("general", "admin_email"),
            "users_can_register": g("general", "users_can_register"), "default_role": g("general", "default_role"),
            "timezone_string": g("general", "timezone_string"), "date_format": g("general", "date_format"), "time_format": g("general", "time_format"),
            "start_of_week": g("general", "start_of_week").to_string().trim_matches('"').to_string(),
            "show_on_front": g("reading", "show_on_front"), "page_on_front": g("reading", "page_on_front"), "page_for_posts": g("reading", "page_for_posts"),
            "posts_per_page": g("reading", "posts_per_page"), "posts_per_rss": g("reading", "posts_per_rss"), "rss_use_excerpt": g("reading", "rss_use_excerpt"),
            "blog_public": g("reading", "blog_public"), "uploads_use_yearmonth_folders": g("media", "uploads_use_yearmonth_folders"),
            "category_base": g("permalinks", "category_base"), "tag_base": g("permalinks", "tag_base"),
            "default_category": g("writing", "default_category"), "page_for_privacy_policy": g("privacy", "page_for_privacy_policy"),
        },
        "categories": crate::content::terms_list(app, "category", &Default::default()).await?.iter().map(|t| json!({"id": t.id, "name": t.name})).collect::<Vec<_>>(),
        "site_url": site,
        "pages": pages.items.iter().map(|p| json!({"id": p["id"], "title": p["title_raw"]})).collect::<Vec<_>>(),
        "sizes": {"thumbnail": size("thumbnail"), "medium": size("medium"), "large": size("large")},
        "timezones": tz,
        "date_formats": date_formats, "time_formats": time_formats,
        "roles": names.iter().map(|(k, n)| json!({"id": k, "name": c.tx(n, "User role")})).collect::<Vec<_>>(),
        "langs": langs, "site_locale": app.cfg().locale_for(&app.cfg().site.default_language),
        "weekdays": (["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].iter().enumerate().map(|(i, d)| json!({"i": i.to_string(), "name": c.t(d)})).collect::<Vec<_>>()),
        "structure": structure,
        "structures": [
            {"key": "", "label": c.t("Plain"), "example": format!("{site}/?p=123")},
            {"key": "/%year%/%monthnum%/%day%/%postname%/", "label": c.t("Day and name"), "example": format!("{site}/2026/10/26/sample-post/")},
            {"key": "/%year%/%monthnum%/%postname%/", "label": c.t("Month and name"), "example": format!("{site}/2026/10/sample-post/")},
            {"key": "/archives/%post_id%", "label": c.t("Numeric"), "example": format!("{site}/archives/123")},
            {"key": "/%postname%/", "label": c.t("Post name"), "example": format!("{site}/sample-post/")},
        ],
        "is_custom": !["", "/%year%/%monthnum%/%day%/%postname%/", "/%year%/%monthnum%/%postname%/", "/archives/%post_id%", "/%postname%/"].contains(&structure.as_str()),
        "structure_tags": ([
            ("year", c.t("The year of the post, four digits, for example 2004.")),
            ("monthnum", c.t("Month of the year, for example 05.")),
            ("day", c.t("Day of the month, for example 28.")),
            ("hour", c.t("Hour of the day, for example 15.")),
            ("minute", c.t("Minute of the hour, for example 43.")),
            ("second", c.t("Second of the minute, for example 33.")),
            ("post_id", c.t("The unique ID of the post, for example 423.")),
            ("postname", c.t("The sanitized post title (slug).")),
            ("category", c.t("Category slug. Nested sub-categories appear as nested directories in the URL.")),
            ("author", c.t("A sanitized version of the author name.")),
        ]).iter().map(|(k, d)| json!({"tag": k, "label": format!("{k} ({d})"), "added": c.t("%s added to permalink structure").replace("%s", k), "removed": c.t("%s removed from permalink structure").replace("%s", k), "used": c.t("%s (already used in permalink structure)").replace("%s", k)})).collect::<Vec<_>>(),
    });
    let mut s = Screen::new(&title, template, vars).current("options-general", sub).class(&format!("{screen}-php")).pagenow(screen);
    if screen == "options-general" {
        let icon = g("general", "site_icon").as_i64().unwrap_or(0);
        let att = if icon > 0 { crate::media::attachment_view(app, icon).await?.unwrap_or(Json::Null) } else { Json::Null };
        s.vars["icon"] = json!({"id": if att.is_null() { 0 } else { icon }, "url": att["url"], "alt": att["alt"], "filename": att["filename"]});
        s.styles.push(super::screens::asset("wp-admin/css/site-icon.min.css"));
        s.styles.push(super::screens::asset("wp-includes/js/imgareaselect/imgareaselect.css"));
        super::posts::media_modal_assets(c, &mut s);
        s.scripts.extend(super::screens::scripts_url(&["wp-includes/js/imgareaselect/jquery.imgareaselect.min.js", "wp-admin/js/site-icon.min.js"]));
    }
    if c.q("settings-updated").is_some() {
        s.notices.push(("success".into(), format!("<strong>{}</strong>", e(&c.t("Settings saved.")))));
    }
    if screen == "options-permalink" && c.q("error").is_some() {
        s.notices.push(("error".into(), format!("<strong>{}</strong>", e(&c.t("A custom structure needs %postname% or %post_id% and may use only the available tags.")))));
    }
    Ok(Out::Page(s))
}

/// A settings page declared by a plugin (settings_page in plugin.json).
pub async fn plugin_page(c: &Ctx<'_>) -> R {
    let app = c.app;
    let page = c.q("page").unwrap_or_default();
    let (sp, _) = app.reg.settings_pages.iter().find(|(p, _)| p.id == page).cloned().ok_or_else(|| anyhow!("unknown settings page"))?;
    require(c, &sp.capability)?;
    let mut errors = Vec::new();
    if c.post() {
        for sec in &sp.sections {
            for f in &sec.fields {
                let (g, k) = f.split_once('.').unwrap_or(("", f));
                let Some(d) = app.reg.setting(g, k) else { continue };
                let field = format!("{g}__{k}");
                let value = match d.ty {
                    wprust_types::meta::ValueType::Bool => json!(c.form.contains_key(&field)),
                    _ => {
                        let v = c.f(&field);
                        // A secret left empty keeps its stored value.
                        if d.secret && v.is_empty() {
                            continue;
                        }
                        if d.ty == wprust_types::meta::ValueType::Json {
                            serde_json::from_str(&v).unwrap_or(Json::String(v))
                        } else {
                            json!(v)
                        }
                    }
                };
                if let Err(err) = app.settings.set(app.db(), &app.reg, g, k, &value).await {
                    errors.push(err.to_string());
                }
            }
        }
        if errors.is_empty() {
            return Ok(Out::Redirect(format!("plugin-settings?page={page}&settings-updated=true")));
        }
    }
    let sections: Vec<Json> = sp
        .sections
        .iter()
        .map(|sec| {
            let fields: Vec<Json> = sec
                .fields
                .iter()
                .filter_map(|f| {
                    let (g, k) = f.split_once('.').unwrap_or(("", f));
                    let d = app.reg.setting(g, k)?;
                    let v = app.settings.get(&app.reg, g, k);
                    let shown = if d.secret { String::new() } else { match &v { Json::String(s) => s.clone(), Json::Null => String::new(), o => o.to_string() } };
                    Some(json!({
                        "name": format!("{g}__{k}"), "label": d.label, "description": d.description, "type": d.ty.as_str(),
                        "control": d.control.clone().unwrap_or_else(|| if d.ty == wprust_types::meta::ValueType::Bool { "checkbox".into() } else if d.secret { "password".into() } else { "text".into() }),
                        "value": shown, "checked": v.as_bool().unwrap_or(false), "secret": d.secret, "is_set": d.secret && !v.is_null() && v != "",
                        "choices": d.choices.clone().map(|c| c.into_iter().map(|(k, v)| json!({"k": k, "v": v})).collect::<Vec<_>>()),
                    }))
                })
                .collect();
            json!({"title": sec.title, "description": sec.description, "fields": fields})
        })
        .collect();
    let mut s = Screen::new(&sp.title, "plugin-settings.html", json!({"page": page, "sections": sections, "heading": sp.title})).current(
        match sp.parent.as_deref() {
            Some("options-general") | Some("settings") => "options-general",
            Some("tools") => "tools",
            _ => "",
        },
        &format!("plugin-settings?page={page}"),
    );
    if s.current.0.is_empty() {
        s.current.0 = format!("plugin-settings?page={page}");
    }
    s.pagenow = "plugin-settings".into();
    if c.q("settings-updated").is_some() {
        s.notices.push(("success".into(), format!("<strong>{}</strong>", e(&c.t("Settings saved.")))));
    }
    for err in errors {
        s.notices.push(("error".into(), e(&err)));
    }
    Ok(Out::Page(s))
}

/// Currencies (constitution 7.9): only with two or more currencies, like WOOCS.
pub async fn currencies(c: &Ctx<'_>) -> R {
    require(c, "manage_currencies")?;
    let app = c.app;
    if !crate::currency::multi(app) && !c.post() {
        return Ok(Out::Redirect("options-general".into()));
    }
    if c.post() {
        if c.f("action") == "add" {
            let code = c.f("new_code").trim().to_uppercase();
            wprust_types::Currency::parse(&code).map_err(|e| anyhow!("{e}"))?;
            app.update_cfg(|cfg| {
                if !cfg.currencies.list.contains(&code) {
                    cfg.currencies.list.push(code.clone());
                }
                Ok(())
            })?;
            return Ok(Out::Redirect("currencies?updated=1".into()));
        }
        if c.f("action") == "refresh" {
            let msg = crate::currency::refresh_rates(app).await?;
            return Ok(Out::Redirect(format!("currencies?refreshed={}", urlencoding::encode(&msg))));
        }
        for cur in crate::currency::list(app) {
            let k = cur.as_str();
            let mut sset = crate::currency::settings_of(app, cur);
            let f = |n: &str| c.form.get(&format!("{n}[{k}]")).cloned();
            if let Some(v) = f("rate") {
                sset.rate = v;
            }
            if let Some(v) = f("symbol") {
                sset.symbol = v;
            }
            if let Some(v) = f("position") {
                sset.position = serde_json::from_value(json!(v)).unwrap_or_default();
            }
            if let Some(v) = f("decimals") {
                sset.decimals = v.parse().unwrap_or(2);
            }
            if let Some(v) = f("rounding") {
                sset.rounding = serde_json::from_value(json!(v)).unwrap_or_default();
            }
            sset.round_step = f("round_step").filter(|v| !v.is_empty());
            // "0.15" adds an amount to the rate, "2%" a percent of it (FOX rate +).
            sset.rate_plus = f("rate_plus").filter(|v| !v.trim().is_empty());
            sset.rate_plus_percent = None;
            sset.auto_update = c.form.contains_key(&format!("auto_update[{k}]"));
            sset.geo = f("geo").unwrap_or_default().split(',').map(|x| x.trim().to_uppercase()).filter(|x| x.len() == 2).collect();
            sset.description = f("description").unwrap_or_default();
            crate::currency::save_settings(app, cur, &sset).await?;
        }
        if let Some(base) = c.form.get("base").filter(|b| **b != app.cfg().currencies.base) {
            let b = base.clone();
            app.update_cfg(|cfg| {
                cfg.currencies.base = b.clone();
                Ok(())
            })?;
        }
        return Ok(Out::Redirect("currencies?updated=1".into()));
    }
    let base = crate::currency::base(app);
    let rows: Vec<Json> = crate::currency::list(app)
        .iter()
        .map(|cur| {
            let s = crate::currency::settings_of(app, *cur);
            let example = crate::currency::format(app, &wprust_types::Money::parse("1234.5", cur.as_str()).unwrap_or(wprust_types::Money::zero(*cur)));
            json!({"code": cur.as_str(), "is_base": *cur == base, "s": s, "example": example})
        })
        .collect();
    let mut s = Screen::new("Currencies", "currencies.html", json!({"rows": rows, "base": base.as_str()})).current("options-general", "currencies").class("settings-currencies").pagenow("currencies");
    if c.q("updated").is_some() {
        s.notices.push(("success".into(), format!("<strong>{}</strong>", e(&c.t("Settings saved.")))));
    }
    if let Some(m) = c.q("refreshed") {
        s.notices.push(("info".into(), e(&m)));
    }
    Ok(Out::Page(s))
}
