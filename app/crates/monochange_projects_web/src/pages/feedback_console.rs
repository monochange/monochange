//! The maintainer console: every feedback item with its triage, what users
//! see, the discussion, and the decisions the pipeline allows.

#[cfg(test)]
#[path = "__tests__/feedback_console_tests.rs"]
mod tests;

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::LazyRoute;
use leptos_router::hooks::use_params_map;
use leptos_router::lazy_route;
use monochange_app_feedback::Actor;
use monochange_app_feedback::FeedbackItem;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::ReproductionOutcome;
use monochange_app_feedback::Sensitivity;
use monochange_app_feedback::Stage;
use monochange_projects::components::arrow::ArrowIcon;
use monochange_projects::error::action_error;
use monochange_projects::server_fns::feedback::ConsoleAction;
use monochange_projects::server_fns::feedback::ConsoleItem;
use monochange_projects::server_fns::feedback::ConsoleTask;
use monochange_projects::server_fns::feedback::ConsoleView;
use monochange_projects::server_fns::feedback::FeedbackAction;
use monochange_projects::server_fns::feedback::MaintainerReply;
use monochange_projects::server_fns::feedback::SetSharedCompute;
use monochange_projects::server_fns::feedback::ShareTask;
use monochange_projects::server_fns::feedback::WithdrawTask;
use monochange_projects::server_fns::feedback::feedback_console;
use monochange_projects::server_fns::organizations::organization_path;
use monochange_projects::server_fns::organizations::project_path;

use crate::pages::organization::Unavailable;

pub fn stage_label(stage: Stage) -> &'static str {
	match stage {
		Stage::Received => "received",
		Stage::Quarantined => "quarantined",
		Stage::Triaging => "triaging",
		Stage::Discussing => "discussing",
		Stage::Voting => "voting",
		Stage::Accepted => "accepted",
		Stage::Declined => "declined",
		Stage::Building => "building",
		Stage::InReview => "in review",
		Stage::Merged => "merged",
		Stage::Shipped => "shipped",
		Stage::Closed => "closed",
	}
}

/// The steps contributors see on the public portal, in order.
use crate::pages::portal::TRACKER_STEPS as PUBLIC_STEPS;

/// Console groups, ordered by what needs the maintainer first.
const CONSOLE_GROUPS: [(&str, &str, &[Stage]); 5] = [
	(
		"Needs triage",
		"New reports waiting for a first look.",
		&[Stage::Received, Stage::Triaging, Stage::Quarantined],
	),
	(
		"Waiting on the reporter",
		"You asked a question; the portal shows it as needing their answer.",
		&[Stage::Discussing],
	),
	(
		"Open for votes",
		"Users can vote on these. Accept one when it's ready to plan.",
		&[Stage::Voting],
	),
	(
		"Planned and in progress",
		"Accepted work on its way to a release.",
		&[
			Stage::Accepted,
			Stage::Building,
			Stage::InReview,
			Stage::Merged,
		],
	),
	(
		"Closed",
		"Shipped, declined, or closed without a decision.",
		&[Stage::Shipped, Stage::Declined, Stage::Closed],
	),
];

/// The console's own word for a stage, matching its group heading.
fn console_chip(stage: Stage) -> &'static str {
	match stage {
		Stage::Received | Stage::Triaging => "New",
		Stage::Quarantined => "Held",
		Stage::Discussing => "Needs answer",
		Stage::Voting => "Voting",
		Stage::Accepted => "Planned",
		Stage::Building | Stage::InReview | Stage::Merged => "In progress",
		Stage::Shipped => "Shipped",
		Stage::Declined => "Declined",
		Stage::Closed => "Closed",
	}
}

/// The status the public portal shows for a stage.
fn public_label(stage: Stage) -> &'static str {
	match stage {
		Stage::Received | Stage::Triaging | Stage::Quarantined => "not public yet",
		Stage::Discussing => "needs the reporter's answer",
		Stage::Voting => "open for votes",
		Stage::Accepted => "planned",
		Stage::Building | Stage::InReview | Stage::Merged => "in progress",
		Stage::Shipped => "shipped",
		Stage::Declined => "declined",
		Stage::Closed => "closed",
	}
}

/// A timeline event as a sentence instead of its command name.
fn event_label(command: &str) -> String {
	let label = match command {
		"receive" => "Received",
		"start-triage" => "Triage started",
		"complete-triage" => "Triage finished",
		"ask-user" => "Asked the reporter a question",
		"post-message" => "Message posted",
		"open-voting" => "Opened for votes",
		"record-vote" => "Vote recorded",
		"retract-vote" => "Vote withdrawn",
		"edit-summary" => "Public title edited",
		"mark-duplicate" => "Marked as a duplicate",
		"absorb-duplicate" => "Duplicate folded in",
		"link-issue" => "GitHub issue linked",
		"start-build" => "Build started",
		"open-pull-request" => "Pull request opened",
		"mark-merged" => "Pull request merged",
		"mark-shipped" => "Shipped",
		other => return other.replace('-', " "),
	};
	label.to_owned()
}

fn sensitivity_label(sensitivity: Sensitivity) -> &'static str {
	sensitivity.label()
}

fn plural(count: usize, word: &str) -> String {
	if count == 1 {
		format!("1 {word}")
	} else {
		format!("{count} {word}s")
	}
}

/// The console's task actions: the opt-in, sharing, and withdrawing.
#[derive(Clone, Copy)]
struct TaskActions {
	opt_in: ServerAction<SetSharedCompute>,
	share: ServerAction<ShareTask>,
	withdraw: ServerAction<WithdrawTask>,
}

impl TaskActions {
	fn new() -> Self {
		Self {
			opt_in: ServerAction::new(),
			share: ServerAction::new(),
			withdraw: ServerAction::new(),
		}
	}

	fn version(self) -> usize {
		self.opt_in.version().get() + self.share.version().get() + self.withdraw.version().get()
	}

	/// The latest failure of any of them, for the console's error line.
	fn error(self) -> Option<server_fn::ServerFnError> {
		[
			self.opt_in.value().get(),
			self.share.value().get(),
			self.withdraw.value().get(),
		]
		.into_iter()
		.flatten()
		.find_map(Result::err)
	}
}

/// Maintainer console data, split into its own WASM chunk.
#[derive(Clone)]
pub struct FeedbackConsoleRoute {
	act: ServerAction<FeedbackAction>,
	reply: ServerAction<MaintainerReply>,
	tasks: TaskActions,
	console: Resource<
		Result<Option<ConsoleView>, server_fn::ServerFnError>,
		crate::resource_codec::JsonSliceCodec,
	>,
}

/// The maintainer console: every feedback item with its triage, what users
/// see, the discussion, and the decisions the pipeline allows.
#[lazy_route]
impl LazyRoute for FeedbackConsoleRoute {
	fn data() -> Self {
		let params = use_params_map();
		let act = ServerAction::<FeedbackAction>::new();
		let reply = ServerAction::<MaintainerReply>::new();
		let tasks = TaskActions::new();
		let key = {
			let (act, reply) = (act, reply);
			move || {
				let params = params.read();
				(
					params.get("organization").unwrap_or_default(),
					params.get("project").unwrap_or_default(),
					act.version().get() + reply.version().get() + tasks.version(),
				)
			}
		};
		let console = Resource::new_with_options(
			key,
			|(organization, project, _)| feedback_console(organization, project),
			true,
		);
		Self {
			act,
			reply,
			tasks,
			console,
		}
	}

	fn view(this: Self) -> AnyView {
		let FeedbackConsoleRoute {
			act,
			reply,
			tasks,
			console,
		} = this;
		view! {
			<section class="site-width dashboard-section">
				<Suspense fallback=|| view! { <p role="status">"Loading feedback…"</p> }>
					{move || console.get().map(|result| match result {
						Ok(Some(view)) => view! { <ConsoleContent view=view act=act reply=reply tasks=tasks /> }.into_any(),
						Ok(None) => view! { <Unavailable title="Project not found" message="It may have been renamed or deleted, or it belongs to an organization you don't own." /> }.into_any(),
						Err(_) => view! { <Unavailable title="Feedback couldn't be loaded" message="Please reload the page to try again." /> }.into_any(),
					})}

				</Suspense>
			</section>
		}
		.into_any()
	}
}

#[component]
fn ConsoleContent(
	view: ConsoleView,
	act: ServerAction<FeedbackAction>,
	reply: ServerAction<MaintainerReply>,
	tasks: TaskActions,
) -> impl IntoView {
	let visibility_note = match view.visibility {
		monochange_app_feedback::RepositoryVisibility::Private => {
			"This project includes a private repository, so users see titles with internal paths, addresses, secrets, and personal details redacted."
		}
		monochange_app_feedback::RepositoryVisibility::Public => {
			"Every repository in this project is public, so users see code paths; internal addresses, secrets, and personal details are still redacted."
		}
	};

	let organization = view.organization.clone();
	let project = view.project_slug.clone();
	let count = view.items.len();
	let others = view.items.clone();

	view! {
		<Title text=format!("Feedback · {} — monochange", view.project_name) />
		<nav class="breadcrumbs" aria-label="Breadcrumb">
			<a href="/projects">"Projects"</a><span aria-hidden="true">"/"</span>
			<a href=organization_path(&organization)>{organization.clone()}</a><span aria-hidden="true">"/"</span>
			<a href=project_path(&organization, &project)>{view.project_name.clone()}</a><span aria-hidden="true">"/"</span>
			<span aria-current="page">"Feedback"</span>
		</nav>
		<div class="project-heading">
			<h1>"Feedback"</h1>
			<p>{format!("Triage the bugs and ideas {} users share, then decide what ships next.", view.project_name)}</p>
			<p class="form-note">{visibility_note}</p>
			<div class="actions"><a class="text-link" href=monochange_projects::server_fns::portal::portal_path(&organization, &project)>"Open the public portal"</a><a class="text-link" href="#feedback-settings">"Settings"</a></div>
		</div>
		{move || act.value().get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{action_error(&error)}</p> })}
		{move || reply.value().get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{action_error(&error)}</p> })}
		{move || tasks.error().map(|error| view! { <p class="form-error" role="alert">{action_error(&error)}</p> })}
		<section class="repository-section" aria-labelledby="feedback-items-title">
			<div class="repository-heading"><h2 id="feedback-items-title">"Items"</h2><p>{plural(count, "item")}</p></div>

			{if view.items.is_empty() {
				view! { <p class="project-empty">"No feedback yet. Share the public portal link with your users; what they send appears here for triage."</p> }.into_any()
			} else {
				let groups = CONSOLE_GROUPS.iter().map(|(heading, note, stages)| {
					let entries = view.items.iter().filter(|entry| stages.contains(&entry.item.stage)).cloned().collect::<Vec<_>>();
					(*heading, *note, entries)
				}).filter(|(_, _, entries)| !entries.is_empty()).collect::<Vec<_>>();
				view! {
					{groups.into_iter().map(|(heading, note, entries)| {
						let count = entries.len();
						view! {
							<section class="console-group" aria-label=heading>
								<h3>{heading}<span class="portal-count" aria-hidden="true">{count}</span><span class="sr-only">{format!(", {count}")}</span></h3>
								<p>{note}</p>
								<div class="console-list">
									{entries.into_iter().map(|entry| {
										let others = others.iter().filter(|other| other.item.id != entry.item.id && other.portal_title.is_some() && other.item.stage.is_open()).map(|other| (other.item.id.clone(), other.portal_title.clone().unwrap_or_default())).collect::<Vec<_>>();
										view! {
											<ConsoleCard
												entry=entry
												organization=organization.clone()
												project=project.clone()
												threshold=view.acceptance_threshold
												repositories=view.repositories.clone()
												others=others
												act=act
												reply=reply
												tasks=tasks
											/>
										}
									}).collect::<Vec<_>>()}
								</div>
							</section>
						}
					}).collect::<Vec<_>>()}
				}.into_any()
			}}

		</section>
		<monochange_projects::pages::embedded_feedback::EmbeddedFeedbackPanel organization=organization.clone() project=project.clone() />
		<SharedComputePanel organization=organization.clone() project=project.clone() enabled=view.shared_compute visibility=view.visibility opt_in=tasks.opt_in />
	}
}

/// The shared compute opt-in. Only public projects can turn it on, since
/// every shared task is public.
#[component]
fn SharedComputePanel(
	organization: String,
	project: String,
	enabled: bool,
	visibility: monochange_app_feedback::RepositoryVisibility,
	opt_in: ServerAction<SetSharedCompute>,
) -> impl IntoView {
	let public = visibility == monochange_app_feedback::RepositoryVisibility::Public;
	let body = if !public {
		view! { <p>"Shared compute needs every repository in this project to be public, because shared tasks are public."</p> }.into_any()
	} else if enabled {
		view! { <p>"On. Accepted items with a GitHub issue can be shared as tasks that contributors run with their own agents. Every task is screened before it lists, and nothing merges without you."</p> }.into_any()
	} else {
		view! { <p>"Share accepted work as tasks that contributors run with their own agents, in a sandbox on their machine. Tasks are public, screened before they list, and come back as pull requests you review."</p> }.into_any()
	};

	view! {
		<section class="repository-section console-shared-compute" aria-labelledby="shared-compute-title">
			<div class="repository-heading"><h2 id="shared-compute-title">"Shared compute" <small class="status-chip">"Experimental"</small></h2></div>
			<div class="availability-note">{body}<a class="text-link" href="/book/guide/feedback-shared-tasks" target="_self">"How shared tasks work"<ArrowIcon /></a></div>
			{(public || enabled).then(|| view! {
				<ActionForm action=opt_in attr:class="console-action">
					<input type="hidden" name="organization" value=organization />
					<input type="hidden" name="project" value=project />
					<input type="hidden" name="enabled" value=(!enabled).to_string() />
					<button type="submit" class=if enabled { "button button-quiet" } else { "button button-brand" }>{if enabled { "Turn off" } else { "Turn on" }}</button>
				</ActionForm>
			})}
		</section>
	}
}

/// The tasks shared from one item, and the form that shares another.
#[component]
fn ItemTasks(
	organization: String,
	project: String,
	item: String,
	title: String,
	tasks: Vec<ConsoleTask>,
	shareable: bool,
	actions: TaskActions,
) -> impl IntoView {
	let fields = |organization: &str, project: &str| {
		view! {
			<input type="hidden" name="organization" value=organization.to_owned() />
			<input type="hidden" name="project" value=project.to_owned() />
		}
	};
	let list = tasks
		.into_iter()
		.map(|entry| {
			let ConsoleTask { id, title, check, state, reasons, withdrawable } = entry;
			let summary = format!("{id} · {state} · {check}");
			let hidden = fields(&organization, &project);
			view! {
				<li class="console-task">
					<div>
						<b>{title}</b>
						<small>{summary}</small>
						{(!reasons.is_empty()).then(|| view! {
							<ul class="console-task-reasons">{reasons.into_iter().map(|reason| view! { <li>{reason}</li> }).collect::<Vec<_>>()}</ul>
						})}
					</div>
					{withdrawable.then(|| view! {
						<ActionForm action=actions.withdraw>
							{hidden}
							<input type="hidden" name="task" value=id />
							<button type="submit" class="text-link">"Withdraw"</button>
						</ActionForm>
					})}
				</li>
			}
		})
		.collect::<Vec<_>>();
	let has_tasks = !list.is_empty();
	let share_fields = fields(&organization, &project);

	view! {
		<div class="console-block">
			<h5>"Contributor tasks"</h5>
			{has_tasks.then(|| view! { <ul class="console-tasks">{list}</ul> })}
			{shareable.then(|| view! {
				<ActionForm action=actions.share attr:class="console-action console-share">
					{share_fields}
					<input type="hidden" name="item" value=item />
					<p>"Contributors' agents see only what you write here, pinned to the default branch as it is now. Screening refuses anything that reaches beyond the code."</p>
					<label class="field"><span>"Task title"</span><input name="title" required maxlength="120" autocomplete="off" value=title /></label>
					<label class="field"><span>"Acceptance criteria " <small>"(one per line)"</small></span><textarea name="acceptance" rows="3" required></textarea></label>
					<label class="field"><span>"Paths it may change " <small>"(one per line, such as src/totals/**)"</small></span><textarea name="paths" rows="2" required></textarea></label>
					<label class="field"><span>"Check command"</span><input name="check" required maxlength="200" autocomplete="off" placeholder="cargo test -p invoices" /></label>
					<button type="submit" class="button button-brand">"Share with contributors"</button>
				</ActionForm>
			})}
		</div>
	}
}

/// Hidden fields every action form carries.
#[component]
fn ActionTarget(
	organization: String,
	project: String,
	item: String,
	action: ConsoleAction,
) -> impl IntoView {
	view! {
		<input type="hidden" name="organization" value=organization />
		<input type="hidden" name="project" value=project />
		<input type="hidden" name="item" value=item />
		<input type="hidden" name="action" value=action.as_str() />
	}
}

#[component]
fn StageTrack(stage: Stage) -> impl IntoView {
	// The same five steps, from the same mapping, that the reporter sees on
	// the public portal. Declined and closed items stop after review.
	let reached = crate::pages::portal::tracker_step(stage).unwrap_or(1);
	let off = matches!(stage, Stage::Declined | Stage::Closed | Stage::Quarantined);
	view! {
		<ol class="portal-tracker" class:off=off aria-hidden="true">
			{PUBLIC_STEPS.iter().enumerate().map(|(index, step)| {
				let state = if index < reached { "done" } else if index == reached && !off { "current" } else if index == reached { "done" } else { "todo" };
				view! { <li data-state=state><span>{*step}</span></li> }
			}).collect::<Vec<_>>()}
		</ol>
	}
}

fn author_name(author: &Actor, submitter: &str) -> String {
	match author {
		Actor::User(id) if id == submitter => format!("{id} (reporter)"),
		Actor::User(id) => id.clone(),
		Actor::Maintainer(login) => format!("@{login}"),
		Actor::Ai => "Assistant".to_owned(),
		Actor::System => "System".to_owned(),
	}
}

#[component]
fn ReproductionView(outcome: ReproductionOutcome) -> impl IntoView {
	match outcome {
		ReproductionOutcome::Reproduced { steps } => view! {
			<p>"Reproduced"</p>
			<ol class="steps">{steps.into_iter().map(|step| view! { <li>{step}</li> }).collect::<Vec<_>>()}</ol>
		}.into_any(),
		ReproductionOutcome::NotReproduced { reasons } => view! { <p>"Not reproduced: " {reasons.join("; ")}</p> }.into_any(),
		ReproductionOutcome::NeedsEnvironment { missing } => view! { <p>"Needs more context: " {missing.join("; ")}</p> }.into_any(),
		ReproductionOutcome::NotApplicable => view! { <p>"Feature request, nothing to reproduce."</p> }.into_any(),
	}
}

fn context_lines(item: &FeedbackItem, threshold: u32) -> Vec<String> {
	let submission = &item.submission;
	let mut lines = vec![match submission.kind {
		FeedbackKind::BugReport => format!("Bug report via {}", submission.app_slug),
		FeedbackKind::FeatureRequest => format!("Feature request via {}", submission.app_slug),
	}];

	match &submission.page {
		Some(page) => {
			lines.push(match &page.app_version {
				Some(version) => format!("Route {} · v{version}", page.route),
				None => format!("Route {}", page.route),
			});
			if let Some(element) = &page.element {
				lines.push(format!(
					"Pinned to {} ({})",
					element.label.clone().unwrap_or_default(),
					element.selector
				));
			}
		}
		None => lines.push("No page context".to_owned()),
	}

	lines.push(format!(
		"{} · {} of {threshold} votes · {}",
		plural(submission.attachments.len(), "attachment"),
		item.votes.total(),
		plural(item.subscribers.len(), "subscriber"),
	));

	if let Some(canonical) = &item.duplicate_of {
		lines.push(format!("Folded into {canonical}"));
	}

	if let Some(decision) = &item.decision {
		let decided = format!(
			"Decided by @{}: {}",
			decision.maintainer, decision.rationale
		);

		lines.push(match &decision.override_vote_threshold {
			Some(override_rationale) => {
				format!("{decided} (threshold overridden: {override_rationale})")
			}
			None => decided,
		});
	}

	if let Some(issue) = &item.issue {
		lines.push(format!(
			"Issue {}#{}",
			issue.repository.clone().unwrap_or_default(),
			issue.number
		));
	}

	if item.stage == Stage::Building {
		lines.push("An agent is building this; its pull request moves it to review".to_owned());
	}

	lines
}

#[component]
#[allow(clippy::too_many_arguments)]
fn ConsoleCard(
	entry: ConsoleItem,
	organization: String,
	project: String,
	threshold: u32,
	repositories: Vec<String>,
	others: Vec<(String, String)>,
	act: ServerAction<FeedbackAction>,
	reply: ServerAction<MaintainerReply>,
	tasks: TaskActions,
) -> AnyView {
	let item = entry.item.clone();
	let id = item.id.clone();
	let submitter = item.submission.submitter.anonymous_id.clone();
	let kind_label = match item.submission.kind {
		monochange_app_feedback::FeedbackKind::BugReport => "Bug",
		monochange_app_feedback::FeedbackKind::FeatureRequest => "Idea",
	};
	let title = entry
		.portal_title
		.clone()
		.or_else(|| {
			item.triage
				.as_ref()
				.map(|report| report.product_summary.clone())
		})
		.unwrap_or_else(|| item.submission.description.clone());
	let heading_title = title.clone();
	let below_threshold = item.votes.total() < threshold;
	let can_reply = matches!(
		item.stage,
		Stage::Discussing
			| Stage::Voting
			| Stage::Accepted
			| Stage::Building
			| Stage::InReview
			| Stage::Merged
	);
	let task_block = (entry.shareable || !entry.tasks.is_empty()).then(|| {
		view! {
			<ItemTasks
				organization=organization.clone()
				project=project.clone()
				item=id.clone()
				title=title.clone()
				tasks=entry.tasks.clone()
				shareable=entry.shareable
				actions=tasks
			/>
		}
	});
	let reply_fields = view! {
		<input type="hidden" name="organization" value=organization.clone() />
		<input type="hidden" name="project" value=project.clone() />
		<input type="hidden" name="item" value=id.clone() />
	};
	let target = move |action: ConsoleAction| {
		view! { <ActionTarget organization=organization.clone() project=project.clone() item=id.clone() action=action /> }
	};
	let resume_target = target(ConsoleAction::Resume);
	let accept_target = target(ConsoleAction::Accept);
	let open_voting_target = target(ConsoleAction::OpenVoting);
	let create_issue_target = target(ConsoleAction::CreateIssue);
	let build_target = target(ConsoleAction::BuildWithAgent);
	let build_repository = item
		.issue
		.as_ref()
		.and_then(|issue| issue.repository.clone())
		.unwrap_or_default();
	let duplicate_target = target(ConsoleAction::Duplicate);
	let edit_summary_target = target(ConsoleAction::EditSummary);
	let decline_target = target(ConsoleAction::Decline);
	let close_target = target(ConsoleAction::Close);
	let has = |action: ConsoleAction| entry.actions.contains(&action);
	let suggested: Vec<String> = entry
		.similar
		.iter()
		.map(|similar| similar.id.clone())
		.collect();
	let mut duplicate_targets = others.clone();
	duplicate_targets.sort_by_key(|(other, _)| {
		suggested
			.iter()
			.position(|id| id == other)
			.unwrap_or(usize::MAX)
	});

	view! {
		<details class="console-card" id=format!("item-{}", item.id)>
			<summary>
				<span class="console-id">{item.id.clone()}</span>
				<span class="console-title">{title.clone()}</span>
				<span class="stage-badge" data-stage=stage_label(item.stage)>{console_chip(item.stage)}</span>
				<span class="console-meta meta-row">
					<span>{kind_label}</span>
					<span>{plural(item.votes.total() as usize, "vote")}</span>
					{(!public_label(item.stage).eq_ignore_ascii_case(console_chip(item.stage))).then(|| view! { <span class="console-public">{format!("Portal: {}", public_label(item.stage))}</span> })}
				</span>
				<span class="console-chevron" aria-hidden="true"><span>"Review"</span><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6" /></svg></span>
				<StageTrack stage=item.stage />
			</summary>
			<div class="console-body">
				<h4 class="sr-only">{format!("{} · {}", item.id, heading_title)}</h4>
				<div class="console-block"><h5>"Report from an anonymous user " <code class="console-viewer">{submitter.clone()}</code></h5><p class="console-quote">{item.submission.description.clone()}</p></div>
				<div class="console-block"><h5>"Context"</h5><ul>{context_lines(&item, threshold).into_iter().map(|line| view! { <li>{line}</li> }).collect::<Vec<_>>()}</ul></div>
				{item.triage.clone().map(|report| view! {
					<div class="console-block">
						<h5>"Triage · " {match report.classification { FeedbackKind::BugReport => "bug", FeedbackKind::FeatureRequest => "feature" }}</h5>
						<ReproductionView outcome=report.reproduction />
						{(!report.questions.is_empty()).then(|| view! { <p>"Open questions: " {report.questions.join(" ")}</p> })}
						{(!report.findings.is_empty()).then(|| view! {
							<h5>"Sensitive details found"</h5>
							<ul class="console-findings">{report.findings.iter().map(|finding| view! { <li><code>{finding.detail.clone()}</code><span class="sensitivity">{sensitivity_label(finding.sensitivity)}</span></li> }).collect::<Vec<_>>()}</ul>
						}.into_any())}
					</div>
				}.into_any())}
				<div class="console-block">
					<h5>"What the portal shows"</h5>

					{match (&entry.withheld, &entry.portal_title) {
						(Some(reason), _) => view! { <p class="form-error">"Withheld from users: " {reason.clone()} ". Rewrite its public title."</p> }.into_any(),
						(None, Some(portal_title)) => view! {
							<div class="console-preview">
								<strong>{portal_title.clone()}</strong>
								{(!entry.redacted.is_empty()).then(|| view! { <small>"Hidden: " {entry.redacted.join(", ")}</small> })}
							</div>
						}.into_any(),
						(None, None) => view! { <p class="project-empty">"Not on the public roadmap while " {stage_label(item.stage)} "."</p> }.into_any(),
					}}

				</div>
				{(!item.discussion.is_empty()).then(|| view! {
					<div class="console-block">
						<h5>"Discussion"</h5>
						{item.discussion.iter().map(|message| view! {
							<div class="console-message" class:held=message.held>
								<b>{author_name(&message.author, &submitter)}{message.held.then_some(" · held by screening")}</b>
								<p>{message.body.clone()}</p>
							</div>
						}).collect::<Vec<_>>()}
					</div>
				}.into_any())}
				{(!entry.actions.is_empty()).then(|| view! {
					<div class="console-actions">
						{has(ConsoleAction::Resume).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{resume_target}
								<p>"Screening flagged this text. Vouch for it to let triage run."</p>
								<button type="submit" class="button button-brand">"Vouch and triage"</button>
							</ActionForm>
						}.into_any())}
						{has(ConsoleAction::Accept).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{accept_target}
								<label class="field"><span>"Why accept"</span><input name="rationale" autocomplete="off" /></label>
								{below_threshold.then(|| view! {
									<label class="field"><span>{format!("Only {} of {threshold} votes: why accept anyway?", item.votes.total())}</span><input name="override_rationale" required autocomplete="off" /></label>
								}.into_any())}
								<button type="submit" class="button button-brand">"Accept"</button>
							</ActionForm>
						}.into_any())}
						{has(ConsoleAction::OpenVoting).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{open_voting_target}
								<button type="submit" class="button button-quiet">"Open voting without waiting"</button>
							</ActionForm>
						}.into_any())}
						{has(ConsoleAction::CreateIssue).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{create_issue_target}
								<label class="field"><span>"Open the issue in"</span>
									<select name="repository">{repositories.iter().map(|repository| view! { <option value=repository.clone()>{repository.clone()}</option> }).collect::<Vec<_>>()}</select>
								</label>
								<button type="submit" class="button button-brand">"Create GitHub issue"</button>
							</ActionForm>
						}.into_any())}
						{has(ConsoleAction::BuildWithAgent).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{build_target}
								<p>"Runs the agent workflow in " <code>{build_repository}</code> " from the issue. Its pull request comes back here for review and never merges on its own."</p>
								<button type="submit" class="button button-brand">"Build with an agent"</button>
							</ActionForm>
						}.into_any())}
						{(has(ConsoleAction::Duplicate) && !duplicate_targets.is_empty()).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{duplicate_target}
								<label class="field"><span>"Fold into"</span>
									<select name="duplicate_of">{duplicate_targets.iter().map(|(other, other_title)| {
										let label = if suggested.contains(other) { format!("Similar · {other} · {other_title}") } else { format!("{other} · {other_title}") };
										view! { <option value=other.clone()>{label}</option> }
									}).collect::<Vec<_>>()}</select>
								</label>
								<button type="submit" class="button button-quiet">"Fold in as duplicate"</button>
							</ActionForm>
						}.into_any())}
						{has(ConsoleAction::EditSummary).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{edit_summary_target}
								<label class="field"><span>"Public title"</span><input name="summary" required autocomplete="off" value=item.summary_override.clone().or_else(|| item.triage.as_ref().map(|report| report.product_summary.clone())).unwrap_or_default() /></label>
								<button type="submit" class="button button-quiet">"Save public title"</button>
							</ActionForm>
						}.into_any())}
						{has(ConsoleAction::Decline).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{decline_target}
								<label class="field"><span>"Why decline " <small>"(shown to users)"</small></span><input name="rationale" required autocomplete="off" /></label>
								<button type="submit" class="button button-danger">"Decline"</button>
							</ActionForm>
						}.into_any())}
						{has(ConsoleAction::Close).then(|| view! {
							<ActionForm action=act attr:class="console-action">
								{close_target}
								<button type="submit" class="text-link">"Close without a decision"</button>
							</ActionForm>
						}.into_any())}
					</div>
				}.into_any())}
				{task_block}
				{can_reply.then(|| view! {
					<ActionForm action=reply attr:class="console-reply">
						{reply_fields}
						<label class="field"><span>"Reply to the discussion"</span><textarea name="body" rows="2" required></textarea></label>
						<button type="submit" class="button button-quiet">"Post reply"</button>
					</ActionForm>
				}.into_any())}
				<div class="console-block"><h5>"Timeline"</h5><div class="console-timeline">{item.events.iter().map(|event| view! { <span>{event_label(&event.command)}</span> }).collect::<Vec<_>>()}</div></div>
			</div>
		</details>
	}
	.into_any()
}
