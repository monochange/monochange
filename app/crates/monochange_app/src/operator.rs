//! Read-only `LeptosKit` Cloud operator calls over the app's GitHub accounts.
//! Only the platform verifier is used. Mounting Auth's router would introduce
//! another sign-in system with different accounts, sessions and permissions.

use axum::Json;
use axum::Router;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::Request;
use axum::extract::State;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::middleware::Next;
use axum::middleware::from_fn_with_state;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use leptoskit_auth as auth;
use leptoskit_auth::Auth;
use leptoskit_auth::AuthError;
use leptoskit_auth::Platform;
use leptoskit_db::Email;
use leptoskit_db::Id;
use leptoskit_db::Timestamp;
use monochange_app_db::DbPool;
use monochange_app_db::sql;
use uuid::Uuid;

/// The verifier supplies a digest and a single-use window. Share the atomic
/// `SQLite` nonce claim across processes and restarts, disjoint from OAuth UUIDs.
struct ReplayGuard(DbPool);

impl auth::RateLimiter for ReplayGuard {
	fn hit<'a>(&'a self, key: &'a [u8], limit: auth::Limit) -> auth::LimitFuture<'a> {
		Box::pin(async move {
			let nonce = format!("platform:{}", hex::encode(key));
			let expires = chrono::Utc::now() + limit.window;
			if monochange_app_db::oauth::consume_state(&self.0, &nonce, expires.timestamp()).await?
			{
				Ok(())
			} else {
				Err(AuthError::RateLimited {
					retry_after: limit.window,
				})
			}
		})
	}
}

fn verifier(db: &DbPool, platform: Platform) -> auth::Result<Auth> {
	// Auth requires local sealing keys and a mailer even for verification
	// alone. Neither is used for platform signatures or persisted sessions.
	let mut key = [0; 32];
	getrandom::fill(&mut key).map_err(|_| AuthError::Config("operator key unavailable".into()))?;
	Auth::builder(db, auth::Keys::single("operator", key))
		.mailer(auth::Mailbox::new())
		.rate_limiter(ReplayGuard(db.clone()))
		.platform(platform)
		.build()
}

pub(crate) fn router(db: &DbPool, platform: Option<Platform>) -> Router {
	let verifier = platform.and_then(|platform| {
		verifier(db, platform)
			.inspect_err(|error| {
				tracing::error!(%error, "Cloud operator access disabled");
			})
			.ok()
	});
	Router::new()
		.route("/auth/operator/summary", get(summary))
		.route("/auth/operator/accounts", get(accounts))
		.route("/auth/operator/accounts/{id}", get(account))
		.route("/auth/operator/accounts/{id}/activity", get(activity))
		.route("/auth/operator/organizations", get(organizations))
		.route("/auth/operator/organizations/{id}", get(organization))
		.layer(from_fn_with_state(verifier, authorize))
		// Never dispatch a management action, even with a signed write token.
		.route(
			"/auth/operator/{*action}",
			post(|| async { Failure::ReadOnly }),
		)
		.with_state(db.clone())
}

async fn authorize(State(verifier): State<Option<Auth>>, request: Request, next: Next) -> Response {
	let mut headers = request.headers().get_all(auth::PLATFORM_HEADER).iter();
	let token = headers.next().and_then(|header| header.to_str().ok());
	let mut response = match (verifier, token, headers.next()) {
		(Some(auth), Some(token), None) => {
			match auth
				.verify_platform_token(token, auth::PlatformOperation::Read)
				.await
			{
				Ok(_) => next.run(request).await,
				Err(AuthError::PlatformToken(_)) => Failure::Unauthorized.into_response(),
				Err(_) => Failure::Unavailable.into_response(),
			}
		}
		_ => Failure::Unauthorized.into_response(),
	};
	response
		.headers_mut()
		.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
	response
}

enum Failure {
	ReadOnly,
	Unauthorized,
	Missing,
	Unavailable,
}

impl From<monochange_app_db::DbError> for Failure {
	fn from(error: monochange_app_db::DbError) -> Self {
		tracing::error!(%error, "Cloud directory read failed");
		Self::Unavailable
	}
}

impl IntoResponse for Failure {
	fn into_response(self) -> Response {
		let (status, error, message) = match self {
			Self::ReadOnly => {
				(
					StatusCode::FORBIDDEN,
					"operator_refused",
					"This directory is read-only",
				)
			}
			Self::Unauthorized => {
				(
					StatusCode::UNAUTHORIZED,
					"platform_token",
					"Cloud read token required",
				)
			}
			Self::Missing => {
				(
					StatusCode::NOT_FOUND,
					"not_found",
					"Directory entry not found",
				)
			}
			Self::Unavailable => {
				(
					StatusCode::SERVICE_UNAVAILABLE,
					"server",
					"Directory unavailable",
				)
			}
		};
		(
			status,
			Json(auth::ErrorResponse {
				error: error.into(),
				message: message.into(),
				retry_after: None,
			}),
		)
			.into_response()
	}
}

// The low 32 bits of each UUIDv8 hold the app's positive SQLite row id.
// Distinct prefixes prevent an organization id from resolving to a user.
const USER: u128 = 0x6d6f_6e6f_0001_8000_8000_0000_0000_0000;
const ORG: u128 = 0x6d6f_6e6f_0002_8000_8000_0000_0000_0000;

fn public_id<T>(prefix: u128, row: i32) -> Id<T> {
	Id::from_uuid(Uuid::from_u128(prefix | u128::from(row.cast_unsigned())))
}

fn row_id<T>(prefix: u128, id: Id<T>) -> Result<i32, Failure> {
	id.uuid()
		.as_u128()
		.checked_sub(prefix)
		.and_then(|value| i32::try_from(value).ok())
		.filter(|row| *row > 0)
		.ok_or(Failure::Missing)
}

type Answer<T> = Result<Json<T>, Failure>;

async fn summary(State(db): State<DbPool>) -> Answer<auth::AuthSummary> {
	let (accounts, signed_up, active) = sql::query(
		"SELECT count(*), count(*) FILTER (WHERE unixepoch(created_at) >= unixepoch('now','-30 days')),
		        count(*) FILTER (WHERE EXISTS (
		            SELECT 1 FROM client_sessions s WHERE s.user_id = users.id
		            AND s.session_epoch = users.session_epoch AND s.expires_at > unixepoch()
		            AND s.last_used_at >= unixepoch('now','-30 days')
		        )) FROM users WHERE provider = 'github'",
	)
	.one::<(i64, i64, i64)>(&db)
	.await?;
	Ok(Json(auth::AuthSummary {
		accounts: accounts.cast_unsigned(),
		signed_up: signed_up.cast_unsigned(),
		active: active.cast_unsigned(),
		days: 30,
		methods: vec![],
		providers: vec![auth::ProviderInfo {
			id: "github".into(),
			name: "GitHub".into(),
		}],
		second_step_required: false,
		second_step_roles: vec![],
		organizations: true,
	}))
}

async fn accounts(
	State(db): State<DbPool>,
	Query(search): Query<auth::AccountSearch>,
) -> Answer<Vec<auth::AccountSummary>> {
	let q = search.q.trim();
	let rows = sql::query(
		"SELECT id, email, created_at FROM users
		 WHERE provider = 'github' AND (?1 IS NULL OR id < ?1)
		 AND (instr(lower(github_login), lower(?2)) OR instr(lower(email), lower(?2))
		      OR cast(github_id AS TEXT) = ?2 OR id = ?3)
		 ORDER BY id DESC LIMIT 50",
	)
	.bind(search.before.map(|id| row_id(USER, id)).transpose()?)
	.bind(q)
	.bind(
		Id::<auth::Account>::parse(q)
			.ok()
			.and_then(|id| row_id(USER, id).ok()),
	)
	.all::<(i32, Option<String>, Timestamp)>(&db)
	.await?;
	Ok(Json(
		rows.into_iter()
			.map(|(id, email, created_at)| {
				auth::AccountSummary {
					id: public_id(USER, id),
					email: email.and_then(|value| Email::parse(value).ok()),
					created_at,
					disabled: false,
					locked: false,
				}
			})
			.collect(),
	))
}

async fn account(
	State(db): State<DbPool>,
	Path(id): Path<Id<auth::Account>>,
) -> Answer<auth::AccountOverview> {
	let user = row_id(USER, id)?;
	let (github_id, login, email, created_at) = sql::query(
		"SELECT github_id, github_login, email, created_at FROM users WHERE id = ?1 AND provider = 'github'",
	)
	.bind(user)
	.first::<(i64, String, Option<String>, Timestamp)>(&db)
	.await?
	.ok_or(Failure::Missing)?;
	let memberships = sql::query(
		"SELECT o.id, o.github_login, m.role, m.created_at FROM organization_members m
		 JOIN organizations o ON o.id = m.org_id WHERE m.user_id = ?1 AND o.provider = 'github'
		 ORDER BY m.created_at, m.id",
	)
	.bind(user)
	.all::<(i32, String, String, Timestamp)>(&db)
	.await?;
	let email = email
		.and_then(|value| Email::parse(value).ok())
		.map(|address| address.to_string());
	Ok(Json(auth::AccountOverview {
		id,
		created_at,
		disabled: None,
		locked_until: None,
		operator: false,
		emails: email
			.iter()
			.map(|address| {
				auth::EmailInfo {
					id: Id::from_natural_key(&[&id.to_string(), address]),
					email: address.clone(),
					primary: true,
					verified_at: None,
					created_at,
				}
			})
			.collect(),
		mfa: auth::MfaStatus::default(),
		passkeys: vec![],
		identities: vec![auth::IdentityInfo {
			id: Id::from_natural_key(&["github", &github_id.to_string()]),
			provider: "github".into(),
			provider_name: "GitHub".into(),
			name: Some(login),
			email,
			email_confirmed: false,
			created_at,
			last_used_at: None,
		}],
		wallets: vec![],
		devices: vec![],
		activity: vec![],
		organizations: memberships
			.into_iter()
			.map(|(org, slug, role, joined_at)| {
				auth::AccountOrganization {
					id: public_id(ORG, org),
					name: slug.clone(),
					slug,
					role,
					joined_at,
				}
			})
			.collect(),
	}))
}

async fn activity(
	State(db): State<DbPool>,
	Path(id): Path<Id<auth::Account>>,
) -> Answer<Vec<auth::Activity>> {
	sql::query("SELECT id FROM users WHERE id = ?1 AND provider = 'github'")
		.bind(row_id(USER, id)?)
		.first::<i32>(&db)
		.await?
		.ok_or(Failure::Missing)?;
	Ok(Json(vec![]))
}

async fn organizations(
	State(db): State<DbPool>,
	Query(search): Query<auth::OrganizationSearch>,
) -> Answer<Vec<auth::OrganizationSummary>> {
	let q = search.q.trim();
	let rows = sql::query(
		"SELECT o.id, o.github_login, o.github_avatar_url, o.created_at,
		        (SELECT count(*) FROM organization_members m JOIN users u ON u.id = m.user_id
		         WHERE m.org_id = o.id AND u.provider = 'github')
		 FROM organizations o WHERE o.provider = 'github' AND (?1 IS NULL OR o.id < ?1)
		 AND (instr(lower(o.github_login), lower(?2)) OR cast(o.github_id AS TEXT) = ?2 OR o.id = ?3)
		 ORDER BY o.id DESC LIMIT 50",
	)
	.bind(search.before.map(|id| row_id(ORG, id)).transpose()?)
	.bind(q)
	.bind(
		Id::<auth::Organization>::parse(q)
			.ok()
			.and_then(|id| row_id(ORG, id).ok()),
	)
	.all::<(i32, String, Option<String>, Timestamp, i64)>(&db)
	.await?;
	Ok(Json(
		rows.into_iter()
			.map(|(org, slug, image_url, created_at, members)| {
				auth::OrganizationSummary {
					id: public_id(ORG, org),
					name: slug.clone(),
					slug,
					image_url,
					created_at,
					members: members.cast_unsigned(),
				}
			})
			.collect(),
	))
}

async fn organization(
	State(db): State<DbPool>,
	Path(id): Path<Id<auth::Organization>>,
) -> Answer<auth::OrganizationOverview> {
	let org = row_id(ORG, id)?;
	let (slug, image_url, created_at) = sql::query(
		"SELECT github_login, github_avatar_url, created_at FROM organizations WHERE id = ?1 AND provider = 'github'",
	)
	.bind(org)
	.first::<(String, Option<String>, Timestamp)>(&db)
	.await?
	.ok_or(Failure::Missing)?;
	let members = sql::query(
		"SELECT u.id, u.email, m.role, m.created_at FROM organization_members m
		 JOIN users u ON u.id = m.user_id WHERE m.org_id = ?1 AND u.provider = 'github'
		 ORDER BY m.role = 'owner' DESC, m.created_at, m.id",
	)
	.bind(org)
	.all::<(i32, Option<String>, String, Timestamp)>(&db)
	.await?;
	Ok(Json(auth::OrganizationOverview {
		id,
		name: slug.clone(),
		slug,
		image_url,
		created_at,
		members: members
			.into_iter()
			.map(|(user, email, role, joined_at)| {
				auth::MemberInfo {
					account_id: public_id(USER, user),
					email: email.and_then(|value| Email::parse(value).ok()),
					role,
					joined_at,
					you: false,
				}
			})
			.collect(),
		invitations: vec![],
		domains: vec![],
		policy: auth::OrganizationPolicy::default(),
		sso: None,
		directory: None,
		setup_link: None,
		offers: auth::SetupParts::default(),
	}))
}

#[cfg(test)]
#[path = "__tests__/operator_tests.rs"]
mod tests;
