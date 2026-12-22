//! Connection management. A one-time token appears once in an answer, and
//! never in an address.
use axum::Extension;
use axum::Form;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use leptoskit_mcp::AccessLevels;
use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_app_api::sessions::Principal;
use monochange_app_db::client_sessions;
use monochange_projects::site::forms;
use serde::Deserialize;

use super::Access;
use super::Authority;
use super::Failure;
use super::consent_user;
use super::document;
use super::issue;
use crate::cloud::connection;

pub(super) async fn connections(
	State(auth): State<Authority>,
	Extension(principal): Extension<Principal>,
) -> Result<Response, Failure> {
	let Principal::Browser(user) = principal else {
		return Ok(Redirect::to("/login?next=%2Foauth%2Fconnections").into_response());
	};
	let sessions = client_sessions::list_sessions(&auth.app.db, user.user_id)
		.await
		.map_err(|_| Failure("temporarily_unavailable"))?;
	let now = chrono::Utc::now();
	let grants = sessions
		.into_iter()
		.filter_map(|session| {
			let (access, source) = connection(&session.client)?;
			let expires = chrono::DateTime::from_timestamp(session.expires_at, 0)?;
			(session.session_epoch == user.epoch && expires > now).then(|| {
				let label = format!(
					"{source} · {} · expires {}",
					access.title(),
					expires.format("%d %b %Y %H:%M UTC")
				);
				html::li().child(html::p().text(label)).child(
					html::form()
						.attr("action", "/oauth/connections")
						.attr("method", "post")
						.child(forms::hidden("id", session.id))
						.child(action("revoke", "button button-quiet", "Revoke connection")),
				)
			})
		})
		.collect::<Vec<_>>();
	let none = grants
		.is_empty()
		.then(|| html::p().text("No active AI connections."));
	let option =
		|access: Access, text: &str| html::option().attr("value", access.as_str()).text(text);
	let create = html::form()
		.attr("method", "post")
		.attr("action", "/oauth/connections")
		.child(
			html::label().text("Access ").child(
				html::select()
					.attr("name", "scope")
					.child(option(Access::Read, "Read only"))
					.child(option(Access::Manage, "Manage projects and improvements")),
			),
		)
		.child(action("create", "button button-brand", "Create token"));

	Ok(page([
		html::p().text(format!("Signed in as {}.", user.github_login)),
		html::p()
			.text("Add ")
			.child(html::code().text(auth.resource()))
			.text(" to your assistant and approve access in your browser. ")
			.child(
				html::a()
					.class("text-link")
					.attr("href", "/monochange-mcp.zip")
					.text("Download assistant plugins"),
			),
		html::h2().text("Active connections"),
	]
	.into_iter()
	.chain(none)
	.chain([
		html::ul().class("repository-list").children(grants),
		html::h2().text("Personal token"),
		html::p().text("Create a token for clients that require a bearer header. Read access covers all your projects, votes and plans. Management also allows project deletion, public replies, decisions, issue creation and starting implementation. Connections expire after 30 days."),
		create,
	])))
}

/// A button that posts its form as the change `name`.
fn action(name: &str, class: &str, text: &str) -> HtmlElement {
	html::button()
		.class(class)
		.attr("name", "action")
		.attr("value", name)
		.text(text)
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(super) enum Change {
	Create { scope: String },
	Revoke { id: String },
}

pub(super) async fn change_connection(
	State(auth): State<Authority>,
	Extension(principal): Extension<Principal>,
	headers: HeaderMap,
	Form(change): Form<Change>,
) -> Result<Response, Failure> {
	let user = consent_user(&auth, principal, &headers)?;
	match change {
		Change::Create { scope } => {
			let access = Access::from_scope(&scope).ok_or(Failure("invalid_scope"))?;
			let token = issue(&auth.app, user.user_id, user.epoch, access, None)
				.await
				.map_err(|_| Failure("temporarily_unavailable"))?;
			Ok(page([
				html::p()
					.text("Copy this token to your client's secret store. You won't see it again."),
				html::p().child(html::code().text(token)),
				html::a()
					.class("button button-quiet")
					.attr("href", "/oauth/connections")
					.text("Hide token and return to connections"),
			]))
		}
		Change::Revoke { id } => {
			client_sessions::revoke_session_by_id(&auth.app.db, user.user_id, &id)
				.await
				.map_err(|_| Failure("temporarily_unavailable"))?;
			Ok(Redirect::to("/oauth/connections").into_response())
		}
	}
}

fn page(content: impl IntoIterator<Item = HtmlElement>) -> Response {
	let main = html::main()
		.class("site-width dashboard-section")
		.child(
			html::a()
				.class("text-link")
				.attr("href", "/account")
				.text("Account and devices"),
		)
		.child(html::h1().text("AI connections"))
		.children(content);

	document("AI connections — monochange", main)
}
