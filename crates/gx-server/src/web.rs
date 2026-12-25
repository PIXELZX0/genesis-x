//! The web panel, embedded at build time from web/dist, and compression of what the server
//! sends.
use axum::{
    http::{header, Extensions, HeaderMap, StatusCode, Uri, Version},
    response::{Html, IntoResponse, Response},
};
use rust_embed::RustEmbed;
use tower_http::{
    compression::{
        predicate::{Predicate, SizeAbove},
        CompressionLayer,
    },
    CompressionLevel,
};

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
struct Assets;

pub async fn serve(uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({ "error": "no such endpoint" }))).into_response();
    }
    if let Some(r) = file(path, &headers).filter(|_| !path.is_empty()) {
        return r;
    }
    // A page left open over an update asks for files of the build before it. It must see
    // that they are gone, not read the page below as a script.
    if path.starts_with("assets/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match file("index.html", &headers) {
        Some(r) => r,
        None => Html("<h1>Genesis X</h1><p>The web panel was not built into this binary. Run <code>npm run build</code> in <code>web/</code> and rebuild the server. The API is available under <code>/api</code>.</p>").into_response(),
    }
}

/// A file of the panel, as the smallest copy the browser takes: the build also writes
/// `.br` and `.gz` ones (web/vite.config.ts). Browsers take Brotli only over HTTPS.
fn file(path: &str, headers: &HeaderMap) -> Option<Response> {
    let plain = Assets::get(path)?;
    let packed = [("br", "br"), ("gzip", "gz")]
        .into_iter()
        .filter(|(encoding, _)| accepts(headers, encoding))
        .find_map(|(encoding, ext)| Some((encoding, Assets::get(&format!("{path}.{ext}"))?)));
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mime = if mime.type_() == "text" { format!("{mime}; charset=utf-8") } else { mime.to_string() };
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let head =
        [(header::CONTENT_TYPE, mime.as_str()), (header::CACHE_CONTROL, cache), (header::VARY, "accept-encoding")];
    Some(match packed {
        Some((encoding, f)) => (head, [(header::CONTENT_ENCODING, encoding)], f.data).into_response(),
        None => (head, plain.data).into_response(),
    })
}

fn accepts(headers: &HeaderMap, encoding: &str) -> bool {
    headers.get_all(header::ACCEPT_ENCODING).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).any(
        |part| {
            let (name, params) = part.split_once(';').unwrap_or((part, ""));
            let refused = params.trim().strip_prefix("q=").and_then(|q| q.parse::<f32>().ok()) == Some(0.0);
            name.trim().eq_ignore_ascii_case(encoding) && !refused
        },
    )
}

/// Gzip for JSON answers that take more than a packet; a long chat is a megabyte. Files
/// and streams go out as they are. The level is a low one: the next ones up take half as
/// long again to save a tenth.
pub fn compression() -> CompressionLayer<impl Predicate> {
    let json = |_: StatusCode, _: Version, h: &HeaderMap, _: &Extensions| {
        h.get(header::CONTENT_TYPE).is_some_and(|t| t.as_bytes().starts_with(b"application/json"))
            && !h.contains_key(header::CONTENT_DISPOSITION)
    };
    CompressionLayer::new().quality(CompressionLevel::Precise(2)).compress_when(SizeAbove::new(1024).and(json))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_accepted_encodings() {
        let h = |v: &str| HeaderMap::from_iter([(header::ACCEPT_ENCODING, v.parse().unwrap())]);
        assert!(accepts(&h("gzip, deflate, br, zstd"), "br"));
        assert!(accepts(&h("GZIP;q=0.5"), "gzip"));
        assert!(!accepts(&h("gzip, br;q=0"), "br"));
        assert!(!accepts(&h("gzip"), "br"));
        assert!(!accepts(&HeaderMap::new(), "gzip"));
    }
}
