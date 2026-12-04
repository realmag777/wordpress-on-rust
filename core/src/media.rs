//! Media library (constitution 7.10, security law 6): uploads go to
//! uploads/YYYY/MM/, size and type rules come from system.json, the content
//! is sniffed (the extension alone is never trusted), executable and
//! scriptable files are refused, image sub-sizes are generated.

use crate::app::App;
use crate::content::{self, PostInput};
use anyhow::{anyhow, bail, Result};
use image::GenericImageView;
use serde_json::{json, Map, Value as Json};
use std::path::{Path, PathBuf};

/// Never stored, whatever system.json says.
const FORBIDDEN_EXT: &[&str] = &[
    "php", "phtml", "php3", "php4", "php5", "phar", "pl", "py", "cgi", "sh", "bash", "exe", "dll", "so", "bat", "cmd", "com", "msi",
    "jar", "js", "mjs", "html", "htm", "xhtml", "shtml", "svg", "svgz", "xml", "asp", "aspx", "jsp", "wasm", "htaccess", "ps1", "vbs",
];

fn ext_of(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Detects the real type from the bytes.
pub fn sniff(data: &[u8]) -> Option<String> {
    infer::get(data).map(|t| t.mime_type().to_string())
}

fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut n = 1;
    while p.exists() {
        p = dir.join(format!("{stem}-{n}.{ext}"));
        n += 1;
    }
    p
}

/// Validates and stores an upload; returns the attachment id.
pub async fn upload(app: &App, filename: &str, data: &[u8], user_id: i64, parent: Option<i64>) -> Result<i64> {
    let cfg = app.cfg();
    let max = cfg.media.max_upload_mb * 1024 * 1024;
    if data.is_empty() {
        bail!("The uploaded file is empty.");
    }
    if data.len() as u64 > max {
        bail!("The uploaded file exceeds the maximum upload size for this site ({} MB).", cfg.media.max_upload_mb);
    }
    let base = Path::new(filename).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let ext = ext_of(&base);
    if ext.is_empty() || FORBIDDEN_EXT.contains(&ext.as_str()) {
        crate::security::event(app, "upload_refused", "-", Some(user_id), &format!("forbidden extension: {base}"));
        bail!("Sorry, you are not allowed to upload this file type.");
    }
    let sniffed = sniff(data).ok_or_else(|| anyhow!("Sorry, the file type could not be recognised from its content."))?;
    if !cfg.media.allowed_types.contains(&sniffed) {
        crate::security::event(app, "upload_refused", "-", Some(user_id), &format!("type {sniffed} not allowed: {base}"));
        bail!("Sorry, you are not allowed to upload this file type.");
    }
    let by_ext = mime_guess::from_ext(&ext).first_raw().unwrap_or("");
    let same_family = by_ext == sniffed || (by_ext == "image/jpeg" && sniffed == "image/jpeg") || (ext == "jpg" && sniffed == "image/jpeg");
    if !same_family {
        crate::security::event(app, "upload_refused", "-", Some(user_id), &format!("extension .{ext} does not match content {sniffed}"));
        bail!("Sorry, the file extension does not match the file content.");
    }
    let name_filtered = crate::hooks::apply_filters(app, "upload_filename", Json::String(base.clone()), &json!({"mime": sniffed})).await?;
    let stem_src = Path::new(name_filtered.as_str().unwrap_or(&base)).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut stem = crate::util::slugify(&stem_src);
    if stem.is_empty() {
        stem = "file".into();
    }
    let sub = if app.settings.get_bool(&app.reg, "media", "uploads_use_yearmonth_folders") {
        chrono::Utc::now().format("%Y/%m").to_string()
    } else {
        String::new()
    };
    let dir = app.paths.uploads().join(&sub);
    std::fs::create_dir_all(&dir)?;
    let ext = if ext == "jpeg" { "jpg".to_string() } else { ext };
    let path = unique_path(&dir, &stem, &ext);
    std::fs::write(&path, data)?;
    let file_name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let rel = if sub.is_empty() { file_name.clone() } else { format!("{sub}/{file_name}") };

    let mut metadata = Map::new();
    metadata.insert("file".into(), json!(rel));
    metadata.insert("filesize".into(), json!(data.len()));
    if matches!(sniffed.as_str(), "image/jpeg" | "image/png" | "image/webp" | "image/gif") {
        match make_sizes(app, &path, &dir, &sniffed) {
            Ok((w, h, sizes)) => {
                metadata.insert("width".into(), json!(w));
                metadata.insert("height".into(), json!(h));
                metadata.insert("sizes".into(), Json::Object(sizes));
            }
            Err(e) => app.log("warn", "media", &format!("sub-sizes of {rel} not generated: {e}")),
        }
    }
    let mut meta = Map::new();
    meta.insert("attached_file".into(), json!(rel));
    meta.insert("attachment_metadata".into(), Json::Object(metadata));
    let id = content::save(
        app,
        PostInput {
            ptype: Some("attachment".into()),
            status: Some("inherit".into()),
            title: Some(stem_src.replace(['-', '_'], " ")),
            mime: Some(sniffed.clone()),
            parent_id: parent,
            author_id: Some(user_id),
            slug: Some(stem.clone()),
            meta,
            ..Default::default()
        },
        None,
    )
    .await?;
    if let Some(p) = content::get(app, id).await? {
        crate::hooks::do_action(app, "media_uploaded", &content::view(app, &p, None, false).await?).await?;
    }
    Ok(id)
}

/// Generates the image sizes of system.json that an image attachment lacks (all of them with
/// `all`), like the Regenerate Thumbnails plugin; returns (images checked, images changed).
pub async fn regenerate(app: &App, all: bool) -> Result<(usize, usize)> {
    use wprust_types::query::{OneOrMany, QuerySpec};
    let wanted: Vec<String> = app.cfg().media.image_sizes.keys().cloned().collect();
    let (mut checked, mut changed, mut page) = (0, 0, 1);
    loop {
        let spec = QuerySpec {
            types: Some(OneOrMany::One("attachment".into())),
            status: Some(OneOrMany::One("inherit".into())),
            mime: Some("image".into()),
            order: Some("id_desc".into()),
            limit: Some(100),
            page: Some(page),
            ..Default::default()
        };
        let r = crate::query::run(app, &spec).await?;
        if r.items.is_empty() {
            break;
        }
        for it in &r.items {
            let Some(id) = it["id"].as_i64() else { continue };
            checked += 1;
            let db = content::db_for(app, "attachment");
            let obj = crate::meta::Obj::post("attachment", id);
            let file = crate::meta::get(app, &db, &obj, "attached_file", None).await?.as_str().unwrap_or("").to_string();
            let mut md = crate::meta::get(app, &db, &obj, "attachment_metadata", None).await?;
            let have: Vec<String> = md.get("sizes").and_then(|s| s.as_object()).map(|s| s.keys().cloned().collect()).unwrap_or_default();
            if file.is_empty() || (!all && wanted.iter().all(|w| have.contains(w))) {
                continue;
            }
            let path = app.paths.uploads().join(&file);
            let Some(dir) = path.parent().map(Path::to_path_buf) else { continue };
            let Some(mime) = std::fs::read(&path).ok().and_then(|d| sniff(&d)) else {
                app.log("warn", "media", &format!("regenerate: {file} is missing or unreadable"));
                continue;
            };
            match make_sizes(app, &path, &dir, &mime) {
                Ok((w, h, sizes)) => {
                    if !md.is_object() {
                        md = json!({"file": file});
                    }
                    md["width"] = json!(w);
                    md["height"] = json!(h);
                    md["sizes"] = Json::Object(sizes);
                    crate::meta::set(app, &db, &obj, "attachment_metadata", &md, None).await?;
                    changed += 1;
                }
                Err(e) => app.log("warn", "media", &format!("regenerate {file}: {e}")),
            }
        }
        page += 1;
    }
    Ok((checked, changed))
}

/// Generates the image sizes of system.json; returns (width, height, sizes).
fn make_sizes(app: &App, path: &Path, dir: &Path, mime: &str) -> Result<(u32, u32, Map<String, Json>)> {
    let img = image::open(path)?;
    let (w, h) = img.dimensions();
    let mut sizes = Map::new();
    let cfg = app.cfg();
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let convert = cfg.media.convert_to.clone().unwrap_or_default();
    let (out_ext, out_mime, fmt) = match convert.as_str() {
        "webp" => ("webp", "image/webp", image::ImageFormat::WebP),
        "jpeg" => ("jpg", "image/jpeg", image::ImageFormat::Jpeg),
        "png" => ("png", "image/png", image::ImageFormat::Png),
        _ => match mime {
            "image/png" => ("png", "image/png", image::ImageFormat::Png),
            "image/webp" => ("webp", "image/webp", image::ImageFormat::WebP),
            "image/gif" => ("gif", "image/gif", image::ImageFormat::Gif),
            _ => ("jpg", "image/jpeg", image::ImageFormat::Jpeg),
        },
    };
    for (name, (sw, sh, crop)) in &cfg.media.image_sizes {
        let (sw, sh) = (*sw, *sh);
        if (sw == 0 || w <= sw) && (sh == 0 || h <= sh) {
            continue; // never upscale, like WordPress
        }
        let resized = if *crop && sw > 0 && sh > 0 {
            img.resize_to_fill(sw, sh, image::imageops::FilterType::Lanczos3)
        } else {
            img.resize(if sw == 0 { u32::MAX } else { sw }, if sh == 0 { u32::MAX } else { sh }, image::imageops::FilterType::Lanczos3)
        };
        let (rw, rh) = resized.dimensions();
        let file = format!("{stem}-{rw}x{rh}.{out_ext}");
        let out = dir.join(&file);
        let to_save = if fmt == image::ImageFormat::Jpeg { image::DynamicImage::ImageRgb8(resized.to_rgb8()) } else { resized };
        to_save.save_with_format(&out, fmt)?;
        sizes.insert(name.clone(), json!({"file": file, "width": rw, "height": rh, "mime_type": out_mime}));
    }
    Ok((w, h, sizes))
}

pub async fn attachment_view(app: &App, id: i64) -> Result<Option<Json>> {
    let Some(p) = content::get(app, id).await? else { return Ok(None) };
    if p.ptype != "attachment" {
        return Ok(None);
    }
    let db = content::db_for(app, "attachment");
    let obj = crate::meta::Obj::post("attachment", id);
    let file = crate::meta::get(app, &db, &obj, "attached_file", None).await?.as_str().unwrap_or("").to_string();
    let md = crate::meta::get(app, &db, &obj, "attachment_metadata", None).await?;
    let alt = crate::meta::get(app, &db, &obj, "alt", None).await?;
    let base = format!("{}/uploads/", app.site_url());
    let dir = file.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
    let mut sizes = Map::new();
    if let Some(s) = md.get("sizes").and_then(|s| s.as_object()) {
        for (k, v) in s {
            sizes.insert(
                k.clone(),
                json!({"url": format!("{base}{dir}{}", v["file"].as_str().unwrap_or("")), "width": v["width"], "height": v["height"], "mime": v["mime_type"]}),
            );
        }
    }
    sizes.insert("full".into(), json!({"url": format!("{base}{file}"), "width": md["width"], "height": md["height"], "mime": p.mime}));
    Ok(Some(json!({
        "id": id,
        "title": p.title,
        "caption": p.excerpt,
        "description": p.content,
        "alt": alt.as_str().unwrap_or(""),
        "mime": p.mime,
        "url": format!("{base}{file}"),
        "file": file,
        "filename": file.rsplit('/').next().unwrap_or(""),
        "width": md["width"],
        "height": md["height"],
        "filesize": md["filesize"],
        "sizes": sizes,
        "date": p.created,
        "author_id": p.author_id,
        "parent_id": p.parent_id,
    })))
}

/// The file of an attachment on disk and its path relative to uploads/.
async fn original_path(app: &App, id: i64) -> Result<(PathBuf, String)> {
    let db = content::db_for(app, "attachment");
    let obj = crate::meta::Obj::post("attachment", id);
    let file = crate::meta::get(app, &db, &obj, "attached_file", None).await?.as_str().unwrap_or("").to_string();
    if file.is_empty() {
        bail!("Image could not be processed.");
    }
    Ok((safe_join(&app.paths.uploads(), &file)?, file))
}

/// Crops a region of an image attachment into a new PNG attachment of dst_w x dst_h (WordPress' crop-image).
pub async fn crop(app: &App, id: i64, region: (u32, u32, u32, u32), dst: (u32, u32), user_id: i64) -> Result<i64> {
    let (path, file) = original_path(app, id).await?;
    let img = image::open(&path)?;
    let (iw, ih) = img.dimensions();
    let (x, y, w, h) = region;
    if w == 0 || h == 0 || x.saturating_add(w) > iw || y.saturating_add(h) > ih {
        bail!("Image could not be processed.");
    }
    let (dw, dh) = (if dst.0 == 0 { w } else { dst.0 }.clamp(16, 2048), if dst.1 == 0 { h } else { dst.1 }.clamp(16, 2048));
    let out = img.crop_imm(x, y, w, h).resize_exact(dw, dh, image::imageops::FilterType::Lanczos3);
    let mut buf = std::io::Cursor::new(Vec::new());
    out.write_to(&mut buf, image::ImageFormat::Png)?;
    let stem = Path::new(&file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
    upload(app, &format!("cropped-{stem}.png"), &buf.into_inner(), user_id, None).await
}

/// Square PNG sub-sizes of an image attachment (the site icon: 32, 180, 192, 270), recorded in its
/// metadata as "site_icon-<n>" so they are deleted with it. Returns {"<n>": url}.
pub async fn square_sizes(app: &App, id: i64, sizes: &[u32]) -> Result<Map<String, Json>> {
    let (path, file) = original_path(app, id).await?;
    let img = image::open(&path)?;
    let dir = path.parent().ok_or_else(|| anyhow!("no upload dir"))?.to_path_buf();
    let rel_dir = file.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
    let stem = Path::new(&file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "icon".into());
    let db = content::db_for(app, "attachment");
    let obj = crate::meta::Obj::post("attachment", id);
    let mut md = crate::meta::get(app, &db, &obj, "attachment_metadata", None).await?;
    if !md.is_object() {
        md = json!({});
    }
    let mut urls = Map::new();
    for &n in sizes {
        let name = format!("{stem}-{n}x{n}.png");
        img.resize_to_fill(n, n, image::imageops::FilterType::Lanczos3).save_with_format(dir.join(&name), image::ImageFormat::Png)?;
        md["sizes"][format!("site_icon-{n}")] = json!({"file": name, "width": n, "height": n, "mime_type": "image/png"});
        urls.insert(n.to_string(), json!(format!("{}/uploads/{rel_dir}{name}", app.site_url())));
    }
    crate::meta::set(app, &db, &obj, "attachment_metadata", &md, None).await?;
    Ok(urls)
}

/// The <link rel="icon"> tags of the site icon (wp_site_icon()), empty without one.
pub fn site_icon_tags(app: &App) -> String {
    let s = app.settings.get(&app.reg, "general", "site_icon_sizes");
    let u = |n: &str| s.get(n).and_then(|v| v.as_str()).map(crate::util::html_escape);
    let mut h = String::new();
    if let Some(v) = u("32") {
        h.push_str(&format!("<link rel=\"icon\" href=\"{v}\" sizes=\"32x32\">\n"));
    }
    if let Some(v) = u("192") {
        h.push_str(&format!("<link rel=\"icon\" href=\"{v}\" sizes=\"192x192\">\n"));
    }
    if let Some(v) = u("180") {
        h.push_str(&format!("<link rel=\"apple-touch-icon\" href=\"{v}\">\n"));
    }
    if let Some(v) = u("270") {
        h.push_str(&format!("<meta name=\"msapplication-TileImage\" content=\"{v}\">\n"));
    }
    h
}

/// The files of an attachment on disk: the original and every sub-size (read before the post is deleted).
pub async fn files_of(app: &App, id: i64) -> Result<Vec<PathBuf>> {
    let db = content::db_for(app, "attachment");
    let obj = crate::meta::Obj::post("attachment", id);
    let file = crate::meta::get(app, &db, &obj, "attached_file", None).await?;
    let md = crate::meta::get(app, &db, &obj, "attachment_metadata", None).await?;
    let Some(file) = file.as_str().filter(|f| !f.is_empty()) else { return Ok(Vec::new()) };
    let main = safe_join(&app.paths.uploads(), file)?;
    let mut out = Vec::new();
    if let (Some(dir), Some(sizes)) = (main.parent(), md.get("sizes").and_then(|s| s.as_object())) {
        for v in sizes.values() {
            if let Some(p) = v["file"].as_str().and_then(|f| safe_join(dir, f).ok()) {
                out.push(p);
            }
        }
    }
    out.push(main);
    Ok(out)
}

/// Joins a relative path under a root and refuses traversal.
pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf> {
    let rel = rel.trim_start_matches('/');
    if rel.split(['/', '\\']).any(|c| c == ".." || c.contains(':')) || rel.contains('\0') {
        bail!("invalid path");
    }
    Ok(root.join(rel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_is_refused() {
        let r = Path::new("/site/uploads");
        assert!(safe_join(r, "2026/10/a.jpg").is_ok());
        assert!(safe_join(r, "../system.json").is_err());
        assert!(safe_join(r, "2026/../../x").is_err());
    }

    #[test]
    fn sniffing_ignores_extension() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        assert_eq!(sniff(png).as_deref(), Some("image/png"));
        assert_eq!(sniff(b"<?php echo 1;"), None);
    }
}
