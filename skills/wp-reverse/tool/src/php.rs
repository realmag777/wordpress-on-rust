//! Small helpers over the tree-sitter PHP syntax tree: node text, literal values,
//! string patterns with dynamic parts, call arguments and array literals.

use serde_json::{json, Map, Value};
use std::borrow::Cow;
use tree_sitter::Node;

/// Source text of a node (lossy UTF-8: plugins sometimes ship Latin-1 files).
pub fn text<'a>(n: Node, src: &'a [u8]) -> Cow<'a, str> {
    let end = n.end_byte().min(src.len());
    let start = n.start_byte().min(end);
    String::from_utf8_lossy(&src[start..end])
}

/// 1-based line number of a node.
pub fn line(n: Node) -> usize {
    n.start_position().row + 1
}

/// Truncates a string on a char boundary and collapses whitespace runs.
pub fn short(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max + 4));
    let mut last_space = false;
    for ch in s.chars() {
        let ws = ch.is_whitespace();
        if ws && last_space {
            continue;
        }
        out.push(if ws { ' ' } else { ch });
        last_space = ws;
        if out.chars().count() >= max {
            out.push('…');
            break;
        }
    }
    out.trim().to_string()
}

/// Removes redundant parentheses around an expression.
pub fn strip_parens(mut n: Node) -> Node {
    while n.kind() == "parenthesized_expression" {
        match n.named_child(0) {
            Some(c) => n = c,
            None => break,
        }
    }
    n
}

/// A string-ish expression rendered as text. Dynamic parts are kept as `{expr}`.
#[derive(Debug, Clone, PartialEq)]
pub struct Pat {
    pub text: String,
    /// true when the whole value is known statically
    pub stat: bool,
}

impl Pat {
    fn stat(t: impl Into<String>) -> Self {
        Pat { text: t.into(), stat: true }
    }
    fn dynamic(t: impl Into<String>) -> Self {
        Pat { text: t.into(), stat: false }
    }
}

fn unescape_single(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.peek() {
                Some('\'') | Some('\\') => {
                    out.push(it.next().unwrap_or('\\'));
                    continue;
                }
                _ => {}
            }
        }
        out.push(c);
    }
    out
}

fn unescape_double(seq: &str) -> String {
    match seq {
        "\\n" => "\n".into(),
        "\\t" => "\t".into(),
        "\\r" => "\r".into(),
        "\\\"" => "\"".into(),
        "\\\\" => "\\".into(),
        "\\$" => "$".into(),
        "\\0" => "\0".into(),
        other => other.to_string(),
    }
}

const TRANSLATE_FNS: &[&str] = &[
    "__", "_e", "_x", "_ex", "esc_html__", "esc_html_e", "esc_attr__", "esc_attr_e", "esc_html_x",
    "esc_attr_x", "_n_noop", "_nx_noop", "translate",
];

/// Renders an expression as a pattern. Literals are static; anything else becomes `{source}`.
pub fn pattern(n: Node, src: &[u8]) -> Pat {
    pattern_depth(n, src, 0)
}

fn pattern_depth(n: Node, src: &[u8], depth: usize) -> Pat {
    let n = strip_parens(n);
    if depth > 200 {
        return Pat::dynamic(format!("{{{}}}", short(&text(n, src), 60)));
    }
    match n.kind() {
        "string" => {
            // Single-quoted string: children are string_content / escape_sequence.
            let raw = text(n, src);
            let inner = raw
                .strip_prefix(|c| c == '\'' || c == '"')
                .unwrap_or(&raw);
            let inner = inner.strip_suffix(|c| c == '\'' || c == '"').unwrap_or(inner);
            // Strings may carry a b'' prefix
            let inner = inner.strip_prefix("b'").unwrap_or(inner);
            Pat::stat(unescape_single(inner))
        }
        "encapsed_string" | "heredoc" | "nowdoc" | "heredoc_body" | "nowdoc_body" => {
            let mut out = String::new();
            let mut stat = true;
            interp_parts(n, src, &mut out, &mut stat, depth);
            Pat { text: out, stat }
        }
        "integer" | "float" => Pat::stat(text(n, src).replace('_', "")),
        "boolean" => Pat::stat(text(n, src).to_ascii_lowercase()),
        "null" => Pat::stat(""),
        "binary_expression" => {
            let op = n.child_by_field_name("operator").map(|o| text(o, src).to_string());
            if op.as_deref() == Some(".") {
                if let (Some(l), Some(r)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) {
                    let a = pattern_depth(l, src, depth + 1);
                    let b = pattern_depth(r, src, depth + 1);
                    return Pat { text: a.text + &b.text, stat: a.stat && b.stat };
                }
            }
            Pat::dynamic(format!("{{{}}}", short(&text(n, src), 60)))
        }
        "function_call_expression" => {
            if let Some(name) = func_name(n, src) {
                if TRANSLATE_FNS.contains(&name.as_str()) {
                    if let Some(a) = call_args(n).first() {
                        return pattern_depth(*a, src, depth + 1);
                    }
                }
            }
            Pat::dynamic(format!("{{{}}}", short(&text(n, src), 60)))
        }
        _ => Pat::dynamic(format!("{{{}}}", short(&text(n, src), 60))),
    }
}

fn interp_parts(n: Node, src: &[u8], out: &mut String, stat: &mut bool, depth: usize) {
    let mut cur = n.walk();
    for c in n.children(&mut cur) {
        match c.kind() {
            "string_content" | "string_value" | "nowdoc_string" | "string_fragment" => {
                out.push_str(&text(c, src))
            }
            "escape_sequence" => out.push_str(&unescape_double(&text(c, src))),
            "heredoc_body" | "nowdoc_body" => interp_parts(c, src, out, stat, depth + 1),
            "heredoc_start" | "heredoc_end" | "\"" | "<<<" | "'" | "{" | "}" | "$" => {}
            k if !c.is_named() || k == "comment" => {}
            _ => {
                *stat = false;
                let t = text(c, src);
                let t = t.trim_start_matches('{').trim_end_matches('}');
                out.push('{');
                out.push_str(&short(t, 60));
                out.push('}');
            }
        }
    }
}

/// Static string value of a literal (None when the expression is dynamic).
pub fn literal(n: Node, src: &[u8]) -> Option<String> {
    let p = pattern(n, src);
    if p.stat {
        Some(p.text)
    } else {
        None
    }
}

/// Lowercased, namespace-free function name of a `function_call_expression`.
pub fn func_name(call: Node, src: &[u8]) -> Option<String> {
    let f = call.child_by_field_name("function")?;
    match f.kind() {
        "name" | "qualified_name" => {
            let t = text(f, src);
            let t = t.trim_start_matches('\\');
            // A namespaced call falls back to the global function in PHP: match on the last segment.
            let last = t.rsplit('\\').next().unwrap_or(t);
            Some(last.to_ascii_lowercase())
        }
        _ => None,
    }
}

/// Expression nodes of the call arguments, in order.
pub fn call_args(call: Node) -> Vec<Node> {
    let Some(args) = call.child_by_field_name("arguments").or_else(|| {
        // object_creation_expression has an unnamed `arguments` child
        let mut cur = call.walk();
        let found = call.named_children(&mut cur).find(|c| c.kind() == "arguments");
        found
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur = args.walk();
    for a in args.named_children(&mut cur) {
        if a.kind() == "argument" {
            let cnt = a.named_child_count();
            if cnt > 0 {
                if let Some(e) = a.named_child(cnt - 1) {
                    out.push(e);
                }
            }
        } else if a.kind() != "comment" {
            out.push(a);
        }
    }
    out
}

/// Entries of an array literal: (static key, value node). Positional entries have no key.
pub fn array_entries<'t>(arr: Node<'t>, src: &[u8]) -> Vec<(Option<String>, Node<'t>)> {
    let arr = strip_parens(arr);
    let mut out = Vec::new();
    if arr.kind() != "array_creation_expression" {
        return out;
    }
    let mut cur = arr.walk();
    for el in arr.named_children(&mut cur) {
        if el.kind() != "array_element_initializer" {
            continue;
        }
        let mut c2 = el.walk();
        let kids: Vec<Node> = el.named_children(&mut c2).filter(|k| k.kind() != "comment").collect();
        let has_arrow = {
            let mut c3 = el.walk();
            let found = el.children(&mut c3).any(|k| k.kind() == "=>");
            found
        };
        if has_arrow && kids.len() >= 2 {
            let key = literal(kids[0], src);
            out.push((key.or_else(|| Some(format!("{{{}}}", short(&text(kids[0], src), 40)))), kids[1]));
        } else if let Some(v) = kids.last() {
            out.push((None, *v));
        }
    }
    out
}

/// Value of `key` in an array literal.
pub fn array_get<'t>(arr: Node<'t>, src: &[u8], key: &str) -> Option<Node<'t>> {
    array_entries(arr, src)
        .into_iter()
        .find(|(k, _)| k.as_deref() == Some(key))
        .map(|(_, v)| v)
}

pub fn is_array(n: Node) -> bool {
    strip_parens(n).kind() == "array_creation_expression"
}

/// Converts an expression into JSON. Arrays become objects/lists, literals keep their type,
/// everything else is `{"expr": "..."}` (with a pattern when it is a string concatenation).
pub fn to_json(n: Node, src: &[u8]) -> Value {
    to_json_depth(n, src, 0)
}

fn to_json_depth(n: Node, src: &[u8], depth: usize) -> Value {
    let n = strip_parens(n);
    if depth > 30 {
        return json!({ "expr": short(&text(n, src), 80) });
    }
    match n.kind() {
        "integer" => {
            let t = text(n, src).replace('_', "");
            t.parse::<i64>().map(Value::from).unwrap_or_else(|_| Value::String(t))
        }
        "float" => {
            let t = text(n, src).replace('_', "");
            t.parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(Value::String(t))
        }
        "boolean" => Value::Bool(text(n, src).eq_ignore_ascii_case("true")),
        "null" => Value::Null,
        "unary_op_expression" => {
            // negative numbers
            let t = text(n, src);
            if let Ok(i) = t.replace(' ', "").parse::<i64>() {
                return Value::from(i);
            }
            json!({ "expr": short(&t, 80) })
        }
        "array_creation_expression" => {
            let entries = array_entries(n, src);
            if entries.iter().all(|(k, _)| k.is_none()) {
                Value::Array(entries.into_iter().map(|(_, v)| to_json_depth(v, src, depth + 1)).collect())
            } else {
                let mut m = Map::new();
                for (i, (k, v)) in entries.into_iter().enumerate() {
                    let key = k.unwrap_or_else(|| i.to_string());
                    m.insert(key, to_json_depth(v, src, depth + 1));
                }
                Value::Object(m)
            }
        }
        _ => {
            let p = pattern(n, src);
            if p.stat {
                Value::String(p.text)
            } else if n.kind() == "binary_expression" || n.kind() == "encapsed_string" {
                json!({ "expr": short(&text(n, src), 120), "pattern": p.text })
            } else {
                json!({ "expr": short(&text(n, src), 120) })
            }
        }
    }
}

/// Variable name (without `$`) when the node is a plain variable.
pub fn var_name(n: Node, src: &[u8]) -> Option<String> {
    let n = strip_parens(n);
    if n.kind() == "variable_name" {
        Some(text(n, src).trim_start_matches('$').to_string())
    } else {
        None
    }
}

/// Finds the right-hand side of the last `$var = ...` assignment before `at`
/// in the same function scope (no data-flow analysis, nested functions are skipped).
pub fn resolve_var<'t>(var: Node<'t>, src: &[u8]) -> Option<Node<'t>> {
    let name = text(var, src).to_string();
    let mut scope = var.parent()?;
    while !matches!(
        scope.kind(),
        "function_definition" | "method_declaration" | "anonymous_function" | "arrow_function" | "program"
    ) {
        scope = scope.parent()?;
    }
    let limit = var.start_byte();
    let mut best: Option<Node> = None;
    let mut stack = vec![scope];
    let mut steps = 0usize;
    while let Some(n) = stack.pop() {
        steps += 1;
        if steps > 200_000 {
            break;
        }
        if n.start_byte() >= limit {
            continue;
        }
        if n.id() != scope.id()
            && matches!(n.kind(), "function_definition" | "method_declaration" | "anonymous_function" | "arrow_function" | "class_declaration")
        {
            continue;
        }
        if n.kind() == "assignment_expression" && n.end_byte() <= limit {
            if let (Some(l), Some(r)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) {
                if text(l, src) == name && best.map(|b| b.start_byte() < n.start_byte()).unwrap_or(true) {
                    best = Some(r);
                }
            }
        }
        let mut cur = n.walk();
        for c in n.children(&mut cur) {
            stack.push(c);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(code: &str) -> tree_sitter::Tree {
        let mut p = tree_sitter::Parser::new();
        p.set_language(&tree_sitter_php::LANGUAGE_PHP.into()).unwrap();
        p.parse(code, None).unwrap()
    }

    fn first_call<'t>(n: Node<'t>) -> Option<Node<'t>> {
        if n.kind() == "function_call_expression" {
            return Some(n);
        }
        let mut cur = n.walk();
        let kids: Vec<Node> = n.children(&mut cur).collect();
        kids.into_iter().find_map(first_call)
    }

    #[test]
    fn patterns_and_literals() {
        let code = "<?php f('a\\'b', \"x_{$id}_y\", 'pre_' . $k . '_suf', __('Label', 'dom'), 42, true);";
        let t = parse(code);
        let call = first_call(t.root_node()).unwrap();
        let a = call_args(call);
        let src = code.as_bytes();
        assert_eq!(pattern(a[0], src), Pat::stat("a'b"));
        let p = pattern(a[1], src);
        assert!(!p.stat);
        assert_eq!(p.text, "x_{$id}_y");
        assert_eq!(pattern(a[2], src).text, "pre_{$k}_suf");
        assert_eq!(literal(a[3], src).as_deref(), Some("Label"));
        assert_eq!(to_json(a[4], src), json!(42));
        assert_eq!(to_json(a[5], src), json!(true));
    }

    #[test]
    fn arrays_to_json_and_var_resolution() {
        let code = "<?php function g(){ $args = array('public' => true, 'labels' => array('name' => 'Books'), 'supports' => ['title','editor']); register_post_type('book', $args); }";
        let t = parse(code);
        let src = code.as_bytes();
        // find register_post_type call
        let mut stack = vec![t.root_node()];
        let mut call = None;
        while let Some(n) = stack.pop() {
            if n.kind() == "function_call_expression" && func_name(n, src).as_deref() == Some("register_post_type") {
                call = Some(n);
            }
            let mut c = n.walk();
            stack.extend(n.children(&mut c));
        }
        let call = call.unwrap();
        let a = call_args(call);
        let rhs = resolve_var(a[1], src).unwrap();
        assert_eq!(
            to_json(rhs, src),
            json!({"public": true, "labels": {"name": "Books"}, "supports": ["title", "editor"]})
        );
    }
}
