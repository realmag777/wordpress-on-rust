//! Interface translations from .po/.mo files, like WordPress (same text
//! domains, same file names), read once at start and kept in memory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default, Clone)]
pub struct Catalog {
    /// msgid (with "ctx\u{4}" prefix for contexts) -> translations (plural forms)
    pub entries: HashMap<String, Vec<String>>,
    pub plural: Option<PluralExpr>,
    pub nplurals: usize,
}

#[derive(Default)]
pub struct I18n {
    /// (domain, locale) -> catalog
    catalogs: HashMap<(String, String), Catalog>,
    pub locales: Vec<String>,
}

impl I18n {
    /// Loads `languages/<locale>.mo` and `languages/admin-<locale>.mo` into the
    /// "default" domain, `languages/plugins/<domain>-<locale>.mo` and the
    /// `languages/` folders of plugins and themes for their domains.
    pub fn load(lang_dir: &Path, domains: &[(String, PathBuf)], locales: &[String]) -> I18n {
        let mut i = I18n { catalogs: HashMap::new(), locales: locales.to_vec() };
        for loc in locales {
            if loc == "en_US" {
                continue;
            }
            let mut def = Catalog::default();
            for f in [format!("{loc}"), format!("admin-{loc}"), format!("wprust-{loc}")] {
                if let Some(c) = load_file(&lang_dir.join(&f)) {
                    def.merge(c);
                }
            }
            if !def.entries.is_empty() {
                i.catalogs.insert(("default".into(), loc.clone()), def);
            }
            for (domain, dir) in domains {
                let mut c = Catalog::default();
                for cand in [lang_dir.join("plugins").join(format!("{domain}-{loc}")), lang_dir.join("themes").join(format!("{domain}-{loc}")), dir.join(format!("{domain}-{loc}")), dir.join(loc)] {
                    if let Some(x) = load_file(&cand) {
                        c.merge(x);
                    }
                }
                if !c.entries.is_empty() {
                    i.catalogs.insert((domain.clone(), loc.clone()), c);
                }
            }
        }
        i
    }

    /// Locales that have a core translation file in languages/.
    pub fn available_locales(lang_dir: &Path) -> Vec<String> {
        let mut v = Vec::new();
        if let Ok(rd) = std::fs::read_dir(lang_dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if let Some(stem) = n.strip_suffix(".mo").or_else(|| n.strip_suffix(".po")) {
                    if !stem.contains('-') && stem.contains('_') || stem.len() == 2 {
                        if !v.contains(&stem.to_string()) {
                            v.push(stem.to_string());
                        }
                    }
                }
            }
        }
        v.sort();
        v
    }

    pub fn t(&self, text: &str, domain: &str, locale: &str) -> String {
        self.catalogs
            .get(&(domain.to_string(), locale.to_string()))
            .and_then(|c| c.entries.get(text))
            .and_then(|v| v.first())
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| text.to_string())
    }

    pub fn tx(&self, text: &str, ctx: &str, domain: &str, locale: &str) -> String {
        let key = format!("{ctx}\u{4}{text}");
        self.catalogs
            .get(&(domain.to_string(), locale.to_string()))
            .and_then(|c| c.entries.get(&key))
            .and_then(|v| v.first())
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| self.t(text, domain, locale))
    }

    pub fn tn(&self, single: &str, plural: &str, n: i64, domain: &str, locale: &str) -> String {
        if let Some(c) = self.catalogs.get(&(domain.to_string(), locale.to_string())) {
            if let Some(v) = c.entries.get(single) {
                let idx = c.plural.as_ref().map(|p| p.eval(n) as usize).unwrap_or(if n == 1 { 0 } else { 1 });
                if let Some(s) = v.get(idx).or(v.last()).filter(|s| !s.is_empty()) {
                    return s.clone();
                }
            }
        }
        if n == 1 { single.to_string() } else { plural.to_string() }
    }

    pub fn has_locale(&self, locale: &str) -> bool {
        self.catalogs.keys().any(|(_, l)| l == locale)
    }
}

impl Catalog {
    fn merge(&mut self, other: Catalog) {
        if self.plural.is_none() {
            self.plural = other.plural;
            self.nplurals = other.nplurals;
        }
        self.entries.extend(other.entries);
    }
}

fn load_file(stem: &Path) -> Option<Catalog> {
    let mo = stem.with_extension("mo");
    if let Ok(b) = std::fs::read(&mo) {
        if let Some(c) = parse_mo(&b) {
            return Some(c);
        }
    }
    let po = stem.with_extension("po");
    std::fs::read_to_string(po).ok().map(|s| parse_po(&s))
}

/// Parses a GNU gettext .mo file.
pub fn parse_mo(b: &[u8]) -> Option<Catalog> {
    if b.len() < 28 {
        return None;
    }
    let magic = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let le = match magic {
        0x950412de => true,
        0xde120495 => false,
        _ => return None,
    };
    let rd = |o: usize| -> Option<u32> {
        let s = b.get(o..o + 4)?;
        Some(if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
    };
    let n = rd(8)? as usize;
    let orig = rd(12)? as usize;
    let trans = rd(16)? as usize;
    let mut c = Catalog::default();
    for i in 0..n {
        let ol = rd(orig + i * 8)? as usize;
        let oo = rd(orig + i * 8 + 4)? as usize;
        let tl = rd(trans + i * 8)? as usize;
        let to = rd(trans + i * 8 + 4)? as usize;
        let o = String::from_utf8_lossy(b.get(oo..oo + ol)?).to_string();
        let t = String::from_utf8_lossy(b.get(to..to + tl)?).to_string();
        if o.is_empty() {
            parse_header(&t, &mut c);
            continue;
        }
        let key = o.split('\0').next().unwrap_or("").to_string();
        c.entries.insert(key, t.split('\0').map(String::from).collect());
    }
    Some(c)
}

fn parse_header(h: &str, c: &mut Catalog) {
    for line in h.lines() {
        if let Some(rest) = line.strip_prefix("Plural-Forms:") {
            for part in rest.split(';') {
                let part = part.trim();
                if let Some(n) = part.strip_prefix("nplurals=") {
                    c.nplurals = n.trim().parse().unwrap_or(2);
                } else if let Some(e) = part.strip_prefix("plural=") {
                    c.plural = PluralExpr::parse(e.trim());
                }
            }
        }
    }
}

/// Minimal .po parser (msgctxt, msgid, msgid_plural, msgstr, msgstr[n]).
pub fn parse_po(s: &str) -> Catalog {
    let mut c = Catalog::default();
    let mut ctx: Option<String> = None;
    let mut id = String::new();
    let mut strs: Vec<String> = Vec::new();
    let mut cur: u8 = 0; // 1 ctx, 2 id, 3 plural, 4 str
    let flush = |c: &mut Catalog, ctx: &mut Option<String>, id: &mut String, strs: &mut Vec<String>| {
        if id.is_empty() && !strs.is_empty() {
            parse_header(&strs[0], c);
        } else if !id.is_empty() {
            let key = match ctx.take() {
                Some(x) => format!("{x}\u{4}{id}"),
                None => id.clone(),
            };
            c.entries.insert(key, std::mem::take(strs));
        }
        id.clear();
        strs.clear();
    };
    for line in s.lines().map(str::trim) {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let unq = |x: &str| -> String {
            let x = x.trim();
            let x = x.strip_prefix('"').and_then(|y| y.strip_suffix('"')).unwrap_or(x);
            x.replace("\\n", "\n").replace("\\\"", "\"").replace("\\t", "\t").replace("\\\\", "\\")
        };
        if let Some(r) = line.strip_prefix("msgctxt ") {
            if !strs.is_empty() {
                flush(&mut c, &mut ctx, &mut id, &mut strs);
            }
            ctx = Some(unq(r));
            cur = 1;
        } else if let Some(r) = line.strip_prefix("msgid_plural ") {
            let _ = unq(r);
            cur = 3;
        } else if let Some(r) = line.strip_prefix("msgid ") {
            if !strs.is_empty() {
                flush(&mut c, &mut ctx, &mut id, &mut strs);
            }
            id = unq(r);
            cur = 2;
        } else if line.starts_with("msgstr") {
            let r = line.split_once(' ').map(|x| x.1).unwrap_or("");
            strs.push(unq(r));
            cur = 4;
        } else if line.starts_with('"') {
            let v = unq(line);
            match cur {
                1 => {
                    if let Some(x) = ctx.as_mut() {
                        x.push_str(&v)
                    }
                }
                2 => id.push_str(&v),
                4 => {
                    if let Some(x) = strs.last_mut() {
                        x.push_str(&v)
                    }
                }
                _ => {}
            }
        }
    }
    flush(&mut c, &mut ctx, &mut id, &mut strs);
    c
}

/// Plural-Forms expression (C syntax subset).
#[derive(Debug, Clone)]
pub enum PluralExpr {
    N,
    Num(i64),
    Un(char, Box<PluralExpr>),
    Bin(String, Box<PluralExpr>, Box<PluralExpr>),
    Tern(Box<PluralExpr>, Box<PluralExpr>, Box<PluralExpr>),
}

impl PluralExpr {
    pub fn parse(s: &str) -> Option<PluralExpr> {
        let toks = tokenize(s);
        let mut p = 0;
        let e = parse_tern(&toks, &mut p)?;
        Some(e)
    }
    pub fn eval(&self, n: i64) -> i64 {
        match self {
            PluralExpr::N => n,
            PluralExpr::Num(x) => *x,
            PluralExpr::Un(_, e) => (e.eval(n) == 0) as i64,
            PluralExpr::Tern(c, a, b) => {
                if c.eval(n) != 0 {
                    a.eval(n)
                } else {
                    b.eval(n)
                }
            }
            PluralExpr::Bin(op, a, b) => {
                let (x, y) = (a.eval(n), b.eval(n));
                match op.as_str() {
                    "||" => (x != 0 || y != 0) as i64,
                    "&&" => (x != 0 && y != 0) as i64,
                    "==" => (x == y) as i64,
                    "!=" => (x != y) as i64,
                    "<" => (x < y) as i64,
                    ">" => (x > y) as i64,
                    "<=" => (x <= y) as i64,
                    ">=" => (x >= y) as i64,
                    "%" => {
                        if y == 0 {
                            0
                        } else {
                            x % y
                        }
                    }
                    "+" => x + y,
                    "-" => x - y,
                    "*" => x * y,
                    "/" => {
                        if y == 0 {
                            0
                        } else {
                            x / y
                        }
                    }
                    _ => 0,
                }
            }
        }
    }
}

fn tokenize(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() || ch == ';' {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() {
            let mut j = i;
            while j < c.len() && c[j].is_ascii_digit() {
                j += 1;
            }
            v.push(c[i..j].iter().collect());
            i = j;
            continue;
        }
        let two: String = c[i..(i + 2).min(c.len())].iter().collect();
        if ["||", "&&", "==", "!=", "<=", ">="].contains(&two.as_str()) {
            v.push(two);
            i += 2;
            continue;
        }
        v.push(ch.to_string());
        i += 1;
    }
    v
}

fn parse_tern(t: &[String], p: &mut usize) -> Option<PluralExpr> {
    let c = parse_bin(t, p, 0)?;
    if t.get(*p).map(|s| s == "?").unwrap_or(false) {
        *p += 1;
        let a = parse_tern(t, p)?;
        if t.get(*p).map(|s| s == ":").unwrap_or(false) {
            *p += 1;
        }
        let b = parse_tern(t, p)?;
        return Some(PluralExpr::Tern(Box::new(c), Box::new(a), Box::new(b)));
    }
    Some(c)
}

const LEVELS: &[&[&str]] = &[&["||"], &["&&"], &["==", "!="], &["<", ">", "<=", ">="], &["+", "-"], &["*", "/", "%"]];

fn parse_bin(t: &[String], p: &mut usize, level: usize) -> Option<PluralExpr> {
    if level >= LEVELS.len() {
        return parse_unary(t, p);
    }
    let mut left = parse_bin(t, p, level + 1)?;
    while let Some(op) = t.get(*p).filter(|s| LEVELS[level].contains(&s.as_str())).cloned() {
        *p += 1;
        let right = parse_bin(t, p, level + 1)?;
        left = PluralExpr::Bin(op, Box::new(left), Box::new(right));
    }
    Some(left)
}

fn parse_unary(t: &[String], p: &mut usize) -> Option<PluralExpr> {
    let tok = t.get(*p)?.clone();
    *p += 1;
    match tok.as_str() {
        "n" => Some(PluralExpr::N),
        "!" => Some(PluralExpr::Un('!', Box::new(parse_unary(t, p)?))),
        "(" => {
            let e = parse_tern(t, p)?;
            if t.get(*p).map(|s| s == ")").unwrap_or(false) {
                *p += 1;
            }
            Some(e)
        }
        num => num.parse().ok().map(PluralExpr::Num),
    }
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Formats "YYYY-MM-DD HH:MM:SS" with a PHP/WordPress date format string.
pub fn format_date(dt: &str, fmt: &str) -> String {
    use chrono::{Datelike, Timelike};
    let Some(d) = crate::util::parse_dt(dt) else { return dt.to_string() };
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            'd' => out.push_str(&format!("{:02}", d.day())),
            'j' => out.push_str(&d.day().to_string()),
            'D' => out.push_str(&DAYS[d.weekday().num_days_from_sunday() as usize][..3]),
            'l' => out.push_str(DAYS[d.weekday().num_days_from_sunday() as usize]),
            'N' => out.push_str(&d.weekday().number_from_monday().to_string()),
            'w' => out.push_str(&d.weekday().num_days_from_sunday().to_string()),
            'S' => out.push_str(match d.day() {
                1 | 21 | 31 => "st",
                2 | 22 => "nd",
                3 | 23 => "rd",
                _ => "th",
            }),
            'z' => out.push_str(&(d.ordinal0()).to_string()),
            'F' => out.push_str(MONTHS[d.month0() as usize]),
            'M' => out.push_str(&MONTHS[d.month0() as usize][..3]),
            'm' => out.push_str(&format!("{:02}", d.month())),
            'n' => out.push_str(&d.month().to_string()),
            'Y' => out.push_str(&d.year().to_string()),
            'y' => out.push_str(&format!("{:02}", d.year() % 100)),
            'a' => out.push_str(if d.hour() < 12 { "am" } else { "pm" }),
            'A' => out.push_str(if d.hour() < 12 { "AM" } else { "PM" }),
            'g' => out.push_str(&(if d.hour() % 12 == 0 { 12 } else { d.hour() % 12 }).to_string()),
            'h' => out.push_str(&format!("{:02}", if d.hour() % 12 == 0 { 12 } else { d.hour() % 12 })),
            'G' => out.push_str(&d.hour().to_string()),
            'H' => out.push_str(&format!("{:02}", d.hour())),
            'i' => out.push_str(&format!("{:02}", d.minute())),
            's' => out.push_str(&format!("{:02}", d.second())),
            'U' => out.push_str(&d.and_utc().timestamp().to_string()),
            'c' => out.push_str(&d.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()),
            'r' => out.push_str(&d.format("%a, %d %b %Y %H:%M:%S +0000").to_string()),
            'T' | 'e' => out.push_str("UTC"),
            'O' => out.push_str("+0000"),
            'P' => out.push_str("+00:00"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_plurals() {
        let e = PluralExpr::parse("(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2)").unwrap();
        assert_eq!(e.eval(1), 0);
        assert_eq!(e.eval(3), 1);
        assert_eq!(e.eval(5), 2);
        assert_eq!(e.eval(11), 2);
        assert_eq!(e.eval(21), 0);
    }

    #[test]
    fn po_parse() {
        let c = parse_po("msgid \"\"\nmsgstr \"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\nmsgid \"Posts\"\nmsgstr \"Записи\"\n\nmsgctxt \"post\"\nmsgid \"Add New\"\nmsgstr \"Добавить\"\n");
        assert_eq!(c.entries.get("Posts").unwrap()[0], "Записи");
        assert_eq!(c.entries.get("post\u{4}Add New").unwrap()[0], "Добавить");
        assert_eq!(c.nplurals, 2);
    }

    #[test]
    fn dates() {
        assert_eq!(format_date("2026-10-05 14:07:00", "F j, Y"), "October 5, 2026");
        assert_eq!(format_date("2026-10-05 14:07:00", "g:i a"), "2:07 pm");
        assert_eq!(format_date("2026-10-05 14:07:00", "Y/m/d \\a\\t H:i"), "2026/10/05 at 14:07");
    }
}
