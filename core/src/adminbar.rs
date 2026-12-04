//! The WordPress toolbar on the front for logged-in users (wp_head / wp_footer
//! parts of `admin-bar.php`): styles and the 32px offset in `head()`, the bar
//! itself and its scripts in `footer_scripts()`, the class `admin-bar` on body.
//! Pages of logged-in users are never page-cached, so the bar never leaks.

use crate::app::App;
use crate::themes::RenderCtx;
use crate::util::html_escape as e;

fn asset(p: &str) -> String {
    crate::admin::screens::asset(p)
}

/// Whether the toolbar is shown on this front page.
/// The toolbar is for staff only (as WooCommerce does for customers): it links into the hidden
/// admin address, which customers and subscribers have no use for.
pub fn shown(app: &App, ctx: &RenderCtx) -> bool {
    ctx.user.as_ref().map(|u| app.user_can(u, "edit_posts")).unwrap_or(false) && app.cfg().has_role("admin")
}

/// Styles for `head()`.
pub fn head(app: &App, ctx: &RenderCtx) -> String {
    if !shown(app, ctx) {
        return String::new();
    }
    format!(
        "<link rel='stylesheet' id='dashicons-css' href='{}' media='all' />\n<link rel='stylesheet' id='admin-bar-css' href='{}' media='all' />\n\
         <style media=\"screen\">html {{ margin-top: 32px !important; }} @media screen and (max-width: 782px) {{ html {{ margin-top: 46px !important; }} }}\n\
         #wpadminbar #wp-admin-bar-wp-logo > .ab-item .ab-icon:before {{ content: \"\"; display: inline-block; width: 20px; height: 20px; margin-top: 1px; background: url({}) center / 20px no-repeat; }}\n\
         @media print {{ #wpadminbar {{ display: none; }} }}</style>\n",
        asset("wp-includes/css/dashicons.min.css"),
        asset("wp-includes/css/admin-bar.min.css"),
        asset("wprust/logo.svg")
    )
}

/// The bar and its scripts for `footer_scripts()`.
pub fn footer(app: &App, ctx: &RenderCtx) -> String {
    let Some(u) = ctx.user.as_ref().filter(|_| shown(app, ctx)) else { return String::new() };
    let cfg = app.cfg();
    let base = cfg.admin_base();
    let locale = if u.locale.is_empty() { cfg.locale_for(&cfg.site.default_language) } else { u.locale.clone() };
    let t = |s: &str| e(&app.i18n.t(s, "default", &locale));
    let site = e(&app.settings.get_str(&app.reg, "general", "blogname"));
    let logout = format!("{base}/logout?_wpnonce={}", crate::users::create_nonce(app, "log-out", u.id, &ctx.session));
    let avatar = asset("wprust/avatar.svg");

    let mut left = format!(
        "<li role='group' id='wp-admin-bar-wp-logo' class='menupop'><a class='ab-item' role='menuitem' href='https://github.com/realmag777/wordpress-on-rust'><span class='ab-icon' aria-hidden='true'></span><span class='screen-reader-text'>About WP Rust</span></a></li>\
         <li role='group' id='wp-admin-bar-site-name' class='menupop'><a class='ab-item' role='menuitem' aria-expanded='false' href='{base}/'>{site}</a>\
         <div class='ab-sub-wrapper'><ul role='menu' id='wp-admin-bar-site-name-default' class='ab-submenu'>\
         <li role='group' id='wp-admin-bar-dashboard'><a class='ab-item' role='menuitem' href='{base}/'>{}</a></li></ul></div></li>",
        t("Dashboard")
    );
    if app.user_can(u, "edit_posts") {
        let n = app.block_on(crate::comments::pending_count(app));
        left.push_str(&format!(
            "<li role='group' id='wp-admin-bar-comments'><a class='ab-item' role='menuitem' href='{base}/edit-comments'><span class='ab-icon' aria-hidden='true'></span><span class='ab-label awaiting-mod pending-count count-{n}' aria-hidden='true'>{n}</span><span class='screen-reader-text comments-in-moderation-text'>{}</span></a></li>",
            e(&app.i18n.tn("%s Comment in moderation", "%s Comments in moderation", n, "default", &locale).replace("%s", &n.to_string()))
        ));
        let mut items = String::new();
        for ct in app.reg.types.values().filter(|c| c.show_in_menu && c.id != "attachment") {
            let href = if ct.id == "post" { format!("{base}/post-new") } else { format!("{base}/post-new?post_type={}", ct.id) };
            items.push_str(&format!("<li role='group' id='wp-admin-bar-new-{}'><a class='ab-item' role='menuitem' href='{href}'>{}</a></li>", e(&ct.id), e(&app.i18n.t(ct.singular.as_str(), "default", &locale))));
        }
        left.push_str(&format!(
            "<li role='group' id='wp-admin-bar-new-content' class='menupop'><a class='ab-item' role='menuitem' aria-expanded='false' href='{base}/post-new'><span class='ab-icon' aria-hidden='true'></span><span class='ab-label'>{}</span></a>\
             <div class='ab-sub-wrapper'><ul role='menu' id='wp-admin-bar-new-content-default' class='ab-submenu'>{items}</ul></div></li>",
            t("New")
        ));
        if let Some((id, label)) = &ctx.edit {
            left.push_str(&format!(
                "<li role='group' id='wp-admin-bar-edit'><a class='ab-item' role='menuitem' href='{base}/post?post={id}&amp;action=edit'>{} {}</a></li>",
                t("Edit"),
                e(&app.i18n.t(label, "default", &locale))
            ));
        }
    }
    let name = e(&u.display_name);
    format!(
        "<div id=\"wpadminbar\" class=\"nojq nojs\"><a class=\"screen-reader-shortcut\" href=\"#wp-toolbar\" tabindex=\"1\">{}</a>\
         <div class=\"quicklinks\" id=\"wp-toolbar\" role=\"navigation\" aria-label=\"{}\">\
         <ul role='menu' id='wp-admin-bar-root-default' class=\"ab-top-menu\">{left}</ul>\
         <ul role='menu' id='wp-admin-bar-top-secondary' class=\"ab-top-secondary ab-top-menu\">\
         <li role='group' id='wp-admin-bar-my-account' class=\"menupop with-avatar\"><a class='ab-item' role='menuitem' aria-expanded='false' href='{base}/profile'>{}<span class=\"display-name\">{name}</span><img alt='' src='{avatar}' class='avatar avatar-26 photo' height='26' width='26' /></a>\
         <div class=\"ab-sub-wrapper\"><ul role='menu' id='wp-admin-bar-user-actions' class=\"ab-submenu\">\
         <li role='group' id='wp-admin-bar-user-info'><a class='ab-item' role='menuitem' href='{base}/profile'><img alt='' src='{avatar}' class='avatar avatar-64 photo' height='64' width='64' /><span class='display-name'>{name}</span><span class='display-name edit-profile'>{}</span></a></li>\
         <li role='group' id='wp-admin-bar-logout'><a class='ab-item' role='menuitem' href='{}'>{}</a></li></ul></div></li></ul></div></div>\n\
         <script src='{}'></script>\n<script src='{}'></script>\n",
        t("Skip to toolbar"),
        t("Toolbar"),
        e(app.i18n.t("Howdy, %s", "default", &locale).replace("%s", "").trim_end()) + " ",
        t("Edit Profile"),
        e(&logout),
        t("Log Out"),
        asset("wp-includes/js/hoverintent-js.min.js"),
        asset("wp-includes/js/admin-bar.min.js"),
    )
}
