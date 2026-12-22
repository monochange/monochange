//! `/auth/callback`: where GitHub sends a visitor back after they approved, or
//! refused, to sign in.

use std::sync::Arc;

use axum::extract::State;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum_extra::extract::cookie::CookieJar;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_app_api::oauth;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::icons;

use super::link;
use super::shell;
use crate::server_fns::auth;

/// Finishes the sign-in and continues where it started, or says why it
/// didn't finish.
pub async fn finish(
	State(state): State<Arc<AppState>>,
	cookies: CookieJar,
	visit: Visit,
) -> Response {
	let Some(code) = visit.query("code").filter(|code| !code.is_empty()) else {
		return failed("No authorization code received").respond(&shell(), &visit);
	};
	let pending = visit.query("state").unwrap_or_default();
	let claimed = match auth::claim_sign_in(&state, &cookies, &pending).await {
		Ok(claimed) => claimed,
		Err(error) => return failed(&error.to_string()).respond(&shell(), &visit),
	};
	// The pending sign-in is spent, whatever comes of it.
	let cookies = CookieJar::new().add(oauth::clear_login_state());

	match claimed.finish(&code).await {
		Ok(sign_in) => {
			(
				cookies.add(oauth::session_cookie(sign_in.token)),
				Redirect::to(&sign_in.return_to),
			)
				.into_response()
		}
		Err(error) => {
			(
				cookies,
				failed(&error.to_string()).respond(&shell(), &visit),
			)
				.into_response()
		}
	}
}

fn failed(reason: &str) -> Page {
	let cross = icons::svg(
		r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 18L18 6M6 6l12 12"></path></svg>"#,
	);
	let panel = html::div()
		.class("auth-panel")
		.attr("role", "alert")
		.child(
			html::span()
				.class("auth-icon")
				.attr("data-tone", "danger")
				.attr("aria-hidden", "true")
				.child(cross),
		)
		.child(html::h1().text("Sign-in didn't finish."))
		.child(html::p().class("auth-detail").text(reason))
		.child(link("/login", "button button-brand", "Try again"));

	Page::new(
		"Signing in — monochange",
		html::section().class("site-width auth-result").child(panel),
	)
	.describe(super::SITE_DESCRIPTION)
}

#[cfg(test)]
#[path = "__tests__/callback_tests.rs"]
mod tests;
