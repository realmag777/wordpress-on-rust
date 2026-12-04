//! Appearance > Widgets (classic widgets.php) on WordPress' widgets.js: Available Widgets dragged into
//! the theme's widget areas, per-widget forms saved by admin-ajax, Inactive Widgets.

use super::screens::{asset, require, scripts_url, Ctx, Out, Screen, R};
use crate::widgets::{self, State, INACTIVE, KINDS};
use serde_json::{json, Value as Json};
use std::collections::HashMap;

/// Display data of one widget control (the `control` macro of widgets.html).
fn control(c: &Ctx<'_>, n: usize, wid: &str, base: &str, number: &str, inst: &Json, multi_number: i64) -> Json {
    let k = widgets::kind(base);
    let t = |s: &str| c.t(s);
    json!({
        "n": n, "wid": wid, "id_base": base, "number": number, "multi_number": multi_number,
        "name": k.map(|k| c.t(k.name)).unwrap_or_else(|| base.to_string()),
        "description": k.map(|k| c.t(k.description)).unwrap_or_default(),
        // Templates of Available Widgets name their fields with __i__ (widgets.js swaps in the new number).
        "form": widgets::form(c.app, &t, base, if number == "-1" { "__i__" } else { number }, inst),
    })
}

pub async fn screen(c: &Ctx<'_>) -> R {
    require(c, "edit_theme_options")?;
    let app = c.app;
    let state = widgets::load(app);
    let theme_areas: Vec<(String, String)> = app.themes.first().map(|t| t.widget_areas.clone().into_iter().collect()).unwrap_or_default();
    let mut n = 0usize;
    let mut next = || {
        n += 1;
        n
    };
    let available: Vec<Json> = KINDS
        .iter()
        .map(|k| {
            let i = next();
            control(c, i, &format!("{}-__i__", k.id_base), k.id_base, "-1", &widgets::defaults(app, k.id_base), state.next_number(k.id_base))
        })
        .collect();
    let mut placed = |area: &str| -> Vec<Json> {
        state
            .area(area)
            .iter()
            .filter_map(|wid| {
                let (base, num) = widgets::split_id(wid)?;
                let inst = state.instance(wid).unwrap_or_else(|| widgets::defaults(app, base));
                Some(control(c, next(), wid, base, &num.to_string(), &inst, 0))
            })
            .collect()
    };
    let areas: Vec<Json> = theme_areas.iter().map(|(id, label)| json!({"id": id, "name": c.t(label), "widgets": placed(id)})).collect();
    let inactive = placed(INACTIVE);
    let split = if areas.len() > 1 { areas.len().div_ceil(2) } else { 0 };
    let mut s = Screen::new(
        &c.t("Widgets"),
        "widgets.html",
        json!({
            "available": available, "areas": areas, "inactive": inactive, "split": split,
            "save_nonce": c.nonce("save-sidebar-widgets"), "remove_nonce": c.nonce("remove-inactive-widgets"),
            "menus_link": app.themes.first().map(|t| !t.menus.is_empty()).unwrap_or(false),
        }),
    )
    .current("themes", "widgets")
    .class("widgets-php")
    .pagenow("widgets");
    s.scripts.extend(scripts_url(&["wp-includes/js/jquery/ui/draggable.min.js", "wp-includes/js/jquery/ui/droppable.min.js", "wp-admin/js/widgets.min.js"]));
    s.styles.push(asset("wp-admin/css/widgets.min.css"));
    Ok(Out::Page(s))
}

/// Widget areas the order may name: the theme's plus Inactive Widgets.
fn known_areas(c: &Ctx<'_>) -> Vec<String> {
    let mut v: Vec<String> = c.app.themes.first().map(|t| t.widget_areas.keys().cloned().collect()).unwrap_or_default();
    v.push(INACTIVE.into());
    v
}

/// Fields of `widget-<base>[<n>][field]` (any n: a new widget posts its __i__ replaced by the number).
fn posted_fields(c: &Ctx<'_>, base: &str) -> HashMap<String, String> {
    let prefix = format!("widget-{base}[");
    c.form
        .iter()
        .filter_map(|(k, v)| {
            let rest = k.strip_prefix(&prefix)?;
            let (_, field) = rest.split_once("][")?;
            Some((field.trim_end_matches(']').to_string(), v.clone()))
        })
        .collect()
}

/// admin-ajax of widgets.js: widgets-order, save-widget, delete-inactive-widgets.
pub async fn ajax(c: &Ctx<'_>, action: &str) -> R {
    let app = c.app;
    let text = |s: String| {
        let mut r = axum::response::IntoResponse::into_response((http::StatusCode::OK, s));
        r.headers_mut().insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static("text/html; charset=UTF-8"));
        Ok(Out::Raw(r))
    };
    let session = c.req.session.clone().unwrap_or_default();
    let (field, nonce_action) = if action == "delete-inactive-widgets" { ("removeinactivewidgets", "remove-inactive-widgets") } else { ("savewidgets", "save-sidebar-widgets") };
    if !c.can("edit_theme_options") || !crate::users::verify_nonce(app, &c.f(field), nonce_action, c.user.id, &session) {
        return text("-1".into());
    }
    let mut state: State = widgets::load(app);
    match action {
        "widgets-order" => {
            for area in known_areas(c) {
                let Some(list) = c.form.get(&format!("sidebars[{area}]")) else { continue };
                // "widget-3_recent-posts-2" → "recent-posts-2"
                let ids: Vec<String> = list.split(',').filter(|v| v.contains("widget-")).filter_map(|v| v.split_once('_').map(|(_, id)| id.to_string())).filter(|id| widgets::split_id(id).is_some()).collect();
                state.set_area(&area, ids);
            }
            widgets::save(app, &state).await?;
            text("1".into())
        }
        "save-widget" => {
            let base = c.f("id_base");
            if widgets::kind(&base).is_none() {
                return text("-1".into());
            }
            let sidebar = c.f("sidebar");
            if !known_areas(c).contains(&sidebar) {
                return text(format!("<p>{}</p>", crate::util::html_escape(&c.t("An error has occurred. Please reload the page and try again."))));
            }
            let mut wid = c.f("widget-id");
            if c.f("delete_widget") == "1" {
                let Some((b, num)) = widgets::split_id(&wid) else { return text("-1".into()) };
                let b = b.to_string();
                let rest: Vec<String> = state.area(&sidebar).into_iter().filter(|x| *x != wid).collect();
                state.set_area(&sidebar, rest);
                state.set_instance(&b, num, None);
                widgets::save(app, &state).await?;
                return text(format!("deleted:{wid}"));
            }
            // A new widget: its id was "<base>-__i__"; multi_number is the number widgets.js gave it.
            let is_new = wid.ends_with("-__i__") || c.form.keys().any(|k| k.contains("[__i__]"));
            if is_new {
                let multi: i64 = c.f("multi_number").parse().unwrap_or(0);
                if multi <= 0 {
                    return text(format!("<p>{}</p>", crate::util::html_escape(&c.t("An error has occurred. Please reload the page and try again."))));
                }
                wid = format!("{base}-{multi}");
            }
            let Some((_, num)) = widgets::split_id(&wid) else { return text("-1".into()) };
            let inst = widgets::sanitize(app, &base, &posted_fields(c, &base));
            state.set_instance(&base, num, Some(inst.clone()));
            let mut list = state.area(&sidebar);
            if !list.contains(&wid) {
                list.push(wid.clone());
                state.set_area(&sidebar, list);
            }
            widgets::save(app, &state).await?;
            if !c.f("add_new").is_empty() {
                return text(String::new());
            }
            let t = |s: &str| c.t(s);
            text(widgets::form(app, &t, &base, &num.to_string(), &inst))
        }
        "delete-inactive-widgets" => {
            for wid in state.area(INACTIVE) {
                if let Some((b, num)) = widgets::split_id(&wid) {
                    let b = b.to_string();
                    state.set_instance(&b, num, None);
                }
            }
            state.set_area(INACTIVE, vec![]);
            widgets::save(app, &state).await?;
            text(String::new())
        }
        _ => text("0".into()),
    }
}
