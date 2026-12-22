//! `/connect`: approve the CLI or a local agent that asks to read an account.
//!
//! The page shows its actions only for a request that the client authority
//! accepts. Approving posts to that authority, never to this page.

use std::sync::Arc;

use axum::Form;
use axum::Router;
use axum::extract::State;
use axum::middleware::from_fn_with_state;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use axum_extra::extract::cookie::CookieJar;
use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_app_api::client_auth;
use monochange_app_api::oauth;
use monochange_projects::site::Account;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::status::status_page;
use monochange_shared::ClientKind;
use monochange_shared::is_valid_code_challenge;
use monochange_shared::is_valid_state;
use serde::Deserialize;

use super::breadcrumbs;
use super::link;
use super::shell;
use super::sign_in_path;
use crate::links::BOOK_URL;

/// Where "Not you? Sign out" posts.
const SWITCH_ACCOUNT_PATH: &str = "/connect/switch-account";

/// What a client asks for, as its connection link carries it.
struct ConnectRequest {
	client: ClientKind,
	redirect_uri: String,
	code_challenge: String,
	state: String,
}

impl ConnectRequest {
	/// The request in the page's address, or `None` when the client authority
	/// wouldn't accept it.
	fn read(state: &AppState, visit: &Visit) -> Option<Self> {
		let request = Self {
			client: ClientKind::parse(&visit.query("client")?)?,
			redirect_uri: visit.query("redirect_uri")?,
			code_challenge: visit.query("code_challenge")?,
			state: visit.query("state")?,
		};
		let valid = visit.query("code_challenge_method").as_deref() == Some("S256")
			&& client_auth::redirect_allowed(state, request.client, &request.redirect_uri)
			&& is_valid_code_challenge(&request.code_challenge)
			&& is_valid_state(&request.state);

		valid.then_some(request)
	}

	/// Where the client learns that it was refused. Registered callbacks have
	/// no query or fragment of their own.
	fn denial_url(&self) -> String {
		let query = url::form_urlencoded::Serializer::new(String::new())
			.append_pair("error", "access_denied")
			.append_pair("state", &self.state)
			.finish();

		format!("{}?{query}", self.redirect_uri)
	}
}

/// The page and the route that switches accounts on it.
pub fn router(state: &Arc<AppState>) -> Router<Arc<AppState>> {
	Router::new()
		.route("/connect", get(page))
		.route(SWITCH_ACCOUNT_PATH, post(switch_account))
		.route_layer(from_fn_with_state(state.clone(), forms::same_origin))
}

/// The consent page.
async fn page(State(state): State<Arc<AppState>>, visit: Visit) -> Response {
	let content = match (&visit.account, visit.user_id) {
		_ if visit.query("code_challenge_method").as_deref() != Some("S256") => invalid(),
		(Account::SignedIn(user), Some(_)) => {
			ConnectRequest::read(&state, &visit).map_or_else(invalid, |request| {
				consent(&request, &user.github_login, &visit)
			})
		}
		_ => signed_out(&visit),
	};
	let section = html::section()
		.class("site-width dashboard-section")
		.child(breadcrumbs(
			&[
				("/projects", "Projects"),
				("/account", "Account and devices"),
			],
			"Approve a device",
		))
		.child(html::h1().text("Approve a device"))
		.child(html::p().class("workspace-lede").text("Let the monochange CLI or a local agent read your organizations and projects. You approve each device here, and you can revoke it in Account and devices."))
		.child(content);

	Page::new("Approve a device — monochange", section)
		.describe(super::SITE_DESCRIPTION)
		.respond(&shell(), &visit)
}

/// The address of this page with its request, to come back to.
fn return_path(visit: &Visit) -> String {
	format!("/connect?{}", visit.uri.query().unwrap_or_default())
}

fn consent(request: &ConnectRequest, login: &str, visit: &Visit) -> HtmlElement {
	let approve = html::form()
		.attr("method", "post")
		.attr("action", client_auth::APPROVE_PATH)
		.child(forms::hidden("client", request.client.to_string()))
		.child(forms::hidden("redirect_uri", &*request.redirect_uri))
		.child(forms::hidden("code_challenge", &*request.code_challenge))
		.child(forms::hidden("state", &*request.state))
		.child(
			html::button()
				.class("button button-brand")
				.attr("type", "submit")
				.text("Approve"),
		);
	let switch = html::form()
		.attr("method", "post")
		.attr("action", SWITCH_ACCOUNT_PATH)
		.child(forms::hidden("next", return_path(visit)))
		.child(
			html::button()
				.attr("type", "submit")
				.text("Not you? Sign out"),
		);

	html::div()
		.class("login-panel")
		.child(html::h2().text(format!("Continue as {login}")))
		.child(html::p().text(format!(
			"Allow the {} client to read your organizations and projects. You can revoke access in Account and devices.",
			request.client
		)))
		.child(approve)
		.child(link(&request.denial_url(), "button button-quiet", "Deny"))
		.child(switch)
}

fn note(title: &str, text: &str, actions: impl IntoIterator<Item = HtmlElement>) -> HtmlElement {
	html::div()
		.class("availability-note connect-note")
		.child(html::h2().text(title))
		.child(html::p().text(text))
		.child(html::div().class("actions").children(actions))
}

fn invalid() -> HtmlElement {
	note(
		"This connection link isn't valid",
		"It may have expired or been opened twice. Start the connection again from the CLI or agent, then open the new link it gives you.",
		[
			link(
				"/account#devices",
				"button button-brand",
				"Back to Account and devices",
			),
			link(BOOK_URL, "text-link", "Read the docs"),
		],
	)
}

fn signed_out(visit: &Visit) -> HtmlElement {
	note(
		"Sign in to review this request",
		"You'll see which client is asking before anything is shared.",
		[link(
			&sign_in_path(&return_path(visit)),
			"button button-brand",
			"Continue with GitHub",
		)],
	)
}

/// Where the visitor was.
#[derive(Deserialize)]
struct SwitchAccount {
	next: String,
}

/// Signs this browser out and returns to the pending request, so another
/// account can approve it.
async fn switch_account(visit: Visit, Form(form): Form<SwitchAccount>) -> Response {
	if visit.user_id.is_none() {
		return Redirect::to(&sign_in_path("/account")).into_response();
	}

	if !crate::typed_routes::is_connect_return(&form.next) {
		return status_page(
			axum::http::StatusCode::BAD_REQUEST,
			Some("That isn't a connection request. Open the link from the CLI or agent again."),
		)
		.respond(&shell(), &visit);
	}

	(
		CookieJar::new().add(oauth::session_cookie(String::new())),
		Redirect::to(&form.next),
	)
		.into_response()
}

#[cfg(test)]
#[path = "__tests__/connect_tests.rs"]
mod tests;
