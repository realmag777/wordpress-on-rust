//! Declarative registries assembled at start from the core, the enabled
//! plugins and the active theme: content types, taxonomies, meta fields,
//! hooks, settings, capabilities.

use crate::config::*;
use anyhow::{bail, Result};
use wprust_types::hooks::{HookDecl, HookKind, PayloadType};
use wprust_types::meta::{MetaFieldDecl, ValueType};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Serialize)]
pub struct ContentType {
    pub id: String,
    pub label: String,
    pub singular: String,
    pub public: bool,
    pub hierarchical: bool,
    pub has_archive: bool,
    pub rewrite_slug: String,
    /// Archive URL slug (= rewrite_slug unless declared).
    pub archive_slug: String,
    pub supports: Vec<String>,
    pub taxonomies: Vec<String>,
    pub menu_icon: String,
    pub menu_position: i32,
    pub show_in_menu: bool,
    pub owner: String,
    pub provider: Option<String>,
}

impl ContentType {
    pub fn supports(&self, f: &str) -> bool {
        self.supports.iter().any(|s| s == f)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Taxonomy {
    pub id: String,
    pub label: String,
    pub singular: String,
    pub hierarchical: bool,
    pub object_types: Vec<String>,
    pub rewrite_slug: String,
    pub public: bool,
    pub show_admin_column: bool,
    pub owner: String,
}

#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub types: BTreeMap<String, ContentType>,
    pub taxonomies: BTreeMap<String, Taxonomy>,
    /// (object, key) -> declaration; object is a content type id, "post" (any type), "term" or "user".
    pub meta: HashMap<(String, String), MetaFieldDecl>,
    pub hooks: BTreeMap<String, (HookDecl, String)>,
    pub settings: BTreeMap<(String, String), (SettingDecl, String)>,
    pub settings_pages: Vec<(SettingsPageDecl, String)>,
    pub extra_caps: Vec<CapabilityDecl>,
    /// pipeline id -> stages in order, with the owner of the pipeline.
    pub pipelines: BTreeMap<String, (Vec<String>, String)>,
}

fn ct(id: &str, label: &str, singular: &str, hierarchical: bool, supports: &[&str], taxes: &[&str], icon: &str, pos: i32) -> ContentType {
    ContentType {
        id: id.into(),
        label: label.into(),
        singular: singular.into(),
        public: true,
        hierarchical,
        has_archive: false,
        rewrite_slug: String::new(),
        archive_slug: String::new(),
        supports: supports.iter().map(|s| s.to_string()).collect(),
        taxonomies: taxes.iter().map(|s| s.to_string()).collect(),
        menu_icon: icon.into(),
        menu_position: pos,
        show_in_menu: true,
        owner: "core".into(),
        provider: None,
    }
}

pub fn core_hooks() -> Vec<HookDecl> {
    use HookKind::*;
    use PayloadType as P;
    let h = |name: &str, kind: HookKind, payload: P, d: &str| HookDecl { name: name.into(), kind, payload, description: d.into() };
    vec![
        h("init", Action, P::Object, "After all plugins are loaded"),
        h("post_saved", Action, P::Post, "After a post of any type is stored"),
        h("post_deleted", Action, P::Object, "After a post is deleted: {id, type}"),
        h("post_status_changed", Action, P::Object, "{id, type, from, to}"),
        h("comment_pre_save", Filter, P::Object, "Front comment form, before storing: value {type, meta, error}, args {post_id, post_type, form, user_id}. Set type (\"review\"), meta to store with the comment, or error to refuse"),
        h("currency_rates_updated", Action, P::Object, "Exchange rates changed: {codes, source}"),
        h("comment_changed", Action, P::Object, "A comment was added, approved, unapproved, spammed, trashed, restored, edited or deleted: {id, post_id, post_type, type, status}"),
        h("media_uploaded", Action, P::Post, "After an attachment is created"),
        h("user_registered", Action, P::Object, "{id, login, email, role}"),
        h("user_login", Action, P::Object, "{id, login}"),
        h("cache_invalidated", Action, P::Object, "Object cache tags were flushed: {tags}"),
        h("mail_sent", Action, P::Object, "A queued mail was delivered: {id, to, subject}"),
        h("order_created", Action, P::Object, "Shop plugins: {id, total, source}"),
        h("order_status_changed", Action, P::Object, "Shop plugins: {id, from, to}"),
        h("the_title", Filter, P::String, "Post title before output"),
        h("the_content", Filter, P::Html, "Post content before output"),
        h("the_excerpt", Filter, P::Html, "Post excerpt before output"),
        h("document_title", Filter, P::String, "<title> of a front page"),
        h("seo_title", Filter, P::String, "<title> of the page (the core keeps canonical/robots)"),
        h("seo_description", Filter, P::String, "meta description of the page"),
        h("seo_jsonld", Filter, P::Json, "Extra JSON-LD nodes (schema_provider role): list of objects"),
        h("asset_tags", Filter, P::Html, "Asset tags printed by the asset pipeline (minify/critical CSS plugins)"),
        h("head_html", Filter, P::Html, "Extra markup printed in <head> (like wp_head)"),
        h("footer_html", Filter, P::Html, "Extra markup printed before </body> (like wp_footer)"),
        h("body_class", Filter, P::Json, "List of body classes"),
        h("post_view", Filter, P::Post, "Post object handed to templates"),
        h("query_spec", Filter, P::Object, "Query spec before execution"),
        h("product_price_display", Filter, P::Money, "Final price shown to the visitor"),
        h("nav_menu_items", Filter, P::Json, "Items of a navigation menu"),
        h("login_redirect", Filter, P::String, "URL after a successful login"),
        h("upload_filename", Filter, P::String, "File name of an upload"),
        h("admin_dashboard_widgets", Filter, P::Json, "Extra dashboard widgets [{title, html}]"),
    ]
}

/// Core pipelines with fixed stages (constitution 7.4).
pub fn core_pipelines() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        ("price", vec!["base", "rules", "currency_conversion", "rounding", "tax", "display"]),
        ("request", vec!["auth", "route", "handler", "render"]),
        ("content_save", vec!["validate", "sanitize", "store", "after_store"]),
    ]
}

pub fn core_settings() -> Vec<SettingDecl> {
    let s = |group: &str, key: &str, ty: ValueType, default: serde_json::Value, label: &str| SettingDecl {
        group: group.into(),
        key: key.into(),
        ty,
        default,
        label: label.into(),
        description: std::string::String::new(),
        control: None,
        choices: None,
        secret: false,
    };
    use ValueType::*;
    vec![
        s("general", "blogname", String, json!("WP Rust"), "Site Title"),
        s("general", "blogdescription", String, json!("Just another WP Rust site"), "Tagline"),
        s("general", "admin_email", String, json!(""), "Administration Email Address"),
        s("general", "users_can_register", Bool, json!(false), "Membership"),
        s("general", "default_role", String, json!("subscriber"), "New User Default Role"),
        s("general", "timezone_string", String, json!("UTC"), "Timezone"),
        s("general", "date_format", String, json!("F j, Y"), "Date Format"),
        s("general", "time_format", String, json!("g:i a"), "Time Format"),
        s("general", "start_of_week", Int, json!(1), "Week Starts On"),
        s("general", "site_icon", Int, json!(0), "Site Icon"),
        s("general", "site_icon_sizes", Json, json!({}), "Site Icon sizes (made on save: size -> URL)"),
        s("reading", "show_on_front", String, json!("posts"), "Your homepage displays"),
        s("reading", "page_on_front", Int, json!(0), "Homepage"),
        s("reading", "page_for_posts", Int, json!(0), "Posts page"),
        s("reading", "posts_per_page", Int, json!(10), "Blog pages show at most"),
        s("reading", "posts_per_rss", Int, json!(10), "Syndication feeds show the most recent"),
        s("reading", "rss_use_excerpt", Bool, json!(false), "For each post in a feed, include"),
        s("reading", "blog_public", Bool, json!(true), "Search engine visibility"),
        s("media", "uploads_use_yearmonth_folders", Bool, json!(true), "Organize my uploads into month- and year-based folders"),
        s("permalinks", "permalink_structure", String, json!("/%postname%/"), "Permalink structure"),
        s("permalinks", "category_base", String, json!(""), "Category base"),
        s("permalinks", "tag_base", String, json!(""), "Tag base"),
        s("writing", "default_category", Int, json!(0), "Default Post Category"),
        s("privacy", "page_for_privacy_policy", Int, json!(0), "Privacy Policy page"),
        s("discussion", "default_comment_status", String, json!("open"), "Allow people to submit comments on new posts"),
        s("discussion", "require_name_email", Bool, json!(true), "Comment author must fill out name and email"),
        s("discussion", "comment_registration", Bool, json!(false), "Users must be registered and logged in to comment"),
        s("discussion", "close_comments_for_old_posts", Bool, json!(false), "Automatically close comments on old posts"),
        s("discussion", "close_comments_days_old", Int, json!(14), "Close comments on posts older than (days)"),
        s("discussion", "thread_comments", Bool, json!(true), "Enable threaded (nested) comments"),
        s("discussion", "thread_comments_depth", Int, json!(5), "Threaded comments levels deep"),
        s("discussion", "comment_order", String, json!("asc"), "Comments order: asc (older first) or desc"),
        s("discussion", "page_comments", Bool, json!(false), "Break comments into pages"),
        s("discussion", "comments_per_page", Int, json!(50), "Top level comments per page"),
        s("discussion", "default_comments_page", String, json!("newest"), "Comments page to display by default: newest (last page) or oldest (first page)"),
        s("discussion", "show_comments_cookies_opt_in", Bool, json!(true), "Show comments cookies opt-in checkbox"),
        s("discussion", "comments_notify", Bool, json!(true), "Email me whenever anyone posts a comment"),
        s("discussion", "moderation_notify", Bool, json!(true), "Email me whenever a comment is held for moderation"),
        s("discussion", "comment_moderation", Bool, json!(false), "Comment must be manually approved"),
        s("discussion", "comment_previously_approved", Bool, json!(true), "Comment author must have a previously approved comment"),
        s("discussion", "comment_max_links", Int, json!(2), "Hold a comment if it contains this many links"),
        s("discussion", "moderation_keys", String, json!(""), "Comment Moderation words, one per line"),
        s("discussion", "disallowed_keys", String, json!(""), "Disallowed Comment Keys, one per line (to spam)"),
        s("discussion", "show_avatars", Bool, json!(true), "Show Avatars (local initials, no Gravatar)"),
        s("discussion", "comments_per_minute", Int, json!(6), "Comments one IP may post per minute"),
        s("menus", "locations", Json, json!({}), "Older flat menus per location: {location: [{title, url}]}"),
        s("menus", "menus", Json, json!([]), "Navigation menus: [{id, name, auto_add, items: [{id, type, object, object_id, parent, title, url, ...}]}]"),
        s("menus", "assign", Json, json!({}), "Theme locations → menu id: {location: id}"),
        s("menus", "next_id", Int, json!(1), "Next free id for menus and menu items"),
        s("widgets", "areas", Json, json!({}), "Old text blocks per widget area (read once as text widgets)"),
        s("widgets", "sidebars", Json, json!({}), "Widgets per area: {area: [\"text-2\", ...], wp_inactive_widgets: [...]}"),
        s("widgets", "instances", Json, json!({}), "Widget settings: {id_base: {number: {...}}}"),
        s("currencies", "settings", Json, json!({}), "Per-currency settings (rate, symbol, position, decimals...)"),
        s("theme", "mods", Json, json!({}), "Customizer values of the active theme"),
    ]
}

impl Registry {
    pub fn build(plugins: &[PluginManifest], theme: &[ThemeManifest]) -> Result<Registry> {
        Registry::build_site(plugins, theme, &[], &[], &[])
    }

    /// Like `build`, plus the content types and taxonomies of system.json (owner "site"),
    /// registered last so they can use the types of plugins and the theme.
    pub fn build_site(
        plugins: &[PluginManifest],
        theme: &[ThemeManifest],
        site_types: &[ContentTypeDecl],
        site_taxonomies: &[TaxonomyDecl],
        pattern_taxonomies: &[(TaxonomyDecl, String)],
    ) -> Result<Registry> {
        let mut r = Registry::default();
        for t in [
            ct("post", "Posts", "Post", false, &["title", "editor", "excerpt", "thumbnail", "author", "revisions", "comments", "custom-fields"], &["category", "post_tag"], "dashicons-admin-post", 5),
            ct("page", "Pages", "Page", true, &["title", "editor", "thumbnail", "author", "page-attributes", "revisions", "comments", "custom-fields"], &[], "dashicons-admin-page", 20),
            ct("attachment", "Media", "Media", false, &["title", "author"], &[], "dashicons-admin-media", 10),
        ] {
            r.types.insert(t.id.clone(), t);
        }
        if let Some(t) = r.types.get_mut("attachment") {
            t.show_in_menu = false;
        }
        for (id, label, singular, hier, slug) in
            [("category", "Categories", "Category", true, "category"), ("post_tag", "Tags", "Tag", false, "tag")]
        {
            r.taxonomies.insert(
                id.into(),
                Taxonomy {
                    id: id.into(),
                    label: label.into(),
                    singular: singular.into(),
                    hierarchical: hier,
                    object_types: vec!["post".into()],
                    rewrite_slug: slug.into(),
                    public: true,
                    show_admin_column: true,
                    owner: "core".into(),
                },
            );
        }
        for (object, key, ty) in [
            ("post", "thumbnail_id", ValueType::Int),
            ("attachment", "attached_file", ValueType::String),
            ("attachment", "attachment_metadata", ValueType::Json),
            ("attachment", "alt", ValueType::String),
            ("user", "first_name", ValueType::String),
            ("user", "last_name", ValueType::String),
            ("user", "nickname", ValueType::String),
            ("user", "description", ValueType::String),
        ] {
            r.meta.insert(
                (object.into(), key.into()),
                MetaFieldDecl { object: object.into(), key: key.into(), ty, indexed: true, translatable: false, label: None, multiple: false },
            );
        }
        for m in crate::seo::meta_decls() {
            r.meta.insert((m.object.clone(), m.key.clone()), m);
        }
        for h in core_hooks() {
            r.hooks.insert(h.name.clone(), (h, "core".into()));
        }
        for (id, stages) in core_pipelines() {
            r.pipelines.insert(id.into(), (stages.iter().map(|s| s.to_string()).collect(), "core".into()));
        }
        for s in core_settings() {
            r.settings.insert((s.group.clone(), s.key.clone()), (s, "core".into()));
        }

        // Theme declarations (parent first, then child).
        for th in theme {
            let owner = format!("theme:{}", th.id);
            for c in &th.content_types {
                r.add_type(c, &owner)?;
            }
            for t in &th.taxonomies {
                r.add_taxonomy(t, &owner)?;
            }
            for m in &th.meta_fields {
                r.add_meta(m, &owner)?;
            }
            for s in &th.customizer {
                let mut s2 = s.clone();
                s2.group = format!("theme_{}", th.id);
                r.settings.insert((s2.group.clone(), s2.key.clone()), (s2, owner.clone()));
            }
        }
        for p in plugins {
            for c in &p.content_types {
                r.add_type(c, &p.id)?;
            }
            for t in &p.taxonomies {
                r.add_taxonomy(t, &p.id)?;
            }
            for m in &p.meta_fields {
                r.add_meta(m, &p.id)?;
            }
            for h in &p.hooks.defines {
                if let Some((_, owner)) = r.hooks.get(&h.name) {
                    bail!("hook '{}' defined by '{}' is already defined by '{owner}'", h.name, p.id);
                }
                r.hooks.insert(h.name.clone(), (h.clone(), p.id.clone()));
            }
            for pl in &p.pipelines {
                if let Some((_, owner)) = r.pipelines.get(&pl.id) {
                    bail!("pipeline '{}' of '{}' is already defined by '{owner}'", pl.id, p.id);
                }
                r.pipelines.insert(pl.id.clone(), (pl.stages.clone(), p.id.clone()));
            }
            for s in &p.settings {
                let k = (s.group.clone(), s.key.clone());
                if let Some((_, owner)) = r.settings.get(&k) {
                    bail!("setting {}.{} of '{}' is already declared by '{owner}'", s.group, s.key, p.id);
                }
                r.settings.insert(k, (s.clone(), p.id.clone()));
            }
            if let Some(sp) = &p.settings_page {
                for sec in &sp.sections {
                    for f in &sec.fields {
                        let (g, k) = f.split_once('.').unwrap_or(("", f));
                        if !r.settings.contains_key(&(g.to_string(), k.to_string())) {
                            bail!("settings page of '{}' references undeclared setting '{f}'", p.id);
                        }
                    }
                }
                r.settings_pages.push((sp.clone(), p.id.clone()));
            }
            r.extra_caps.extend(p.capabilities.iter().cloned());
        }
        for (t, owner) in pattern_taxonomies {
            r.add_taxonomy(t, owner)?;
        }
        for c in site_types {
            r.add_type(c, "site")?;
        }
        for t in site_taxonomies {
            r.add_taxonomy(t, "site")?;
        }
        // Content types that list a taxonomy are added to its object types (a theme
        // can put its "news" type into the core "category" taxonomy).
        let pairs: Vec<(String, String)> = r.types.values().flat_map(|t| t.taxonomies.iter().map(move |x| (x.clone(), t.id.clone()))).collect();
        for (tax, ty) in pairs {
            if let Some(t) = r.taxonomies.get_mut(&tax) {
                if !t.object_types.contains(&ty) {
                    t.object_types.push(ty);
                }
            }
        }
        // Taxonomies attach themselves to their object types.
        let taxes: Vec<Taxonomy> = r.taxonomies.values().cloned().collect();
        for t in taxes {
            for ot in &t.object_types {
                if let Some(c) = r.types.get_mut(ot) {
                    if !c.taxonomies.contains(&t.id) {
                        c.taxonomies.push(t.id.clone());
                    }
                }
            }
        }
        Ok(r)
    }

    fn add_type(&mut self, c: &ContentTypeDecl, owner: &str) -> Result<()> {
        if let Some(e) = self.types.get(&c.id) {
            bail!("content type '{}' of '{owner}' is already registered by '{}'", c.id, e.owner);
        }
        self.types.insert(
            c.id.clone(),
            ContentType {
                id: c.id.clone(),
                label: c.label.clone(),
                singular: c.singular.clone().unwrap_or_else(|| c.label.clone()),
                public: c.public,
                hierarchical: c.hierarchical,
                has_archive: c.has_archive,
                rewrite_slug: c.rewrite_slug.clone().unwrap_or_else(|| c.id.clone()),
                archive_slug: c.archive_slug.clone().or_else(|| c.rewrite_slug.clone()).unwrap_or_else(|| c.id.clone()),
                supports: c.supports.clone(),
                taxonomies: c.taxonomies.clone(),
                menu_icon: c.menu_icon.clone().unwrap_or_else(|| "dashicons-admin-post".into()),
                menu_position: c.menu_position.unwrap_or(25),
                show_in_menu: c.show_in_menu,
                owner: owner.into(),
                provider: c.provider.clone(),
            },
        );
        Ok(())
    }

    fn add_taxonomy(&mut self, t: &TaxonomyDecl, owner: &str) -> Result<()> {
        if let Some(e) = self.taxonomies.get(&t.id) {
            bail!("taxonomy '{}' of '{owner}' is already registered by '{}'", t.id, e.owner);
        }
        self.taxonomies.insert(
            t.id.clone(),
            Taxonomy {
                id: t.id.clone(),
                label: t.label.clone(),
                singular: t.singular.clone().unwrap_or_else(|| t.label.clone()),
                hierarchical: t.hierarchical,
                object_types: t.object_types.clone(),
                rewrite_slug: t.rewrite_slug.clone().unwrap_or_else(|| t.id.clone()),
                public: t.public,
                show_admin_column: t.show_admin_column,
                owner: owner.into(),
            },
        );
        Ok(())
    }

    fn add_meta(&mut self, m: &MetaFieldDecl, owner: &str) -> Result<()> {
        let k = (m.object.clone(), m.key.clone());
        if let Some(e) = self.meta.get(&k) {
            if e.ty != m.ty {
                bail!("meta field {}.{} of '{owner}' conflicts with an existing declaration of another type", m.object, m.key);
            }
        }
        self.meta.insert(k, m.clone());
        Ok(())
    }

    /// Declared type of a meta key for an object (content type id, "term", "user").
    pub fn meta_decl(&self, object: &str, key: &str) -> Option<&MetaFieldDecl> {
        self.meta.get(&(object.to_string(), key.to_string())).or_else(|| {
            if self.types.contains_key(object) {
                self.meta.get(&("post".to_string(), key.to_string()))
            } else {
                None
            }
        })
    }

    pub fn meta_fields_for(&self, object: &str) -> Vec<&MetaFieldDecl> {
        let mut v: Vec<&MetaFieldDecl> = self
            .meta
            .values()
            .filter(|m| m.object == object || (m.object == "post" && self.types.contains_key(object)))
            .collect();
        v.sort_by(|a, b| a.key.cmp(&b.key));
        v
    }

    pub fn hook(&self, name: &str) -> Option<&HookDecl> {
        self.hooks.get(name).map(|(h, _)| h)
    }

    pub fn setting(&self, group: &str, key: &str) -> Option<&SettingDecl> {
        self.settings.get(&(group.to_string(), key.to_string())).map(|(s, _)| s)
    }

    pub fn type_by_slug(&self, slug: &str) -> Option<&ContentType> {
        self.types.values().find(|t| t.has_archive && t.public && t.rewrite_slug == slug && t.owner != "core")
    }
    /// Type whose archive lives at /<slug>/.
    pub fn type_by_archive_slug(&self, slug: &str) -> Option<&ContentType> {
        self.types.values().find(|t| t.has_archive && t.public && t.archive_slug == slug && t.owner != "core")
    }
    /// Type whose singles live at /<slug>/<post>/.
    pub fn type_by_single_slug(&self, slug: &str) -> Option<&ContentType> {
        self.types.values().find(|t| t.public && t.rewrite_slug == slug && t.owner != "core")
    }
    pub fn taxonomy_by_slug(&self, slug: &str) -> Option<&Taxonomy> {
        self.taxonomies.values().find(|t| t.public && t.rewrite_slug == slug)
    }
}
