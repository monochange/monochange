//! OAuth adapter for the existing Cloud session authority. A public client
//! has one operator-registered return URL. Its stable id binds that URL to
//! the S256 grant without trusting a client-supplied application name.

use std::sync::Arc;

use axum::Extension;
use axum::Form;
use axum::Json;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::extract::OriginalUri;
use axum::extract::Query;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::http::header;
use axum::response::Html;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use leptoskit_mcp::AccessLevels;
use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_app_api::sessions::BrowserPrincipal;
use monochange_app_api::sessions::Principal;
use monochange_app_db::client_sessions;
use monochange_projects::site::forms;
use monochange_shared::routing::WEBSITE_STYLESHEET;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;

use super::Access;

#[derive(Clone)]
struct Authority {
	app: Arc<AppState>,
	origin: String,
	callbacks: Vec<String>,
}

impl Authority {
	fn client_id(&self, uri: &str) -> Result<String, Failure> {
		if !self.callbacks.iter().any(|registered| registered == uri)
			|| !url::Url::parse(uri).is_ok_and(|url| {
				url.scheme() == "https"
					&& url.host().is_some()
					&& url.username().is_empty()
					&& url.password().is_none()
					&& url.fragment().is_none()
					&& url.query().is_none()
					&& url.as_str() == uri
			}) {
			return Err(Failure("invalid_redirect_uri"));
		}
		Ok(format!("mc-{}", client_sessions::hash_secret(uri)))
	}

	fn resource(&self) -> String {
		format!("{}/mcp", self.origin)
	}

	fn validate(&self, request: &Authorization) -> Result<Access, Failure> {
		if self.client_id(&request.redirect_uri)? != request.client_id
			|| request.response_type != "code"
			|| request.code_challenge_method != "S256"
			|| !monochange_shared::is_valid_code_challenge(&request.code_challenge)
			|| request.state.is_empty()
			|| request.state.len() > 512
			|| request.resource != self.resource()
		{
			return Err(Failure("invalid_request"));
		}
		let mut level = Access::Read;

		for scope in request.scope.split_ascii_whitespace() {
			level = level.max(Access::from_scope(scope).ok_or(Failure("invalid_scope"))?);
		}

		Ok(level)
	}
}

struct Failure(&'static str);

impl IntoResponse for Failure {
	fn into_response(self) -> Response {
		(StatusCode::BAD_REQUEST, Json(json!({"error": self.0}))).into_response()
	}
}

pub(super) fn router(app: &Arc<AppState>) -> Router {
	let Some(origin) = app.site_origin() else {
		return Router::new();
	};
	let callbacks = std::env::var("MONOCHANGE_MCP_REDIRECT_URIS")
		.unwrap_or_default()
		.split(',')
		.map(str::trim)
		.map(str::to_owned)
		.collect();
	routes(Authority {
		app: app.clone(),
		origin,
		callbacks,
	})
}

fn routes(authority: Authority) -> Router {
	Router::new()
		.route("/.well-known/oauth-protected-resource/mcp", get(resource))
		.route("/.well-known/oauth-protected-resource", get(resource))
		.route("/.well-known/oauth-authorization-server", get(metadata))
		.route("/oauth/register", post(register))
		.route(
			"/oauth/connections",
			get(connections).post(change_connection),
		)
		.route("/oauth/authorize", get(authorize).post(decide))
		.route("/oauth/token", post(exchange))
		.layer(DefaultBodyLimit::max(8192))
		.layer(axum::middleware::map_response(private_response))
		.with_state(authority)
}

async fn private_response(mut response: Response) -> Response {
	let headers = response.headers_mut();
	headers.insert(
		header::CACHE_CONTROL,
		header::HeaderValue::from_static("no-store"),
	);
	headers.insert(
		header::REFERRER_POLICY,
		header::HeaderValue::from_static("no-referrer"),
	);
	headers.insert(
		header::CONTENT_SECURITY_POLICY,
		header::HeaderValue::from_static(
			"default-src 'none'; frame-ancestors 'none'; base-uri 'none'; style-src 'self'",
		),
	);
	response
}

async fn resource(State(auth): State<Authority>) -> Json<Value> {
	Json(json!({
		"resource":auth.resource(), "authorization_servers":[auth.origin],
		"scopes_supported":[Access::Read.as_str(), Access::Manage.as_str()],
		"bearer_methods_supported":["header"]
	}))
}

async fn metadata(State(auth): State<Authority>) -> Json<Value> {
	let origin = auth.origin;
	Json(json!({
		"issuer":origin, "authorization_endpoint":format!("{origin}/oauth/authorize"),
		"token_endpoint":format!("{origin}/oauth/token"), "registration_endpoint":format!("{origin}/oauth/register"),
		"response_types_supported":["code"], "grant_types_supported":["authorization_code"],
		"token_endpoint_auth_methods_supported":["none"], "code_challenge_methods_supported":["S256"],
		"authorization_response_iss_parameter_supported":true,
		"scopes_supported":[Access::Read.as_str(),Access::Manage.as_str()]
	}))
}

#[derive(Deserialize)]
struct Registration {
	redirect_uris: Vec<String>,
	token_endpoint_auth_method: Option<String>,
}

async fn register(
	State(auth): State<Authority>,
	Json(input): Json<Registration>,
) -> Result<(StatusCode, Json<Value>), Failure> {
	let [uri] = input.redirect_uris.as_slice() else {
		return Err(Failure("invalid_redirect_uri"));
	};

	if input
		.token_endpoint_auth_method
		.is_some_and(|method| method != "none")
	{
		return Err(Failure("invalid_client_metadata"));
	}
	let id = auth.client_id(uri)?;
	Ok((
		StatusCode::CREATED,
		Json(json!({
			"client_id":id,"redirect_uris":[uri],"token_endpoint_auth_method":"none",
			"grant_types":["authorization_code"],"response_types":["code"]
		})),
	))
}

#[derive(Deserialize)]
struct Authorization {
	client_id: String,
	response_type: String,
	redirect_uri: String,
	code_challenge: String,
	code_challenge_method: String,
	state: String,
	resource: String,
	#[serde(default)]
	scope: String,
	decision: Option<String>,
}

async fn authorize(
	State(auth): State<Authority>,
	Extension(principal): Extension<Principal>,
	OriginalUri(uri): OriginalUri,
	Query(request): Query<Authorization>,
) -> Result<Response, Failure> {
	let level = auth.validate(&request)?;
	let Principal::Browser(user) = principal else {
		let next = monochange_app_api::oauth::return_path(&uri.to_string())
			.ok_or(Failure("sign_in_first"))?;
		return Ok(Redirect::to(&format!(
			"/login?next={}",
			monochange_shared::routing::form_urlencoded_component(&next)
		))
		.into_response());
	};
	Ok(document(
		"Connect monochange Cloud",
		consent(&request, level, &user.github_login),
	))
}

/// The form that approves or denies `request`, up to the access it asks for.
fn consent(request: &Authorization, level: Access, login: &str) -> HtmlElement {
	let choice = |scope: &str, class: &str, text: &str| {
		html::button()
			.class(class)
			.attr("name", "decision")
			.attr("value", scope)
			.text(text)
	};
	let manage = (level == Access::Manage).then(|| {
		HtmlNode::fragment([
			html::p().text("Management also allows project deletion, feedback decisions, public replies, issue creation and starting implementation.").into(),
			choice(Access::Manage.as_str(), "button button-quiet", "Allow management").into(),
		])
	});

	html::main()
		.class("site-width dashboard-section")
		.child(html::h1().text("Connect monochange Cloud"))
		.child(html::p().text(format!(
			"Signed in as {login}. Only approve a connection you started."
		)))
		.child(
			html::p()
				.text("Return address ")
				.child(html::code().text(&*request.redirect_uri)),
		)
		.child(html::p().text("Read access includes all your accessible projects, votes and plans for 30 days. Revoke access in Account and devices."))
		.child(
			html::form()
				.attr("method", "post")
				.attr("action", "/oauth/authorize")
				.child(forms::hidden("client_id", &*request.client_id))
				.child(forms::hidden("response_type", "code"))
				.child(forms::hidden("redirect_uri", &*request.redirect_uri))
				.child(forms::hidden("resource", &*request.resource))
				.child(forms::hidden("state", &*request.state))
				.child(forms::hidden("scope", &*request.scope))
				.child(forms::hidden("code_challenge_method", "S256"))
				.child(forms::hidden("code_challenge", &*request.code_challenge))
				.child(choice("deny", "button button-quiet", "Deny"))
				.child(choice(
					Access::Read.as_str(),
					"button button-brand",
					"Allow read only",
				))
				.child_opt(manage),
		)
}

/// A document without the website's header and scripts: these pages approve
/// access and show tokens, so [`private_response`] lets them load nothing but
/// the stylesheet.
fn document(title: &str, main: HtmlElement) -> Response {
	let head = html::head()
		.child(html::title().text(title))
		.child(
			html::meta()
				.attr("name", "viewport")
				.attr("content", "width=device-width, initial-scale=1"),
		)
		.child(
			html::link()
				.attr("rel", "stylesheet")
				.attr("href", WEBSITE_STYLESHEET),
		);
	let html = html::html()
		.attr("lang", "en")
		.child(head)
		.child(html::body().child(main))
		.to_html_string();

	Html(format!("<!DOCTYPE html>{html}")).into_response()
}

fn consent_user(
	auth: &Authority,
	principal: Principal,
	headers: &HeaderMap,
) -> Result<BrowserPrincipal, Failure> {
	let Principal::Browser(user) = principal else {
		return Err(Failure("access_denied"));
	};

	if headers
		.get(header::ORIGIN)
		.and_then(|value| value.to_str().ok())
		!= Some(&auth.origin)
	{
		return Err(Failure("access_denied"));
	}
	Ok(user)
}

async fn decide(
	State(auth): State<Authority>,
	Extension(principal): Extension<Principal>,
	headers: HeaderMap,
	Form(request): Form<Authorization>,
) -> Result<Redirect, Failure> {
	let user = consent_user(&auth, principal, &headers)?;
	let cap = auth.validate(&request)?;
	let mut redirect =
		url::Url::parse(&request.redirect_uri).map_err(|_| Failure("invalid_redirect_uri"))?;
	let decision = request
		.decision
		.as_deref()
		.ok_or(Failure("invalid_request"))?;

	if decision == "deny" {
		redirect
			.query_pairs_mut()
			.append_pair("error", "access_denied");
	} else {
		let level = Access::from_scope(decision)
			.filter(|level| *level <= cap)
			.ok_or(Failure("invalid_scope"))?;
		let code = client_sessions::issue_grant(
			&auth.app.db,
			user.user_id,
			level.as_str(),
			&request.redirect_uri,
			&request.code_challenge,
			user.epoch,
		)
		.await
		.map_err(|_| Failure("temporarily_unavailable"))?;
		redirect.query_pairs_mut().append_pair("code", &code);
	}

	redirect
		.query_pairs_mut()
		.append_pair("state", &request.state)
		.append_pair("iss", &auth.origin);
	Ok(Redirect::to(redirect.as_str()))
}

#[derive(Deserialize)]
struct Exchange {
	client_id: String,
	grant_type: String,
	redirect_uri: String,
	code: String,
	code_verifier: String,
	resource: String,
}

async fn exchange(
	State(auth): State<Authority>,
	headers: HeaderMap,
	Form(request): Form<Exchange>,
) -> Result<Json<Value>, Failure> {
	if headers.contains_key(header::ORIGIN) || request.grant_type != "authorization_code" {
		return Err(Failure("invalid_request"));
	}

	let invalid = || Failure("invalid_grant");
	let grant = client_sessions::consume_grant(&auth.app.db, &request.code)
		.await
		.map_err(|_| invalid())?
		.ok_or_else(invalid)?;
	let access = Access::from_scope(&grant.client).ok_or_else(invalid)?;

	if grant.expires_at <= chrono::Utc::now().timestamp()
		|| grant.redirect_uri != request.redirect_uri
		|| auth.client_id(&request.redirect_uri)? != request.client_id
		|| request.resource != auth.resource()
		|| !monochange_shared::is_valid_code_verifier(&request.code_verifier)
		|| monochange_shared::code_challenge(&request.code_verifier) != grant.code_challenge
	{
		return Err(invalid());
	}
	let callback = url::Url::parse(&grant.redirect_uri).map_err(|_| invalid())?;
	let host = callback.host_str().ok_or_else(invalid)?;
	let token = issue(
		&auth.app,
		grant.user_id,
		grant.session_epoch,
		access,
		Some(host),
	)
	.await
	.map_err(|_| invalid())?;
	Ok(Json(
		json!({"access_token":token,"token_type":"Bearer","scope":access.as_str(),"expires_in":client_sessions::CLIENT_TOKEN_TTL_SECS}),
	))
}

async fn issue(
	state: &AppState,
	user: i32,
	epoch: i64,
	access: Access,
	host: Option<&str>,
) -> Result<String, monochange_app_db::DbError> {
	let token = format!("mcp_{}", uuid::Uuid::new_v4().simple());
	let client = host.map_or_else(
		|| access.as_str().to_owned(),
		|host| format!("{} {host}", access.as_str()),
	);
	client_sessions::create_session(&state.db, user, &client, epoch, &token).await?;
	Ok(token)
}

mod connections;
use connections::change_connection;
use connections::connections;

#[cfg(test)]
#[path = "__tests__/oauth_tests.rs"]
mod tests;
