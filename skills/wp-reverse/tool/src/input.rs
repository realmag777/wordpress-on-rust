//! Loads a plugin or theme from a folder or a .zip archive. Only files the analyzer reads
//! (PHP, block.json, style.css, readme.txt) are kept in memory; everything else is listed with its size.

use std::fs;
use std::io::Read;
use std::path::Path;

pub struct SourceFile {
    /// path relative to the plugin/theme root, with forward slashes
    pub path: String,
    pub size: u64,
    /// file content, only for files the analyzer needs
    pub data: Option<Vec<u8>>,
}

pub struct Source {
    pub files: Vec<SourceFile>,
    /// size limit for parsed files; bigger files are listed but skipped
    pub skipped: Vec<(String, String)>,
}

pub const MAX_PARSE_BYTES: u64 = 4 * 1024 * 1024;

pub fn wants_content(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    lower.ends_with(".php")
        || lower.ends_with(".inc")
        || lower.ends_with(".phtml")
        || name == "block.json"
        || name == "style.css"
        || name == "readme.txt"
        || name == "theme.json"
}

pub struct Filter {
    pub skip_vendor: bool,
    pub exclude: Vec<String>,
}

impl Filter {
    pub fn excluded(&self, path: &str) -> bool {
        if self.skip_vendor {
            let p = format!("/{}", path);
            if p.contains("/vendor/") || p.contains("/node_modules/") {
                return true;
            }
        }
        self.exclude.iter().any(|e| path.starts_with(e.trim_start_matches("./")))
    }
}

/// Removes a single common top folder (zip of `plugin-slug/...`).
fn strip_common_root(files: &mut [SourceFile]) {
    let first = match files.first() {
        Some(f) => f.path.split('/').next().unwrap_or("").to_string(),
        None => return,
    };
    if first.is_empty() || !files.iter().all(|f| f.path.starts_with(&format!("{}/", first))) {
        return;
    }
    let cut = first.len() + 1;
    for f in files.iter_mut() {
        f.path = f.path[cut..].to_string();
    }
}

pub fn load(path: &Path, filter: &Filter) -> Result<Source, String> {
    let mut src = Source { files: Vec::new(), skipped: Vec::new() };
    if path.is_dir() {
        for entry in walkdir::WalkDir::new(path).follow_links(false).sort_by_file_name() {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    src.skipped.push((e.path().map(|p| p.display().to_string()).unwrap_or_default(), e.to_string()));
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(path)
                .unwrap_or(entry.path())
                .to_string_lossy()
                .replace('\\', "/");
            if filter.excluded(&rel) {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let data = if wants_content(&rel) {
                if size > MAX_PARSE_BYTES {
                    src.skipped.push((rel.clone(), format!("larger than {} bytes", MAX_PARSE_BYTES)));
                    None
                } else {
                    match fs::read(entry.path()) {
                        Ok(d) => Some(d),
                        Err(e) => {
                            src.skipped.push((rel.clone(), e.to_string()));
                            None
                        }
                    }
                }
            } else {
                None
            };
            src.files.push(SourceFile { path: rel, size, data });
        }
    } else if path.extension().map(|e| e.eq_ignore_ascii_case("zip")).unwrap_or(false) {
        let f = fs::File::open(path).map_err(|e| format!("cannot open {}: {}", path.display(), e))?;
        let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("bad zip: {}", e))?;
        for i in 0..zip.len() {
            let mut entry = match zip.by_index(i) {
                Ok(e) => e,
                Err(e) => {
                    src.skipped.push((format!("#{}", i), e.to_string()));
                    continue;
                }
            };
            if entry.is_dir() {
                continue;
            }
            // enclosed_name rejects absolute paths and `..` (zip-slip); we never write files anyway
            let Some(name) = entry.enclosed_name() else {
                src.skipped.push((entry.name().to_string(), "unsafe path in zip".into()));
                continue;
            };
            let rel = name.to_string_lossy().replace('\\', "/");
            let size = entry.size();
            let data = if wants_content(&rel) && size <= MAX_PARSE_BYTES {
                let mut buf = Vec::with_capacity(size as usize);
                match entry.by_ref().take(MAX_PARSE_BYTES + 1).read_to_end(&mut buf) {
                    Ok(_) => Some(buf),
                    Err(e) => {
                        src.skipped.push((rel.clone(), e.to_string()));
                        None
                    }
                }
            } else {
                if wants_content(&rel) {
                    src.skipped.push((rel.clone(), format!("larger than {} bytes", MAX_PARSE_BYTES)));
                }
                None
            };
            src.files.push(SourceFile { path: rel, size, data });
        }
        strip_common_root(&mut src.files);
        src.files.retain(|f| !filter.excluded(&f.path));
        src.files.sort_by(|a, b| a.path.cmp(&b.path));
    } else {
        return Err(format!("{} is neither a folder nor a .zip", path.display()));
    }
    Ok(src)
}
