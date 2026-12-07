//! The web panel, embedded at build time from web/dist.
use axum::{
    http::{header, StatusCode, Uri},
    response::{Html, IntoResponse, Response},
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
struct Assets;

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({ "error": "no such endpoint" }))).into_response();
    }
    if let Some(f) = Assets::get(path).filter(|_| !path.is_empty()) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
        return (
            [(header::CONTENT_TYPE, mime.as_ref().to_string()), (header::CACHE_CONTROL, cache.to_string())],
            f.data,
        )
            .into_response();
    }
    match Assets::get("index.html") {
        Some(f) => ([(header::CACHE_CONTROL, "no-cache")], Html(f.data)).into_response(),
        None => Html("<h1>Genesis X</h1><p>The web panel was not built into this binary. Run <code>npm run build</code> in <code>web/</code> and rebuild the server. The API is available under <code>/api</code>.</p>").into_response(),
    }
}
