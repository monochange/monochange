//! The parts a form on a server-rendered page is made of.
//!
//! A form posts to a route of its own page and needs no script: the route
//! answers a success with a redirect back to the page, and a refusal with the
//! page itself, the form still filled in. The workspace script submits the
//! form in place instead and renews only the parts of the page it names, so
//! everything else on the page keeps its state.

use axum::extract::Request;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::ORIGIN;
use axum::middleware::Next;
use axum::response::IntoResponse;
use axum::response::Response;
use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_app_api::AppState;

/// What submitting a form did, in words for the visitor.
pub type Outcome = Result<String, String>;

/// A form that posts to `action`. `parts` are the ids, separated by spaces,
/// of the elements that its answer renews in place.
#[must_use]
pub fn post(action: impl Into<String>, parts: &str) -> HtmlElement {
	html::form()
		.attr("method", "post")
		.attr("action", action)
		.attr("data-parts", parts)
}

/// A value the visitor doesn't edit.
#[must_use]
pub fn hidden(name: &str, value: impl Into<String>) -> HtmlElement {
	html::input()
		.attr("type", "hidden")
		.attr("name", name)
		.attr("value", value)
}

/// The words on a submit button.
#[derive(Clone, Copy, Debug)]
pub struct Submit<'a> {
	pub class: &'a str,
	pub label: &'a str,
	/// Shown while the form is on its way.
	pub pending: &'a str,
	/// Spoken after the label when several buttons share it, or empty.
	pub subject: &'a str,
}

/// A submit button.
#[must_use]
pub fn submit(button: Submit<'_>) -> HtmlElement {
	html::button()
		.attr("type", "submit")
		.class(button.class)
		.attr("data-pending", button.pending)
		.child(
			html::span()
				.text(button.label)
				.child_opt(spoken(button.subject)),
		)
}

/// `text` for screen readers, after a label that isn't clear on its own.
fn spoken(text: &str) -> Option<HtmlElement> {
	(!text.is_empty()).then(|| html::span().class("sr-only").text(format!(" {text}")))
}

/// A destructive action behind a disclosure, so confirming it needs no
/// script. Opening it explains what `form` does. `subject` is spoken after the
/// label, since several toggles share it.
#[must_use]
pub fn confirm(label: &str, subject: &str, form: HtmlElement) -> HtmlElement {
	html::details()
		.class("danger-zone confirm-action")
		.child(
			html::summary()
				.class("button button-quiet button-compact")
				.child(html::span().text(label).child_opt(spoken(subject))),
		)
		.child(form)
}

/// Announces a success.
#[must_use]
pub fn notice(message: Option<&str>) -> HtmlElement {
	html::div()
		.attr("role", "status")
		.child_opt(message.map(|message| html::p().class("model-key-notice").text(message)))
}

/// Announces a failure, if there is one.
#[must_use]
pub fn failure(message: Option<&str>) -> HtmlNode {
	HtmlNode::fragment(message.map(|message| {
		html::p()
			.class("form-error")
			.attr("role", "alert")
			.text(message)
			.into()
	}))
}

/// Refuses a form that another site submits with this visitor's session.
/// Browsers name the origin of every form they post.
pub async fn same_origin(
	State(state): State<std::sync::Arc<AppState>>,
	request: Request,
	next: Next,
) -> Response {
	let own = state.site_origin();
	let origin = request
		.headers()
		.get(ORIGIN)
		.and_then(|origin| origin.to_str().ok());

	if request.method().is_safe() || (origin.is_some() && origin == own.as_deref()) {
		return next.run(request).await;
	}

	(StatusCode::FORBIDDEN, "Cross-origin request rejected").into_response()
}

#[cfg(test)]
#[path = "__tests__/forms_tests.rs"]
mod tests;
