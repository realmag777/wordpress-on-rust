//! Type guessing for meta and option values from how they are read and written.

use crate::php::{call_args, func_name, literal, resolve_var, strip_parens, text};
use std::collections::BTreeMap;
use tree_sitter::Node;

fn cast_type(t: &str) -> Option<&'static str> {
    let t = t.trim_matches(|c| c == '(' || c == ')' || c == ' ').to_ascii_lowercase();
    match t.as_str() {
        "int" | "integer" => Some("int"),
        "float" | "double" | "real" => Some("decimal"),
        "bool" | "boolean" => Some("bool"),
        "string" => Some("string"),
        "array" | "object" => Some("array"),
        _ => None,
    }
}

fn fn_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "intval" | "absint" => "int",
        "floatval" | "doubleval" | "wc_format_decimal" | "round" | "number_format" | "wc_round_tax_total" => "decimal",
        "boolval" | "wc_string_to_bool" | "rest_sanitize_boolean" => "bool",
        "json_decode" => "json",
        "maybe_unserialize" | "unserialize" => "serialized",
        "wc_price" | "wc_format_localized_price" | "wc_get_price_to_display" => "money",
        "strtotime" | "date_i18n" | "wp_date" | "date" | "gmdate" | "mysql2date" => "datetime",
        "is_array" | "count" | "array_keys" | "array_values" | "array_merge" | "array_map" | "array_filter" | "array_key_exists" | "implode" | "wp_list_pluck" => "array",
        "is_numeric" => "number",
        "esc_html" | "esc_attr" | "esc_url" | "sanitize_text_field" | "strtolower" | "strtoupper" | "trim" | "explode" | "str_replace" => "string",
        _ => return None,
    })
}

fn literal_type(n: Node, src: &[u8]) -> Option<&'static str> {
    let n = strip_parens(n);
    match n.kind() {
        "integer" => Some("int"),
        "float" => Some("decimal"),
        "boolean" => Some("bool"),
        "array_creation_expression" => Some("array"),
        "string" | "encapsed_string" => {
            let v = literal(n, src)?;
            let l = v.to_ascii_lowercase();
            if matches!(l.as_str(), "yes" | "no" | "on" | "off") {
                Some("bool_yesno")
            } else if v.is_empty() {
                None
            } else if v.parse::<i64>().is_ok() {
                Some("int")
            } else if v.parse::<f64>().is_ok() {
                Some("decimal")
            } else {
                Some("string")
            }
        }
        _ => None,
    }
}

/// Evidence from the place where a value is read: casts, wrapping functions, comparisons.
pub fn read_evidence(call: Node, src: &[u8]) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut cur = call;
    for _ in 0..4 {
        let Some(p) = cur.parent() else { break };
        match p.kind() {
            "parenthesized_expression" => {
                cur = p;
                continue;
            }
            "cast_expression" => {
                if let Some(t) = p.child_by_field_name("type").and_then(|t| cast_type(&text(t, src))) {
                    out.push(t);
                }
            }
            "argument" => {
                if let Some(call2) = p.parent().and_then(|a| a.parent()) {
                    if call2.kind() == "function_call_expression" {
                        if let Some(t) = func_name(call2, src).as_deref().and_then(fn_type) {
                            out.push(t);
                        }
                    }
                }
            }
            "binary_expression" => {
                let op = p.child_by_field_name("operator").map(|o| text(o, src).to_string()).unwrap_or_default();
                let other = if p.child_by_field_name("left").map(|l| l.id()) == Some(cur.id()) {
                    p.child_by_field_name("right")
                } else {
                    p.child_by_field_name("left")
                };
                match op.as_str() {
                    "==" | "===" | "!=" | "!==" | "<>" => {
                        if let Some(t) = other.and_then(|o| literal_type(o, src)) {
                            out.push(t);
                        }
                    }
                    "<" | ">" | "<=" | ">=" | "+" | "-" | "*" | "/" | "%" => {
                        out.push(other.and_then(|o| literal_type(o, src)).filter(|t| *t == "decimal").unwrap_or("number"))
                    }
                    "&&" | "||" | "and" | "or" => out.push("bool"),
                    _ => {}
                }
            }
            "unary_op_expression" => {
                if text(p, src).trim_start().starts_with('!') {
                    out.push("bool");
                }
            }
            "foreach_statement" => out.push("array"),
            "subscript_expression"
                if p.named_child(0).map(|c| c.id()) == Some(cur.id()) => {
                    out.push("array");
                }
            _ => {}
        }
        break;
    }
    out
}

/// Evidence from a written value expression.
pub fn write_evidence(val: Node, src: &[u8]) -> Vec<&'static str> {
    write_evidence_depth(val, src, 0)
}

fn write_evidence_depth(val: Node, src: &[u8], depth: usize) -> Vec<&'static str> {
    let val = strip_parens(val);
    if let Some(t) = literal_type(val, src) {
        return vec![t];
    }
    match val.kind() {
        "cast_expression" => val
            .child_by_field_name("type")
            .and_then(|t| cast_type(&text(t, src)))
            .into_iter()
            .collect(),
        "function_call_expression" => {
            let name = func_name(val, src).unwrap_or_default();
            match name.as_str() {
                "json_encode" | "wp_json_encode" => vec!["json"],
                "serialize" | "maybe_serialize" => vec!["serialized"],
                "time" | "current_time" | "mktime" | "strtotime" | "date" | "gmdate" | "current_datetime" => vec!["datetime"],
                "sanitize_text_field" | "sanitize_key" | "sanitize_title" | "sanitize_email" | "esc_url_raw" | "wc_clean" | "sanitize_textarea_field" => vec!["string"],
                "wp_unslash" | "stripslashes" => call_args(val).first().map(|a| write_evidence_depth(*a, src, depth + 1)).unwrap_or_default(),
                other => fn_type(other).into_iter().filter(|t| *t != "array" || other.starts_with("array")).collect(),
            }
        }
        "conditional_expression" => {
            // `$x ? 'yes' : 'no'`
            let kids: Vec<Node> = {
                let mut c = val.walk();
                val.named_children(&mut c).collect()
            };
            let ts: Vec<&'static str> = kids.iter().skip(1).filter_map(|k| literal_type(*k, src)).collect();
            if ts.len() == 2 && ts[0] == ts[1] {
                vec![ts[0]]
            } else {
                Vec::new()
            }
        }
        "variable_name" if depth < 2 => resolve_var(val, src)
            .map(|rhs| write_evidence_depth(rhs, src, depth + 1))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Hint from the key name alone (used only when usage gives no evidence).
pub fn name_hint(key: &str) -> Option<&'static str> {
    let k = key.to_ascii_lowercase();
    if ["price", "amount", "total", "cost", "fee", "_sum", "balance", "discount"].iter().any(|w| k.contains(w)) || k.ends_with("_tax") || k.ends_with("_shipping") {
        Some("money")
    } else if ["date", "_time", "timestamp", "expires", "_at"].iter().any(|w| k.ends_with(w) || k.contains(&format!("{}_", w))) {
        Some("datetime")
    } else if k.starts_with("is_") || k.starts_with("_is_") || k.contains("enable") || k.contains("disable") || k.starts_with("show_") || k.starts_with("hide_") {
        Some("bool")
    } else if k.ends_with("_id") || k.ends_with("_count") || k.starts_with("count_") || k.contains("_count_") || k.contains("qty") || k.contains("quantity") || k.ends_with("_num") {
        Some("int")
    } else {
        None
    }
}

/// Combines evidence counts into a guessed WordPress-side type and a WP Rust meta/setting type.
pub fn guess(evidence: &BTreeMap<String, u64>, key: &str) -> (String, String, String) {
    let has = |t: &str| evidence.get(t).copied().unwrap_or(0) > 0;
    let money_name = name_hint(key) == Some("money");
    let wp = if evidence.is_empty() {
        match name_hint(key) {
            Some(h) => return (format!("unknown ({} by name)", h), bo_type(h).into(), "name_hint".into()),
            None => return ("unknown".into(), "string".into(), "none".into()),
        }
    } else if has("json") {
        "json"
    } else if has("serialized") || has("array") {
        "array (serialized)"
    } else if has("money") || ((has("decimal") || has("number")) && money_name) {
        "money"
    } else if has("decimal") {
        "decimal"
    } else if has("datetime") {
        "datetime"
    } else if has("bool_yesno") {
        "bool (yes/no string)"
    } else if has("bool") && !has("int") && !has("string") {
        "bool"
    } else if has("int") || has("number") {
        // integers alone do not make a money value (flags like show_price = 1), decimals do
        if money_name && has("number") {
            "money"
        } else if has("number") && !has("int") {
            "decimal"
        } else {
            "int"
        }
    } else if has("string") {
        "string"
    } else {
        "bool"
    };
    let bo = bo_type(wp);
    (wp.to_string(), bo.to_string(), "usage".into())
}

fn bo_type(wp: &str) -> &'static str {
    match wp {
        "json" | "array (serialized)" | "array" | "serialized" => "json",
        "money" => "money",
        "decimal" | "number" => "decimal",
        "datetime" => "datetime",
        "bool" | "bool (yes/no string)" | "bool_yesno" => "bool",
        "int" => "int",
        _ => "string",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses() {
        let mut e = BTreeMap::new();
        e.insert("int".to_string(), 2);
        assert_eq!(guess(&e, "_views").1, "int");
        e.insert("decimal".to_string(), 1);
        assert_eq!(guess(&e, "_regular_price").1, "money");
        let e2: BTreeMap<String, u64> = [("bool_yesno".to_string(), 1)].into_iter().collect();
        assert_eq!(guess(&e2, "woocs_on").0, "bool (yes/no string)");
        assert_eq!(guess(&BTreeMap::new(), "order_total").1, "money");
        let e3: BTreeMap<String, u64> = [("array".to_string(), 1), ("int".to_string(), 1)].into_iter().collect();
        assert_eq!(guess(&e3, "x").1, "json");
    }
}
