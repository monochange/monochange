#![allow(clippy::disallowed_methods)]

use super::*;
use crate::tests::feedback::project;
use crate::tests::feedback::state;

#[tokio::test]
async fn only_project_maintainers_can_manage_clients_workers_and_plans() {
	let state = state().await;

	for user in [2, 3] {
		assert!(embedded_console(&state, project(user)).await.is_err());

		let policy = EmbeddedInput {
			action: "policy".into(),
			..EmbeddedInput::default()
		};
		assert!(
			embedded_action(&state, project(user), &policy)
				.await
				.is_err()
		);
	}

	let registered = embedded_action(
		&state,
		project(1),
		&EmbeddedInput {
			action: "register".into(),
			name: Some("Web".into()),
			namespace: Some("accounts".into()),
			origins: Some("https://example.com".into()),
			surfaces: Some("both".into()),
			..EmbeddedInput::default()
		},
	)
	.await
	.unwrap();
	let plaintext = registered.credential.unwrap();

	let view = embedded_console(&state, project(1)).await.unwrap();
	assert_eq!(view.integrations.len(), 1);
	assert!(!format!("{view:?}").contains(&plaintext));
	embedded_action(
		&state,
		project(1),
		&EmbeddedInput {
			action: "policy".into(),
			repository: Some("alice/web".into()),
			automatic: true,
			daily_limit: Some(4),
			..EmbeddedInput::default()
		},
	)
	.await
	.unwrap();
	let view = embedded_console(&state, project(1)).await.unwrap();
	assert!(view.policy.automatic_features);
	assert_eq!(view.policy.daily_limit, 4);
	let paired = embedded_action(
		&state,
		project(1),
		&EmbeddedInput {
			action: "pair_worker".into(),
			name: Some("Local".into()),
			repository: Some("alice/web".into()),
			..EmbeddedInput::default()
		},
	)
	.await
	.unwrap();

	assert!(paired.credential.unwrap().starts_with("mcfp.1."));
}

async fn action(
	state: &monochange_app_api::AppState,
	command: &str,
	id: Option<&str>,
	surface: Option<&str>,
) -> Result<EmbeddedReceipt, Refusal> {
	let input = EmbeddedInput {
		action: command.into(),
		id: id.map(str::to_owned),
		name: Some("App".into()),
		namespace: Some("accounts".into()),
		origins: Some("https://example.com".into()),
		surfaces: surface.map(str::to_owned),
		repository: Some("alice/web".into()),
		rationale: Some("Maintainer verified the worker stopped".into()),
		automatic: false,
		daily_limit: Some(4),
	};

	embedded_action(state, project(1), &input).await
}

#[tokio::test]
async fn integration_actions_enforce_form_choices_and_revoke_credentials() {
	let state = state().await;
	assert!(required(None).is_err());
	assert!(required(Some(" ")).is_err());

	for surface in ["web", "mobile", "desktop", "both", "all"] {
		assert!(
			action(&state, "register", None, Some(surface))
				.await
				.unwrap()
				.credential
				.is_some()
		);
	}

	assert!(
		action(&state, "register", None, Some("invalid"))
			.await
			.is_err()
	);
	assert!(action(&state, "unknown", None, None).await.is_err());

	let data = embedded_console(&state, project(1)).await.unwrap();
	let id = &data.integrations[0].id;
	assert!(
		action(&state, "rotate", Some(id), None)
			.await
			.unwrap()
			.credential
			.is_some()
	);
	assert!(
		action(&state, "revoke_integration", Some(id), None)
			.await
			.unwrap()
			.credential
			.is_none()
	);
	assert!(
		action(&state, "revoke_worker", Some("missing"), None)
			.await
			.is_err()
	);
	assert!(action(&state, "plan", Some("missing"), None).await.is_err());
	assert!(
		action(&state, "approve", Some("missing"), None)
			.await
			.is_err()
	);
}

#[tokio::test]
async fn plan_review_cancel_confirm_and_retry_actions_use_the_current_brief() {
	use monochange_app_api::feedback;
	use monochange_app_feedback::planning::ImplementationPlan;
	use monochange_app_feedback::planning::JobStatus;
	use monochange_app_feedback::planning::PlanningBrief;
	let state = state().await;
	let item = crate::tests::feedback::submit(
		&state,
		"reporter",
		monochange_app_feedback::FeedbackKind::FeatureRequest,
		"Export CSV",
	)
	.await;
	let public = feedback::public_project(&state, "alice", "pocketbook")
		.await
		.unwrap()
		.unwrap();
	let scope = &public.scope;
	let plan = ImplementationPlan {
		summary: "Export CSV".into(),
		acceptance: vec!["Includes totals".into()],
		changes: vec!["Add serializer".into()],
		paths: vec!["src/**".into()],
		checks: vec!["Run tests".into()],
		risks: vec![],
	};

	for command in ["reject", "changes"] {
		let id = feedback::update(&state, scope, |service| {
			let version = monochange_app_api::embedded_api::admin::brief_version(
				service,
				&item,
				"alice/web",
				&"a".repeat(40),
			)?;
			let id = service.planning_mut().queue(
				PlanningBrief {
					item: item.clone(),
					version,
					repository: "alice/web".into(),
					commit: "a".repeat(40),
					text: "Export CSV".into(),
				},
				false,
				1,
			)?;
			service
				.planning_mut()
				.claim("worker", "lease", &["alice/web".into()], 2)
				.unwrap();
			service
				.planning_mut()
				.complete_plan(&id, "worker", "lease", plan.clone(), 3)?;
			Ok(id)
		})
		.await
		.unwrap();
		action(&state, command, Some(&id), None).await.unwrap();

		// Use a different request revision for the next review, preserving immutable history.
		feedback::update(&state, scope, |service| {
			service.edit_summary(&item, "alice", command)?;
			Ok(())
		})
		.await
		.unwrap();
	}

	let id = feedback::update(&state, scope, |service| {
		let version = monochange_app_api::embedded_api::admin::brief_version(
			service,
			&item,
			"alice/web",
			&"a".repeat(40),
		)?;
		let id = service.planning_mut().queue(
			PlanningBrief {
				item: item.clone(),
				version,
				repository: "alice/web".into(),
				commit: "a".repeat(40),
				text: "Export CSV".into(),
			},
			false,
			10,
		)?;
		service
			.planning_mut()
			.claim("worker", "lease", &["alice/web".into()], 11)
			.unwrap();
		Ok(id)
	})
	.await
	.unwrap();
	action(&state, "cancel", Some(&id), None).await.unwrap();
	action(&state, "confirm_stopped", Some(&id), None)
		.await
		.unwrap();
	action(&state, "retry", Some(&id), None).await.unwrap();
	let loaded = feedback::load(&state, scope).await.unwrap();
	assert_eq!(
		loaded.service.planning().jobs.last().unwrap().status,
		JobStatus::Queued
	);
	assert!(action(&state, "cancel", None, None).await.is_err());
}

#[tokio::test]
async fn worker_console_omits_credentials_and_lease_secrets() {
	let state = state().await;
	let public = monochange_app_api::feedback::public_project(&state, "alice", "pocketbook")
		.await
		.unwrap()
		.unwrap();
	monochange_app_api::feedback::update(&state, &public.scope, |service| {
		service
			.embedded_mut()
			.workers
			.push(monochange_app_feedback::embedded::Worker {
				id: "worker".into(),
				name: "Self hosted".into(),
				credential_hash: "private-worker-digest".into(),
				repositories: vec!["alice/web".into()],
				revoked: false,
				last_seen: i64::MAX,
			});
		let id = service.planning_mut().queue(
			monochange_app_feedback::planning::PlanningBrief {
				item: "fb-1".into(),
				version: "v1".into(),
				repository: "alice/web".into(),
				commit: "a".repeat(40),
				text: "Export CSV".into(),
			},
			false,
			1,
		)?;
		service
			.planning_mut()
			.claim("worker", "private-lease-digest", &["alice/web".into()], 2)
			.unwrap();
		assert_eq!(id, "job-1");
		Ok(())
	})
	.await
	.unwrap();
	let data = embedded_console(&state, project(1)).await.unwrap();
	let shown = format!("{data:?}");
	assert!(!shown.contains("private-worker-digest"));
	assert!(!shown.contains("private-lease-digest"));

	assert_eq!(data.workers[0].last_seen, "");
	action(&state, "revoke_worker", Some("worker"), None)
		.await
		.unwrap();
	let loaded = monochange_app_api::feedback::load(&state, &public.scope)
		.await
		.unwrap();
	assert!(loaded.service.embedded().workers[0].revoked);
}

#[tokio::test]
async fn invalid_budgets_and_stale_recovery_commands_are_rejected() {
	let state = state().await;
	assert!(
		embedded_action(
			&state,
			project(1),
			&EmbeddedInput {
				action: "policy".into(),
				daily_limit: Some(0),
				..EmbeddedInput::default()
			}
		)
		.await
		.is_err()
	);
	let item = crate::tests::feedback::submit(
		&state,
		"reporter",
		monochange_app_feedback::FeedbackKind::FeatureRequest,
		"Export CSV",
	)
	.await;
	let public = monochange_app_api::feedback::public_project(&state, "alice", "pocketbook")
		.await
		.unwrap()
		.unwrap();
	let id = monochange_app_api::feedback::update(&state, &public.scope, |service| {
		let version = monochange_app_api::embedded_api::admin::brief_version(
			service,
			&item,
			"alice/web",
			&"a".repeat(40),
		)?;
		service
			.planning_mut()
			.queue(
				monochange_app_feedback::planning::PlanningBrief {
					item: item.clone(),
					version,
					repository: "alice/web".into(),
					commit: "a".repeat(40),
					text: "Export CSV".into(),
				},
				false,
				1,
			)
			.map_err(Into::into)
	})
	.await
	.unwrap();
	assert!(action(&state, "retry", Some(&id), None).await.is_err());
	assert!(
		action(&state, "confirm_stopped", Some(&id), None)
			.await
			.is_err()
	);

	monochange_app_api::feedback::update(&state, &public.scope, |service| {
		service.edit_summary(&item, "alice", "Changed requirement")?;
		Ok(())
	})
	.await
	.unwrap();
	assert!(action(&state, "retry", Some(&id), None).await.is_err());
}
