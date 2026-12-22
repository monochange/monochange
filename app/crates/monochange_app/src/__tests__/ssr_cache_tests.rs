#![allow(clippy::disallowed_methods)]

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use axum::Router;
use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware::from_fn_with_state;
use axum::response::Html;
use axum::routing::get;
use tower::ServiceExt;

use super::SsrCache;

#[tokio::test]
async fn caches_anonymous_public_html_with_gzip_and_304_while_bypassing_authenticated() {
	let hits = Arc::new(AtomicUsize::new(0));
	let hits_clone = Arc::clone(&hits);
	let body_html = format!(
		"<!doctype html><html><body>{}</body></html>",
		"hello ".repeat(80)
	);
	let body_clone = body_html.clone();

	let app = Router::new()
		.route(
			"/pricing",
			get(move || {
				let hits = Arc::clone(&hits_clone);
				let html = body_clone.clone();
				async move {
					hits.fetch_add(1, Ordering::SeqCst);
					Html(html)
				}
			}),
		)
		.layer(from_fn_with_state(
			Arc::new(SsrCache::new()),
			SsrCache::middleware,
		));

	// First anonymous request renders and populates cache.
	let first = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pricing")
				.header(header::ACCEPT_ENCODING, "gzip")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(first.status(), StatusCode::OK);
	assert_eq!(first.headers()[header::CONTENT_ENCODING], "gzip");
	assert!(first.headers().contains_key(header::CONTENT_LENGTH));
	let etag = first.headers()[header::ETAG].clone();
	assert_eq!(hits.load(Ordering::SeqCst), 1);

	// Second anonymous request hits cache without re-running handler.
	let second = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pricing")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(second.status(), StatusCode::OK);
	assert!(!second.headers().contains_key(header::CONTENT_ENCODING));
	let raw = to_bytes(second.into_body(), 4096).await.unwrap();
	assert_eq!(std::str::from_utf8(&raw).unwrap(), body_html);
	assert_eq!(hits.load(Ordering::SeqCst), 1);

	// Matching ETag returns 304 Not Modified.
	let not_mod = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pricing")
				.header(header::ACCEPT_ENCODING, "gzip")
				.header(header::IF_NONE_MATCH, etag)
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(not_mod.status(), StatusCode::NOT_MODIFIED);
	assert_eq!(hits.load(Ordering::SeqCst), 1);

	// A pending sign-in or third-party cookie does not change a public page.
	let other_cookies = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pricing")
				.header(header::COOKIE, "__Host-monochange_oauth=abc; theme=dark")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(other_cookies.status(), StatusCode::OK);
	assert_eq!(hits.load(Ordering::SeqCst), 1);

	// Requests carrying a session or a query string always bypass the cache.
	let authed = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pricing")
				.header(header::COOKIE, "theme=dark; __Host-monochange_session=abc")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(authed.status(), StatusCode::OK);
	assert_eq!(hits.load(Ordering::SeqCst), 2);

	let queried = app
		.oneshot(
			Request::builder()
				.uri("/pricing?utm=1")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(queried.status(), StatusCode::OK);
	assert_eq!(hits.load(Ordering::SeqCst), 3);
}
