//! Cross-file assembly: resolves callbacks and calls against the plugin's own symbols,
//! aggregates keys, computes security signals and builds the final JSON map.

use crate::facts::{CallRef, ClassFacts, FileFacts, FnFacts};
use crate::sql;
use crate::types::guess;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub struct Extra {
    pub kind: String,
    pub main_file: Option<String>,
    pub header: Map<String, Value>,
    pub readme: Map<String, Value>,
    pub files: Vec<(String, u64)>,
    pub skipped: Vec<(String, String)>,
    pub block_json: Vec<(String, Value)>,
    pub input: String,
}

struct Index {
    fns: BTreeMap<String, FnFacts>,
    fn_lc: HashMap<String, String>,
    classes: HashMap<String, ClassFacts>,
    method_owners: HashMap<String, Vec<String>>,
}

impl Index {
    fn resolve_method(&self, class: &str, method: &str, depth: usize) -> Option<String> {
        if depth > 12 {
            return None;
        }
        let key = format!("{}::{}", class, method).to_ascii_lowercase();
        if let Some(k) = self.fn_lc.get(&key) {
            return Some(k.clone());
        }
        let parent = self.classes.get(&class.to_ascii_lowercase())?.extends.clone()?;
        self.resolve_method(&parent, method, depth + 1)
    }

    fn unique_owner(&self, method: &str) -> Option<String> {
        match self.method_owners.get(&method.to_ascii_lowercase()) {
            Some(v) if v.len() == 1 => Some(v[0].clone()),
            _ => None,
        }
    }

    /// (certain, guessed-by-unique-method-name)
    fn resolve(&self, c: &CallRef) -> (Option<String>, Option<String>) {
        match c {
            CallRef::Func(n) => (self.fn_lc.get(n).cloned(), None),
            CallRef::Own { class, method } => match self.resolve_method(class, method, 0) {
                Some(k) => (Some(k), None),
                None => (None, self.unique_owner(method)),
            },
            CallRef::Parent { class, method } => {
                let parent = self.classes.get(&class.to_ascii_lowercase()).and_then(|c| c.extends.clone());
                (parent.and_then(|p| self.resolve_method(&p, method, 0)), None)
            }
            CallRef::Static { class, method } => (self.resolve_method(class, method, 0), None),
            CallRef::Unknown { method } => (None, self.unique_owner(method)),
            CallRef::New { class } => (self.resolve_method(class, "__construct", 0), None),
            CallRef::Closure(k) => (Some(k.clone()), None),
        }
    }

    fn resolve_callback(&self, cb: &str) -> Option<String> {
        if cb.starts_with("{closure}") {
            return self.fns.contains_key(cb).then(|| cb.to_string());
        }
        if let Some(m) = cb.strip_prefix("?->") {
            return self.unique_owner(m);
        }
        if let Some((c, m)) = cb.split_once("::") {
            return self.resolve_method(c, m, 0);
        }
        self.fn_lc.get(&cb.to_ascii_lowercase()).cloned()
    }

    fn extends_chain(&self, class: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = class.to_string();
        for _ in 0..12 {
            let Some(p) = self.classes.get(&cur.to_ascii_lowercase()).and_then(|c| c.extends.clone()) else { break };
            out.push(p.clone());
            cur = p;
        }
        out
    }
}

fn s<'v>(v: &'v Value, k: &str) -> &'v str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

fn push_loc(list: &mut Vec<Value>, loc: &Value, max: usize) {
    if list.len() < max && !list.contains(loc) {
        list.push(loc.clone());
    }
}

const WIDGET_METHODS: [&str; 3] = ["widget", "form", "update"];

const KNOWN_PLUGINS: &[(&str, &[&str])] = &[
    // name, signatures: "fn:" function prefix, "class:" class name prefix, "hook:" hook prefix, "const:" constant
    // class:X matches X exactly; class:X_ or class:X\ matches a prefix
    ("WooCommerce", &["class:WooCommerce", "fn:wc", "fn:wc_", "hook:woocommerce_", "class:WC_", "const:WC_VERSION"]),
    ("WPML", &["fn:icl_", "hook:wpml_", "const:ICL_SITEPRESS_VERSION", "class:SitePress", "const:ICL_LANGUAGE_CODE"]),
    ("Polylang", &["fn:pll_", "const:POLYLANG_VERSION", "class:Polylang"]),
    ("Elementor", &["class:Elementor\\", "class:Elementor", "hook:elementor/", "const:ELEMENTOR_VERSION"]),
    ("Advanced Custom Fields", &["fn:get_field", "fn:acf_", "class:ACF", "class:acf"]),
    ("WooCommerce Subscriptions", &["class:WC_Subscriptions", "class:WC_Subscriptions_", "fn:wcs_", "hook:woocommerce_subscription"]),
    ("WooCommerce Bookings", &["class:WC_Bookings", "class:WC_Product_Booking"]),
    ("WooCommerce Product Bundles", &["class:WC_Bundles", "class:WC_PB_"]),
    ("WooCommerce Composite Products", &["class:WC_Composite_Products", "class:WC_CP_"]),
    ("SUMO Subscriptions", &["class:SUMOSubscriptions", "fn:sumo_", "const:SUMO_SUBSCRIPTIONS_PLUGIN_FILE"]),
    ("Yoast SEO", &["class:WPSEO_Options", "class:WPSEO_Meta", "const:WPSEO_VERSION", "hook:wpseo_"]),
    ("Freemius", &["fn:fs_dynamic_init", "class:Freemius"]),
    ("Action Scheduler", &["fn:as_schedule_", "fn:as_enqueue_", "class:ActionScheduler"]),
    ("Dokan", &["fn:dokan", "class:WeDevs_Dokan"]),
    ("WCFM", &["class:WCFM", "fn:wcfm_"]),
    ("Gravity Forms", &["class:GFForms", "class:GFAPI"]),
    ("Contact Form 7", &["class:WPCF7", "fn:wpcf7_"]),
    ("Jetpack", &["class:Jetpack", "class:Jetpack_"]),
    ("WooCommerce Payments", &["class:WC_Payments", "class:WC_Payments_", "class:WCPay\\"]),
    ("WooCommerce Blocks / HPOS", &["class:Automattic\\WooCommerce", "class:OrderUtil", "class:FeaturesUtil"]),
];

pub fn assemble(files: Vec<FileFacts>, extra: Extra) -> Value {
    // ------------------------------------------------------------ index
    let mut idx = Index { fns: BTreeMap::new(), fn_lc: HashMap::new(), classes: HashMap::new(), method_owners: HashMap::new() };
    let mut duplicates: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut items: BTreeMap<&'static str, Vec<Value>> = BTreeMap::new();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut parse_errors = Vec::new();
    let mut php_lines = 0usize;
    for f in files {
        php_lines += f.lines;
        if let Some(e) = f.parse_error {
            parse_errors.push(e);
        }
        for (k, v) in f.counts {
            *counts.entry(k).or_insert(0) += v;
        }
        for (sec, v) in f.items {
            items.entry(sec).or_default().push(v);
        }
        for c in f.classes {
            let lc = c.name.to_ascii_lowercase();
            if let Some(prev) = idx.classes.get_mut(&lc) {
                duplicates.entry(c.name.clone()).or_default().push(format!("{}:{}", c.file, c.line));
                for (p, v) in c.props {
                    prev.props.entry(p).or_default().extend(v);
                }
            } else {
                idx.classes.insert(lc, c);
            }
        }
        for func in f.functions {
            let lc = func.key.to_ascii_lowercase();
            if let Some(m) = func.key.split_once("::").map(|(_, m)| m.to_ascii_lowercase()) {
                let owner = idx.method_owners.entry(m).or_default();
                if !owner.contains(&func.key) {
                    owner.push(func.key.clone());
                }
            }
            if let Some(existing) = idx.fn_lc.get(&lc).cloned() {
                // conditional re-declarations: merge facts into the first one
                duplicates.entry(func.key.clone()).or_default().push(format!("{}:{}", func.file, func.line));
                if let Some(e) = idx.fns.get_mut(&existing) {
                    e.calls.extend(func.calls);
                    e.nonce |= func.nonce;
                    e.cap |= func.cap;
                    e.superglobals.extend(func.superglobals);
                    e.writes.extend(func.writes);
                    e.param_keys.extend(func.param_keys);
                }
            } else {
                idx.fn_lc.insert(lc, func.key.clone());
                idx.fns.insert(func.key.clone(), func);
            }
        }
    }
    let take = |items: &mut BTreeMap<&'static str, Vec<Value>>, k: &str| items.remove(k).unwrap_or_default();

    // ------------------------------------------------------------ call graph
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut guessed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut callers: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (k, f) in &idx.fns {
        for c in &f.calls {
            let (certain, guess_k) = idx.resolve(c);
            if let Some(t) = certain {
                if &t != k {
                    callers.entry(t.clone()).or_default().insert(k.clone());
                    edges.entry(k.clone()).or_default().insert(t);
                }
            } else if let Some(t) = guess_k {
                if &t != k {
                    callers.entry(t.clone()).or_default().insert(k.clone());
                    guessed.entry(k.clone()).or_default().insert(t);
                }
            }
        }
    }

    // hook -> callback edges
    let mut hooks_registered = take(&mut items, "hooks_registered");
    let mut fn_hooks: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut hook_edges = Vec::new();
    let defined_hooks: BTreeSet<String> = items.get("hooks_defined").map(|v| v.iter().map(|h| s(h, "hook").to_string()).collect()).unwrap_or_default();
    for h in hooks_registered.iter_mut() {
        let cb = s(h, "callback").to_string();
        let resolved = idx.resolve_callback(&cb);
        if let Some(r) = &resolved {
            fn_hooks.entry(r.clone()).or_default().insert(s(h, "hook").to_string());
        }
        let hook = s(h, "hook").to_string();
        let origin = if defined_hooks.contains(&hook) {
            "plugin"
        } else if hook.starts_with("woocommerce_") || hook.starts_with("wc_") || hook.starts_with("woocommerce/") {
            "woocommerce"
        } else if hook.starts_with("wp_ajax_") || hook.starts_with("admin_post_") {
            "wordpress (ajax/admin-post)"
        } else {
            "wordpress or other plugin"
        };
        if let Value::Object(m) = h {
            m.insert("callback_resolved".into(), json!(resolved));
            m.insert("origin".into(), json!(origin));
        }
        hook_edges.push(json!({ "hook": hook, "type": s(h, "type"), "callback": cb, "resolved": resolved }));
    }

    // entry hooks of each function (backwards over callers)
    let entry_hooks = |key: &str| -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut out = BTreeSet::new();
        let mut q = VecDeque::new();
        q.push_back((key.to_string(), 0usize));
        while let Some((k, d)) = q.pop_front() {
            if !seen.insert(k.clone()) || seen.len() > 3000 {
                continue;
            }
            if let Some(hs) = fn_hooks.get(&k) {
                out.extend(hs.iter().cloned());
            }
            if d < 6 {
                if let Some(cs) = callers.get(&k) {
                    for c in cs {
                        q.push_back((c.clone(), d + 1));
                    }
                }
            }
        }
        out.into_iter().collect()
    };

    // forward reachability for security signals (depth 3)
    let reach = |key: &str, pred: &dyn Fn(&FnFacts) -> bool| -> Option<String> {
        let mut seen = BTreeSet::new();
        let mut q = VecDeque::new();
        q.push_back((key.to_string(), 0usize));
        while let Some((k, d)) = q.pop_front() {
            if !seen.insert(k.clone()) {
                continue;
            }
            if let Some(f) = idx.fns.get(&k) {
                if pred(f) {
                    return Some(if k == key { "direct".to_string() } else { format!("via {}", k) });
                }
            }
            if d < 3 {
                for t in edges.get(&k).into_iter().flatten().chain(guessed.get(&k).into_iter().flatten()) {
                    q.push_back((t.clone(), d + 1));
                }
            }
        }
        None
    };
    let collect_inputs = |key: &str| -> (Vec<String>, Vec<String>) {
        let mut seen = BTreeSet::new();
        let mut q = VecDeque::new();
        let mut inputs = BTreeSet::new();
        let mut writes = BTreeSet::new();
        q.push_back((key.to_string(), 0usize));
        while let Some((k, d)) = q.pop_front() {
            if !seen.insert(k.clone()) {
                continue;
            }
            if let Some(f) = idx.fns.get(&k) {
                inputs.extend(f.superglobals.iter().cloned());
                writes.extend(f.writes.iter().cloned());
            }
            if d < 2 {
                for t in edges.get(&k).into_iter().flatten().chain(guessed.get(&k).into_iter().flatten()) {
                    q.push_back((t.clone(), d + 1));
                }
            }
        }
        (inputs.into_iter().take(30).collect(), writes.into_iter().collect())
    };

    let mut findings: Vec<Value> = Vec::new();

    // ------------------------------------------------------------ ajax / admin-post
    let mut ajax: BTreeMap<String, Value> = BTreeMap::new();
    let mut admin_post: BTreeMap<String, Value> = BTreeMap::new();
    for h in &hooks_registered {
        let hook = s(h, "hook");
        let (target, action, nopriv) = if let Some(a) = hook.strip_prefix("wp_ajax_nopriv_") {
            (&mut ajax, a, true)
        } else if let Some(a) = hook.strip_prefix("wp_ajax_") {
            (&mut ajax, a, false)
        } else if let Some(a) = hook.strip_prefix("admin_post_nopriv_") {
            (&mut admin_post, a, true)
        } else if let Some(a) = hook.strip_prefix("admin_post_") {
            (&mut admin_post, a, false)
        } else {
            continue;
        };
        let cb = s(h, "callback").to_string();
        let resolved = h.get("callback_resolved").and_then(|x| x.as_str()).map(|x| x.to_string());
        let (nonce, cap, inputs, writes) = match &resolved {
            Some(r) => {
                let (i, w) = collect_inputs(r);
                (reach(r, &|f| f.nonce), reach(r, &|f| f.cap), i, w)
            }
            None => (None, None, Vec::new(), Vec::new()),
        };
        let e = target.entry(action.to_string()).or_insert_with(|| {
            json!({ "action": action, "logged_in": false, "nopriv": false, "callback": cb, "callback_resolved": resolved,
                    "nonce_check": nonce.clone().unwrap_or_else(|| if resolved.is_some() { "none".into() } else { "unknown (callback not resolved)".into() }),
                    "capability_check": cap.clone().unwrap_or_else(|| if resolved.is_some() { "none".into() } else { "unknown (callback not resolved)".into() }),
                    "reads_input": inputs, "writes": writes, "locs": [] })
        });
        if let Value::Object(m) = e {
            if nopriv {
                m.insert("nopriv".into(), json!(true));
            } else {
                m.insert("logged_in".into(), json!(true));
            }
            if let Some(Value::Array(l)) = m.get_mut("locs") {
                l.push(h["loc"].clone());
            }
        }
    }
    for (name, kind) in [("ajax", &ajax), ("admin_post", &admin_post)] {
        for (action, e) in kind {
            let nonce = s(e, "nonce_check");
            let cap = s(e, "capability_check");
            let nopriv = e["nopriv"].as_bool().unwrap_or(false);
            let writes = e["writes"].as_array().map(|a| !a.is_empty()).unwrap_or(false);
            let loc = e["locs"].get(0).cloned().unwrap_or(Value::Null);
            if action.starts_with("woocommerce_") && !defined_hooks.contains(&format!("wp_ajax_{}", action)) {
                findings.push(json!({ "severity": "info", "kind": format!("{}_on_woocommerce_action", name), "where": action, "loc": loc, "detail": format!("extra handler on WooCommerce's own AJAX action '{}': WooCommerce checks its nonce/capability in its handler; check the priority (a handler that runs first runs before that check)", action) }));
                continue;
            }
            if nonce == "none" {
                let sev = if writes { "high" } else { "medium" };
                findings.push(json!({ "severity": sev, "kind": format!("{}_without_nonce", name), "where": action, "loc": loc, "detail": format!("{} action '{}'{} has no nonce check in its callback (depth 3){}", name, action, if nopriv { " (also for visitors: nopriv)" } else { "" }, if writes { "; it writes state" } else { "" }) }));
            }
            if nopriv {
                findings.push(json!({ "severity": if writes { "high" } else { "info" }, "kind": format!("{}_nopriv", name), "where": action, "loc": loc, "detail": format!("'{}' is callable by anonymous visitors{}", action, if writes { " and writes state" } else { "" }) }));
            }
            if cap == "none" && e["logged_in"].as_bool().unwrap_or(false) && writes {
                findings.push(json!({ "severity": "medium", "kind": format!("{}_without_capability", name), "where": action, "loc": loc, "detail": format!("'{}' writes state but has no current_user_can() check: any logged-in user (customer, subscriber) can call it", action) }));
            }
        }
    }

    // ------------------------------------------------------------ REST
    let mut rest = take(&mut items, "rest");
    for r in rest.iter_mut() {
        let route = format!("{}{}", s(r, "namespace"), s(r, "route"));
        let loc = r["loc"].clone();
        if let Some(Value::Array(eps)) = r.get_mut("endpoints") {
            for ep in eps.iter_mut() {
                let cb = ep.get("callback").and_then(|x| x.as_str()).map(|x| x.to_string());
                let pc = ep.get("permission_callback").and_then(|x| x.as_str()).map(|x| x.to_string());
                let cbr = cb.as_deref().and_then(|c| idx.resolve_callback(c));
                let pcr = pc.as_deref().and_then(|c| idx.resolve_callback(c));
                let cap_in_perm = pcr.as_deref().and_then(|p| reach(p, &|f| f.cap));
                let (inputs, writes) = cbr.as_deref().map(&collect_inputs).unwrap_or_default();
                if let Value::Object(m) = ep {
                    m.insert("callback_resolved".into(), json!(cbr));
                    m.insert("permission_resolved".into(), json!(pcr));
                    m.insert("permission_has_cap_check".into(), json!(cap_in_perm));
                    m.insert("writes".into(), json!(writes));
                    m.insert("reads_superglobals".into(), json!(inputs));
                }
                if ep["permission_missing"].as_bool().unwrap_or(false) {
                    findings.push(json!({ "severity": "medium", "kind": "rest_permission_missing", "where": route, "loc": loc, "detail": "register_rest_route without permission_callback (WP 5.5+ warns; route is public)" }));
                } else if ep["public"].as_bool().unwrap_or(false) {
                    findings.push(json!({ "severity": if !ep["writes"].as_array().map(|a| a.is_empty()).unwrap_or(true) { "high" } else { "info" }, "kind": "rest_public", "where": route, "loc": loc, "detail": "permission_callback is __return_true: public endpoint (check output for personal data)" }));
                }
            }
        }
    }

    // ------------------------------------------------------------ shortcodes
    let atts = take(&mut items, "shortcode_atts");
    let mut shortcodes = take(&mut items, "shortcodes");
    for sc in shortcodes.iter_mut() {
        let tag = s(sc, "tag").to_string();
        let cbr = idx.resolve_callback(s(sc, "callback"));
        let mut near: BTreeSet<String> = BTreeSet::new();
        if let Some(c) = &cbr {
            near.insert(c.clone());
            for t in edges.get(c).into_iter().flatten() {
                near.insert(t.clone());
            }
        }
        let mut attributes = Map::new();
        for a in &atts {
            let by_tag = !tag.is_empty() && s(a, "tag") == tag;
            let by_fn = near.contains(s(a, "in"));
            if by_tag || by_fn {
                if let Some(Value::Object(d)) = a.get("defaults") {
                    for (k, v) in d {
                        if !k.starts_with('_') {
                            attributes.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
        }
        // attributes read directly as $atts['x'] in the callback (no shortcode_atts)
        let mut direct: Vec<String> = Vec::new();
        if let Some(f) = cbr.as_deref().and_then(|c| idx.fns.get(c)) {
            for k in &f.param_keys {
                if !attributes.contains_key(k) {
                    direct.push(k.clone());
                }
            }
        }
        if let Value::Object(m) = sc {
            m.insert("callback_resolved".into(), json!(cbr));
            m.insert("attributes".into(), Value::Object(attributes));
            m.insert("attributes_read_directly".into(), json!(direct));
        }
    }

    // ------------------------------------------------------------ widgets
    let registered_widgets = take(&mut items, "widgets_registered");
    let mut widgets = Vec::new();
    let mut class_list: Vec<&ClassFacts> = idx.classes.values().collect();
    class_list.sort_by(|a, b| (a.file.as_str(), a.line).cmp(&(b.file.as_str(), b.line)));
    for c in &class_list {
        let chain = idx.extends_chain(&c.name);
        if chain.iter().any(|p| p == "WP_Widget") {
            let ctor = c.parent_ctor.clone().unwrap_or_default();
            widgets.push(json!({
                "class": c.name, "loc": format!("{}:{}", c.file, c.line),
                "id_base": ctor.first().map(|v| if v.get("expr").and_then(|e| e.as_str()) == Some("__CLASS__") { json!(c.name) } else { v.clone() }), "name": ctor.get(1), "options": ctor.get(2),
                "registered": registered_widgets.iter().any(|w| s(w, "class").eq_ignore_ascii_case(&c.name)),
                "methods": WIDGET_METHODS.iter().filter(|m| idx.resolve_method(&c.name, m, 0).map(|k| k.starts_with(&c.name)).unwrap_or(false)).collect::<Vec<_>>(),
            }));
        }
    }

    // framework classes the plugin extends (WC gateways, list tables, REST controllers ...)
    let mut framework = Vec::new();
    for c in &class_list {
        if let Some(p) = &c.extends {
            if !idx.classes.contains_key(&p.to_ascii_lowercase()) {
                framework.push(json!({ "class": c.name, "extends": p, "loc": format!("{}:{}", c.file, c.line) }));
            }
        }
        for i in &c.implements {
            if !idx.classes.contains_key(&i.to_ascii_lowercase()) {
                framework.push(json!({ "class": c.name, "implements": i, "loc": format!("{}:{}", c.file, c.line) }));
            }
        }
    }

    // ------------------------------------------------------------ meta keys
    // keys built from class properties (`{$this->settings_key}`) are resolved when the property value is known
    let resolve_keys = |list: Vec<Value>| -> Vec<Value> {
        list.into_iter()
            .map(|mut v| {
                let key = s(&v, "key").to_string();
                if key.contains("{$this->") {
                    let class = v.get("class").and_then(|c| c.as_str()).map(|c| c.to_string());
                    let r = resolve_props(&key, class.as_deref(), &idx);
                    if r != key && !r.contains("{$this->") && has_literal_text(&r) {
                        if let Value::Object(m) = &mut v {
                            m.insert("key_expr".into(), json!(key));
                            m.insert("key".into(), json!(r));
                        }
                    }
                }
                v
            })
            .collect()
    };
    let meta_items = resolve_keys(take(&mut items, "meta_keys"));
    let meta_keys = aggregate_keys(&meta_items, |v| format!("{}\u{1}{}", s(v, "object"), s(v, "key")));
    // ------------------------------------------------------------ options
    let opt_items = resolve_keys(take(&mut items, "options"));
    let options = aggregate_keys(&opt_items, |v| s(v, "key").to_string());

    // ------------------------------------------------------------ transients
    let tr_items = resolve_keys(take(&mut items, "transients"));
    let mut transients: BTreeMap<String, Value> = BTreeMap::new();
    for t in &tr_items {
        let key = t.get("key").and_then(|k| k.as_str()).unwrap_or("?").to_string();
        let e = transients.entry(key.clone()).or_insert_with(|| json!({ "key": key, "dynamic": t["dynamic"], "site": t["site"], "ops": {}, "expirations": [], "locs": [] }));
        let op = s(t, "op").to_string();
        if let Value::Object(m) = e {
            if let Some(Value::Object(ops)) = m.get_mut("ops") {
                let c = ops.get(&op).and_then(|x| x.as_u64()).unwrap_or(0) + 1;
                ops.insert(op, json!(c));
            }
            if let (Some(x), Some(Value::Array(l))) = (t.get("expiration"), m.get_mut("expirations")) {
                if !x.is_null() && !l.contains(x) {
                    l.push(x.clone());
                }
            }
            if let Some(Value::Array(l)) = m.get_mut("locs") {
                push_loc(l, &t["loc"], 6);
            }
        }
    }

    // ------------------------------------------------------------ database
    let mut tables = take(&mut items, "tables");
    for t in tables.iter_mut() {
        let name = s(t, "name").to_string();
        let class = t.get("class").and_then(|c| c.as_str()).map(|c| c.to_string());
        let resolved = resolve_props(&name, class.as_deref(), &idx);
        if let Value::Object(m) = t {
            m.insert("resolved_name".into(), json!(sql::normalize_table(&resolved)));
        }
    }
    let mut queries = take(&mut items, "db_queries");
    let mut sql_kinds: BTreeMap<String, u64> = BTreeMap::new();
    let mut tables_ref: BTreeMap<String, u64> = BTreeMap::new();
    for q in queries.iter_mut() {
        *sql_kinds.entry(s(q, "sql_kind").to_string()).or_insert(0) += 1;
        let class = q.get("class").and_then(|c| c.as_str()).map(|c| c.to_string());
        let mut resolved_tables = Vec::new();
        if let Some(Value::Array(ts)) = q.get("tables") {
            for t in ts {
                let r = sql::normalize_table(&resolve_props(t.as_str().unwrap_or(""), class.as_deref(), &idx));
                *tables_ref.entry(r.clone()).or_insert(0) += 1;
                resolved_tables.push(r);
            }
        }
        if let Value::Object(m) = q {
            m.insert("tables".into(), json!(resolved_tables));
        }
        let kind = s(q, "sql_kind");
        if matches!(kind, "raw_interpolated" | "prepare_with_interpolation" | "prepared_with_interpolation" | "variable_unresolved") {
            let raw = q["raw_parts"].to_string();
            let input = raw.contains("$_");
            let sev = if input { "high" } else if kind == "raw_interpolated" { "medium" } else { "low" };
            findings.push(json!({ "severity": sev, "kind": format!("sql_{}", kind), "where": s(q, "in"), "loc": q["loc"], "detail": format!("$wpdb->{} with SQL built from {} (no placeholders for these parts)", s(q, "method"), raw) }));
        }
    }

    // ------------------------------------------------------------ dangerous + state change without nonce
    let dangerous = take(&mut items, "dangerous");
    for d in &dangerous {
        let sev = s(d, "severity");
        if sev == "high" || sev == "medium" {
            findings.push(json!({ "severity": sev, "kind": format!("dangerous_{}", s(d, "fn")), "where": s(d, "in"), "loc": d["loc"], "detail": s(d, "note") }));
        }
    }
    let mut hook_firers: HashMap<String, Vec<String>> = HashMap::new();
    for h in items.get("hooks_defined").map(|v| v.as_slice()).unwrap_or(&[]) {
        hook_firers.entry(s(h, "hook").to_string()).or_default().push(s(h, "in").to_string());
    }
    let ajax_cbs: BTreeSet<String> = ajax.values().chain(admin_post.values()).filter_map(|e| e["callback_resolved"].as_str().map(|x| x.to_string())).collect();
    for (k, f) in &idx.fns {
        let input: Vec<&String> = f.superglobals.iter().filter(|x| x.starts_with("$_POST") || x.starts_with("$_GET") || x.starts_with("$_REQUEST")).collect();
        let writes: Vec<&String> = f.writes.iter().filter(|w| *w != "wp_mail").collect();
        if !input.is_empty() && !writes.is_empty() && !f.nonce && !ajax_cbs.contains(k) {
            // maybe a caller checks the nonce
            let caller_nonce = callers.get(k).map(|cs| cs.iter().any(|c| idx.fns.get(c).map(|cf| cf.nonce).unwrap_or(false))).unwrap_or(false);
            // or the function is a callback of the plugin's own hook fired from a function that checks the nonce
            let fired_after_nonce = fn_hooks.get(k).map(|hs| hs.iter().any(|h| hook_firers.get(h).map(|fs| fs.iter().any(|fk| idx.fns.get(fk).map(|ff| ff.nonce).unwrap_or(false))).unwrap_or(false))).unwrap_or(false);
            if !caller_nonce && !fired_after_nonce {
                findings.push(json!({ "severity": "low", "kind": "input_to_write_without_nonce", "where": k, "loc": format!("{}:{}", f.file, f.line), "detail": format!("reads {:?} and calls {:?} without a nonce check in the function or its direct callers (review: may be protected elsewhere)", input.iter().take(5).collect::<Vec<_>>(), writes) }));
            }
        }
    }
    let sev_rank = |s: &str| match s {
        "high" => 0,
        "medium" => 1,
        "low" => 2,
        _ => 3,
    };
    findings.sort_by(|a, b| sev_rank(s(a, "severity")).cmp(&sev_rank(s(b, "severity"))).then(s(a, "kind").cmp(s(b, "kind"))));

    // ------------------------------------------------------------ cron
    let cron_items = take(&mut items, "cron");
    let mut cron_events = Vec::new();
    for c in &cron_items {
        let mut c2 = c.clone();
        let hook = s(c, "hook").to_string();
        let handlers: Vec<Value> = hooks_registered.iter().filter(|h| s(h, "hook") == hook).map(|h| json!({ "callback": h["callback"], "resolved": h["callback_resolved"] })).collect();
        if let Value::Object(m) = &mut c2 {
            m.insert("handlers".into(), json!(handlers));
        }
        cron_events.push(c2);
    }

    // ------------------------------------------------------------ assets
    let add_ctx = |list: Vec<Value>| -> Vec<Value> {
        list.into_iter()
            .map(|mut a| {
                let hooks = entry_hooks(s(&a, "in"));
                if let Value::Object(m) = &mut a {
                    m.insert("entry_hooks".into(), json!(hooks));
                }
                a
            })
            .collect()
    };
    let assets = add_ctx(take(&mut items, "assets"));
    let (scripts, styles): (Vec<Value>, Vec<Value>) = assets.into_iter().partition(|a| s(a, "kind") != "style");

    // ------------------------------------------------------------ dependencies
    let dep_checks = take(&mut items, "dep_checks");
    let mut dep_targets: BTreeMap<String, Value> = BTreeMap::new();
    for d in &dep_checks {
        let key = format!("{}({})", s(d, "check"), s(d, "target"));
        let e = dep_targets.entry(key.clone()).or_insert_with(|| json!({ "check": s(d, "check"), "target": s(d, "target"), "count": 0, "locs": [] }));
        if let Value::Object(m) = e {
            let c = m["count"].as_u64().unwrap_or(0) + 1;
            m.insert("count".into(), json!(c));
            if let Some(Value::Array(l)) = m.get_mut("locs") {
                push_loc(l, &d["loc"], 3);
            }
        }
    }
    let own_fn = |name: &str| idx.fn_lc.contains_key(name);
    let ext_fns: BTreeMap<String, u64> = counts.iter().filter_map(|(k, v)| k.strip_prefix("fn:").filter(|n| !own_fn(n)).map(|n| (n.to_string(), *v))).collect();
    let class_refs: BTreeSet<String> = counts
        .keys()
        .filter_map(|k| k.strip_prefix("new:").or_else(|| k.strip_prefix("wcclass:")).map(|x| x.to_string()))
        .chain(framework.iter().filter_map(|f| f.get("extends").or_else(|| f.get("implements")).and_then(|x| x.as_str()).map(|x| x.to_string())))
        .chain(dep_checks.iter().filter(|d| s(d, "check").contains("class") || s(d, "check").contains("interface")).map(|d| s(d, "target").to_string()))
        .collect();
    let consts: BTreeSet<String> = dep_checks.iter().filter(|d| s(d, "check") == "defined").map(|d| s(d, "target").to_string()).collect();
    let hook_names: Vec<String> = hooks_registered.iter().map(|h| s(h, "hook").to_string()).collect();
    let mut detected = Vec::new();
    for (name, sigs) in KNOWN_PLUGINS {
        let mut ev = Vec::new();
        for sig in *sigs {
            let (kind, v) = sig.split_once(':').unwrap_or(("", ""));
            let hit: usize = match kind {
                "fn" => ext_fns.iter().filter(|(f, _)| if v.ends_with('_') { f.starts_with(v) } else { f.as_str() == v || (f.starts_with(v) && v != "wc") }).map(|(_, c)| *c as usize).sum(),
                "class" => {
                    let m = |c: &str| if v.ends_with('_') || v.ends_with('\\') { c.starts_with(v) } else { c == v };
                    class_refs.iter().filter(|c| m(c)).count() + dep_checks.iter().filter(|d| m(s(d, "target"))).count()
                }
                "hook" => hook_names.iter().filter(|h| h.starts_with(v)).count(),
                "const" => consts.iter().filter(|c| c.as_str() == v).count(),
                _ => 0,
            };
            if hit > 0 {
                ev.push(json!({ "signature": sig, "hits": hit }));
            }
        }
        if !ev.is_empty() {
            detected.push(json!({ "plugin": name, "evidence": ev }));
        }
    }
    let wc_fn_calls: BTreeMap<&String, &u64> = ext_fns.iter().filter(|(f, _)| f.as_str() == "wc" || f.starts_with("wc_")).collect();
    let wc_hooks: Vec<&String> = hook_names.iter().filter(|h| (h.starts_with("woocommerce_") || h.starts_with("wc_")) && !defined_hooks.contains(*h)).collect();
    let wc_hooks_unique: BTreeSet<&String> = wc_hooks.iter().copied().collect();
    let requires_plugins = extra.header.get("requires_plugins").cloned();
    let wc_required = requires_plugins.as_ref().and_then(|v| v.as_str()).map(|v| v.contains("woocommerce")).unwrap_or(false)
        || extra.header.contains_key("wc_requires")
        || dep_targets.keys().any(|k| k.contains("WooCommerce"));

    // ------------------------------------------------------------ external
    let url_strings = take(&mut items, "url_strings");
    let mut ext_calls = take(&mut items, "external_calls");
    // hosts written in the same class / file help when the URL is a variable
    for e in ext_calls.iter_mut() {
        if e.get("host").map(|h| h.is_null()).unwrap_or(true) {
            let file = s(e, "loc").rsplit_once(':').map(|(f, _)| f.to_string()).unwrap_or_default();
            let class = e.get("class").and_then(|c| c.as_str()).map(|c| c.to_string());
            let near: BTreeSet<String> = url_strings
                .iter()
                .filter(|u| s(u, "loc").rsplit_once(':').map(|(f, _)| f == file).unwrap_or(false) || (class.is_some() && u.get("class").and_then(|c| c.as_str()) == class.as_deref()))
                .map(|u| s(u, "host").to_string())
                .collect();
            if let Value::Object(m) = e {
                m.insert("hosts_nearby".into(), json!(near));
            }
        }
    }
    let mut ext_hosts: BTreeMap<String, u64> = BTreeMap::new();
    for e in &ext_calls {
        if let Some(h) = e.get("host").and_then(|x| x.as_str()) {
            *ext_hosts.entry(h.to_string()).or_insert(0) += 1;
        }
    }
    let string_hosts: BTreeMap<String, u64> = counts.iter().filter_map(|(k, v)| k.strip_prefix("host:").map(|h| (h.to_string(), *v))).collect();

    // ------------------------------------------------------------ security counters
    let by_prefix = |p: &str| -> BTreeMap<String, u64> { counts.iter().filter_map(|(k, v)| k.strip_prefix(p).map(|n| (n.to_string(), *v))).collect() };
    let sec = by_prefix("sec:");
    let caps = by_prefix("cap:");
    let san = by_prefix("san:");
    let esc = by_prefix("esc:");
    let mut sg: Vec<(String, u64)> = by_prefix("sg:").into_iter().collect();
    sg.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    // ------------------------------------------------------------ theme
    let theme_items = take(&mut items, "theme");
    let template_files: Vec<&String> = extra
        .files
        .iter()
        .map(|(p, _)| p)
        .filter(|p| is_template_file(p))
        .collect();

    // ------------------------------------------------------------ i18n
    let domains = by_prefix("i18n:");
    let lang_files: Vec<&String> = extra.files.iter().map(|(p, _)| p).filter(|p| p.ends_with(".po") || p.ends_with(".mo") || p.ends_with(".pot") || p.ends_with(".json") && p.contains("languages/")).collect();

    // ------------------------------------------------------------ call graph output
    let mut functions = Map::new();
    for (k, f) in &idx.fns {
        if f.kind == "toplevel" && f.calls.is_empty() && f.superglobals.is_empty() {
            continue;
        }
        let calls: Vec<&String> = edges.get(k).map(|e| e.iter().collect()).unwrap_or_default();
        let g: Vec<&String> = guessed.get(k).map(|e| e.iter().collect()).unwrap_or_default();
        let hooks: Vec<String> = fn_hooks.get(k).map(|h| h.iter().cloned().collect()).unwrap_or_default();
        let ext: BTreeSet<String> = f.calls.iter().filter_map(|c| if let CallRef::Func(n) = c { (!own_fn(n)).then(|| n.clone()) } else { None }).collect();
        functions.insert(
            k.clone(),
            json!({
                "kind": f.kind, "class": f.class, "loc": format!("{}:{}-{}", f.file, f.line, f.end_line),
                "calls": calls, "calls_guessed": g,
                "called_by": callers.get(k).map(|c| c.len()).unwrap_or(0),
                "hooks": hooks,
                "wp_php_calls": ext,
                "nonce_check": f.nonce, "capability_check": f.cap,
                "reads_input": f.superglobals, "writes": f.writes,
            }),
        );
    }

    // ------------------------------------------------------------ meta section
    let mut ext_count: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_size = 0u64;
    for (p, sz) in &extra.files {
        total_size += sz;
        let ext = p.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_else(|| "(none)".into());
        *ext_count.entry(ext).or_insert(0) += 1;
    }
    let vendor_dirs: BTreeSet<String> = extra
        .files
        .iter()
        .filter_map(|(p, _)| {
            ["vendor/", "node_modules/", "freemius/", "lib/", "libs/", "includes/libraries/"].iter().find_map(|v| p.find(v).map(|i| p[..i + v.len()].to_string()))
        })
        .collect();

    let hooks_defined = take(&mut items, "hooks_defined");
    let hooks_removed = take(&mut items, "hooks_removed");
    let post_types = take(&mut items, "post_types");
    let taxonomies = take(&mut items, "taxonomies");
    let post_statuses = take(&mut items, "post_statuses");
    let registered_meta = take(&mut items, "registered_meta");
    let settings_api = take(&mut items, "settings_api");
    let settings_fields_arrays = take(&mut items, "settings_fields_arrays");
    let admin_pages = take(&mut items, "admin_pages");
    // admin UI built through hooks (WooCommerce settings tabs, product data panels, list columns ...)
    const UI_HOOKS: &[&str] = &[
        "admin_menu", "network_admin_menu", "admin_init", "admin_notices", "network_admin_notices", "admin_bar_menu", "wp_dashboard_setup",
        "add_meta_boxes", "woocommerce_settings_tabs_", "woocommerce_settings_", "woocommerce_get_settings_", "woocommerce_get_sections_",
        "woocommerce_product_options_", "woocommerce_product_data_", "woocommerce_variation_options", "woocommerce_product_after_variable_attributes",
        "woocommerce_coupon_options", "woocommerce_admin_order_", "woocommerce_process_product_meta", "woocommerce_save_product_variation",
        "manage_", "plugin_action_links", "plugin_row_meta", "admin_enqueue_scripts", "admin_footer", "admin_head",
    ];
    let ui_hooks: Vec<Value> = hooks_registered
        .iter()
        .filter(|h| {
            let n = s(h, "hook");
            UI_HOOKS.iter().any(|p| if p.ends_with('_') { n.starts_with(p) } else { n == *p })
        })
        .map(|h| json!({ "hook": h["hook"], "callback": h["callback"], "resolved": h["callback_resolved"], "loc": h["loc"] }))
        .collect();
    let metaboxes = take(&mut items, "metaboxes");
    let blocks = take(&mut items, "blocks");
    let cron_intervals = take(&mut items, "cron_intervals");
    let localized = take(&mut items, "assets_localized");
    let inline = take(&mut items, "assets_inline");
    let rewrite = take(&mut items, "rewrite");
    let mail = take(&mut items, "mail");
    let roles_caps = take(&mut items, "roles_caps");
    let i18n_load = take(&mut items, "i18n_load");

    let unique_hooks: BTreeSet<&str> = hooks_registered.iter().map(|h| s(h, "hook")).collect();
    let unique_defined: BTreeSet<&str> = hooks_defined.iter().map(|h| s(h, "hook")).collect();
    let block_json: Vec<Value> = extra.block_json.iter().map(|(p, v)| json!({ "file": p, "name": v.get("name"), "title": v.get("title"), "attributes": v.get("attributes"), "render": v.get("render"), "editorScript": v.get("editorScript"), "viewScript": v.get("viewScript") })).collect();
    let findings_by_sev: BTreeMap<String, u64> = findings.iter().fold(BTreeMap::new(), |mut m, f| {
        *m.entry(s(f, "severity").to_string()).or_insert(0) += 1;
        m
    });

    let summary = json!({
        "files": extra.files.len(),
        "php_files": ext_count.get("php").copied().unwrap_or(0),
        "js_files": ext_count.get("js").copied().unwrap_or(0),
        "css_files": ext_count.get("css").copied().unwrap_or(0),
        "php_lines": php_lines,
        "classes": idx.classes.len(),
        "functions_and_methods": idx.fns.values().filter(|f| f.kind == "function" || f.kind == "method").count(),
        "closures": idx.fns.values().filter(|f| f.kind == "closure").count(),
        "hooks_registered": hooks_registered.len(),
        "hooks_registered_unique": unique_hooks.len(),
        "hooks_defined": hooks_defined.len(),
        "hooks_defined_unique": unique_defined.len(),
        "post_types": post_types.len(),
        "taxonomies": taxonomies.len(),
        "meta_keys": meta_keys.len(),
        "options": options.len(),
        "settings_api": settings_api.len(),
        "settings_fields_arrays": settings_fields_arrays.len(),
        "admin_pages": admin_pages.len(),
        "metaboxes": metaboxes.len(),
        "shortcodes": shortcodes.len(),
        "widgets": widgets.len(),
        "blocks": blocks.len() + block_json.len(),
        "rest_routes": rest.len(),
        "ajax_actions": ajax.len(),
        "ajax_nopriv": ajax.values().filter(|a| a["nopriv"].as_bool().unwrap_or(false)).count(),
        "admin_post_actions": admin_post.len(),
        "cron_calls": cron_events.len(),
        "cron_intervals": cron_intervals.len(),
        "transients": transients.len(),
        "custom_tables": tables.len(),
        "db_queries": queries.len(),
        "db_sql_kinds": sql_kinds,
        "scripts": scripts.len(),
        "styles": styles.len(),
        "localized_scripts": localized.len(),
        "external_calls": ext_calls.len(),
        "external_hosts": ext_hosts.len(),
        "dangerous_calls": dangerous.len(),
        "findings": findings_by_sev,
        "parse_errors": parse_errors.len(),
    });

    json!({
        "tool": { "name": "wp-reverse", "version": env!("CARGO_PKG_VERSION"), "input": extra.input, "note": "static analysis: dynamic names are shown as {expr}; verify important facts in the code (loc = file:line)" },
        "meta": {
            "kind": extra.kind,
            "main_file": extra.main_file,
            "header": extra.header,
            "readme": extra.readme,
            "counts": { "files": extra.files.len(), "total_bytes": total_size, "by_extension": ext_count, "php_lines": php_lines },
            "bundled_dirs": vendor_dirs,
            "files": extra.files.iter().map(|(p, s)| json!({ "path": p, "size": s })).collect::<Vec<_>>(),
            "skipped": extra.skipped.iter().map(|(p, r)| json!({ "path": p, "reason": r })).collect::<Vec<_>>(),
            "duplicate_symbols": duplicates,
        },
        "summary": summary,
        "hooks": { "registered": hooks_registered, "defined": hooks_defined, "removed": hooks_removed },
        "post_types": post_types,
        "taxonomies": taxonomies,
        "post_statuses": post_statuses,
        "registered_meta": registered_meta,
        "meta_keys": meta_keys,
        "options": { "keys": options, "settings_api": settings_api, "settings_fields_arrays": settings_fields_arrays },
        "admin": { "pages": admin_pages, "metaboxes": metaboxes, "ui_hooks": ui_hooks },
        "shortcodes": shortcodes,
        "widgets": { "classes": widgets, "register_calls": registered_widgets },
        "blocks": { "registered": blocks, "block_json": block_json },
        "rest": rest,
        "ajax": ajax.into_values().collect::<Vec<_>>(),
        "admin_post": admin_post.into_values().collect::<Vec<_>>(),
        "cron": { "events": cron_events, "intervals": cron_intervals },
        "transients": transients.into_values().collect::<Vec<_>>(),
        "database": { "tables": tables, "queries": queries, "sql_kinds": sql_kinds, "tables_referenced": tables_ref, "wpdb_methods": by_prefix("wpdb:") },
        "assets": { "scripts": scripts, "styles": styles, "localized": localized, "inline": inline },
        "dependencies": {
            "requires_plugins_header": requires_plugins,
            "woocommerce": {
                "required": wc_required,
                "wc_function_calls": wc_fn_calls,
                "wc_classes": by_prefix("wcclass:"),
                "woocommerce_hooks_used": wc_hooks.len(),
                "woocommerce_hooks": wc_hooks_unique,
            },
            "detected_plugins": detected,
            "checks": dep_targets.into_values().collect::<Vec<_>>(),
            "framework_classes": framework,
        },
        "external": { "calls": ext_calls, "hosts": ext_hosts, "hosts_in_strings": string_hosts },
        "security": {
            "nonce_and_capability_calls": sec,
            "capabilities_checked": caps,
            "sanitize_calls": san,
            "escape_calls": esc,
            "superglobals": sg.into_iter().take(200).map(|(k, v)| json!({ "key": k, "count": v })).collect::<Vec<_>>(),
            "dangerous": dangerous,
            "findings": findings,
        },
        "theme": { "template_files": template_files, "calls": theme_items },
        "other": { "rewrite": rewrite, "mail": mail, "roles_caps": roles_caps },
        "i18n": { "domains": domains, "load_calls": i18n_load, "language_files": lang_files },
        "call_graph": {
            "classes": class_list.iter().map(|c| json!({ "name": c.name, "kind": c.kind, "namespace": c.namespace, "extends": c.extends, "implements": c.implements, "loc": format!("{}:{}", c.file, c.line) })).collect::<Vec<_>>(),
            "functions": functions,
            "hook_edges": hook_edges,
        },
        "external_functions": ext_fns,
        "parse_errors": parse_errors,
    })
}

/// Aggregates meta/option accesses by key with type evidence.
fn aggregate_keys(list: &[Value], key_of: impl Fn(&Value) -> String) -> Vec<Value> {
    let mut map: BTreeMap<String, (Value, BTreeMap<String, u64>, BTreeMap<String, u64>, Vec<Value>, BTreeSet<String>, Vec<Value>, Vec<Value>)> = BTreeMap::new();
    for it in list {
        let k = key_of(it);
        let e = map.entry(k).or_insert_with(|| (it.clone(), BTreeMap::new(), BTreeMap::new(), Vec::new(), BTreeSet::new(), Vec::new(), Vec::new()));
        *e.1.entry(s(it, "op").to_string()).or_insert(0) += 1;
        if let Some(Value::Array(ev)) = it.get("evidence") {
            for x in ev {
                if let Some(t) = x.as_str() {
                    *e.2.entry(t.to_string()).or_insert(0) += 1;
                }
            }
        }
        push_loc(&mut e.3, &it["loc"], 8);
        e.4.insert(s(it, "in").to_string());
        if let Some(d) = it.get("default") {
            if e.5.len() < 4 && !e.5.contains(d) {
                e.5.push(d.clone());
            }
        }
        if let Some(a) = it.get("autoload") {
            if !e.6.contains(a) {
                e.6.push(a.clone());
            }
        }
    }
    map.into_values()
        .map(|(first, ops, ev, locs, fns, defaults, autoload)| {
            let key = s(&first, "key").to_string();
            let (wp, bo, src) = guess(&ev, &key);
            let mut m = Map::new();
            if let Some(o) = first.get("object") {
                m.insert("object".into(), o.clone());
            }
            m.insert("key".into(), json!(key));
            m.insert("dynamic".into(), first["dynamic"].clone());
            if let Some(e) = first.get("key_expr") {
                m.insert("key_expr".into(), e.clone());
            }
            m.insert("ops".into(), json!(ops));
            m.insert("evidence".into(), json!(ev));
            m.insert("wp_type".into(), json!(wp));
            m.insert("wprust_type".into(), json!(bo));
            m.insert("type_source".into(), json!(src));
            if !defaults.is_empty() {
                m.insert("defaults".into(), json!(defaults));
            }
            if !autoload.is_empty() {
                m.insert("autoload".into(), json!(autoload));
            }
            m.insert("functions".into(), json!(fns.into_iter().take(8).collect::<Vec<_>>()));
            m.insert("locs".into(), json!(locs));
            Value::Object(m)
        })
        .collect()
}

/// true when a pattern has text outside `{...}` parts (`{$key}` alone tells nothing)
fn has_literal_text(p: &str) -> bool {
    let mut depth = 0i32;
    for ch in p.chars() {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// Replaces `{$this->prop}` in a table name with the class property value when it is known.
fn resolve_props(name: &str, class: Option<&str>, idx: &Index) -> String {
    let Some(class) = class else { return name.to_string() };
    let mut out = name.to_string();
    for _ in 0..3 {
        let Some(i) = out.find("{$this->") else { break };
        let Some(j) = out[i..].find('}') else { break };
        let prop = out[i + 8..i + j].to_string();
        let mut vals: Vec<String> = Vec::new();
        let mut c = Some(class.to_string());
        for _ in 0..6 {
            let Some(cn) = c.clone() else { break };
            if let Some(cf) = idx.classes.get(&cn.to_ascii_lowercase()) {
                if let Some(v) = cf.props.get(&prop) {
                    vals.extend(v.iter().cloned());
                }
                c = cf.extends.clone();
            } else {
                break;
            }
        }
        let placeholder = format!("{{$this->{}}}", prop);
        let nonempty: Vec<&String> = vals.iter().filter(|v| !v.is_empty()).collect();
        // `$this->t = $wpdb->prefix . $this->t` style augmentation of a default value
        let augmented = nonempty.iter().find(|v| v.contains(&placeholder)).map(|v| v.to_string());
        let plain: Vec<&String> = nonempty.iter().copied().filter(|v| !v.contains("{$this->")).collect();
        let best_plain = plain.iter().find(|v| v.contains("prefix")).or(plain.last()).map(|v| v.to_string());
        let first_plain = plain.first().map(|v| v.to_string());
        let rep = match (augmented, first_plain, best_plain) {
            (Some(a), Some(d), _) => a.replace(&placeholder, &d),
            (_, _, Some(b)) => b,
            (Some(a), None, None) => a.replace(&placeholder, &format!("{{{}}}", prop)),
            (None, _, None) => format!("{{{}}}", prop),
        };
        out = format!("{}{}{}", &out[..i], rep, &out[i + j + 1..]);
    }
    out
}

fn is_template_file(p: &str) -> bool {
    if p.contains('/') && !(p.starts_with("templates/") || p.starts_with("parts/") || p.starts_with("template-parts/") || p.starts_with("page-templates/") || p.starts_with("woocommerce/")) {
        return false;
    }
    let name = p.rsplit('/').next().unwrap_or(p);
    let base = name.trim_end_matches(".php").trim_end_matches(".html");
    if !(name.ends_with(".php") || name.ends_with(".html")) {
        return false;
    }
    p.starts_with("templates/")
        || p.starts_with("parts/")
        || p.starts_with("template-parts/")
        || p.starts_with("page-templates/")
        || p.starts_with("woocommerce/")
        || [
            "index", "single", "page", "archive", "home", "front-page", "404", "search", "header", "footer", "sidebar", "comments", "functions", "attachment", "author", "category", "tag", "taxonomy", "date", "singular", "searchform", "image", "privacy-policy", "embed",
        ]
        .iter()
        .any(|t| base == *t || base.starts_with(&format!("{}-", t)))
}
