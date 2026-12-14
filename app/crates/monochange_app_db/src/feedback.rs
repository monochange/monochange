//! Storage for each project's feedback document and its notifications.
//!
//! The document's shape belongs to the feedback crate; this module stores it
//! as JSON text with a version number so concurrent writers cannot silently
//! overwrite each other.

use crate::DbPool;

/// A project's stored feedback document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFeedback {
	pub state_json: String,
	pub version: i64,
}

/// A notification to store alongside a saved document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationRecord {
	pub recipient: String,
	pub item_id: String,
	pub notification_json: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
	Saved {
		version: i64,
	},
	/// Someone else saved first; reload and try again.
	Conflict,
}

fn now() -> String {
	chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub async fn load_feedback(
	pool: &DbPool,
	project_id: i32,
) -> Result<Option<StoredFeedback>, sqlx::Error> {
	let row: Option<(String, i64)> =
		sqlx::query_as("SELECT state_json, version FROM project_feedback WHERE project_id = $1")
			.bind(project_id)
			.fetch_optional(pool)
			.await?;
	Ok(row.map(|(state_json, version)| {
		StoredFeedback {
			state_json,
			version,
		}
	}))
}

/// Counts of active feedback items for one project grouped by what they need next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoredFeedbackStageCounts {
	pub needs_triage: usize,
	pub open_for_votes: usize,
	pub waiting_on_reporter: usize,
	pub planned_or_in_progress: usize,
}

/// Compute active feedback stage counts across many projects in batched `SQLite`
/// queries using `json_each`, avoiding transferring or deserializing full
/// `state_json` documents just to render summary lines.
pub async fn load_feedback_stage_counts(
	pool: &DbPool,
	project_ids: &[i32],
) -> Result<std::collections::HashMap<i32, StoredFeedbackStageCounts>, sqlx::Error> {
	use std::collections::HashMap;

	use sqlx::Row;

	let mut counts_by_project: HashMap<i32, StoredFeedbackStageCounts> =
		HashMap::with_capacity(project_ids.len());
	if project_ids.is_empty() {
		return Ok(counts_by_project);
	}

	for chunk in project_ids.chunks(500) {
		let mut builder = sqlx::QueryBuilder::new(
			"SELECT pf.project_id AS project_id,
			        json_extract(item.value, '$.stage') AS stage,
			        COUNT(*) AS item_count
			 FROM project_feedback pf,
			      json_each(
			          CASE
			              WHEN json_valid(pf.state_json) AND json_type(pf.state_json, '$.items') = 'array'
			              THEN pf.state_json
			              ELSE '{\"items\":[]}'
			          END,
			          '$.items'
			      ) AS item
			 WHERE pf.project_id IN (",
		);
		let mut separated = builder.separated(", ");
		for &project_id in chunk {
			separated.push_bind(project_id);
		}
		separated.push_unseparated(") GROUP BY pf.project_id, stage");

		let rows = builder.build().fetch_all(pool).await?;
		for row in &rows {
			let project_id: i32 = row.get("project_id");
			let stage: Option<String> = row.get("stage");
			let count = usize::try_from(row.get::<i64, _>("item_count")).unwrap_or(0);
			let entry = counts_by_project.entry(project_id).or_default();
			match stage.as_deref() {
				Some("received" | "triaging" | "quarantined") => entry.needs_triage += count,
				Some("discussing") => entry.waiting_on_reporter += count,
				Some("voting") => entry.open_for_votes += count,
				Some("accepted" | "building" | "in_review" | "merged") => {
					entry.planned_or_in_progress += count;
				}
				_ => {}
			}
		}
	}

	Ok(counts_by_project)
}

/// Saves the document if it is still at `expected_version` (`None` for a
/// project with no document yet) and stores `notifications` with it.
pub async fn save_feedback(
	pool: &DbPool,
	project_id: i32,
	state_json: &str,
	expected_version: Option<i64>,
	notifications: &[NotificationRecord],
) -> Result<SaveOutcome, sqlx::Error> {
	let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;

	let saved = match expected_version {
		None => {
			sqlx::query(
				"INSERT INTO project_feedback (project_id, state_json, version, updated_at)
				 VALUES ($1, $2, 1, $3) ON CONFLICT(project_id) DO NOTHING",
			)
			.bind(project_id)
			.bind(state_json)
			.bind(now())
			.execute(&mut *transaction)
			.await?
			.rows_affected()
		}
		Some(version) => sqlx::query(
			"UPDATE project_feedback SET state_json = $2, version = version + 1, updated_at = $3
				 WHERE project_id = $1 AND version = $4",
		)
		.bind(project_id)
		.bind(state_json)
		.bind(now())
		.bind(version)
		.execute(&mut *transaction)
		.await?
		.rows_affected(),
	};

	if saved == 0 {
		return Ok(SaveOutcome::Conflict);
	}

	for notification in notifications {
		sqlx::query(
			"INSERT INTO feedback_notifications (project_id, recipient, item_id, notification_json, created_at)
			 VALUES ($1, $2, $3, $4, $5)",
		)
		.bind(project_id)
		.bind(&notification.recipient)
		.bind(&notification.item_id)
		.bind(&notification.notification_json)
		.bind(now())
		.execute(&mut *transaction)
		.await?;
	}

	transaction.commit().await?;
	Ok(SaveOutcome::Saved {
		version: expected_version.map_or(1, |version| version + 1),
	})
}

/// The newest notifications for one recipient, newest first.
pub async fn list_notifications(
	pool: &DbPool,
	project_id: i32,
	recipient: &str,
	limit: u32,
) -> Result<Vec<String>, sqlx::Error> {
	sqlx::query_scalar(
		"SELECT notification_json FROM feedback_notifications
		 WHERE project_id = $1 AND recipient = $2 ORDER BY id DESC LIMIT $3",
	)
	.bind(project_id)
	.bind(recipient)
	.bind(limit)
	.fetch_all(pool)
	.await
}

#[cfg(test)]
#[path = "__tests__/feedback_tests.rs"]
mod tests;
