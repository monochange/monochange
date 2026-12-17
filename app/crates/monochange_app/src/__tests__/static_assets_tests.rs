#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Method;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware::from_fn_with_state;
use axum::routing::get;
use tower::ServiceExt;

use super::StaticAssets;
use super::accepts_encoding;

fn test_router(assets: StaticAssets) -> Router {
	Router::new()
		.route("/fallback", get(|| async { "dynamic" }))
		.layer(from_fn_with_state(
			Arc::new(assets),
			StaticAssets::middleware,
		))
}

#[tokio::test]
async fn serves_precompressed_brotli_gzip_and_304_revalidation() {
	let dir = tempfile::tempdir().unwrap();
	let pkg = dir.path().join("pkg/site");
	std::fs::create_dir_all(&pkg).unwrap();
	let raw = "console.log('hello world');\n".repeat(40);
	std::fs::write(pkg.join("app.js"), &raw).unwrap();
	std::fs::write(pkg.join("app.js.br"), b"tiny-br").unwrap();
	std::fs::write(pkg.join("app.js.gz"), b"tiny-gzip").unwrap();
	std::fs::create_dir_all(dir.path().join("fonts")).unwrap();
	std::fs::write(dir.path().join("fonts/test.woff2"), b"woff2data").unwrap();

	let app = test_router(StaticAssets::load(dir.path()));

	// Brotli preferred when accepted.
	let br_resp = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pkg/site/app.js")
				.header(header::ACCEPT_ENCODING, "gzip, br")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(br_resp.status(), StatusCode::OK);
	assert_eq!(br_resp.headers()[header::CONTENT_ENCODING], "br");
	assert_eq!(
		br_resp.headers()[header::CACHE_CONTROL],
		"public, max-age=0, must-revalidate"
	);
	assert_eq!(br_resp.headers()[header::CONTENT_LENGTH], "7");
	let br_etag = br_resp.headers()[header::ETAG].clone();
	let last_modified = br_resp.headers()[header::LAST_MODIFIED].clone();
	let body = to_bytes(br_resp.into_body(), 1024).await.unwrap();
	assert_eq!(&body[..], b"tiny-br");

	// ETag match yields 304 Not Modified with empty body.
	let not_mod = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pkg/site/app.js")
				.header(header::ACCEPT_ENCODING, "br")
				.header(header::IF_NONE_MATCH, br_etag)
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(not_mod.status(), StatusCode::NOT_MODIFIED);
	assert!(
		to_bytes(not_mod.into_body(), 1024)
			.await
			.unwrap()
			.is_empty()
	);

	// If-Modified-Since without If-None-Match also yields 304.
	let ims_resp = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pkg/site/app.js")
				.header(header::IF_MODIFIED_SINCE, last_modified)
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(ims_resp.status(), StatusCode::NOT_MODIFIED);

	// Gzip selected when br is rejected with q=0.
	let gz_resp = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/pkg/site/app.js")
				.header(header::ACCEPT_ENCODING, "br;q=0, gzip")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(gz_resp.headers()[header::CONTENT_ENCODING], "gzip");

	// HEAD returns Content-Length with empty body.
	let head_resp = app
		.clone()
		.oneshot(
			Request::builder()
				.method(Method::HEAD)
				.uri("/fonts/test.woff2")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(head_resp.status(), StatusCode::OK);
	assert_eq!(
		head_resp.headers()[header::CACHE_CONTROL],
		"public, max-age=31536000, immutable"
	);
	assert_eq!(head_resp.headers()[header::CONTENT_LENGTH], "9");
	assert!(
		to_bytes(head_resp.into_body(), 1024)
			.await
			.unwrap()
			.is_empty()
	);

	// Unknown path falls through to router.
	let fallback = app
		.oneshot(
			Request::builder()
				.uri("/fallback")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(fallback.status(), StatusCode::OK);
	assert_eq!(
		&to_bytes(fallback.into_body(), 1024).await.unwrap()[..],
		b"dynamic"
	);
}

#[test]
fn accepts_encoding_respects_q_values() {
	let mut headers = axum::http::HeaderMap::new();
	headers.insert(
		header::ACCEPT_ENCODING,
		axum::http::HeaderValue::from_static("gzip;q=1.0, br;q=0"),
	);
	assert!(accepts_encoding(&headers, "gzip"));
	assert!(!accepts_encoding(&headers, "br"));
}

#[test]
fn plugin_bundle_is_a_zip_download() {
	assert_eq!(
		super::content_type_for_extension(Some("zip")),
		"application/zip"
	);
}
