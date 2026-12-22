//! `/account`: a user's AI model keys and the devices signed in to their
//! account.

use std::sync::Arc;

use axum::Form;
use axum::Router;
use axum::extract::Path;
use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware::from_fn_with_state;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use axum_extra::extract::cookie::CookieJar;
use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_app_api::oauth;
use monochange_projects::server_fns::Refusal;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Outcome;
use monochange_projects::site::forms::Submit;
use monochange_shared::ClientSessionInfo;

use super::breadcrumbs;
use super::link;
use super::shell;
use super::sign_in_path;
use crate::server_fns::model_keys;
use crate::server_fns::model_keys::ModelKeyInput;
use crate::server_fns::session;

mod keys;

/// The address of the page.
const PATH: &str = "/account";
/// The id of the devices section, which its forms renew.
const DEVICES: &str = "devices";

/// The part of the page that shows what a form did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
	SavedKeys,
	NewKey,
	/// One saved key.
	Key(i32),
	LinkedRepositories,
	Devices,
}

/// What the form a visitor just submitted did, or nothing.
#[derive(Default)]
struct Answer {
	outcome: Option<(Place, Outcome)>,
	/// The new key a refused form described.
	draft: ModelKeyInput,
}

impl Answer {
	fn new(place: Place, outcome: Outcome) -> Self {
		Self {
			outcome: Some((place, outcome)),
			draft: ModelKeyInput::default(),
		}
	}

	fn at(&self, place: Place) -> Option<&Outcome> {
		self.outcome
			.as_ref()
			.filter(|(at, _)| *at == place)
			.map(|(_, outcome)| outcome)
	}

	fn success(&self, place: Place) -> Option<&str> {
		self.at(place)?.as_deref().ok()
	}

	fn failure(&self, place: Place) -> Option<&str> {
		self.at(place)?.as_ref().err().map(String::as_str)
	}
}

/// The success a redirect back to the page reports, so that reloading the
/// page never submits a form again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Done {
	KeySaved,
	KeyDeleted,
	LinkRemoved,
	DeviceRevoked,
}

impl Done {
	const ALL: [Self; 4] = [
		Self::KeySaved,
		Self::KeyDeleted,
		Self::LinkRemoved,
		Self::DeviceRevoked,
	];

	fn name(self) -> &'static str {
		match self {
			Self::KeySaved => "key-saved",
			Self::KeyDeleted => "key-deleted",
			Self::LinkRemoved => "link-removed",
			Self::DeviceRevoked => "device-revoked",
		}
	}

	fn redirect(self) -> Response {
		Redirect::to(&format!("{PATH}?done={}", self.name())).into_response()
	}

	/// What the address of the page reports.
	fn read(visit: &Visit) -> Answer {
		let name = visit.query("done");
		let done = Self::ALL
			.into_iter()
			.find(|done| Some(done.name()) == name.as_deref());

		match done {
			None => Answer::default(),
			Some(done) => Answer::new(done.place(), Ok(done.message().to_owned())),
		}
	}

	fn place(self) -> Place {
		match self {
			Self::KeySaved | Self::KeyDeleted => Place::SavedKeys,
			Self::LinkRemoved => Place::LinkedRepositories,
			Self::DeviceRevoked => Place::Devices,
		}
	}

	fn message(self) -> &'static str {
		match self {
			Self::KeySaved => "Key saved.",
			Self::KeyDeleted => "Key deleted.",
			Self::LinkRemoved => "Link removed.",
			Self::DeviceRevoked => "Device revoked.",
		}
	}
}

/// The page and the routes its forms post to.
pub fn router(state: &Arc<AppState>) -> Router<Arc<AppState>> {
	Router::new()
		.route(PATH, get(show))
		.route("/account/keys", post(add_key))
		.route("/account/keys/{key}/test", post(test_key))
		.route("/account/keys/{key}/delete", post(delete_key))
		.route("/account/links/{repository}/delete", post(remove_link))
		.route("/account/devices/{device}/revoke", post(revoke_device))
		.route("/account/sign-out-everywhere", post(sign_out_everywhere))
		.route_layer(from_fn_with_state(state.clone(), forms::same_origin))
}

async fn show(State(state): State<Arc<AppState>>, visit: Visit) -> Response {
	let answer = Done::read(&visit);

	render(&state, &visit, &answer, StatusCode::OK).await
}

async fn add_key(
	State(state): State<Arc<AppState>>,
	visit: Visit,
	Form(input): Form<ModelKeyInput>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let input = input.for_provider();

	match model_keys::create_user_model_key(&state, user_id, &input).await {
		Ok(_) => Done::KeySaved.redirect(),
		Err(error) => {
			let answer = Answer {
				draft: input,
				..Answer::new(Place::NewKey, Err(error.to_string()))
			};

			refuse(&state, &visit, &answer).await
		}
	}
}

async fn test_key(
	State(state): State<Arc<AppState>>,
	visit: Visit,
	Path(key): Path<i32>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let outcome = match model_keys::probe_model_key(&state, user_id, key).await {
		Ok(result) if result.ok => Ok("This key works. The provider answered.".to_owned()),
		Ok(result) => Err(result.message),
		Err(error) => Err(error.to_string()),
	};
	let answer = Answer::new(Place::Key(key), outcome);

	render(&state, &visit, &answer, StatusCode::OK).await
}

async fn delete_key(
	State(state): State<Arc<AppState>>,
	visit: Visit,
	Path(key): Path<i32>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let deleted = model_keys::delete_user_model_key(&state, user_id, key).await;

	answer(&state, &visit, deleted, Done::KeyDeleted).await
}

async fn remove_link(
	State(state): State<Arc<AppState>>,
	visit: Visit,
	Path(repository): Path<i32>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let removed = model_keys::remove_user_model_key_link(&state, user_id, repository).await;

	answer(&state, &visit, removed, Done::LinkRemoved).await
}

async fn revoke_device(
	State(state): State<Arc<AppState>>,
	visit: Visit,
	Path(device): Path<String>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let revoked = session::revoke_client_session(&state, user_id, &device).await;

	answer(&state, &visit, revoked, Done::DeviceRevoked).await
}

/// Signs out this browser and everything else that uses the account.
async fn sign_out_everywhere(State(state): State<Arc<AppState>>, visit: Visit) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};

	match session::sign_out_everywhere(&state, user_id).await {
		Ok(()) => {
			(
				CookieJar::new().add(oauth::session_cookie(String::new())),
				Redirect::to("/login"),
			)
				.into_response()
		}
		Err(error) => {
			let answer = Answer::new(Place::Devices, Err(error.to_string()));

			refuse(&state, &visit, &answer).await
		}
	}
}

/// A form can only come from someone whose session ended while the page was
/// open.
fn signed_out() -> Response {
	Redirect::to(&sign_in_path(PATH)).into_response()
}

async fn answer(
	state: &AppState,
	visit: &Visit,
	result: Result<(), Refusal>,
	done: Done,
) -> Response {
	match result {
		Ok(()) => done.redirect(),
		Err(error) => {
			let answer = Answer::new(done.place(), Err(error.to_string()));

			refuse(state, visit, &answer).await
		}
	}
}

async fn refuse(state: &AppState, visit: &Visit, answer: &Answer) -> Response {
	render(state, visit, answer, StatusCode::UNPROCESSABLE_ENTITY).await
}

async fn render(state: &AppState, visit: &Visit, answer: &Answer, status: StatusCode) -> Response {
	let unauthorized = || Refusal::new("Authentication required");
	let (saved, links, devices) = match visit.user_id {
		None => {
			(
				Err(unauthorized()),
				Err(unauthorized()),
				Err(unauthorized()),
			)
		}
		Some(user_id) => {
			tokio::join!(
				model_keys::list_user_model_keys(state, user_id),
				model_keys::list_user_model_key_links(state, user_id),
				session::list_client_sessions(state, user_id),
			)
		}
	};
	let ai_connections = html::section()
		.class("repository-section account-devices")
		.id("cloud")
		.attr("aria-labelledby", "cloud-title")
		.child(heading("cloud-title", "AI connections"))
		.child(html::p().text("Connect an assistant to your projects or review its access."))
		.child(link(
			"/oauth/connections",
			"button button-quiet",
			"Manage AI connections",
		))
		.text(" ")
		.child(link(
			"/monochange-mcp.zip",
			"text-link",
			"Download assistant plugins",
		));
	let content = html::section()
		.class("site-width dashboard-section")
		.child(breadcrumbs(&[("/projects", "Projects")], "Account and devices"))
		.child(html::h1().text("Account and devices"))
		.child(html::p().class("workspace-lede").text("Manage the AI model keys your repositories use and the devices signed in to your monochange account."))
		.child(keys::section(&saved, &links, answer))
		.child(ai_connections)
		.child(device_section(&devices, answer));

	Page::new("Account and devices — monochange", content)
		.describe(super::SITE_DESCRIPTION)
		.workspace()
		.status(status)
		.respond(&shell(), visit)
}

fn heading(id: &str, text: &str) -> HtmlElement {
	html::div()
		.class("repository-heading")
		.child(html::h2().id(id).text(text))
}

fn device_section(
	devices: &Result<Vec<ClientSessionInfo>, Refusal>,
	answer: &Answer,
) -> HtmlElement {
	let list: HtmlNode = match devices {
		Ok(devices) if devices.is_empty() => {
			html::p().class("project-empty").text("No devices are connected. When you sign in from the CLI or a local agent, it appears here so you can revoke it.").into()
		}
		Ok(devices) => {
			html::ul()
				.class("repository-list")
				.children(devices.iter().map(device))
				.into()
		}
		Err(_) => {
			HtmlNode::fragment([
				html::p()
					.attr("role", "alert")
					.text("Your devices couldn't be loaded. Sign in or reload to try again.")
					.into(),
				link(&sign_in_path(PATH), "text-link", "Sign in").into(),
			])
		}
	};
	let everywhere = forms::post("/account/sign-out-everywhere", DEVICES)
		.class("account-sign-out")
		.child(
			html::p().text("Signs out this browser and every connected device and AI assistant."),
		)
		.child(forms::submit(Submit {
			class: "button button-quiet button-danger-quiet",
			label: "Sign out everywhere",
			pending: "Signing out…",
			subject: "",
		}));

	html::section()
		.class("repository-section account-devices")
		.id(DEVICES)
		.attr("aria-labelledby", "account-devices-title")
		.child(heading("account-devices-title", "Devices"))
		.child(forms::notice(answer.success(Place::Devices)))
		.child(list)
		.child(forms::failure(answer.failure(Place::Devices)))
		.child(everywhere)
}

fn device(session: &ClientSessionInfo) -> HtmlElement {
	let expires = chrono::DateTime::from_timestamp(session.expires_at, 0)
		.map_or_else(String::new, |time| time.format("%-d %B %Y").to_string());
	let revoke = forms::post(format!("/account/devices/{}/revoke", session.id), DEVICES).child(
		forms::submit(Submit {
			class: "button button-quiet",
			label: "Revoke",
			pending: "Revoking…",
			subject: &format!("the {} device that expires {expires}", session.client),
		}),
	);

	html::li()
		.child(html::p().text(format!("{} · expires {expires}", session.client)))
		.child(revoke)
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
