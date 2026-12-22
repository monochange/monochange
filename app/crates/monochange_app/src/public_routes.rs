//! Public documentation redirects and assets embedded with the book.

use std::sync::Arc;

use axum::Router;
use axum::extract::Path;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;

/// Documentation destinations served without authentication or application state.
pub fn book_redirects() -> Router {
	Router::new()
		.route("/docs", get(|| async { book_redirect() }))
		.route("/docs/", get(|| async { book_redirect() }))
		.route(
			"/docs/{*chapter}",
			get(|Path(chapter): Path<String>| {
				async move { Redirect::permanent(&crate::book::chapter_href(&chapter)) }
			}),
		)
		.route(
			"/book-assets/{*asset}",
			get(|headers: HeaderMap, Path(asset): Path<String>| {
				async move { book_asset(&headers, &asset) }
			}),
		)
}

/// The typed `/book` destination for the legacy documentation paths.
fn book_redirect() -> Redirect {
	let book = crate::typed_routes::book_root();
	Redirect::permanent(&book)
}

fn book_asset(headers: &HeaderMap, asset: &str) -> Response {
	let Some((mime, etag, contents)) = crate::book::book_asset_entry(asset) else {
		return StatusCode::NOT_FOUND.into_response();
	};

	if headers.contains_key(header::IF_NONE_MATCH)
		&& crate::static_assets::etag_matches(headers, etag)
	{
		return (
			StatusCode::NOT_MODIFIED,
			[
				(header::ETAG, HeaderValue::from_static(etag)),
				(
					header::CACHE_CONTROL,
					HeaderValue::from_static("public, max-age=3600"),
				),
			],
		)
			.into_response();
	}

	(
		[
			(header::CONTENT_TYPE, HeaderValue::from_static(mime)),
			(header::ETAG, HeaderValue::from_static(etag)),
			(
				header::CACHE_CONTROL,
				HeaderValue::from_static("public, max-age=3600"),
			),
			(header::CONTENT_LENGTH, HeaderValue::from(contents.len())),
		],
		contents,
	)
		.into_response()
}

/// Serves `/pkg` assets with revalidation caching: the static file handler
/// answers `If-Modified-Since` with cheap 304s, so browsers reuse the cached
/// stylesheet while a deployment can never pair fresh HTML with a stale one. The image ships precompressed `.gz`/`.br` siblings that the
/// file handler serves to clients that accept them.
pub async fn pkg_cache_control(
	request: axum::extract::Request,
	next: axum::middleware::Next,
) -> Response {
	let is_pkg_asset = request.uri().path().starts_with("/pkg/");
	let mut response = next.run(request).await;
	if is_pkg_asset {
		response.headers_mut().insert(
			header::CACHE_CONTROL,
			axum::http::HeaderValue::from_static("public, max-age=0, must-revalidate"),
		);
	}
	response
}
#[cfg(test)]
#[path = "__tests__/public_routes_tests.rs"]
mod tests;

/// Keep existing project bookmarks as HTTP redirects before SSR starts streaming.
pub async fn legacy_projects(
	request: axum::extract::Request,
	next: axum::middleware::Next,
) -> axum::response::Response {
	use axum::response::IntoResponse;
	if let Some(rest) = request.uri().path().strip_prefix("/dashboard/") {
		let mut location = format!("/projects/{rest}");
		if let Some(query) = request.uri().query() {
			location.push('?');
			location.push_str(query);
		}
		return axum::response::Redirect::permanent(&location).into_response();
	}
	next.run(request).await
}

/// Sends `www.` and `app.` in front of the site's own host to that host, for
/// hosting without a proxy of its own that does. `origin` is the site's.
pub async fn canonical_host(
	State(origin): State<Arc<str>>,
	request: axum::extract::Request,
	next: axum::middleware::Next,
) -> Response {
	let own_host = origin.split_once("://").map(|(_, host)| host);
	let alias_of = request
		.headers()
		.get(header::HOST)
		.and_then(|host| host.to_str().ok())
		.and_then(|host| {
			host.strip_prefix("www.")
				.or_else(|| host.strip_prefix("app."))
		});

	if alias_of.is_some() && alias_of == own_host {
		let path = request
			.uri()
			.path_and_query()
			.map_or("/", |path| path.as_str());

		return Redirect::permanent(&format!("{origin}{path}")).into_response();
	}

	next.run(request).await
}
