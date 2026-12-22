//! In-memory SSR HTML cache for deterministic anonymous public routes.
//!
//! Caches rendered HTML responses for public GET pages when the request carries
//! no session cookie, no `Authorization`, and no query string. Cached entries store
//! both raw and precompressed gzip-9 `Bytes` buffers plus strong SHA-256 `ETag` values,
//! serving hits in a single write with `Content-Length`, `Content-Encoding`,
//! and `304 Not Modified` support while bypassing the downstream middleware and
//! Leptos SSR pipeline.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::RwLock;

use axum::body::Body;
use axum::body::to_bytes;
use axum::extract::Request;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::Method;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use axum_extra::extract::cookie::CookieJar;
use bytes::Bytes;
use monochange_app_api::oauth::SESSION_COOKIE_NAME;

use crate::static_assets::accepts_encoding;
use crate::static_assets::etag_matches;
use crate::static_assets::gzip_compress;
use crate::static_assets::sha256_etag_prefix;

/// Maximum cached public routes per router instance.
const MAX_CACHED_PAGES: usize = 256;

/// Maximum buffered HTML size eligible for SSR caching (2 MiB).
const MAX_CACHED_BODY_BYTES: usize = 2 * 1024 * 1024;

struct CachedPage {
	raw: Bytes,
	gz: Option<Bytes>,
	content_type: HeaderValue,
	etag_raw: HeaderValue,
	etag_gz: HeaderValue,
}

/// Bounded per-router cache of anonymous public SSR HTML responses.
#[derive(Default)]
pub struct SsrCache {
	pages: RwLock<HashMap<String, Arc<CachedPage>>>,
}

impl SsrCache {
	/// Create an empty SSR response cache.
	#[must_use]
	pub fn new() -> Self {
		Self::default()
	}

	/// Axum middleware that serves cached anonymous public SSR pages directly
	/// from memory and populates the cache on first `GET` render.
	pub async fn middleware(
		State(cache): State<Arc<Self>>,
		request: Request,
		next: Next,
	) -> Response {
		let method = request.method().clone();
		if method != Method::GET && method != Method::HEAD {
			return next.run(request).await;
		}

		let uri = request.uri();
		if uri.query().is_some() || !is_cacheable_public_path(uri.path()) {
			return next.run(request).await;
		}

		let req_headers = request.headers();
		if has_session_cookie(req_headers) || req_headers.contains_key(header::AUTHORIZATION) {
			return next.run(request).await;
		}

		let cached = cache
			.pages
			.read()
			.ok()
			.and_then(|guard| guard.get(uri.path()).cloned());

		if let Some(page) = cached {
			return build_cached_response(&page, &method, req_headers);
		}

		// Only populate cache from GET responses so HEAD never caches an empty body.
		if method == Method::HEAD {
			return next.run(request).await;
		}

		let path = uri.path().to_owned();
		let client_accepts_gzip = accepts_encoding(req_headers, "gzip");
		let req_if_none_match = req_headers.get(header::IF_NONE_MATCH).cloned();
		let response = next.run(request).await;

		if !is_cacheable_response(&response) {
			return response;
		}

		if response
			.headers()
			.get(header::CONTENT_LENGTH)
			.and_then(|value| value.to_str().ok())
			.and_then(|value| value.parse::<usize>().ok())
			.is_some_and(|len| len > MAX_CACHED_BODY_BYTES)
		{
			return response;
		}

		let (parts, body) = response.into_parts();
		let Ok(raw) = to_bytes(body, MAX_CACHED_BODY_BYTES).await else {
			return Response::builder()
				.status(StatusCode::INTERNAL_SERVER_ERROR)
				.body(Body::empty())
				.unwrap_or_else(|_| Response::new(Body::empty()));
		};

		let content_type = parts
			.headers
			.get(header::CONTENT_TYPE)
			.cloned()
			.unwrap_or_else(|| HeaderValue::from_static("text/html; charset=utf-8"));
		let gz = gzip_compress(&raw).filter(|compressed| compressed.len() < raw.len());
		let hash = sha256_etag_prefix(&raw);
		let (Ok(etag_raw), Ok(etag_gz)) = (
			HeaderValue::from_str(&format!("\"{hash}\"")),
			HeaderValue::from_str(&format!("\"{hash}-gz\"")),
		) else {
			return Response::from_parts(parts, Body::from(raw));
		};

		let page = Arc::new(CachedPage {
			raw,
			gz,
			content_type,
			etag_raw,
			etag_gz,
		});

		if let Ok(mut guard) = cache.pages.write()
			&& guard.len() < MAX_CACHED_PAGES
		{
			guard.insert(path, Arc::clone(&page));
		}

		let mut synthetic_headers = HeaderMap::new();
		if client_accepts_gzip {
			synthetic_headers.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
		}
		if let Some(inm) = req_if_none_match {
			synthetic_headers.insert(header::IF_NONE_MATCH, inm);
		}
		build_cached_response(&page, &method, &synthetic_headers)
	}
}

/// Whether the request carries the one cookie public pages render from.
///
/// Opening `/login` sets a pending sign-in cookie, and analytics or browser
/// extensions add their own. None of them changes a public page, so those
/// visitors share the anonymous render.
fn has_session_cookie(headers: &HeaderMap) -> bool {
	headers.contains_key(header::COOKIE)
		&& CookieJar::from_headers(headers)
			.get(SESSION_COOKIE_NAME)
			.is_some()
}

/// Deterministic public HTML routes whose anonymous response depends only on
/// the built binary and static release files.
pub(crate) fn is_cacheable_public_path(path: &str) -> bool {
	matches!(
		path,
		"/" | "/install" | "/pricing" | "/changelog" | "/book" | "/projects"
	) || path.starts_with("/book/")
}

fn is_cacheable_response(response: &Response) -> bool {
	if response.status() != StatusCode::OK {
		return false;
	}
	let headers = response.headers();
	if headers.contains_key(header::SET_COOKIE) || headers.contains_key(header::CONTENT_ENCODING) {
		return false;
	}
	headers
		.get(header::CONTENT_TYPE)
		.and_then(|value| value.to_str().ok())
		.is_some_and(|content_type| content_type.starts_with("text/html"))
}

fn build_cached_response(page: &CachedPage, method: &Method, req_headers: &HeaderMap) -> Response {
	let (payload, encoding, etag) = if let Some(gz) = page
		.gz
		.as_ref()
		.filter(|_| accepts_encoding(req_headers, "gzip"))
	{
		(gz, Some("gzip"), &page.etag_gz)
	} else {
		(&page.raw, None, &page.etag_raw)
	};

	if req_headers.contains_key(header::IF_NONE_MATCH)
		&& etag
			.to_str()
			.is_ok_and(|value| etag_matches(req_headers, value))
	{
		let mut response = Response::new(Body::empty());
		*response.status_mut() = StatusCode::NOT_MODIFIED;
		let headers = response.headers_mut();
		headers.insert(header::ETAG, etag.clone());
		headers.insert(
			header::CACHE_CONTROL,
			HeaderValue::from_static("public, max-age=0, must-revalidate"),
		);
		headers.insert(
			header::VARY,
			HeaderValue::from_static("Accept-Encoding, Cookie, Authorization"),
		);
		return response;
	}

	let body = if *method == Method::HEAD {
		Body::empty()
	} else {
		Body::from(payload.clone())
	};
	let mut response = Response::new(body);
	let headers = response.headers_mut();
	headers.insert(header::CONTENT_TYPE, page.content_type.clone());
	headers.insert(header::CONTENT_LENGTH, HeaderValue::from(payload.len()));
	headers.insert(header::ETAG, etag.clone());
	headers.insert(
		header::CACHE_CONTROL,
		HeaderValue::from_static("public, max-age=0, must-revalidate"),
	);
	headers.insert(
		header::VARY,
		HeaderValue::from_static("Accept-Encoding, Cookie, Authorization"),
	);
	if let Some(encoding) = encoding {
		headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(encoding));
	}
	response
}

#[cfg(test)]
#[path = "__tests__/ssr_cache_tests.rs"]
mod tests;
