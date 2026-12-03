//! Public documentation redirects and assets embedded with the book.

use axum::Router;
use axum::extract::Path;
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
	let mime = match std::path::Path::new(asset)
		.extension()
		.and_then(|extension| extension.to_str())
	{
		Some("svg") => "image/svg+xml",
		Some("png") => "image/png",
		Some("json") => "application/json",

		_ => return StatusCode::NOT_FOUND.into_response(),
	};

	match crate::book::BOOK_FILES.get_file(asset) {
		Some(file) => {
			let contents = file.contents();
			let etag = format!("\"{}\"", crate::static_assets::sha256_etag_prefix(contents));
			if headers.contains_key(header::IF_NONE_MATCH)
				&& crate::static_assets::etag_matches(headers, &etag)
			{
				let mut response = StatusCode::NOT_MODIFIED.into_response();
				let resp_headers = response.headers_mut();
				if let Ok(value) = HeaderValue::from_str(&etag) {
					resp_headers.insert(header::ETAG, value);
				}
				resp_headers.insert(
					header::CACHE_CONTROL,
					HeaderValue::from_static("public, max-age=3600"),
				);
				return response;
			}

			let mut response = (
				[
					(header::CONTENT_TYPE, HeaderValue::from_static(mime)),
					(
						header::CACHE_CONTROL,
						HeaderValue::from_static("public, max-age=3600"),
					),
					(header::CONTENT_LENGTH, HeaderValue::from(contents.len())),
				],
				contents,
			)
				.into_response();
			if let Ok(value) = HeaderValue::from_str(&etag) {
				response.headers_mut().insert(header::ETAG, value);
			}
			response
		}
		None => StatusCode::NOT_FOUND.into_response(),
	}
}

/// Serves `/pkg` hydration assets with revalidation caching: the static file
/// handler answers `If-Modified-Since` with cheap 304s, so browsers reuse the
/// cached WASM chunks while a deployment can never pair fresh HTML with stale
/// client code. The image ships precompressed `.gz`/`.br` siblings that the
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
