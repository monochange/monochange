//! GitHub App webhook receiver.
//!
//! The monochange GitHub App points its webhooks at `POST /api/github/webhooks`.
//! Installation events keep the app's repository list in sync: an install adds
//! its repositories, a removal deletes them. Every payload is verified with
//! the app webhook secret before it is trusted.
//!
//! Pull request and release events move accepted feedback along: a pull
//! request that closes an item's issue puts it in review, merging it marks it
//! merged, and publishing a release ships every merged item in that
//! repository. Prereleases don't count as shipped.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use monochange_app_feedback::PullRequestRef;
use monochange_app_feedback::ReleaseLink;
use serde::Deserialize;
use serde::Serialize;

use crate::AppState;
use crate::feedback::Delivery;
use crate::github_app::InstallationRepository;

/// Error response body for webhook failures.
#[derive(Debug, Serialize)]
pub struct WebhookError {
	pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action")]
enum WebhookEvent {
	#[serde(rename = "created")]
	Created {
		installation: InstallationPayload,
		#[serde(default)]
		sender: Option<InstallationAccount>,
		#[serde(default)]
		repositories: Vec<WebhookRepository>,
	},
	#[serde(rename = "added")]
	Added {
		installation: InstallationPayload,
		#[serde(default)]
		sender: Option<InstallationAccount>,
		#[serde(default, rename = "repositories_added")]
		repositories_added: Vec<WebhookRepository>,
	},
	#[serde(rename = "removed")]
	Removed {
		installation: InstallationPayload,
		#[serde(default)]
		sender: Option<InstallationAccount>,
		#[serde(default, rename = "repositories_removed")]
		repositories_removed: Vec<WebhookRepository>,
	},
	#[serde(rename = "deleted")]
	Deleted { installation: InstallationPayload },
	#[serde(rename = "suspend")]
	Suspend { installation: InstallationPayload },
	#[serde(rename = "unsuspend")]
	Unsuspend { installation: InstallationPayload },
	#[serde(other)]
	Ignored,
}

/// The parts of `pull_request` and `release` payloads feedback reads.
#[derive(Debug, Deserialize)]
struct DeliveryPayload {
	action: String,
	repository: DeliveryRepository,
	#[serde(default)]
	pull_request: Option<PullRequestPayload>,
	#[serde(default)]
	release: Option<ReleasePayload>,
}

#[derive(Debug, Deserialize)]
struct DeliveryRepository {
	id: i64,
	full_name: String,
}

#[derive(Debug, Deserialize)]
struct PullRequestBranchPayload {
	#[serde(rename = "ref", default)]
	ref_name: String,
}

#[derive(Debug, Deserialize)]
struct PullRequestPayload {
	number: u64,
	html_url: String,
	#[serde(default)]
	body: Option<String>,
	#[serde(default)]
	merged: bool,
	#[serde(default)]
	merged_at: Option<String>,
	#[serde(default)]
	base: Option<PullRequestBranchPayload>,
	#[serde(default)]
	head: Option<PullRequestBranchPayload>,
}

#[derive(Debug, Deserialize)]
struct ReleasePayload {
	tag_name: String,
	html_url: String,
	#[serde(default)]
	prerelease: bool,
}

impl DeliveryPayload {
	/// What the event means for feedback, if anything.
	fn delivery(self, event_name: &str) -> Option<Delivery> {
		let repository = self.repository.full_name;
		match (
			event_name,
			self.action.as_str(),
			self.pull_request,
			self.release,
		) {
			("pull_request", "opened" | "reopened" | "edited", Some(pull_request), _) => {
				Some(Delivery::PullRequestOpened {
					pull_request: PullRequestRef {
						repository: Some(repository),
						number: pull_request.number,
						url: pull_request.html_url,
					},
					body: pull_request.body.unwrap_or_default(),
				})
			}

			("pull_request", "closed", Some(pull_request), _) if pull_request.merged => {
				Some(Delivery::PullRequestMerged {
					repository,
					number: pull_request.number,
				})
			}

			("release", "published", _, Some(release)) if !release.prerelease => {
				Some(Delivery::ReleasePublished {
					repository,
					release: ReleaseLink {
						version: release_version(&release.tag_name),
						notes_url: release.html_url,
					},
				})
			}

			_ => None,
		}
	}
}

/// The version a release tag names: `v1.2.0` and `web/v1.2.0` are `1.2.0`.
fn release_version(tag: &str) -> String {
	let name = tag.rsplit('/').next().unwrap_or(tag);
	name.strip_prefix('v')
		.filter(|version| version.starts_with(|first: char| first.is_ascii_digit()))
		.unwrap_or(name)
		.to_owned()
}

/// Record a merged non-automation pull request for high-velocity cut detection.
async fn record_merged_pr_for_velocity(state: &AppState, payload: &DeliveryPayload) {
	if payload.action != "closed" {
		return;
	}
	let Some(pull_request) = payload.pull_request.as_ref() else {
		return;
	};
	if !pull_request.merged {
		return;
	}

	let base_branch = pull_request
		.base
		.as_ref()
		.map_or("", |branch| branch.ref_name.as_str());
	let head_branch = pull_request
		.head
		.as_ref()
		.map_or("", |branch| branch.ref_name.as_str());

	// Ignore monochange's own release/sync branches and frozen cut targets.
	if head_branch.starts_with("monochange/")
		|| base_branch.starts_with("release/")
		|| base_branch.starts_with("releases/")
	{
		return;
	}

	let merged_at_unix = pull_request
		.merged_at
		.as_deref()
		.and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
		.map_or_else(|| chrono::Utc::now().timestamp(), |dt| dt.timestamp());
	let pr_number = i64::try_from(pull_request.number).unwrap_or(i64::MAX);

	if let Err(error) = monochange_app_db::velocity::record_merged_pull_request(
		&state.db,
		payload.repository.id,
		pr_number,
		base_branch,
		merged_at_unix,
	)
	.await
	{
		tracing::warn!(%error, github_repo_id = payload.repository.id, "failed to record merged PR for velocity tracking");
	}
}

/// Moves feedback along for a `pull_request` or `release` event.
async fn delivery_event(
	state: &AppState,
	event_name: &str,
	body: &[u8],
) -> Result<StatusCode, (StatusCode, Json<WebhookError>)> {
	let payload: DeliveryPayload =
		serde_json::from_slice(body).map_err(|error| invalid_payload(&error))?;
	let github_repo_id = payload.repository.id;
	if event_name == "pull_request" {
		record_merged_pr_for_velocity(state, &payload).await;
	}
	let Some(delivery) = payload.delivery(event_name) else {
		return Ok(StatusCode::OK);
	};
	let advanced = crate::feedback::observe_delivery(state, github_repo_id, &delivery)
		.await
		.map_err(|error| {
			tracing::error!(%error, "feedback delivery failed");
			(
				StatusCode::INTERNAL_SERVER_ERROR,
				Json(WebhookError {
					message: "feedback update failed".to_string(),
				}),
			)
		})?;
	tracing::info!(github_repo_id, ?advanced, "feedback delivery observed");
	Ok(StatusCode::OK)
}

fn invalid_payload(error: &serde_json::Error) -> (StatusCode, Json<WebhookError>) {
	(
		StatusCode::BAD_REQUEST,
		Json(WebhookError {
			message: format!("invalid webhook payload: {error}"),
		}),
	)
}

#[derive(Debug, Deserialize)]
struct InstallationPayload {
	id: i64,
	#[serde(default)]
	account: Option<InstallationAccount>,
}

#[derive(Debug, Deserialize)]
struct InstallationAccount {
	#[serde(default)]
	id: Option<i64>,
	login: Option<String>,
	#[serde(default)]
	r#type: Option<String>,
	#[serde(default)]
	avatar_url: Option<String>,
}

impl InstallationAccount {
	/// The account as an organisation identity, when GitHub sent its id, login,
	/// and explicit account type.
	///
	/// A missing `type` is never defaulted to `"User"` so model-key scoping
	/// cannot mistake an unverified installation for a personal account.
	fn identity(&self) -> Option<monochange_app_db::projects::AccountIdentity> {
		let external_id = self.id.filter(|id| *id > 0)?;
		let login = self.login.clone().filter(|login| !login.is_empty())?;
		let account_type = self
			.r#type
			.as_deref()
			.filter(|kind| !kind.trim().is_empty())?
			.to_owned();
		Some(monochange_app_db::projects::AccountIdentity {
			provider: monochange_app_db::projects::GITHUB.to_owned(),
			external_id,
			login,
			account_type,
			avatar_url: self.avatar_url.clone(),
		})
	}
}

#[derive(Debug, Deserialize)]
struct WebhookRepository {
	id: i64,
	#[serde(default)]
	full_name: Option<String>,
	#[serde(default)]
	private: bool,
}

/// `POST /api/github/webhooks` — installation lifecycle, pull request, and
/// release events.
pub async fn github_webhook(
	State(state): State<AppState>,
	headers: HeaderMap,
	body: axum::body::Bytes,
) -> Result<StatusCode, (StatusCode, Json<WebhookError>)> {
	let Some(app) = state.github_app.as_ref() else {
		return Err((
			StatusCode::SERVICE_UNAVAILABLE,
			Json(WebhookError {
				message: "GitHub App is not configured".to_string(),
			}),
		));
	};

	if !app.webhook_configured() {
		return Err((
			StatusCode::SERVICE_UNAVAILABLE,
			Json(WebhookError {
				message: "webhook secret is not configured".to_string(),
			}),
		));
	}

	let signature = headers
		.get("x-hub-signature-256")
		.and_then(|value| value.to_str().ok())
		.unwrap_or_default();
	app.verify_webhook_signature(&body, signature)
		.map_err(|_| {
			(
				StatusCode::UNAUTHORIZED,
				Json(WebhookError {
					message: "invalid webhook signature".to_string(),
				}),
			)
		})?;
	let event_name = headers
		.get("x-github-event")
		.and_then(|value| value.to_str().ok())
		.unwrap_or_default();

	if matches!(event_name, "pull_request" | "release") {
		return delivery_event(&state, event_name, &body).await;
	}

	if !matches!(event_name, "installation" | "installation_repositories") {
		return Ok(StatusCode::OK);
	}

	let event: WebhookEvent =
		serde_json::from_slice(&body).map_err(|error| invalid_payload(&error))?;
	if matches!(
		(event_name, &event),
		(
			"installation",
			WebhookEvent::Added { .. } | WebhookEvent::Removed { .. }
		) | (
			"installation_repositories",
			WebhookEvent::Created { .. }
				| WebhookEvent::Deleted { .. }
				| WebhookEvent::Suspend { .. }
				| WebhookEvent::Unsuspend { .. }
		)
	) {
		return Ok(StatusCode::OK);
	}

	match event {
		WebhookEvent::Created {
			installation,
			sender,
			repositories,
		} => {
			sync_installation(
				&state,
				&installation,
				sender.as_ref(),
				repositories
					.into_iter()
					.map(WebhookRepository::into_repo)
					.collect(),
				true,
			)
			.await
		}
		WebhookEvent::Added {
			installation,
			sender,
			repositories_added,
		} => {
			sync_installation(
				&state,
				&installation,
				sender.as_ref(),
				repositories_added
					.into_iter()
					.map(WebhookRepository::into_repo)
					.collect(),
				true,
			)
			.await
		}
		WebhookEvent::Removed {
			installation,
			sender,
			repositories_removed,
		} => {
			sync_installation(
				&state,
				&installation,
				sender.as_ref(),
				repositories_removed
					.into_iter()
					.map(WebhookRepository::into_repo)
					.collect(),
				false,
			)
			.await
		}
		WebhookEvent::Deleted { installation } => {
			delete_installation_repositories(&state, installation.id).await
		}
		WebhookEvent::Suspend { installation } => {
			set_installation_suspended(&state, &installation, true).await
		}
		WebhookEvent::Unsuspend { installation } => {
			set_installation_suspended(&state, &installation, false).await
		}
		WebhookEvent::Ignored => Ok(StatusCode::OK),
	}
}

impl WebhookRepository {
	fn into_repo(self) -> InstallationRepository {
		InstallationRepository {
			id: self.id,
			name: self
				.full_name
				.as_deref()
				.and_then(|full| full.rsplit('/').next())
				.unwrap_or("unknown")
				.to_string(),
			full_name: self
				.full_name
				.unwrap_or_else(|| "unknown/unknown".to_string()),
			private: self.private,
		}
	}
}

async fn sync_installation(
	state: &AppState,
	installation: &InstallationPayload,
	sender: Option<&InstallationAccount>,
	repositories: Vec<InstallationRepository>,
	add: bool,
) -> Result<StatusCode, (StatusCode, Json<WebhookError>)> {
	let mut transaction = state.db.begin().await.map_err(|error| db_error(&error))?;
	let account = installation.account.as_ref();
	let account_id = account.and_then(|account| account.id).filter(|id| *id > 0);
	let login = account
		.and_then(|account| account.login.clone())
		.unwrap_or_else(|| "unknown".to_string());
	let explicit_account_type = account
		.and_then(|account| account.r#type.as_deref())
		.filter(|kind| !kind.trim().is_empty());
	let account_type = explicit_account_type.unwrap_or("Unknown");

	let installation_id: i32 =
		sqlx::query_scalar("SELECT id FROM installations WHERE github_installation_id = $1")
			.bind(installation.id)
			.fetch_optional(&mut *transaction)
			.await
			.map_err(|error| db_error(&error))?
			.unwrap_or(0);

	// A verified installation can arrive before OAuth. Store its real owner
	// identity so OAuth's GitHub-id upsert finds the same account later.
	let installation_id = if installation_id == 0 {
		let owner = if account_type == "User" {
			account
		} else {
			sender
		};

		let github_id = owner.and_then(|owner| owner.id).filter(|id| *id > 0);
		let owner_login = owner
			.and_then(|owner| owner.login.as_deref())
			.filter(|login| !login.is_empty());
		let (Some(github_id), Some(owner_login)) = (github_id, owner_login) else {
			return Err((
				StatusCode::BAD_REQUEST,
				Json(WebhookError {
					message: "installation owner identity is missing".to_string(),
				}),
			));
		};

		let user_id: i32 = sqlx::query_scalar(
			"INSERT INTO users (github_id, github_login, github_access_token)
			 VALUES ($1, $2, '') ON CONFLICT(github_id) DO UPDATE SET github_login = excluded.github_login RETURNING id",
		).bind(github_id).bind(owner_login).fetch_one(&mut *transaction).await.map_err(|error| db_error(&error))?;
		let id: i32 = sqlx::query_scalar(
			"INSERT INTO installations (user_id, github_installation_id, github_account_id, github_account_login, github_account_type, target_type)
			 VALUES ($1, $2, $3, $4, $5, 'selected') RETURNING id",
		)
		.bind(user_id)
		.bind(installation.id)
		.bind(account_id)
		.bind(&login)
		.bind(account_type)
		.fetch_one(&mut *transaction)
		.await
		.map_err(|error| db_error(&error))?;
		id
	} else {
		sqlx::query(
			"UPDATE installations
			 SET github_account_login = $2,
			     github_account_id = COALESCE($3, github_account_id),
			     github_account_type = COALESCE($4, github_account_type),
			     updated_at = $5
			 WHERE id = $1",
		)
		.bind(installation_id)
		.bind(&login)
		.bind(account_id)
		.bind(explicit_account_type)
		.bind(chrono::Utc::now().to_rfc3339())
		.execute(&mut *transaction)
		.await
		.map_err(|error| db_error(&error))?;
		installation_id
	};

	// Projects belong to the account, not the installation, so they survive
	// an uninstall and reinstall.
	if let Some(identity) = account.and_then(InstallationAccount::identity) {
		match monochange_app_db::projects::link_installation_organization(
			&mut transaction,
			installation_id,
			&identity,
		)
		.await
		.map_err(|error| db_error(&error))?
		{
			monochange_app_db::projects::LinkInstallationOutcome::Linked(_)
			| monochange_app_db::projects::LinkInstallationOutcome::AccountConflict
			| monochange_app_db::projects::LinkInstallationOutcome::InstallationUnavailable
			| monochange_app_db::projects::LinkInstallationOutcome::InvalidAccount => {}
		}
	}

	for repository in repositories {
		if add {
			let existing: Option<(i32, i32)> = sqlx::query_as(
				"SELECT id, installation_id FROM repositories WHERE github_repo_id = $1",
			)
			.bind(repository.id)
			.fetch_optional(&mut *transaction)
			.await
			.map_err(|error| db_error(&error))?;

			if let Some((repo_id, existing_installation_id)) = existing {
				if existing_installation_id != installation_id {
					// A repository moving to a different installation must never
					// inherit the previous owner's personal model key link.
					sqlx::query("DELETE FROM repository_model_links WHERE repository_id = $1")
						.bind(repo_id)
						.execute(&mut *transaction)
						.await
						.map_err(|error| db_error(&error))?;
				}
				sqlx::query(
					"UPDATE repositories SET installation_id = $2, github_full_name = $3, github_private = $4, updated_at = $5 WHERE github_repo_id = $1",
				)
				.bind(repository.id)
				.bind(installation_id)
				.bind(&repository.full_name)
				.bind(repository.private)
				.bind(chrono::Utc::now().to_rfc3339())
				.execute(&mut *transaction)
				.await
				.map_err(|error| db_error(&error))?;
			} else {
				sqlx::query(
					"INSERT INTO repositories (installation_id, github_repo_id, github_full_name, github_private, created_at, updated_at)
					 VALUES ($1, $2, $3, $4, $5, $5)",
				)
				.bind(installation_id)
				.bind(repository.id)
				.bind(&repository.full_name)
				.bind(repository.private)
				.bind(chrono::Utc::now().to_rfc3339())
					.execute(&mut *transaction)
				.await
				.map_err(|error| db_error(&error))?;
			}
		} else {
			sqlx::query(
				"DELETE FROM repositories WHERE github_repo_id = $1 AND installation_id = $2",
			)
			.bind(repository.id)
			.bind(installation_id)
			.execute(&mut *transaction)
			.await
			.map_err(|error| db_error(&error))?;
		}
	}

	transaction
		.commit()
		.await
		.map_err(|error| db_error(&error))?;

	tracing::info!(
		installation = installation.id,
		add,
		"installation repositories synchronized"
	);
	Ok(StatusCode::OK)
}

async fn delete_installation_repositories(
	state: &AppState,
	github_installation_id: i64,
) -> Result<StatusCode, (StatusCode, Json<WebhookError>)> {
	sqlx::query("DELETE FROM installations WHERE github_installation_id = $1")
		.bind(github_installation_id)
		.execute(&state.db)
		.await
		.map_err(|error| db_error(&error))?;
	// repositories cascade through installation_id
	tracing::info!(
		installation = github_installation_id,
		"installation deleted"
	);
	Ok(StatusCode::OK)
}

async fn set_installation_suspended(
	state: &AppState,
	installation: &InstallationPayload,
	suspended: bool,
) -> Result<StatusCode, (StatusCode, Json<WebhookError>)> {
	let target_type = if suspended { "suspended" } else { "selected" };
	let account_id = installation
		.account
		.as_ref()
		.and_then(|account| account.id)
		.filter(|id| *id > 0);
	sqlx::query(
		"UPDATE installations
		 SET target_type = $2,
		     github_account_id = COALESCE($3, github_account_id),
		     updated_at = $4
		 WHERE github_installation_id = $1",
	)
	.bind(installation.id)
	.bind(target_type)
	.bind(account_id)
	.bind(chrono::Utc::now().to_rfc3339())
	.execute(&state.db)
	.await
	.map_err(|error| db_error(&error))?;
	tracing::info!(
		installation = installation.id,
		suspended,
		"installation suspension updated"
	);
	Ok(StatusCode::OK)
}

fn db_error(error: &sqlx::Error) -> (StatusCode, Json<WebhookError>) {
	tracing::error!(%error, "webhook database error");
	(
		StatusCode::INTERNAL_SERVER_ERROR,
		Json(WebhookError {
			message: "database error".to_string(),
		}),
	)
}

#[cfg(test)]
#[path = "__tests__/webhooks_tests.rs"]
mod tests;
