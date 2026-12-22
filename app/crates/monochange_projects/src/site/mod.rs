//! Server-rendered pages, built with leptoskit's HTML builders.
//!
//! A page is plain HTML: its handler loads what the page shows, builds a
//! [`Page`], and answers with one finished document. Nothing on it hydrates.
//! One small inline script adds the behaviour markup alone can't carry, such
//! as the theme switch.

use std::convert::Infallible;
use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use axum::http::Uri;
use axum::http::request::Parts;
use axum::response::Html;
use axum::response::IntoResponse;
use axum::response::Response;
use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::RawHtml;
use leptoskit_web::html;
use monochange_app_api::sessions::Principal;
use monochange_shared::SessionUser;
use monochange_shared::routing::WEBSITE_STYLESHEET;

pub mod footer;
pub mod forms;
pub mod header;
pub mod icons;
pub mod model_keys;
pub mod repositories;
pub mod status;

/// The origin canonical links name.
const ORIGIN: &str = "https://monochange.dev";
/// Fonts every page paints its first text with.
const FONTS: [&str; 3] = [
	"/fonts/bricolage-800.woff2",
	"/fonts/hanken-400.woff2",
	"/fonts/hanken-700.woff2",
];

/// What every document of one deployment shares.
#[derive(Clone, Copy, Debug)]
pub struct Shell {
	/// Runs before the first paint, so a saved dark theme never flashes light.
	pub theme_script: &'static str,
	/// Adds the page's behaviour once its markup is on screen.
	pub page_script: &'static str,
	/// Submits forms and filters lists in place, on pages that have them.
	pub workspace_script: &'static str,
	/// The website release the footer links to.
	pub website_version: &'static str,
}

/// Who is looking at a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Account {
	SignedOut,
	SignedIn(SessionUser),
	/// The visitor presented a session that doesn't verify.
	Unverified,
}

/// The path in front of every `/pkg/…` address a document names, such as
/// `/assets/<version>`. The default is empty, for a server without a built
/// bundle.
#[derive(Clone, Debug, Default)]
pub struct AssetRoot(Arc<str>);

impl AssetRoot {
	#[must_use]
	pub fn new(root: &str) -> Self {
		Self(root.into())
	}
}

/// One request for a page: the address, who asked, and where the router that
/// answers serves its assets.
#[derive(Clone, Debug)]
pub struct Visit {
	pub uri: Uri,
	pub account: Account,
	/// The visitor's account id, when they signed in with this browser. Only a
	/// browser session manages an account; a client's token can't.
	pub user_id: Option<i32>,
	pub asset_root: AssetRoot,
}

impl Visit {
	/// The path of the page.
	#[must_use]
	pub fn path(&self) -> &str {
		self.uri.path()
	}

	/// The first value of the query parameter `name`.
	#[must_use]
	pub fn query(&self, name: &str) -> Option<String> {
		url::form_urlencoded::parse(self.uri.query()?.as_bytes())
			.find(|(key, _)| key == name)
			.map(|(_, value)| value.into_owned())
	}

	/// Whether the page is a project's public feedback portal, which belongs
	/// to that project's users instead of to monochange's own site.
	#[must_use]
	pub fn is_portal(&self) -> bool {
		self.path().starts_with("/p/")
	}
}

impl<S: Sync> FromRequestParts<S> for Visit {
	type Rejection = Infallible;

	/// Reads the session that `principal_middleware` already resolved, and the
	/// [`AssetRoot`] the router provides as an extension. A page served without
	/// them has no session to show, and names its assets by their plain paths.
	async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
		let principal = parts.extensions.get::<Principal>();
		let user_id = match principal {
			Some(Principal::Browser(user)) => Some(user.user_id),
			_ => None,
		};
		let account = match principal {
			None | Some(Principal::Anonymous | Principal::Stale) => Account::SignedOut,
			Some(Principal::Invalid) => Account::Unverified,
			Some(principal) => {
				principal
					.session_user()
					.map_or(Account::SignedOut, Account::SignedIn)
			}
		};

		Ok(Self {
			uri: parts.uri.clone(),
			account,
			user_id,
			asset_root: parts.extensions.get().cloned().unwrap_or_default(),
		})
	}
}

/// One page's own part of a document.
#[derive(Debug)]
pub struct Page {
	title: String,
	description: Option<String>,
	status: StatusCode,
	content: HtmlNode,
	workspace: bool,
	script: Option<&'static str>,
}

impl Page {
	/// A page named `title` in browser tabs, search results, and shared links.
	#[must_use]
	pub fn new(title: impl Into<String>, content: impl Into<HtmlNode>) -> Self {
		Self {
			title: title.into(),
			description: None,
			status: StatusCode::OK,
			content: content.into(),
			workspace: false,
			script: None,
		}
	}

	/// A page whose forms and lists the workspace script improves.
	#[must_use]
	pub fn workspace(mut self) -> Self {
		self.workspace = true;
		self
	}

	/// A page with a script of its own.
	#[must_use]
	pub fn script(mut self, source: &'static str) -> Self {
		self.script = Some(source);
		self
	}

	/// The sentence a search result or a shared link shows.
	#[must_use]
	pub fn describe(mut self, description: impl Into<String>) -> Self {
		self.description = Some(description.into());
		self
	}

	/// Answer with `status` instead of 200.
	#[must_use]
	pub fn status(mut self, status: StatusCode) -> Self {
		self.status = status;
		self
	}

	/// The finished document as a response.
	#[must_use]
	pub fn respond(self, shell: &Shell, visit: &Visit) -> Response {
		let status = self.status;

		(status, Html(self.document(shell, visit))).into_response()
	}

	/// The finished document.
	#[must_use]
	pub fn document(self, shell: &Shell, visit: &Visit) -> String {
		let body = html::body()
			.child(header::header(visit))
			.child(
				html::main()
					.id("main-content")
					.class("min-h-screen")
					.child(self.content),
			)
			.child(footer::footer(visit, shell.website_version));
		let document = html::html()
			.attr("lang", "en")
			.child(
				head(shell, visit, &self.title, self.description.as_deref())
					.child_opt(
						self.workspace
							.then(|| inline_script(shell.workspace_script)),
					)
					.child_opt(self.script.map(inline_script)),
			)
			.child(body);
		let mut out = String::from("<!DOCTYPE html>");

		document.write_html(&mut out);
		out
	}
}

fn head(shell: &Shell, visit: &Visit, title: &str, description: Option<&str>) -> HtmlElement {
	let icon = |rel: &str, href: &str| html::link().attr("rel", rel).attr("href", href);
	let stylesheet = format!("{}{WEBSITE_STYLESHEET}", visit.asset_root.0);

	html::head()
		.child(html::meta().attr("charset", "utf-8"))
		.child(named_meta(
			"viewport",
			"width=device-width, initial-scale=1.0",
		))
		.child(inline_script(shell.theme_script))
		.child(icon("stylesheet", &stylesheet))
		.children(FONTS.map(|font| {
			icon("preload", font)
				.attr("as", "font")
				.attr("type", "font/woff2")
				.attr("crossorigin", "anonymous")
		}))
		.child(html::title().text(title))
		.child(named_meta("theme-color", "#5433d1"))
		.child_opt(description.map(|text| named_meta("description", text)))
		.child(icon("canonical", &format!("{ORIGIN}{}", visit.path())))
		.child(icon("icon", "/favicon.svg").attr("type", "image/svg+xml"))
		.child(icon("icon", "/favicon.ico").attr("sizes", "any"))
		.child(icon("apple-touch-icon", "/apple-touch-icon.png").attr("sizes", "180x180"))
		.child(icon("manifest", "/site.webmanifest"))
		.child(open_graph(
			"og:image",
			&format!("{ORIGIN}/branding/social.png"),
		))
		.child(open_graph(
			"og:image:alt",
			"monochange — release planning for monorepos",
		))
		.child_opt(description.map(|text| open_graph("og:description", text)))
		.child(named_meta("twitter:card", "summary_large_image"))
		.child(inline_script(shell.page_script).attr("data-public-ssr", "true"))
}

/// The letter that stands in for an account without a picture.
#[must_use]
pub fn initial(login: &str) -> String {
	login
		.chars()
		.next()
		.map_or('?', |letter| letter.to_ascii_uppercase())
		.to_string()
}

fn named_meta(name: &str, content: &str) -> HtmlElement {
	html::meta().attr("name", name).attr("content", content)
}

fn open_graph(property: &str, content: &str) -> HtmlElement {
	html::meta()
		.attr("property", property)
		.attr("content", content)
}

fn inline_script(source: &'static str) -> HtmlElement {
	html::script().raw_html(RawHtml::trusted(source))
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
