//! Raw facts collected per file before cross-file assembly.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// A call made from inside a function, before resolution against the plugin's own symbols.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum CallRef {
    /// plain function call (lowercased name)
    Func(String),
    /// `$this->m()` / `self::m()` / `static::m()` inside class `class`
    Own { class: String, method: String },
    /// `parent::m()` inside class `class`
    Parent { class: String, method: String },
    /// `ClassName::m()`
    Static { class: String, method: String },
    /// `$obj->m()` on an unknown object
    Unknown { method: String },
    /// `new ClassName(...)` -> constructor
    New { class: String },
    /// closure defined inside the function
    Closure(String),
}

#[derive(Debug, Clone, Default)]
pub struct FnFacts {
    /// unique key: `name` for functions, `Class::method`, `{closure}@file:line:col`, `{file}@toplevel`
    pub key: String,
    pub kind: &'static str,
    pub class: Option<String>,
    pub file: String,
    pub line: usize,
    pub end_line: usize,
    pub calls: Vec<CallRef>,
    pub nonce: bool,
    pub cap: bool,
    pub superglobals: BTreeSet<String>,
    /// first parameter name (`$atts`) and the literal keys read from it (`$atts['id']`)
    pub first_param: Option<String>,
    pub param_keys: BTreeSet<String>,
    /// state-changing WordPress calls made directly (update_option, $wpdb->insert ...)
    pub writes: BTreeSet<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ClassFacts {
    pub name: String,
    pub kind: &'static str,
    pub namespace: String,
    pub extends: Option<String>,
    pub implements: Vec<String>,
    pub file: String,
    pub line: usize,
    /// property -> default value pattern / assigned patterns
    pub props: BTreeMap<String, Vec<String>>,
    /// arguments of `parent::__construct(...)` (used for WP_Widget id/name)
    pub parent_ctor: Option<Vec<Value>>,
}

#[derive(Debug, Default)]
pub struct FileFacts {
    /// (section, item) pairs in source order
    pub items: Vec<(&'static str, Value)>,
    pub functions: Vec<FnFacts>,
    pub classes: Vec<ClassFacts>,
    /// generic counters: `prefix:name` -> count
    pub counts: BTreeMap<String, u64>,
    pub parse_error: Option<Value>,
    pub lines: usize,
}
