//! A document an app keeps a copy of (the team dictionary, the
//! organization setup): served with an `ETag`, and as a 304 to a client
//! that already has it.

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

pub(crate) fn etag_of<T: serde::Serialize>(doc: &T) -> String {
    let body = serde_json::to_string(doc).expect("document serialises");
    format!("\"{}\"", &crate::keys::sha256_hex(&body)[..16])
}

/// `doc` with its ETag. Clients revalidate (`no-cache`), never reuse it
/// blindly.
pub(crate) fn tagged<T: serde::Serialize>(doc: &T, etag: &str) -> Response {
    let json = [(header::CONTENT_TYPE, "application/json")];
    let body = serde_json::to_string(doc).expect("document serialises");
    with_etag((StatusCode::OK, json, body).into_response(), etag)
}

/// The answer to a `GET`: 304 when the client has this version, else `doc`.
pub(crate) fn conditional<T: serde::Serialize>(
    headers: &HeaderMap,
    doc: &T,
    etag: &str,
) -> Response {
    if not_modified(headers, etag) {
        return with_etag(StatusCode::NOT_MODIFIED.into_response(), etag);
    }
    tagged(doc, etag)
}

fn with_etag(mut r: Response, etag: &str) -> Response {
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(v) = HeaderValue::from_str(etag) {
        h.insert(header::ETAG, v);
    }
    r
}

/// `If-None-Match` names `etag` (or `*`).
fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|t| t.trim().trim_start_matches("W/"))
        .any(|t| t == etag || t == "*")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_none_match_lists_and_weak_tags() {
        let mut h = HeaderMap::new();
        assert!(!not_modified(&h, "\"abc\""));
        h.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"x\", W/\"abc\""),
        );
        assert!(not_modified(&h, "\"abc\""));
        assert!(!not_modified(&h, "\"abd\""));
    }
}
