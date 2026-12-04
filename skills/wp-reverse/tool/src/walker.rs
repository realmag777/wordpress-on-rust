//! Per-file extraction: walks one PHP syntax tree and records WordPress API usage as raw facts.

use crate::facts::{CallRef, ClassFacts, FileFacts, FnFacts};
use crate::php::{array_entries, array_get, call_args, func_name, is_array, line, literal, pattern, resolve_var, short, strip_parens, text, to_json, var_name};
use crate::sql;
use crate::types::{read_evidence, write_evidence};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use tree_sitter::{Node, Parser};

const SUPERGLOBALS: &[&str] = &["$_GET", "$_POST", "$_REQUEST", "$_COOKIE", "$_SERVER", "$_FILES"];

const NONCE_CHECKS: &[&str] = &["wp_verify_nonce", "check_ajax_referer", "check_admin_referer"];
const NONCE_MAKERS: &[&str] = &["wp_create_nonce", "wp_nonce_field", "wp_nonce_url"];
const CAP_CHECKS: &[&str] = &["current_user_can", "user_can", "current_user_can_for_blog", "is_super_admin", "author_can", "wc_current_user_has_role"];
const WRITE_FNS: &[&str] = &[
    "update_option", "add_option", "delete_option", "update_site_option", "add_site_option", "delete_site_option",
    "update_post_meta", "add_post_meta", "delete_post_meta", "update_user_meta", "add_user_meta", "delete_user_meta",
    "update_term_meta", "add_term_meta", "delete_term_meta", "update_metadata", "add_metadata", "delete_metadata",
    "wp_insert_post", "wp_update_post", "wp_delete_post", "wp_trash_post", "wp_insert_term", "wp_update_term",
    "wp_delete_term", "wp_set_object_terms", "wp_set_post_terms", "wp_insert_user", "wp_update_user", "wp_delete_user",
    "wp_mail", "update_user_option", "wp_set_current_user", "wp_set_auth_cookie", "set_role",
];

const WC_SETTING_TYPES: &[&str] = &[
    "text", "checkbox", "select", "multiselect", "number", "textarea", "radio", "color", "password", "email", "url",
    "single_select_page", "single_select_country", "multi_select_countries", "image_width", "relative_date_selector",
];

struct W<'a> {
    src: &'a [u8],
    file: &'a str,
    ff: FileFacts,
    class_stack: Vec<usize>,
    fn_stack: Vec<usize>,
    ns: String,
    seen_sql: HashSet<usize>,
}

/// Parses one PHP file and extracts facts. Never panics on bad input: parse errors are recorded.
pub fn analyze_file(path: &str, data: &[u8], parser: &mut Parser) -> FileFacts {
    let mut ff = FileFacts::default();
    ff.lines = data.iter().filter(|b| **b == b'\n').count() + 1;
    let Some(tree) = parser.parse(data, None) else {
        ff.parse_error = Some(json!({ "file": path, "error": "parser returned no tree (timeout or cancelled)" }));
        return ff;
    };
    let root = tree.root_node();
    if root.has_error() {
        let mut errs = Vec::new();
        let mut count = 0usize;
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            if n.is_error() || n.is_missing() {
                count += 1;
                if errs.len() < 5 {
                    errs.push(json!({ "line": line(n), "kind": if n.is_missing() { format!("missing {}", n.kind()) } else { "syntax error".to_string() }, "text": short(&text(n, data), 60) }));
                }
                if n.is_error() {
                    continue;
                }
            }
            if n.has_error() {
                let mut c = n.walk();
                stack.extend(n.children(&mut c));
            }
        }
        ff.parse_error = Some(json!({ "file": path, "errors": count, "first": errs, "note": "the rest of the file was still analyzed" }));
    }
    let mut w = W { src: data, file: path, ff, class_stack: Vec::new(), fn_stack: Vec::new(), ns: String::new(), seen_sql: HashSet::new() };
    w.ff.functions.push(FnFacts {
        key: format!("{{file}}@{}", path),
        kind: "toplevel",
        file: path.to_string(),
        line: 1,
        end_line: root.end_position().row + 1,
        ..Default::default()
    });
    w.fn_stack.push(0);
    w.visit(root);
    w.ff
}

impl<'a> W<'a> {
    fn t(&self, n: Node) -> String {
        text(n, self.src).to_string()
    }

    fn loc(&self, n: Node) -> String {
        format!("{}:{}", self.file, line(n))
    }

    fn cur_fn(&mut self) -> &mut FnFacts {
        let i = *self.fn_stack.last().unwrap_or(&0);
        &mut self.ff.functions[i]
    }

    fn cur_fn_key(&self) -> String {
        let i = *self.fn_stack.last().unwrap_or(&0);
        self.ff.functions[i].key.clone()
    }

    fn cur_class(&self) -> Option<String> {
        self.class_stack.last().map(|i| self.ff.classes[*i].name.clone())
    }

    fn count(&mut self, key: String) {
        *self.ff.counts.entry(key).or_insert(0) += 1;
    }

    fn item(&mut self, section: &'static str, n: Node, v: Value) {
        let mut v = v;
        if let Value::Object(ref mut m) = v {
            m.insert("loc".into(), Value::String(self.loc(n)));
            m.insert("in".into(), Value::String(self.cur_fn_key()));
            if let Some(c) = self.cur_class() {
                m.insert("class".into(), Value::String(c));
            }
        }
        self.ff.items.push((section, v));
    }

    /// Value of an argument, following `$var = array(...)` in the same function.
    fn val(&self, n: Node) -> Value {
        let n = strip_parens(n);
        if n.kind() == "variable_name" {
            if let Some(rhs) = resolve_var(n, self.src) {
                let mut v = to_json(rhs, self.src);
                if let Value::Object(ref mut m) = v {
                    m.insert("_resolved_from".into(), Value::String(self.t(n)));
                }
                return v;
            }
        }
        to_json(n, self.src)
    }

    fn node_or_resolved<'t>(&self, n: Node<'t>) -> Node<'t> {
        let n = strip_parens(n);
        if n.kind() == "variable_name" {
            if let Some(rhs) = resolve_var(n, self.src) {
                return rhs;
            }
        }
        n
    }

    fn first_param(&self, n: Node) -> Option<String> {
        let params = n.child_by_field_name("parameters")?;
        let mut c = params.walk();
        let first = params.named_children(&mut c).find(|p| p.kind().ends_with("_parameter"));
        first.and_then(|p| p.child_by_field_name("name")).map(|v| self.t(v))
    }

    fn closure_key(&self, n: Node) -> String {
        format!("{{closure}}@{}:{}:{}", self.file, line(n), n.start_position().column + 1)
    }

    /// Renders a PHP callable as a symbol: `fn`, `Class::method`, `?->method`, `{closure}@...`.
    fn callback(&self, n: Node) -> String {
        let n = strip_parens(n);
        let cls = self.cur_class().unwrap_or_else(|| "?".into());
        match n.kind() {
            "anonymous_function" | "arrow_function" => self.closure_key(n),
            "array_creation_expression" => {
                let e = array_entries(n, self.src);
                if e.len() == 2 {
                    let obj = strip_parens(e[0].1);
                    let method = literal(e[1].1, self.src).unwrap_or_else(|| format!("{{{}}}", short(&self.t(e[1].1), 40)));
                    let ot = self.t(obj);
                    let owner = if ot == "$this" || ot == "__CLASS__" || ot == "self::class" || ot == "static::class" || ot == "get_class($this)" || ot == "get_called_class()" {
                        cls
                    } else if let Some(l) = literal(obj, self.src) {
                        l.trim_start_matches('\\').rsplit('\\').next().unwrap_or("").to_string()
                    } else if ot.ends_with("::class") {
                        ot.trim_end_matches("::class").trim_start_matches('\\').rsplit('\\').next().unwrap_or("").to_string()
                    } else {
                        return format!("?->{}", method);
                    };
                    format!("{}::{}", owner, method)
                } else {
                    format!("{{{}}}", short(&self.t(n), 60))
                }
            }
            "member_call_expression" => {
                // first-class callable syntax: $this->m(...)
                let obj = n.child_by_field_name("object").map(|o| self.t(o)).unwrap_or_default();
                let m = n.child_by_field_name("name").map(|o| self.t(o)).unwrap_or_default();
                if obj == "$this" && self.t(n).ends_with("(...)") {
                    format!("{}::{}", cls, m)
                } else {
                    format!("{{{}}}", short(&self.t(n), 60))
                }
            }
            _ => match literal(n, self.src) {
                Some(s) => s.trim_start_matches('\\').to_string(),
                None => format!("{{{}}}", short(&self.t(n), 60)),
            },
        }
    }

    fn visit(&mut self, n: Node) {
        match n.kind() {
            "comment" => return,
            "namespace_definition" => {
                let name = n.child_by_field_name("name").map(|x| self.t(x)).unwrap_or_default();
                if let Some(body) = n.child_by_field_name("body") {
                    let old = std::mem::replace(&mut self.ns, name);
                    self.visit_children(body);
                    self.ns = old;
                } else {
                    self.ns = name;
                }
                return;
            }
            "class_declaration" | "interface_declaration" | "trait_declaration" | "enum_declaration" => {
                self.class_decl(n);
                return;
            }
            "function_definition" | "method_declaration" => {
                self.func_decl(n);
                return;
            }
            "anonymous_function" | "arrow_function" => {
                self.closure(n);
                return;
            }
            "function_call_expression" => self.on_call(n),
            "member_call_expression" | "nullsafe_member_call_expression" => self.on_member_call(n),
            "scoped_call_expression" => self.on_static_call(n),
            "object_creation_expression" => self.on_new(n),
            "variable_name" => self.on_variable(n),
            "subscript_expression" => self.on_subscript(n),
            "string" | "encapsed_string" | "heredoc" | "nowdoc" => self.on_string(n),
            "array_creation_expression" => self.on_array(n),
            "assignment_expression" => self.on_assign(n),
            "property_declaration" => self.on_property(n),
            "shell_command_expression" => {
                let v = json!({ "fn": "`backtick`", "severity": "high", "note": "shell command execution", "arg": short(&self.t(n), 80) });
                self.item("dangerous", n, v);
            }
            "include_expression" | "include_once_expression" | "require_expression" | "require_once_expression" => self.on_include(n),
            _ => {}
        }
        self.visit_children(n);
    }

    fn visit_children(&mut self, n: Node) {
        let mut cur = n.walk();
        let kids: Vec<Node> = n.children(&mut cur).collect();
        for c in kids {
            self.visit(c);
        }
    }

    fn class_decl(&mut self, n: Node) {
        let name = n.child_by_field_name("name").map(|x| self.t(x)).unwrap_or_else(|| "{anonymous}".into());
        let mut extends = None;
        let mut implements = Vec::new();
        let mut cur = n.walk();
        for c in n.named_children(&mut cur) {
            match c.kind() {
                "base_clause" => {
                    let mut c2 = c.walk();
                    let first = c.named_children(&mut c2).next();
                    if let Some(b) = first {
                        extends = Some(self.t(b).trim_start_matches('\\').rsplit('\\').next().unwrap_or("").to_string());
                    }
                }
                "class_interface_clause" => {
                    let mut c2 = c.walk();
                    for b in c.named_children(&mut c2) {
                        implements.push(self.t(b).trim_start_matches('\\').rsplit('\\').next().unwrap_or("").to_string());
                    }
                }
                _ => {}
            }
        }
        let kind = match n.kind() {
            "interface_declaration" => "interface",
            "trait_declaration" => "trait",
            "enum_declaration" => "enum",
            _ => "class",
        };
        self.ff.classes.push(ClassFacts {
            name,
            kind,
            namespace: self.ns.clone(),
            extends,
            implements,
            file: self.file.to_string(),
            line: line(n),
            ..Default::default()
        });
        self.class_stack.push(self.ff.classes.len() - 1);
        if let Some(body) = n.child_by_field_name("body") {
            self.visit_children(body);
        }
        self.class_stack.pop();
    }

    fn func_decl(&mut self, n: Node) {
        let name = n.child_by_field_name("name").map(|x| self.t(x)).unwrap_or_default();
        let is_method = n.kind() == "method_declaration";
        let class = if is_method { self.cur_class() } else { None };
        let key = match &class {
            Some(c) => format!("{}::{}", c, name),
            None => name.clone(),
        };
        let first_param = self.first_param(n);
        self.ff.functions.push(FnFacts {
            key,
            first_param,
            kind: if is_method { "method" } else { "function" },
            class: class.or(None),
            file: self.file.to_string(),
            line: line(n),
            end_line: n.end_position().row + 1,
            ..Default::default()
        });
        self.fn_stack.push(self.ff.functions.len() - 1);
        if let Some(body) = n.child_by_field_name("body") {
            self.visit_children(body);
        }
        self.fn_stack.pop();
    }

    fn closure(&mut self, n: Node) {
        let key = self.closure_key(n);
        self.cur_fn().calls.push(CallRef::Closure(key.clone()));
        let class = self.cur_class();
        let first_param = self.first_param(n);
        self.ff.functions.push(FnFacts {
            key,
            first_param,
            kind: "closure",
            class,
            file: self.file.to_string(),
            line: line(n),
            end_line: n.end_position().row + 1,
            ..Default::default()
        });
        self.fn_stack.push(self.ff.functions.len() - 1);
        self.visit_children(n);
        self.fn_stack.pop();
    }

    // ---------------------------------------------------------------- function calls

    fn on_call(&mut self, n: Node) {
        let Some(name) = func_name(n, self.src) else {
            self.count("dynamic_call".into());
            return;
        };
        self.cur_fn().calls.push(CallRef::Func(name.clone()));
        self.count(format!("fn:{}", name));
        let args = call_args(n);
        let a = |i: usize| args.get(i).copied();
        let lit = |w: &W, i: usize| a(i).map(|x| pattern(x, w.src).text);

        if NONCE_CHECKS.contains(&name.as_str()) {
            self.cur_fn().nonce = true;
        }
        if CAP_CHECKS.contains(&name.as_str()) {
            self.cur_fn().cap = true;
            if let Some(cap) = a(if name == "user_can" || name == "author_can" { 1 } else { 0 }).and_then(|x| literal(x, self.src)) {
                self.count(format!("cap:{}", cap));
            }
        }
        if WRITE_FNS.contains(&name.as_str()) {
            self.cur_fn().writes.insert(name.clone());
        }

        match name.as_str() {
            // ---------------------------------------------------------- hooks
            "add_action" | "add_filter" => {
                if let Some(h) = a(0) {
                    let p = pattern(h, self.src);
                    let cb = a(1).map(|c| self.callback(c));
                    let v = json!({
                        "type": if name == "add_action" { "action" } else { "filter" },
                        "hook": p.text, "dynamic": !p.stat,
                        "callback": cb,
                        "priority": a(2).map(|x| to_json(x, self.src)).unwrap_or(json!(10)),
                        "accepted_args": a(3).map(|x| to_json(x, self.src)).unwrap_or(json!(1)),
                    });
                    self.item("hooks_registered", n, v);
                }
            }
            "remove_action" | "remove_filter" | "remove_all_actions" | "remove_all_filters" => {
                let v = json!({ "fn": name, "hook": lit(self, 0), "callback": a(1).map(|c| self.callback(c)) });
                self.item("hooks_removed", n, v);
            }
            "do_action" | "do_action_ref_array" | "do_action_deprecated" | "apply_filters" | "apply_filters_ref_array" | "apply_filters_deprecated" => {
                if let Some(h) = a(0) {
                    let p = pattern(h, self.src);
                    let v = json!({
                        "type": if name.starts_with("do_action") { "action" } else { "filter" },
                        "hook": p.text, "dynamic": !p.stat,
                        "args": args.len().saturating_sub(1),
                        "first_arg": a(1).map(|x| short(&self.t(x), 60)),
                    });
                    self.item("hooks_defined", n, v);
                }
            }
            // ---------------------------------------------------------- content model
            "register_post_type" => {
                let v = json!({ "name": lit(self, 0), "args": a(1).map(|x| self.val(x)) });
                self.item("post_types", n, v);
            }
            "register_taxonomy" => {
                let v = json!({ "name": lit(self, 0), "object_type": a(1).map(|x| self.val(x)), "args": a(2).map(|x| self.val(x)) });
                self.item("taxonomies", n, v);
            }
            "register_post_status" => {
                let v = json!({ "name": lit(self, 0), "args": a(1).map(|x| self.val(x)) });
                self.item("post_statuses", n, v);
            }
            "register_meta" | "register_post_meta" | "register_term_meta" => {
                let (obj, key, args_i) = (lit(self, 0), lit(self, 1), 2);
                let v = json!({ "fn": name, "object": obj, "key": key, "args": a(args_i).map(|x| self.val(x)) });
                self.item("registered_meta", n, v);
            }
            // ---------------------------------------------------------- metadata
            "get_post_meta" | "get_user_meta" | "get_term_meta" | "get_comment_meta" => {
                let kind = meta_kind(&name);
                self.meta_access(kind, "get", a(1), None, n);
            }
            "update_post_meta" | "update_user_meta" | "update_term_meta" | "update_comment_meta" => {
                let kind = meta_kind(&name);
                self.meta_access(kind, "update", a(1), a(2), n);
            }
            "add_post_meta" | "add_user_meta" | "add_term_meta" | "add_comment_meta" => {
                let kind = meta_kind(&name);
                self.meta_access(kind, "add", a(1), a(2), n);
            }
            "delete_post_meta" | "delete_user_meta" | "delete_term_meta" | "delete_comment_meta" => {
                let kind = meta_kind(&name);
                self.meta_access(kind, "delete", a(1), None, n);
            }
            "get_metadata" | "update_metadata" | "add_metadata" | "delete_metadata" => {
                let kind = lit(self, 0).unwrap_or_else(|| "?".into());
                let op = name.trim_end_matches("_metadata").to_string();
                let val = if op == "update" || op == "add" { a(3) } else { None };
                let kind: &'static str = match kind.as_str() {
                    "post" => "post",
                    "user" => "user",
                    "term" => "term",
                    "comment" => "comment",
                    _ => "other",
                };
                let op: &'static str = match op.as_str() {
                    "get" => "get",
                    "update" => "update",
                    "add" => "add",
                    _ => "delete",
                };
                self.meta_access(kind, op, a(2), val, n);
            }
            "get_user_option" => self.meta_access("user", "get", a(0), None, n),
            "update_user_option" => self.meta_access("user", "update", a(1), a(2), n),
            // ---------------------------------------------------------- options
            "get_option" | "get_site_option" => {
                let mut ev = read_evidence(n, self.src);
                if let Some(d) = a(1) {
                    ev.extend(write_evidence(d, self.src));
                }
                self.option_access("get", a(0), ev, a(1).map(|d| to_json(d, self.src)), None, n);
            }
            "update_option" | "update_site_option" => {
                let ev = a(1).map(|v| write_evidence(v, self.src)).unwrap_or_default();
                self.option_access("update", a(0), ev, None, a(2).map(|x| to_json(x, self.src)), n);
            }
            "add_option" | "add_site_option" => {
                let ev = a(1).map(|v| write_evidence(v, self.src)).unwrap_or_default();
                self.option_access("add", a(0), ev, None, a(3).map(|x| to_json(x, self.src)), n);
            }
            "delete_option" | "delete_site_option" => self.option_access("delete", a(0), Vec::new(), None, None, n),
            "register_setting" => {
                let v = json!({ "kind": "setting", "group": lit(self, 0), "option": lit(self, 1), "args": a(2).map(|x| self.val(x)) });
                self.item("settings_api", n, v);
            }
            "add_settings_section" => {
                let v = json!({ "kind": "section", "id": lit(self, 0), "title": lit(self, 1), "callback": a(2).map(|c| self.callback(c)), "page": lit(self, 3) });
                self.item("settings_api", n, v);
            }
            "add_settings_field" => {
                let v = json!({ "kind": "field", "id": lit(self, 0), "title": lit(self, 1), "callback": a(2).map(|c| self.callback(c)), "page": lit(self, 3), "section": lit(self, 4), "args": a(5).map(|x| self.val(x)) });
                self.item("settings_api", n, v);
            }
            // ---------------------------------------------------------- admin
            "add_menu_page" | "add_object_page" | "add_utility_page" => {
                let v = json!({ "fn": name, "parent": null, "page_title": lit(self, 0), "menu_title": lit(self, 1), "capability": lit(self, 2), "slug": lit(self, 3), "callback": a(4).map(|c| self.callback(c)), "icon": lit(self, 5), "position": a(6).map(|x| to_json(x, self.src)) });
                self.item("admin_pages", n, v);
            }
            "add_submenu_page" => {
                let v = json!({ "fn": name, "parent": lit(self, 0), "page_title": lit(self, 1), "menu_title": lit(self, 2), "capability": lit(self, 3), "slug": lit(self, 4), "callback": a(5).map(|c| self.callback(c)) });
                self.item("admin_pages", n, v);
            }
            "add_options_page" | "add_management_page" | "add_theme_page" | "add_plugins_page" | "add_users_page" | "add_dashboard_page" | "add_posts_page" | "add_media_page" | "add_pages_page" | "add_comments_page" | "add_links_page" => {
                let parent = match name.as_str() {
                    "add_options_page" => "options-general.php",
                    "add_management_page" => "tools.php",
                    "add_theme_page" => "themes.php",
                    "add_plugins_page" => "plugins.php",
                    "add_users_page" => "users.php",
                    "add_dashboard_page" => "index.php",
                    "add_posts_page" => "edit.php",
                    "add_media_page" => "upload.php",
                    "add_pages_page" => "edit.php?post_type=page",
                    "add_comments_page" => "edit-comments.php",
                    _ => "link-manager.php",
                };
                let v = json!({ "fn": name, "parent": parent, "page_title": lit(self, 0), "menu_title": lit(self, 1), "capability": lit(self, 2), "slug": lit(self, 3), "callback": a(4).map(|c| self.callback(c)) });
                self.item("admin_pages", n, v);
            }
            "add_meta_box" => {
                let v = json!({ "id": lit(self, 0), "title": lit(self, 1), "callback": a(2).map(|c| self.callback(c)), "screen": a(3).map(|x| self.val(x)), "context": lit(self, 4), "priority": lit(self, 5) });
                self.item("metaboxes", n, v);
            }
            // ---------------------------------------------------------- shortcodes, widgets, blocks
            "add_shortcode" => {
                let v = json!({ "tag": lit(self, 0), "callback": a(1).map(|c| self.callback(c)) });
                self.item("shortcodes", n, v);
            }
            "shortcode_atts" => {
                let v = json!({ "defaults": a(0).map(|x| self.val(x)), "tag": a(2).and_then(|x| literal(x, self.src)) });
                self.item("shortcode_atts", n, v);
            }
            "register_widget" | "unregister_widget" => {
                let cls = a(0).map(|x| {
                    let x = strip_parens(x);
                    let t = if x.kind() == "object_creation_expression" {
                        let mut c = x.walk();
                        let found = x.named_children(&mut c).find(|k| k.kind() == "name" || k.kind() == "qualified_name").map(|k| self.t(k)).unwrap_or_default();
                        found
                    } else {
                        literal(x, self.src).unwrap_or_else(|| self.t(x).trim_end_matches("::class").to_string())
                    };
                    t.trim_start_matches('\\').rsplit('\\').next().unwrap_or("").to_string()
                });
                let v = json!({ "op": name, "class": cls });
                self.item("widgets_registered", n, v);
            }
            "register_block_type" | "register_block_type_from_metadata" => {
                let v = json!({ "name_or_path": lit(self, 0), "args": a(1).map(|x| self.val(x)) });
                self.item("blocks", n, v);
            }
            "register_block_pattern" | "register_block_style" => {
                let v = json!({ "fn": name, "name": lit(self, 0) });
                self.item("blocks", n, v);
            }
            // ---------------------------------------------------------- REST
            "register_rest_route" => self.on_rest(n, &args),
            // ---------------------------------------------------------- cron
            "wp_schedule_event" => {
                let v = json!({ "op": "schedule_recurring", "recurrence": lit(self, 1), "hook": lit(self, 2) });
                self.item("cron", n, v);
            }
            "wp_schedule_single_event" => {
                let v = json!({ "op": "schedule_single", "hook": lit(self, 1), "when": a(0).map(|x| short(&self.t(x), 60)) });
                self.item("cron", n, v);
            }
            "wp_next_scheduled" | "wp_clear_scheduled_hook" | "wp_unschedule_hook" => {
                let v = json!({ "op": name, "hook": lit(self, 0) });
                self.item("cron", n, v);
            }
            "wp_unschedule_event" => {
                let v = json!({ "op": name, "hook": lit(self, 1) });
                self.item("cron", n, v);
            }
            "as_schedule_recurring_action" => {
                let v = json!({ "op": "action_scheduler_recurring", "interval": a(1).map(|x| to_json(x, self.src)), "hook": lit(self, 2) });
                self.item("cron", n, v);
            }
            "as_schedule_cron_action" => {
                let v = json!({ "op": "action_scheduler_cron", "schedule": lit(self, 1), "hook": lit(self, 2) });
                self.item("cron", n, v);
            }
            "as_schedule_single_action" => {
                let v = json!({ "op": "action_scheduler_single", "hook": lit(self, 1) });
                self.item("cron", n, v);
            }
            "as_enqueue_async_action" => {
                let v = json!({ "op": "action_scheduler_async", "hook": lit(self, 0) });
                self.item("cron", n, v);
            }
            // ---------------------------------------------------------- transients
            "set_transient" | "set_site_transient" => {
                let v = json!({ "op": "set", "key": lit(self, 0), "dynamic": a(0).map(|x| !pattern(x, self.src).stat), "expiration": a(2).map(|x| to_json(x, self.src)), "site": name.contains("site") });
                self.item("transients", n, v);
            }
            "get_transient" | "get_site_transient" | "delete_transient" | "delete_site_transient" => {
                let v = json!({ "op": if name.starts_with("get") { "get" } else { "delete" }, "key": lit(self, 0), "dynamic": a(0).map(|x| !pattern(x, self.src).stat), "site": name.contains("site") });
                self.item("transients", n, v);
            }
            // ---------------------------------------------------------- assets
            "wp_enqueue_script" | "wp_register_script" | "wp_enqueue_style" | "wp_register_style" | "wp_enqueue_script_module" | "wp_register_script_module" => {
                let kind = if name.contains("style") { "style" } else if name.contains("module") { "module" } else { "script" };
                let op = if name.starts_with("wp_enqueue") { "enqueue" } else { "register" };
                let v = json!({
                    "kind": kind, "op": op, "handle": lit(self, 0),
                    "src": a(1).map(|x| pattern(x, self.src).text),
                    "deps": a(2).map(|x| self.val(x)),
                    "ver": a(3).map(|x| short(&self.t(x), 60)),
                    "extra": a(4).map(|x| to_json(x, self.src)),
                });
                self.item("assets", n, v);
            }
            "wp_localize_script" => {
                let data = a(2).map(|x| self.val(x));
                let keys: Vec<String> = match &data {
                    Some(Value::Object(m)) => m.keys().filter(|k| !k.starts_with('_')).cloned().collect(),
                    _ => Vec::new(),
                };
                let v = json!({ "handle": lit(self, 0), "object": lit(self, 1), "keys": keys, "data": data });
                self.item("assets_localized", n, v);
            }
            "wp_add_inline_script" | "wp_add_inline_style" => {
                let v = json!({ "fn": name, "handle": lit(self, 0), "data": a(1).map(|x| short(&self.t(x), 120)) });
                self.item("assets_inline", n, v);
            }
            // ---------------------------------------------------------- dependencies
            "class_exists" | "interface_exists" | "trait_exists" | "function_exists" | "defined" | "is_plugin_active" | "is_plugin_active_for_network" | "is_callable" | "method_exists" => {
                if let Some(t) = a(if name == "method_exists" { 1 } else { 0 }).and_then(|x| literal(x, self.src)) {
                    let v = json!({ "check": name, "target": t.trim_start_matches('\\') });
                    self.item("dep_checks", n, v);
                }
            }
            "did_action" => {
                if let Some(t) = a(0).and_then(|x| literal(x, self.src)) {
                    let v = json!({ "check": name, "target": t });
                    self.item("dep_checks", n, v);
                }
            }
            // ---------------------------------------------------------- external HTTP
            "wp_remote_get" | "wp_remote_post" | "wp_remote_head" | "wp_remote_request" | "wp_safe_remote_get" | "wp_safe_remote_post" | "wp_safe_remote_head" | "wp_safe_remote_request" | "download_url" | "fetch_feed" | "wp_http_validate_url" | "vip_safe_wp_remote_get" => {
                if name != "wp_http_validate_url" {
                    self.external(n, &name, a(0));
                }
            }
            "curl_init" => self.external(n, &name, a(0)),
            "curl_setopt" => {
                if a(1).map(|x| self.t(x)) == Some("CURLOPT_URL".into()) {
                    self.external(n, &name, a(2));
                }
            }
            "file_get_contents" | "fopen" | "simplexml_load_file" | "get_headers" | "fsockopen" | "readfile" | "file" => {
                if let Some(x) = a(0) {
                    let p = pattern(x, self.src);
                    let remote = p.text.contains("://") || name == "fsockopen" || name == "get_headers";
                    let dyn_url = !p.stat && (p.text.starts_with('{') && (p.text.contains("url") || p.text.contains("link") || p.text.contains("api")));
                    if remote || dyn_url {
                        self.external(n, &name, Some(x));
                    }
                }
            }
            // ---------------------------------------------------------- theme
            "register_nav_menu" | "register_nav_menus" => {
                let v = json!({ "kind": "nav_menus", "value": if name == "register_nav_menu" { json!({ "location": lit(self, 0), "description": lit(self, 1) }) } else { a(0).map(|x| self.val(x)).unwrap_or(Value::Null) } });
                self.item("theme", n, v);
            }
            "register_sidebar" | "register_sidebars" => {
                let v = json!({ "kind": "sidebar", "value": a(if name == "register_sidebars" { 1 } else { 0 }).map(|x| self.val(x)) });
                self.item("theme", n, v);
            }
            "add_theme_support" | "remove_theme_support" => {
                let v = json!({ "kind": name, "feature": lit(self, 0), "args": a(1).map(|x| self.val(x)) });
                self.item("theme", n, v);
            }
            "add_image_size" | "set_post_thumbnail_size" => {
                let v = json!({ "kind": "image_size", "fn": name, "args": args.iter().map(|x| to_json(*x, self.src)).collect::<Vec<_>>() });
                self.item("theme", n, v);
            }
            "get_template_part" | "locate_template" | "load_template" | "get_header" | "get_footer" | "get_sidebar" | "comments_template" => {
                let v = json!({ "kind": "template_load", "fn": name, "slug": lit(self, 0), "name": lit(self, 1) });
                self.item("theme", n, v);
            }
            "add_rewrite_rule" | "add_rewrite_tag" | "add_rewrite_endpoint" => {
                let v = json!({ "fn": name, "args": args.iter().map(|x| to_json(*x, self.src)).collect::<Vec<_>>() });
                self.item("rewrite", n, v);
            }
            "wp_mail" => {
                let v = json!({ "to": lit(self, 0), "subject": lit(self, 1) });
                self.item("mail", n, v);
            }
            "add_role" | "remove_role" => {
                let v = json!({ "fn": name, "role": lit(self, 0), "caps": a(2).map(|x| self.val(x)) });
                self.item("roles_caps", n, v);
            }
            "load_plugin_textdomain" | "load_theme_textdomain" | "load_child_theme_textdomain" => {
                let v = json!({ "fn": name, "domain": lit(self, 0) });
                self.item("i18n_load", n, v);
            }
            _ => {}
        }

        // ---------------------------------------------------------- i18n domains
        let dom_idx = match name.as_str() {
            "__" | "_e" | "esc_html__" | "esc_html_e" | "esc_attr__" | "esc_attr_e" => Some(1),
            "_x" | "_ex" | "esc_html_x" | "esc_attr_x" => Some(2),
            "_n" | "_n_noop" => Some(if name == "_n" { 3 } else { 2 }),
            "_nx" => Some(4),
            _ => None,
        };
        if let Some(i) = dom_idx {
            let d = a(i).map(|x| pattern(x, self.src)).map(|p| if p.stat { p.text } else { format!("dynamic:{}", p.text) }).unwrap_or_else(|| "(none: default domain)".into());
            self.count(format!("i18n:{}", d));
        }

        // ---------------------------------------------------------- security signals
        self.security_call(n, &name, &args);
    }

    fn security_call(&mut self, n: Node, name: &str, args: &[Node]) {
        let first = args.first().map(|x| self.t(*x)).unwrap_or_default();
        let from_input = SUPERGLOBALS.iter().any(|s| first.contains(s));
        if NONCE_CHECKS.contains(&name) || NONCE_MAKERS.contains(&name) || CAP_CHECKS.contains(&name) || name == "is_admin" {
            self.count(format!("sec:{}", name));
        }
        if name.starts_with("sanitize_") || name == "absint" || name == "intval" || name == "wc_clean" || name == "wp_unslash" || name == "filter_input" || name == "filter_var" || name == "wp_kses" || name.starts_with("wp_kses_") {
            self.count(format!("san:{}", name));
        }
        if name.starts_with("esc_") || name == "wp_json_encode" {
            self.count(format!("esc:{}", name));
        }
        let danger: Option<(&str, String)> = match name {
            "eval" => Some(("high", "eval() executes PHP code".into())),
            "create_function" => Some(("high", "create_function() is eval in disguise (removed in PHP 8)".into())),
            "assert" if args.first().map(|x| matches!(strip_parens(*x).kind(), "string" | "encapsed_string" | "variable_name" | "binary_expression")).unwrap_or(false) => {
                Some(("high", "assert() with a string or variable can evaluate code on old PHP".into()))
            }
            "system" | "exec" | "shell_exec" | "passthru" | "popen" | "proc_open" | "pcntl_exec" => Some(("high", "shell command execution".into())),
            "base64_decode" | "gzinflate" | "gzuncompress" | "gzdecode" | "str_rot13" | "convert_uudecode" => Some((
                if from_input { "high" } else { "info" },
                "decoding function (common obfuscation sign; check the argument)".into(),
            )),
            "unserialize" => Some((
                if from_input { "high" } else { "medium" },
                "unserialize() (PHP object injection when the data can come from users; maybe_unserialize/json_decode preferred)".into(),
            )),
            "extract" => Some((if from_input { "high" } else { "low" }, "extract() creates variables from an array".into())),
            "call_user_func" | "call_user_func_array" if from_input => Some(("high", "callable taken from request input".into())),
            "move_uploaded_file" => Some(("medium", "direct file upload handling (check type/size/path validation)".into())),
            "preg_replace" => {
                let pat = args.first().and_then(|x| literal(*x, self.src)).unwrap_or_default();
                let mods = pat.chars().next().filter(|c| !c.is_alphanumeric() && !c.is_whitespace()).and_then(|d| {
                    let end = if d == '(' { ')' } else if d == '{' { '}' } else if d == '[' { ']' } else { d };
                    pat.rfind(end).map(|i| pat[i + 1..].to_string())
                });
                if mods.map(|m| m.contains('e')).unwrap_or(false) {
                    Some(("high", "preg_replace with /e modifier evaluates code".into()))
                } else {
                    None
                }
            }
            "wp_redirect" | "wp_safe_redirect" if from_input => Some(("medium", "redirect target taken from request input".into())),
            "file_put_contents" | "unlink" if args.iter().any(|x| SUPERGLOBALS.iter().any(|s| self.t(*x).contains(s))) => {
                Some(("high", "file write/delete with request input in the arguments".into()))
            }
            _ => None,
        };
        if let Some((sev, note)) = danger {
            let v = json!({ "fn": name, "severity": sev, "note": note, "arg": short(&first, 80) });
            self.item("dangerous", n, v);
        }
    }

    fn meta_access(&mut self, kind: &'static str, op: &'static str, key: Option<Node>, val: Option<Node>, call: Node) {
        let (k, dynamic) = match key {
            Some(x) => {
                let p = pattern(x, self.src);
                (p.text, !p.stat)
            }
            None => ("*".to_string(), false),
        };
        let ev: Vec<&str> = if op == "get" {
            read_evidence(call, self.src)
        } else {
            val.map(|v| write_evidence(v, self.src)).unwrap_or_default()
        };
        if op != "get" {
            self.cur_fn().writes.insert(format!("{}_meta:{}", kind, op));
        }
        let v = json!({ "object": kind, "op": op, "key": k, "dynamic": dynamic, "evidence": ev });
        self.item("meta_keys", call, v);
    }

    fn option_access(&mut self, op: &'static str, key: Option<Node>, ev: Vec<&'static str>, default: Option<Value>, autoload: Option<Value>, call: Node) {
        let Some(key) = key else { return };
        let p = pattern(key, self.src);
        let mut m = Map::new();
        m.insert("op".into(), json!(op));
        m.insert("key".into(), json!(p.text));
        m.insert("dynamic".into(), json!(!p.stat));
        m.insert("evidence".into(), json!(ev));
        if let Some(d) = default {
            m.insert("default".into(), d);
        }
        if let Some(a) = autoload {
            m.insert("autoload".into(), a);
        }
        self.item("options", call, Value::Object(m));
    }

    fn external(&mut self, n: Node, fname: &str, url: Option<Node>) {
        let p = url.map(|u| {
            let u = self.node_or_resolved(u);
            pattern(u, self.src)
        });
        let host = p.as_ref().and_then(|p| host_of(&p.text));
        let v = json!({ "fn": fname, "url": p.as_ref().map(|p| short(&p.text, 160)), "host": host });
        self.item("external_calls", n, v);
    }

    fn on_rest(&mut self, n: Node, args: &[Node]) {
        let ns = args.first().map(|x| pattern(*x, self.src).text);
        let route = args.get(1).map(|x| pattern(*x, self.src).text);
        let mut endpoints = Vec::new();
        if let Some(cfg) = args.get(2) {
            let cfg = self.node_or_resolved(*cfg);
            let single = array_get(cfg, self.src, "methods").is_some() || array_get(cfg, self.src, "callback").is_some();
            let list: Vec<Node> = if single {
                vec![cfg]
            } else {
                array_entries(cfg, self.src).into_iter().filter(|(k, v)| k.is_none() && is_array(*v)).map(|(_, v)| v).collect()
            };
            for ep in list {
                let methods = array_get(ep, self.src, "methods").map(|x| to_json(x, self.src)).unwrap_or(json!("GET"));
                let cb = array_get(ep, self.src, "callback").map(|x| self.callback(x));
                let perm_node = array_get(ep, self.src, "permission_callback");
                let perm = perm_node.map(|x| self.callback(x));
                let params: Vec<String> = array_get(ep, self.src, "args")
                    .map(|x| self.node_or_resolved(x))
                    .map(|x| array_entries(x, self.src).into_iter().filter_map(|(k, _)| k).collect())
                    .unwrap_or_default();
                endpoints.push(json!({
                    "methods": methods,
                    "callback": cb,
                    "permission_callback": perm,
                    "permission_missing": perm_node.is_none(),
                    "public": perm.as_deref() == Some("__return_true") || perm_node.map(|p| self.always_true(p)).unwrap_or(false),
                    "args": params,
                }));
            }
            if endpoints.is_empty() {
                endpoints.push(json!({ "unparsed": short(&self.t(cfg), 200) }));
            }
        }
        let v = json!({ "namespace": ns, "route": route, "endpoints": endpoints });
        self.item("rest", n, v);
    }

    /// `function () { return true; }` / `fn() => true` used as a permission callback
    fn always_true(&self, n: Node) -> bool {
        let n = strip_parens(n);
        if !matches!(n.kind(), "anonymous_function" | "arrow_function") {
            return false;
        }
        let body = n.child_by_field_name("body").map(|b| self.t(b)).unwrap_or_default();
        let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
        compact == "{returntrue;}" || compact == "true"
    }

    // ---------------------------------------------------------------- method calls

    fn on_member_call(&mut self, n: Node) {
        let obj = n.child_by_field_name("object").map(|o| self.t(o)).unwrap_or_default();
        let method = n.child_by_field_name("name").map(|o| self.t(o)).unwrap_or_default();
        let ml = method.to_ascii_lowercase();
        let cls = self.cur_class();
        let call = match (&cls, obj.as_str()) {
            (Some(c), "$this") => CallRef::Own { class: c.clone(), method: ml.clone() },
            _ => CallRef::Unknown { method: ml.clone() },
        };
        self.cur_fn().calls.push(call);
        let args = call_args(n);
        let is_wpdb = obj == "$wpdb" || obj == "$this->wpdb" || obj.contains("['wpdb']") || obj.contains("[\"wpdb\"]");
        if is_wpdb {
            self.on_wpdb(n, &ml, &args);
            return;
        }
        match ml.as_str() {
            "get_meta" | "update_meta_data" | "add_meta_data" | "delete_meta_data" | "delete_meta_data_value" => {
                let op: &'static str = match ml.as_str() {
                    "get_meta" => "get",
                    "update_meta_data" => "update",
                    "add_meta_data" => "add",
                    _ => "delete",
                };
                let val = if op == "update" || op == "add" { args.get(1).copied() } else { None };
                if !args.is_empty() {
                    self.meta_access("wc_object", op, args.first().copied(), val, n);
                }
            }
            "add_setting" | "add_control" | "add_section" | "add_panel" if obj == "$wp_customize" => {
                let v = json!({ "kind": format!("customizer_{}", ml.trim_start_matches("add_")), "id": args.first().map(|x| pattern(*x, self.src).text), "args": args.get(1).map(|x| self.val(*x)) });
                self.item("theme", n, v);
            }
            "add_cap" | "remove_cap" => {
                let v = json!({ "fn": ml, "on": short(&obj, 40), "cap": args.first().map(|x| pattern(*x, self.src).text) });
                self.item("roles_caps", n, v);
            }
            _ => {}
        }
    }

    fn on_wpdb(&mut self, n: Node, method: &str, args: &[Node]) {
        self.count(format!("wpdb:{}", method));
        match method {
            "query" | "get_results" | "get_row" | "get_var" | "get_col" => {
                let Some(q) = args.first().copied() else { return };
                let (kind, pat, raw_parts) = self.classify_sql(q, 0);
                let tables = sql::tables_in(&pat);
                let upper = pat.trim_start().to_ascii_uppercase();
                let write = ["INSERT", "UPDATE", "DELETE", "REPLACE", "DROP", "ALTER", "CREATE", "TRUNCATE"].iter().any(|w| upper.starts_with(w));
                if write || method == "query" {
                    self.cur_fn().writes.insert(format!("wpdb:{}", method));
                }
                let v = json!({ "method": method, "sql_kind": kind, "write": write, "tables": tables, "sql": short(&pat, 300), "raw_parts": raw_parts });
                self.item("db_queries", n, v);
            }
            "insert" | "update" | "delete" | "replace" => {
                self.cur_fn().writes.insert(format!("wpdb:{}", method));
                let table = args.first().map(|x| sql::normalize_table(&pattern(self.node_or_resolved(*x), self.src).text));
                let data = args.get(1).map(|x| self.val(*x));
                let cols: Vec<String> = match &data {
                    Some(Value::Object(m)) => m.keys().filter(|k| !k.starts_with('_')).cloned().collect(),
                    _ => Vec::new(),
                };
                let v = json!({ "method": method, "sql_kind": "builder", "write": true, "tables": table.into_iter().collect::<Vec<_>>(), "columns": cols });
                self.item("db_queries", n, v);
            }
            "prepare" => {
                // A prepare() whose format string is itself built from variables is still injectable.
                // nested in $wpdb->get_*( $wpdb->prepare(...) ) or assigned to a variable:
                // the executing call reports it, so only stand-alone prepares are recorded here
                let nested = n.parent().map(|p| p.kind() == "argument" || p.kind() == "assignment_expression").unwrap_or(false);
                if let Some(q) = args.first().filter(|_| !nested) {
                    let (_, pat, raw) = self.classify_sql(*q, 0);
                    if !raw.is_empty() {
                        let v = json!({ "method": "prepare", "sql_kind": "prepare_with_interpolation", "write": false, "tables": sql::tables_in(&pat), "sql": short(&pat, 300), "raw_parts": raw });
                        self.item("db_queries", n, v);
                    }
                }
            }
            _ => {}
        }
    }

    /// Classifies the SQL argument: (kind, pattern, raw dynamic parts).
    fn classify_sql(&self, q: Node, depth: usize) -> (String, String, Vec<String>) {
        let q = strip_parens(q);
        if q.kind() == "member_call_expression" {
            let m = q.child_by_field_name("name").map(|x| self.t(x)).unwrap_or_default();
            if m.eq_ignore_ascii_case("prepare") {
                let inner = call_args(q).first().map(|f| self.classify_sql(*f, depth + 1));
                return match inner {
                    Some((_, pat, raw)) if !raw.is_empty() => ("prepared_with_interpolation".into(), pat, raw),
                    Some((_, pat, _)) => ("prepared".into(), pat, Vec::new()),
                    None => ("prepared".into(), String::new(), Vec::new()),
                };
            }
        }
        if q.kind() == "variable_name" {
            if depth < 3 {
                if let Some(rhs) = resolve_var(q, self.src) {
                    let (k, p, r) = self.classify_sql(rhs, depth + 1);
                    return (k, p, r);
                }
            }
            return ("variable_unresolved".into(), self.t(q), vec![self.t(q)]);
        }
        let p = pattern(q, self.src);
        if p.stat {
            return ("static".into(), p.text, Vec::new());
        }
        let mut parts = Vec::new();
        dynamic_parts(q, self.src, &mut parts, 0);
        let mut raw = Vec::new();
        let mut kinds: Vec<&str> = Vec::new();
        for part in parts {
            let t = text(part, self.src).trim().trim_start_matches('{').trim_end_matches('}').to_string();
            let k = if t.starts_with("$wpdb->") {
                "table"
            } else if t.starts_with("$this->") && !t.contains('(') && !t.contains('[') {
                "property"
            } else if part.kind() == "name" || part.kind() == "class_constant_access_expression" {
                "constant"
            } else if part.kind() == "cast_expression" {
                "casted"
            } else if part.kind() == "function_call_expression" {
                match func_name(part, self.src).as_deref() {
                    Some("intval") | Some("absint") | Some("floatval") | Some("esc_sql") | Some("wc_format_decimal") => "casted",
                    _ => "raw",
                }
            } else if part.kind() == "variable_name" {
                // a local variable: look at its last assignment
                match resolve_var(part, self.src) {
                    Some(rhs) => {
                        let rt = self.t(rhs);
                        let rl = rt.to_ascii_lowercase();
                        if pattern(rhs, self.src).stat {
                            "constant"
                        } else if rt.contains("$wpdb->") || rl.contains("table_name(") || rl.contains("get_table(") {
                            "table"
                        } else if rl.contains("array_fill") && (rt.contains("%d") || rt.contains("%s") || rt.contains("%f")) {
                            "placeholders"
                        } else if rl.starts_with("intval") || rl.starts_with("absint") || rl.starts_with("(int)") || rl.starts_with("esc_sql") || rl.contains("array_map( 'intval'") || rl.contains("array_map('intval'") || rl.contains("array_map( 'absint'") {
                            "casted"
                        } else {
                            "raw"
                        }
                    }
                    None => "raw",
                }
            } else {
                "raw"
            };
            // table names from class properties are not counted as raw input
            if k == "raw" {
                // show where a raw variable comes from (request input is what makes it exploitable)
                let origin = if part.kind() == "variable_name" { resolve_var(part, self.src).map(|r| short(&self.t(r), 60)) } else { None };
                raw.push(match origin {
                    Some(o) => format!("{} = {}", short(&t, 60), o),
                    None => short(&t, 60),
                });
            }
            kinds.push(k);
        }
        let kind = if kinds.contains(&"raw") {
            "raw_interpolated"
        } else if kinds.contains(&"property") {
            "interpolated_property"
        } else {
            "interpolated_safe"
        };
        (kind.into(), p.text, raw)
    }

    // ---------------------------------------------------------------- static calls / new

    fn on_static_call(&mut self, n: Node) {
        let scope = n.child_by_field_name("scope").map(|x| self.t(x)).unwrap_or_default();
        let method = n.child_by_field_name("name").map(|x| self.t(x)).unwrap_or_default().to_ascii_lowercase();
        let cls = self.cur_class().unwrap_or_else(|| "?".into());
        let call = match scope.to_ascii_lowercase().as_str() {
            "self" | "static" => CallRef::Own { class: cls.clone(), method: method.clone() },
            "parent" => CallRef::Parent { class: cls.clone(), method: method.clone() },
            _ => {
                let c = scope.trim_start_matches('\\').rsplit('\\').next().unwrap_or("").to_string();
                if c.starts_with("WC_") || scope.contains("Automattic\\WooCommerce") {
                    self.count(format!("wcclass:{}", c));
                }
                CallRef::Static { class: c, method: method.clone() }
            }
        };
        self.cur_fn().calls.push(call);
        if scope.eq_ignore_ascii_case("parent") && method == "__construct" {
            if let Some(i) = self.class_stack.last().copied() {
                let args: Vec<Value> = call_args(n).into_iter().map(|a| to_json(a, self.src)).collect();
                self.ff.classes[i].parent_ctor = Some(args);
            }
        }
    }

    fn on_new(&mut self, n: Node) {
        let mut c = n.walk();
        let name = n
            .named_children(&mut c)
            .find(|k| k.kind() == "name" || k.kind() == "qualified_name")
            .map(|k| self.t(k).trim_start_matches('\\').rsplit('\\').next().unwrap_or("").to_string());
        if let Some(cls) = name {
            if cls.starts_with("WC_") {
                self.count(format!("wcclass:{}", cls));
            }
            if cls == "SoapClient" {
                let args = call_args(n);
                self.external(n, "new SoapClient", args.first().copied());
            }
            self.count(format!("new:{}", cls));
            self.cur_fn().calls.push(CallRef::New { class: cls });
        }
    }

    // ---------------------------------------------------------------- other nodes

    fn on_variable(&mut self, n: Node) {
        let t = self.t(n);
        if !SUPERGLOBALS.contains(&t.as_str()) {
            return;
        }
        let key = match n.parent() {
            Some(p) if p.kind() == "subscript_expression" && p.named_child(0).map(|c| c.id()) == Some(n.id()) => {
                p.named_child(1).map(|k| pattern(k, self.src).text).unwrap_or_else(|| "*".into())
            }
            _ => "*".into(),
        };
        let entry = format!("{}[{}]", t, key);
        self.count(format!("sg:{}", entry));
        if t != "$_SERVER" {
            self.cur_fn().superglobals.insert(entry);
        }
    }

    /// `$atts['key']` on the first parameter: attribute names of shortcodes that skip shortcode_atts()
    fn on_subscript(&mut self, n: Node) {
        let (Some(obj), Some(idx)) = (n.named_child(0), n.named_child(1)) else { return };
        if obj.kind() != "variable_name" {
            return;
        }
        // `$atts['x'] = ...` writes a key, it is not an attribute
        if let Some(p) = n.parent() {
            if p.kind() == "assignment_expression" && p.child_by_field_name("left").map(|l| l.id()) == Some(n.id()) {
                return;
            }
        }
        let name = self.t(obj);
        let Some(key) = literal(idx, self.src) else { return };
        let f = self.cur_fn();
        if f.first_param.as_deref() == Some(name.as_str()) && f.param_keys.len() < 100 {
            f.param_keys.insert(key);
        }
    }

    fn on_string(&mut self, n: Node) {
        let raw = self.t(n);
        for host in hosts_in(&raw) {
            self.count(format!("host:{}", host));
            self.item("url_strings", n, json!({ "host": host }));
        }
        if raw.to_ascii_lowercase().contains("create table") {
            // climb to the whole concatenation
            let mut top = n;
            while let Some(p) = top.parent() {
                let concat = p.kind() == "binary_expression" && p.child_by_field_name("operator").map(|o| self.t(o)) == Some(".".into());
                if concat || p.kind() == "parenthesized_expression" {
                    top = p;
                } else {
                    break;
                }
            }
            if self.seen_sql.insert(top.id()) {
                let pat = pattern(top, self.src).text;
                for mut t in sql::parse_create_tables(&pat) {
                    if let Value::Object(ref mut m) = t {
                        m.insert("sql".into(), Value::String(short(&pat, 400)));
                    }
                    self.item("tables", top, t);
                }
            }
        }
    }

    fn on_array(&mut self, n: Node) {
        let entries = array_entries(n, self.src);
        let has = |k: &str| entries.iter().any(|(key, _)| key.as_deref() == Some(k));
        if has("interval") && has("display") {
            let name = n.parent().and_then(|p| match p.kind() {
                "assignment_expression" => p.child_by_field_name("left").filter(|l| l.kind() == "subscript_expression").and_then(|l| l.named_child(1)).map(|k| pattern(k, self.src).text),
                "array_element_initializer" => p.named_child(0).filter(|k| k.id() != n.id()).map(|k| pattern(k, self.src).text),
                _ => None,
            });
            let v = json!({ "name": name, "interval": array_get(n, self.src, "interval").map(|x| to_json(x, self.src)), "display": array_get(n, self.src, "display").map(|x| pattern(x, self.src).text) });
            self.item("cron_intervals", n, v);
        }
        if has("id") && has("type") {
            let ty = array_get(n, self.src, "type").and_then(|x| literal(x, self.src));
            let id = array_get(n, self.src, "id").map(|x| pattern(x, self.src));
            if let (Some(ty), Some(id)) = (ty, id) {
                if WC_SETTING_TYPES.contains(&ty.as_str()) && id.stat && !id.text.is_empty() {
                    let title = array_get(n, self.src, "title").or_else(|| array_get(n, self.src, "name")).and_then(|x| literal(x, self.src));
                    let v = json!({ "id": id.text, "type": ty, "title": title, "default": array_get(n, self.src, "default").map(|x| to_json(x, self.src)), "options": array_get(n, self.src, "options").map(|x| short(&self.t(x), 200)) });
                    self.item("settings_fields_arrays", n, v);
                }
            }
        }
    }

    fn on_assign(&mut self, n: Node) {
        let Some(i) = self.class_stack.last().copied() else { return };
        let (Some(l), Some(r)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) else { return };
        if l.kind() == "member_access_expression" && l.child_by_field_name("object").map(|o| self.t(o)) == Some("$this".into()) {
            if let Some(prop) = l.child_by_field_name("name").map(|x| self.t(x)) {
                let p = pattern(r, self.src).text;
                let e = self.ff.classes[i].props.entry(prop).or_default();
                if e.len() < 5 && !e.contains(&p) {
                    e.push(p);
                }
            }
        }
    }

    fn on_property(&mut self, n: Node) {
        let Some(i) = self.class_stack.last().copied() else { return };
        let mut c = n.walk();
        for el in n.named_children(&mut c) {
            if el.kind() != "property_element" {
                continue;
            }
            let mut c2 = el.walk();
            let kids: Vec<Node> = el.named_children(&mut c2).collect();
            let Some(name) = kids.first().and_then(|k| var_name(*k, self.src)) else { continue };
            let default = kids.get(1).map(|d| {
                let d = if d.kind() == "property_initializer" { d.named_child(0).unwrap_or(*d) } else { *d };
                pattern(d, self.src).text
            });
            if let Some(d) = default {
                self.ff.classes[i].props.entry(name).or_default().insert(0, d);
            }
        }
    }

    fn on_include(&mut self, n: Node) {
        let Some(arg) = n.named_child(0) else { return };
        let p = pattern(arg, self.src);
        if SUPERGLOBALS.iter().any(|s| p.text.contains(s)) {
            let v = json!({ "fn": n.kind().trim_end_matches("_expression"), "severity": "high", "note": "include path built from request input", "arg": short(&p.text, 80) });
            self.item("dangerous", n, v);
        } else {
            self.count("include".into());
        }
    }
}

fn meta_kind(fname: &str) -> &'static str {
    if fname.contains("_post_") {
        "post"
    } else if fname.contains("_user_") {
        "user"
    } else if fname.contains("_term_") {
        "term"
    } else if fname.contains("_comment_") {
        "comment"
    } else {
        "other"
    }
}

/// Leaves of a concatenation / interpolated string that are not literals.
fn dynamic_parts<'t>(n: Node<'t>, src: &[u8], out: &mut Vec<Node<'t>>, depth: usize) {
    let n = strip_parens(n);
    if depth > 200 {
        out.push(n);
        return;
    }
    match n.kind() {
        "string" | "integer" | "float" | "string_content" | "escape_sequence" | "nowdoc" => {}
        "binary_expression" if n.child_by_field_name("operator").map(|o| text(o, src) == ".").unwrap_or(false) => {
            if let Some(l) = n.child_by_field_name("left") {
                dynamic_parts(l, src, out, depth + 1);
            }
            if let Some(r) = n.child_by_field_name("right") {
                dynamic_parts(r, src, out, depth + 1);
            }
        }
        "encapsed_string" | "heredoc" | "heredoc_body" => {
            let mut c = n.walk();
            for k in n.named_children(&mut c) {
                if !matches!(k.kind(), "string_content" | "escape_sequence" | "heredoc_start" | "heredoc_end" | "string_value") {
                    if k.kind() == "heredoc_body" {
                        dynamic_parts(k, src, out, depth + 1);
                    } else {
                        out.push(k);
                    }
                }
            }
        }
        "function_call_expression" if crate::php::literal(n, src).is_some() => {}
        _ => out.push(n),
    }
}

/// Host part of an URL pattern (`https://api.x.com/v1` -> `api.x.com`).
pub fn host_of(url: &str) -> Option<String> {
    let i = url.find("://")?;
    let rest = &url[i + 3..];
    let end = rest.find(['/', ':', '?', '#', '\'', '"', ' ', '{', '}', '\\', ')', '<', '>']).unwrap_or(rest.len());
    let h = rest[..end].trim().to_ascii_lowercase();
    if h.is_empty() || !h.contains('.') {
        None
    } else {
        Some(h)
    }
}

fn hosts_in(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find("http") {
        let tail = &rest[i..];
        if tail.starts_with("http://") || tail.starts_with("https://") {
            if let Some(h) = host_of(tail) {
                if !out.contains(&h) {
                    out.push(h);
                }
            }
        }
        rest = &rest[i + 4..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://api.example.com/v1?x=1"), Some("api.example.com".into()));
        assert_eq!(host_of("{$url}"), None);
        assert_eq!(hosts_in("see http://a.org/x and https://b.net"), vec!["a.org".to_string(), "b.net".to_string()]);
    }
}
