//! wp-reverse: static analyzer that turns a WordPress plugin or theme (folder or .zip)
//! into one JSON map used to plan a migration to WP Rust. The analyzed code is data only:
//! it is parsed with tree-sitter and never executed.

mod assemble;
mod facts;
mod header;
mod input;
mod php;
mod sql;
mod summary;
mod types;
mod walker;

use rayon::prelude::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "wp-reverse <plugin-or-theme folder | .zip> [options]

Options:
  --out FILE          write the full JSON map to FILE (default: stdout)
  --summary FILE      also write a compact summary JSON to FILE
  --compact           no pretty-printing
  --skip-vendor       do not analyze vendor/ and node_modules/
  --exclude PREFIX    skip paths starting with PREFIX (repeatable)
  --dump-tree FILE    print the tree-sitter S-expression of one PHP file and exit
  -h, --help          this help";

fn php_parser() -> tree_sitter::Parser {
    let mut p = tree_sitter::Parser::new();
    p.set_language(&tree_sitter_php::LANGUAGE_PHP.into()).expect("tree-sitter-php grammar is compatible");
    p
}

/// Runs the whole analysis over an already loaded source set.
pub fn analyze(src: input::Source, label: &str) -> Value {
    // ---- kind, main file, headers
    let mut kind = "unknown".to_string();
    let mut main_file = None;
    let mut header = serde_json::Map::new();
    if let Some(style) = src.files.iter().find(|f| f.path == "style.css") {
        if let Some(d) = &style.data {
            let h = header::parse(d, header::THEME_KEYS);
            if h.contains_key("name") {
                kind = "theme".into();
                main_file = Some("style.css".to_string());
                header = h;
            }
        }
    }
    if kind == "unknown" {
        // plugin main file: a root PHP file with "Plugin Name:", else one level deeper
        for depth in 0..2 {
            let found = src.files.iter().find(|f| {
                f.path.ends_with(".php")
                    && f.path.matches('/').count() == depth
                    && f.data.as_ref().map(|d| header::parse(d, header::PLUGIN_KEYS).contains_key("name")).unwrap_or(false)
            });
            if let Some(f) = found {
                kind = "plugin".into();
                main_file = Some(f.path.clone());
                header = header::parse(f.data.as_deref().unwrap_or_default(), header::PLUGIN_KEYS);
                break;
            }
        }
    }
    let readme = src
        .files
        .iter()
        .find(|f| f.path.eq_ignore_ascii_case("readme.txt"))
        .and_then(|f| f.data.as_ref())
        .map(|d| header::parse_readme(d))
        .unwrap_or_default();
    let block_json: Vec<(String, Value)> = src
        .files
        .iter()
        .filter(|f| f.path.ends_with("block.json"))
        .filter_map(|f| f.data.as_ref().map(|d| (f.path.clone(), serde_json::from_slice(d).unwrap_or_else(|e| json!({ "parse_error": e.to_string() })))))
        .collect();

    // ---- parse PHP files in parallel; a panic in one file never stops the run
    let php: Vec<(&str, &[u8])> = src
        .files
        .iter()
        .filter(|f| {
            let l = f.path.to_ascii_lowercase();
            l.ends_with(".php") || l.ends_with(".inc") || l.ends_with(".phtml")
        })
        .filter_map(|f| f.data.as_deref().map(|d| (f.path.as_str(), d)))
        .collect();
    let facts: Vec<facts::FileFacts> = php
        .par_iter()
        .map_init(php_parser, |parser, (path, data)| {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| walker::analyze_file(path, data, parser))) {
                Ok(f) => f,
                Err(_) => {
                    *parser = php_parser();
                    facts::FileFacts {
                        parse_error: Some(json!({ "file": path, "error": "analyzer panicked on this file; it was skipped" })),
                        ..Default::default()
                    }
                }
            }
        })
        .collect();

    let extra = assemble::Extra {
        kind,
        main_file,
        header,
        readme,
        files: src.files.iter().map(|f| (f.path.clone(), f.size)).collect(),
        skipped: src.skipped.clone(),
        block_json,
        input: label.to_string(),
    };
    assemble::assemble(facts, extra)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{}", USAGE);
        return ExitCode::SUCCESS;
    }
    let mut input_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut summary_out: Option<PathBuf> = None;
    let mut compact = false;
    let mut filter = input::Filter { skip_vendor: false, exclude: Vec::new() };
    let mut i = 0;
    while i < args.len() {
        let a = args[i].clone();
        let mut next = || -> Option<String> {
            i += 1;
            args.get(i).cloned()
        };
        match a.as_str() {
            "--out" => out = next().map(PathBuf::from),
            "--summary" => summary_out = next().map(PathBuf::from),
            "--compact" => compact = true,
            "--skip-vendor" => filter.skip_vendor = true,
            "--exclude" => {
                if let Some(e) = next() {
                    filter.exclude.push(e)
                }
            }
            "--dump-tree" => {
                let Some(f) = next() else {
                    eprintln!("--dump-tree needs a file");
                    return ExitCode::from(2);
                };
                let data = match std::fs::read(&f) {
                    Ok(d) => d,
                    Err(e) => {
                        eprintln!("cannot read {}: {}", f, e);
                        return ExitCode::from(2);
                    }
                };
                match php_parser().parse(&data, None) {
                    Some(t) => println!("{}", t.root_node().to_sexp()),
                    None => eprintln!("parse failed"),
                }
                return ExitCode::SUCCESS;
            }
            s if s.starts_with("--") => {
                eprintln!("unknown option {}\n\n{}", s, USAGE);
                return ExitCode::from(2);
            }
            _ => input_path = Some(PathBuf::from(&a)),
        }
        i += 1;
    }
    let Some(path) = input_path else {
        eprintln!("{}", USAGE);
        return ExitCode::from(2);
    };
    // deep expression chains (long concatenations) need a big stack
    let pool = rayon::ThreadPoolBuilder::new().stack_size(256 * 1024 * 1024).build();
    let run = || -> Result<Value, String> {
        let src = input::load(&path, &filter)?;
        Ok(analyze(src, &path.display().to_string()))
    };
    let result = match pool {
        Ok(p) => p.install(run),
        Err(_) => run(),
    };
    let map = match result {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(1);
        }
    };
    let render = |v: &Value| if compact { serde_json::to_string(v) } else { serde_json::to_string_pretty(v) }.unwrap_or_default();
    if let Some(sp) = summary_out {
        if let Err(e) = std::fs::write(&sp, render(&summary::summarize(&map)) + "\n") {
            eprintln!("cannot write {}: {}", sp.display(), e);
            return ExitCode::from(1);
        }
    }
    match out {
        Some(o) => {
            if let Err(e) = std::fs::write(&o, render(&map) + "\n") {
                eprintln!("cannot write {}: {}", o.display(), e);
                return ExitCode::from(1);
            }
            eprintln!("wp-reverse: {} -> {}", path.display(), o.display());
            eprintln!("{}", serde_json::to_string(&map["summary"]).unwrap_or_default());
        }
        None => println!("{}", render(&map)),
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests;
