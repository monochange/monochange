//! Server-rendered connection management. The one-time token stays out of
//! hydration data, browser URLs and the Account WebAssembly bundle.
use axum::Extension;
use axum::Form;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Html;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use leptos::prelude::*;
use leptoskit_mcp::AccessLevels;
use monochange_app_api::sessions::Principal;
use monochange_app_db::client_sessions;
use serde::Deserialize;

use super::Access;
use super::Authority;
use super::Failure;
use super::consent_user;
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
				view! {
					<li>
						<p>{label}</p>
						<form action="/oauth/connections" method="post">
							<input type="hidden" name="id" value=session.id/>
							<button class="button button-quiet" name="action" value="revoke">"Revoke connection"</button>
						</form>
					</li>
				}
			})
		})
		.collect::<Vec<_>>();
	let empty = grants.is_empty();
	Ok(page(view! {
		<p>"Signed in as " {user.github_login} "."</p>
		<p>"Add " <code>{auth.resource()}</code> " to your assistant and approve access in your browser. "
			<a class="text-link" href="/monochange-mcp.zip">"Download assistant plugins"</a>
		</p>
		<h2>"Active connections"</h2>
		{empty.then(|| view! { <p>"No active AI connections."</p> })}
		<ul class="repository-list">{grants}</ul>
		<h2>"Personal token"</h2>
		<p>"Create a token for clients that require a bearer header. Read access covers all your projects, votes and plans. Management also allows project deletion, public replies, decisions, issue creation and starting implementation. Connections expire after 30 days."</p>
		<form method="post" action="/oauth/connections">
			<label>"Access "
				<select name="scope">
					<option value="cloud:read">"Read only"</option>
					<option value="cloud:manage">"Manage projects and improvements"</option>
				</select>
			</label>
			<button class="button button-brand" name="action" value="create">"Create token"</button>
		</form>
	}))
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
			Ok(page(view! {
				<p>"Copy this token to your client's secret store. You won't see it again."</p>
				<p><code>{token}</code></p>
				<a class="button button-quiet" href="/oauth/connections">"Hide token and return to connections"</a>
			}))
		}
		Change::Revoke { id } => {
			client_sessions::revoke_session_by_id(&auth.app.db, user.user_id, &id)
				.await
				.map_err(|_| Failure("temporarily_unavailable"))?;
			Ok(Redirect::to("/oauth/connections").into_response())
		}
	}
}

fn page(content: impl IntoView) -> Response {
	let html = view! {
		<html lang="en">
			<head><title>"AI connections — monochange"</title>
				<meta name="viewport" content="width=device-width, initial-scale=1"/>
				<link rel="stylesheet" href="/pkg/site/monochange_app.css"/>
			</head>
			<body><main class="site-width dashboard-section">
				<a class="text-link" href="/account">"Account and devices"</a>
				<h1>"AI connections"</h1>
				{content}
			</main></body>
		</html>
	}
	.to_html();
	Html(format!("<!DOCTYPE html>{html}")).into_response()
}
