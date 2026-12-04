//! Very small SQL helpers: CREATE TABLE parsing and table-name extraction from query patterns.
//! The input is a pattern produced by `php::pattern` (dynamic parts look like `{$wpdb->prefix}`).

use serde_json::{json, Value};

/// Normalizes well-known dynamic table prefixes so names are readable: `{$wpdb->prefix}x` -> `{prefix}x`.
pub fn normalize_table(raw: &str) -> String {
    let t = raw.trim_matches(|c: char| c == '`' || c == '"' || c == '\'' || c == ';' || c == ',' || c == '(' || c == ')');
    let t = t.replace("{$wpdb->prefix}", "{prefix}").replace("{$wpdb->base_prefix}", "{prefix}");
    // {$wpdb->posts} -> {prefix}posts
    let mut out = String::new();
    let mut rest = t.as_str();
    while let Some(i) = rest.find("{$wpdb->") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 8..];
        if let Some(j) = after.find('}') {
            out.push_str("{prefix}");
            out.push_str(&after[..j]);
            rest = &after[j + 1..];
        } else {
            out.push_str(&rest[i..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

/// Table names referenced by FROM / INTO / UPDATE / JOIN / TABLE in a query pattern.
pub fn tables_in(sql: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let toks: Vec<&str> = sql.split_whitespace().collect();
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i].to_ascii_uppercase();
        if matches!(t.as_str(), "FROM" | "INTO" | "UPDATE" | "JOIN" | "TABLE" | "LIKE") && i + 1 < toks.len() {
            let mut j = i + 1;
            // CREATE TABLE IF NOT EXISTS name
            while j < toks.len() && matches!(toks[j].to_ascii_uppercase().as_str(), "IF" | "NOT" | "EXISTS" | "IGNORE" | "LOW_PRIORITY") {
                j += 1;
            }
            if j < toks.len() {
                let raw = toks[j].split('(').next().unwrap_or("");
                let name = normalize_table(raw);
                let upper = name.to_ascii_uppercase();
                let looks_like_table = !name.is_empty()
                    && !name.starts_with('%')
                    && !matches!(upper.as_str(), "SELECT" | "WHERE" | "SET" | "VALUES" | "DUAL")
                    && (t != "LIKE" || (i > 0 && toks[i - 1].eq_ignore_ascii_case("TABLES")))
                    && !(t == "UPDATE" && i > 0 && toks[i - 1].eq_ignore_ascii_case("KEY"));
                if looks_like_table && !out.contains(&name) {
                    out.push(name);
                }
            }
            i = j;
        }
        i += 1;
    }
    out
}

/// Suggests a WP Rust `tables` column type for a MySQL column type.
pub fn wprust_column_type(sql_type: &str, auto_increment: bool) -> Value {
    let t = sql_type.to_ascii_lowercase();
    let base = t.split('(').next().unwrap_or("").trim();
    let arg = t.split('(').nth(1).and_then(|s| s.split(')').next()).unwrap_or("");
    match base {
        "bigint" | "int" | "integer" | "mediumint" if auto_increment => json!("id"),
        "bigint" => json!("bigint"),
        "tinyint" if arg.trim() == "1" => json!("bool"),
        "bit" | "bool" | "boolean" => json!("bool"),
        "int" | "integer" | "mediumint" | "smallint" | "tinyint" | "year" => json!("int"),
        "decimal" | "numeric" => json!("decimal"),
        "float" | "double" | "real" => json!("decimal"),
        "varchar" | "varbinary" => json!({ "varchar": arg.trim().parse::<u64>().unwrap_or(255) }),
        "char" | "binary" => json!({ "char": arg.trim().parse::<u64>().unwrap_or(1) }),
        "tinytext" | "text" | "mediumtext" | "enum" | "set" => json!("text"),
        "longtext" | "blob" | "mediumblob" | "longblob" | "tinyblob" => json!("longtext"),
        "datetime" | "timestamp" | "date" | "time" => json!("datetime"),
        "json" => json!("json"),
        _ => json!("text"),
    }
}

fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in s.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => {
                quote = Some(ch);
                cur.push(ch);
            }
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn cols_of(def: &str) -> Vec<String> {
    let inner = def.split('(').nth(1).map(|s| s.split(')').next().unwrap_or("")).unwrap_or("");
    inner
        .split(',')
        .map(|c| c.trim().trim_matches('`').split('(').next().unwrap_or("").trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

/// Parses every `CREATE TABLE` statement found in the text.
pub fn parse_create_tables(sql: &str) -> Vec<Value> {
    let lower = sql.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(off) = lower[pos..].find("create table") {
        let start = pos + off;
        let after = &sql[start + "create table".len()..];
        let mut words = after.split_whitespace().peekable();
        let mut name = String::new();
        for w in words {
            let up = w.to_ascii_uppercase();
            if matches!(up.as_str(), "IF" | "NOT" | "EXISTS") {
                continue;
            }
            name = w.split('(').next().unwrap_or("").to_string();
            break;
        }
        let name = normalize_table(&name);
        // body between the first '(' after the name and its matching ')'
        let rel_open = after.find('(');
        let mut columns = Vec::new();
        let mut primary = Vec::new();
        let mut indexes = Vec::new();
        let mut consumed = after.len();
        if let Some(o) = rel_open {
            let body_start = o + 1;
            let mut depth = 1i32;
            let mut end = None;
            for (i, ch) in after[body_start..].char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(body_start + i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let body_end = end.unwrap_or(after.len());
            consumed = body_end;
            for part in split_top(&after[body_start..body_end]) {
                let up = part.to_ascii_uppercase();
                if up.starts_with("PRIMARY KEY") {
                    primary = cols_of(&part);
                } else if up.starts_with("KEY ") || up.starts_with("INDEX ") || up.starts_with("UNIQUE") || up.starts_with("FULLTEXT") {
                    let unique = up.starts_with("UNIQUE");
                    let iname = part
                        .split_whitespace()
                        .find(|w| !matches!(w.to_ascii_uppercase().as_str(), "KEY" | "INDEX" | "UNIQUE" | "FULLTEXT"))
                        .unwrap_or("")
                        .split('(')
                        .next()
                        .unwrap_or("")
                        .trim_matches('`')
                        .to_string();
                    indexes.push(json!({ "name": iname, "columns": cols_of(&part), "unique": unique }));
                } else if up.starts_with("CONSTRAINT") || up.starts_with("FOREIGN") || up.starts_with("CHECK") {
                    indexes.push(json!({ "constraint": part }));
                } else {
                    let mut w = part.split_whitespace();
                    let cname = w.next().unwrap_or("").trim_matches('`').to_string();
                    let ctype = w.next().unwrap_or("").to_string();
                    if cname.is_empty() {
                        continue;
                    }
                    let auto = up.contains("AUTO_INCREMENT");
                    if up.contains("PRIMARY KEY") {
                        primary.push(cname.clone());
                    }
                    columns.push(json!({
                        "name": cname,
                        "sql_type": ctype,
                        "nullable": !up.contains("NOT NULL"),
                        "auto_increment": auto,
                        "wprust_type": wprust_column_type(&ctype, auto),
                    }));
                }
            }
        }
        out.push(json!({ "name": name, "columns": columns, "primary_key": primary, "indexes": indexes }));
        pos = start + "create table".len() + consumed.min(after.len());
        if pos >= sql.len() {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_table_is_parsed() {
        let sql = "CREATE TABLE IF NOT EXISTS `{$wpdb->prefix}woocs_stat` (
            `id` bigint(20) NOT NULL AUTO_INCREMENT,
            `currency` varchar(16) NOT NULL,
            `amount` decimal(15,4) DEFAULT NULL,
            `is_on` tinyint(1) NOT NULL DEFAULT 0,
            `intime` int(11) NOT NULL,
            PRIMARY KEY (`id`),
            KEY currency (currency)
        ) {$charset};";
        let t = parse_create_tables(sql);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0]["name"], "{prefix}woocs_stat");
        let cols = t[0]["columns"].as_array().unwrap();
        assert_eq!(cols.len(), 5);
        assert_eq!(cols[0]["wprust_type"], "id");
        assert_eq!(cols[1]["wprust_type"], json!({"varchar": 16}));
        assert_eq!(cols[2]["wprust_type"], "decimal");
        assert_eq!(cols[3]["wprust_type"], "bool");
        assert_eq!(t[0]["primary_key"], json!(["id"]));
        assert_eq!(t[0]["indexes"][0]["columns"], json!(["currency"]));
    }

    #[test]
    fn tables_are_extracted() {
        let t = tables_in("SELECT a FROM {$wpdb->prefix}postmeta pm JOIN {$wpdb->posts} p ON p.ID = pm.post_id WHERE x = %s");
        assert_eq!(t, vec!["{prefix}postmeta".to_string(), "{prefix}posts".to_string()]);
        assert_eq!(tables_in("SHOW TABLES LIKE '{$this->table}'"), vec!["{$this->table}".to_string()]);
    }
}
