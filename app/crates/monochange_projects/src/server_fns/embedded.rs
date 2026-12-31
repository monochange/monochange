//! Maintainer controls for embedded clients, connected workers, and plan review.

use monochange_app_feedback::planning::PlanningJob;
use monochange_app_feedback::planning::PlanningPolicy;
use serde::Deserialize;

use super::Refusal;
use super::organizations::ProjectRef;

#[cfg(test)]
#[path = "__tests__/embedded_tests.rs"]
mod tests;

#[derive(Debug, Clone)]
pub struct IntegrationView {
	pub id: String,
	pub name: String,
	pub namespace: String,
	pub origins: Vec<String>,
	pub revoked: bool,
}

#[derive(Debug, Clone)]
pub struct WorkerView {
	pub id: String,
	pub name: String,
	pub repositories: Vec<String>,
	pub last_seen: String,
	pub revoked: bool,
}

#[derive(Debug, Clone)]
pub struct EmbeddedView {
	pub project_id: i32,
	pub integrations: Vec<IntegrationView>,
	pub workers: Vec<WorkerView>,
	pub policy: PlanningPolicy,
	pub jobs: Vec<PlanningJob>,
	pub repositories: Vec<String>,
	pub items: Vec<(String, String)>,
	pub assistant_enabled: bool,
}

#[derive(Debug, Clone)]
pub struct EmbeddedReceipt {
	pub message: String,
	pub credential: Option<String>,
}

fn required(value: Option<&str>) -> Result<&str, Refusal> {
	value
		.filter(|value| !value.trim().is_empty())
		.ok_or_else(|| Refusal::new("Complete the required fields."))
}

async fn require_maintained(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
) -> Result<super::organizations::MaintainedProject, Refusal> {
	super::organizations::maintained_project(state, at)
		.await?
		.ok_or_else(|| Refusal::new("That project is not available to you."))
}

/// The project's embedded clients, workers, and plans, for its maintainer.
///
/// # Errors
/// Refuses anyone but the project's maintainer.
pub async fn embedded_console(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
) -> Result<EmbeddedView, Refusal> {
	let access = require_maintained(state, at).await?;
	let loaded = monochange_app_api::feedback::load(state, &access.scope)
		.await
		.map_err(super::feedback::feedback_error)?;
	let embedded = loaded.service.embedded();
	let mut jobs = loaded.service.planning().jobs.clone();
	jobs.reverse();

	for job in &mut jobs {
		job.lease = None;
	}

	Ok(EmbeddedView {
		project_id: access.scope.project_id,
		integrations: embedded
			.integrations
			.iter()
			.map(|app| {
				IntegrationView {
					id: app.id.clone(),
					name: app.name.clone(),
					namespace: app.namespace.clone(),
					origins: app.origins.clone(),
					revoked: app.revoked,
				}
			})
			.collect(),
		workers: embedded
			.workers
			.iter()
			.map(|worker| {
				WorkerView {
					id: worker.id.clone(),
					name: worker.name.clone(),
					repositories: worker.repositories.clone(),
					revoked: worker.revoked,
					last_seen: chrono::DateTime::from_timestamp(worker.last_seen, 0)
						.map(|time| time.format("%d %b %Y %H:%M UTC").to_string())
						.unwrap_or_default(),
				}
			})
			.collect(),
		policy: loaded.service.planning().policy.clone(),
		jobs,
		repositories: access
			.scope
			.repositories
			.iter()
			.map(|repository| repository.full_name.clone())
			.collect(),
		items: loaded
			.service
			.items()
			.iter()
			.filter(|item| {
				matches!(
					item.stage,
					monochange_app_feedback::Stage::Voting
						| monochange_app_feedback::Stage::Accepted
				)
			})
			.map(|item| {
				(
					item.id.clone(),
					item.triage
						.as_ref()
						.map_or_else(|| item.id.clone(), |report| report.product_summary.clone()),
				)
			})
			.collect(),
		assistant_enabled: state.feedback_assistant.is_some(),
	})
}

/// One change to the embedded clients, workers, or plans. `action` names it; it
/// ignores the fields it doesn't use, and a blank field counts as missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct EmbeddedInput {
	pub action: String,
	pub id: Option<String>,
	pub name: Option<String>,
	pub namespace: Option<String>,
	/// One origin a line.
	pub origins: Option<String>,
	pub surfaces: Option<String>,
	pub repository: Option<String>,
	pub rationale: Option<String>,
	pub automatic: bool,
	pub daily_limit: Option<usize>,
}

/// Makes the change `input` describes.
///
/// # Errors
/// Refuses incomplete input, a change that the current state doesn't allow, and
/// anyone but the project's maintainer.
pub async fn embedded_action(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
	input: &EmbeddedInput,
) -> Result<EmbeddedReceipt, Refusal> {
	use monochange_app_api::embedded_api::admin;
	use monochange_app_feedback::embedded::ClientSurface;
	use monochange_app_feedback::planning::ReviewDecision;

	let access = require_maintained(state, at).await?;
	let action = &*input.action;
	let id = input.id.as_deref();
	let name = input.name.as_deref();
	let repository = input.repository.as_deref();
	let rationale = input.rationale.as_deref();
	let scope = &access.scope;
	let error = |error: monochange_app_api::embedded_api::ApiFailure| Refusal::new(error.message);
	let mut credential = None;

	match action {
		"register" => {
			let surfaces = match input.surfaces.as_deref().unwrap_or("both") {
				"web" => vec![ClientSurface::Web],
				"mobile" => vec![ClientSurface::Mobile],
				"desktop" => vec![ClientSurface::Desktop],
				"both" => vec![ClientSurface::Web, ClientSurface::Mobile],
				"all" => {
					vec![
						ClientSurface::Web,
						ClientSurface::Mobile,
						ClientSurface::Desktop,
					]
				}
				_ => {
					return Err(Refusal::new("Choose web, mobile, desktop, both, or all."));
				}
			};

			let issued = admin::register(
				state,
				scope,
				admin::IntegrationInput {
					name: required(name)?.into(),
					namespace: required(input.namespace.as_deref())?.into(),
					origins: input
						.origins
						.as_deref()
						.unwrap_or_default()
						.lines()
						.map(str::trim)
						.filter(|origin| !origin.is_empty())
						.map(str::to_owned)
						.collect(),
					surfaces,
				},
			)
			.await
			.map_err(error)?;
			credential = Some(issued.token);
		}
		"rotate" | "revoke_integration" => {
			credential = Some(
				admin::rotate(state, scope, required(id)?, action == "revoke_integration")
					.await
					.map_err(error)?
					.token,
			);
		}
		"pair_worker" => {
			credential = Some(
				admin::pairing(
					state,
					scope,
					required(name)?,
					&[required(repository)?.into()],
				)
				.await
				.map_err(error)?
				.token,
			);
		}
		"revoke_worker" => {
			admin::revoke_worker(state, scope, required(id)?)
				.await
				.map_err(error)?;
		}
		"policy" => {
			let limit = input.daily_limit.unwrap_or(10);
			if !(1..=100).contains(&limit) {
				return Err(Refusal::new(
					"Choose a daily planning limit between 1 and 100.",
				));
			}

			admin::set_policy(
				state,
				scope,
				input.automatic,
				repository.unwrap_or_default(),
				limit,
				&access.maintainer,
			)
			.await
			.map_err(error)?;
		}
		"plan" => {
			admin::queue_plan(state, scope, required(id)?, required(repository)?)
				.await
				.map_err(error)?;
		}
		"approve" => {
			admin::approve(state, scope, required(id)?, &access.maintainer)
				.await
				.map_err(error)?;
		}
		"reject" | "changes" => {
			admin::review(
				state,
				scope,
				required(id)?,
				if action == "reject" {
					ReviewDecision::Reject
				} else {
					ReviewDecision::RequestChanges
				},
				&access.maintainer,
				required(rationale)?,
			)
			.await
			.map_err(error)?;
		}
		"cancel" => {
			monochange_app_api::feedback::update(state, scope, |service| {
				service.planning_mut().cancel(required(id).map_err(|_| {
					monochange_app_feedback::embedded::EmbeddedError::Invalid("job id")
				})?)?;
				Ok(())
			})
			.await
			.map_err(super::feedback::feedback_error)?;
		}
		"retry" => {
			let job_id = required(id)?;
			monochange_app_api::feedback::update(state, scope, |service| {
				let previous = service.planning().job(job_id)?.clone();
				if admin::brief_version(
					service,
					&previous.brief.item,
					&previous.brief.repository,
					&previous.brief.commit,
				)? != previous.brief.version
				{
					return Err(monochange_app_feedback::planning::PlanningError::Conflict.into());
				}
				service.planning_mut().retry(
					job_id,
					&access.maintainer,
					chrono::Utc::now().timestamp(),
				)?;
				Ok(())
			})
			.await
			.map_err(super::feedback::feedback_error)?;
		}
		"confirm_stopped" => {
			let job_id = required(id)?;
			let reason = required(rationale)?;
			monochange_app_api::feedback::update(state, scope, |service| {
				service.planning_mut().confirm_stopped(
					job_id,
					&access.maintainer,
					reason,
					chrono::Utc::now().timestamp(),
				)?;
				Ok(())
			})
			.await
			.map_err(super::feedback::feedback_error)?;
		}

		_ => {
			return Err(Refusal::new("Unknown feedback integration action."));
		}
	}

	Ok(EmbeddedReceipt {
		message: if credential.as_ref().is_some_and(|value| !value.is_empty()) {
			"Copy this credential now; it is displayed once. Keep it on your backend or worker."
				.into()
		} else {
			"Feedback settings updated.".into()
		},

		credential: credential.filter(|value| !value.is_empty()),
	})
}
