//! The website's own pages: landing, install, pricing, changelog, docs,
//! sign-in, the repositories dashboard, account settings, and projects.
//!
//! Each page is one finished HTML document with no WASM. A handler loads the
//! page's data first, so a page never shows a loading state. Forms post to
//! routes beside their page and work without a script.

use std::sync::Arc;

use axum::Router;
use axum::extract::Path;
use axum::extract::State;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::Uri;
use axum::http::header::SET_COOKIE;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use axum_extra::extract::cookie::CookieJar;
use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_app_api::oauth::session_cookie;
use monochange_projects::site::Shell;
use monochange_projects::site::Visit;
use monochange_projects::site::initial;
use monochange_projects::site::status::status_page;

use crate::links::BOOK_URL;
use crate::server_fns::auth;
use crate::server_fns::releases;

pub mod account;
pub mod book;
pub mod callback;
pub mod changelog;
pub mod connect;
pub mod dashboard;
pub mod home;
pub mod install;
pub mod login;
pub mod portal;
pub mod pricing;
pub mod projects;

/// The description of the pages that speak for the whole site.
pub(crate) const SITE_DESCRIPTION: &str = "Free, open-source release planning for monorepos. Coordinate projects, releases, and feedback for your organizations across Cargo, npm, Dart, Python, and Go.";

/// Where the header's sign-out button posts.
pub(crate) const LOGOUT_PATH: &str = "/api/logout";

/// What this deployment's documents share.
fn shell() -> Shell {
	Shell {
		theme_script: crate::scripts::THEME_INIT,
		page_script: crate::scripts::minified_public_chrome(),
		workspace_script: crate::scripts::minified_workspace(),
		website_version: env!("CARGO_PKG_VERSION"),
	}
}

/// The pages, at the addresses the generated file routes give them.
/// Each also answers with a trailing slash, by redirecting to its address.
pub fn router(state: &Arc<AppState>) -> Router {
	let pages = Router::new()
		.route(
			"/",
			get(|visit: Visit| async move { home::page(&visit.account).respond(&shell(), &visit) }),
		)
		.route(
			"/install",
			get(|visit: Visit| async move { install::page().respond(&shell(), &visit) }),
		)
		.route(
			"/pricing",
			get(|visit: Visit| async move { pricing::page().respond(&shell(), &visit) }),
		)
		.route("/changelog", get(changelog))
		.route(
			BOOK_URL,
			get(|visit: Visit| async move { book::page("").respond(&shell(), &visit) }),
		)
		.route(
			&format!("{BOOK_URL}/{{*chapter}}"),
			get(|Path(chapter): Path<String>, visit: Visit| {
				async move { book::page(&chapter).respond(&shell(), &visit) }
			}),
		)
		.route("/login", get(login))
		.route("/auth/callback", get(callback::finish))
		.route(LOGOUT_PATH, post(logout))
		.merge(account::router(state))
		.merge(connect::router(state))
		.merge(dashboard::router(state))
		.merge(portal::router(state))
		.merge(projects::router(state))
		.with_state(state.clone());

	[
		"/install",
		"/pricing",
		"/changelog",
		"/login",
		"/auth/callback",
		"/account",
		"/connect",
		"/dashboard",
		"/projects",
		"/projects/{organization}",
		"/projects/{organization}/projects/{project}",
		"/projects/{organization}/projects/{project}/feedback",
		"/p/{organization}/{project}",
		BOOK_URL,
	]
	.into_iter()
	.fold(pages, |pages, path| {
		pages.route(&format!("{path}/"), get(without_trailing_slash))
	})
	.fallback(not_found)
}

/// The answer for an address that no page has.
async fn not_found(visit: Visit) -> Response {
	status_page(StatusCode::NOT_FOUND, None).respond(&shell(), &visit)
}

async fn without_trailing_slash(uri: Uri) -> Redirect {
	let path = uri.path().trim_end_matches('/');

	match uri.query() {
		Some(query) => Redirect::permanent(&format!("{path}?{query}")),
		None => Redirect::permanent(path),
	}
}

async fn changelog(visit: Visit) -> Response {
	let releases = releases::website_releases().await;

	changelog::page(releases.as_deref().map_err(|message| *message)).respond(&shell(), &visit)
}

/// Signs this browser out and returns to the homepage.
async fn logout() -> Response {
	(
		CookieJar::new().add(session_cookie(String::new())),
		Redirect::to("/"),
	)
		.into_response()
}

/// The sign-in page, with the cookie that ties GitHub's answer to this browser.
async fn login(State(state): State<Arc<AppState>>, visit: Visit) -> Response {
	let next = visit.query("next");
	let from_portal = next.as_deref().is_some_and(|next| next.starts_with("/p/"));
	let sign_in = auth::begin_sign_in(&state, next.as_deref())
		.and_then(|(url, cookie)| Ok((url, HeaderValue::from_str(&cookie)?)))
		.inspect_err(|error| tracing::error!(%error, "GitHub sign-in could not start"))
		.ok();
	let url = sign_in.as_ref().map(|(url, _)| url.as_str());
	let mut response = login::page(url, from_portal).respond(&shell(), &visit);

	if let Some((_, cookie)) = sign_in {
		response.headers_mut().append(SET_COOKIE, cookie);
	}

	response.into_response()
}

/// The sign-in page, which continues at `next` afterwards.
fn sign_in_path(next: &str) -> String {
	format!(
		"/login?next={}",
		monochange_shared::routing::form_urlencoded_component(next)
	)
}

/// The way back to the pages above `current`, each an address and a name.
fn breadcrumbs(pages: &[(&str, &str)], current: &str) -> HtmlElement {
	let above = pages.iter().flat_map(|(href, name)| {
		[
			html::a().attr("href", *href).text(*name),
			html::span().attr("aria-hidden", "true").text("/"),
		]
	});

	html::nav()
		.class("breadcrumbs")
		.attr("aria-label", "Breadcrumb")
		.children(above)
		.child(html::span().attr("aria-current", "page").text(current))
}

/// An organization's picture, or its initial when GitHub hasn't sent one.
fn avatar(login: &str, url: Option<&str>) -> HtmlElement {
	if let Some(url) = url {
		html::img()
			.class("organization-avatar")
			.attr("src", url)
			.attr("alt", "")
			.attr("width", "48")
			.attr("height", "48")
	} else {
		html::span()
			.class("organization-avatar")
			.attr("title", login)
			.attr("aria-hidden", "true")
			.text(initial(login))
	}
}

/// A link to `href` with the given classes, starting with `text`.
fn link(href: &str, class: &str, text: &str) -> HtmlElement {
	let link = html::a().attr("href", href).class(class);

	if text.is_empty() {
		link
	} else {
		link.text(text)
	}
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
