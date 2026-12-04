//! The admin: wp-admin carried over 1:1 (constitution 10). Markup is
//! generated on the server from MiniJinja templates embedded in the binary;
//! CSS, fonts and scripts come from WordPress (core/admin/assets).

pub mod ajax;
pub mod comments;
pub mod media;
pub mod menus;
pub mod misc;
pub mod posts;
pub mod screens;
pub mod settings;
pub mod structure;
pub mod terms;
pub mod users;
pub mod widgets;

use crate::app::AppRef;
use crate::server::S;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;

#[derive(rust_embed::RustEmbed)]
#[folder = "admin/assets/"]
pub struct Assets;

#[derive(rust_embed::RustEmbed)]
#[folder = "admin/templates/"]
pub struct Templates;

/// Contextual help of the screens (captured from WordPress, GPL).
#[derive(rust_embed::RustEmbed)]
#[folder = "admin/help/"]
pub struct Help;

/// The admin lives under the path of system.json admin_path (constitution 25.3).
pub fn router(base: &str) -> Router<AppRef> {
    let b = base.to_string();
    Router::new()
        .route(base, axum::routing::get(move || { let b = b.clone(); async move { crate::server::redirect(&format!("{b}/")) } }))
        .route(&format!("{base}/"), axum::routing::any(screens::dispatch_root))
        .route(&format!("{base}/{{screen}}"), axum::routing::any(screens::dispatch))
}

/// Serves embedded admin assets (/bs-assets/...).
pub async fn assets(_s: S, axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    if path.contains("..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match Assets::get(&path) {
        Some(f) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream().to_string();
            let mut r = (StatusCode::OK, f.data.into_owned()).into_response();
            r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
            r.headers_mut().insert(http::header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=604800"));
            r
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
