//! Install clients, pair workers, and review complete implementation plans.

use leptos::prelude::*;
use monochange_app_feedback::planning::JobStatus;
use monochange_app_feedback::planning::PlanningJob;

use crate::server_fns::embedded::EmbeddedAction;
use crate::server_fns::embedded::EmbeddedReceipt;
use crate::server_fns::embedded::EmbeddedView;
use crate::server_fns::embedded::embedded_console;

#[cfg(test)]
#[path = "__tests__/embedded_feedback_tests.rs"]
mod tests;

#[component]
pub fn EmbeddedFeedbackPanel(organization: String, project: String) -> impl IntoView {
	let action = ServerAction::<EmbeddedAction>::new();
	let organization = StoredValue::new(organization);
	let project = StoredValue::new(project);
	let org = organization.get_value();
	let slug = project.get_value();
	let data = Resource::new_blocking(
		move || action.version().get(),
		move |_| embedded_console(org.clone(), slug.clone()),
	);
	view! {
		<section class="repository-section" id="feedback-settings" aria-labelledby="embedded-feedback-heading">
			<div class="repository-heading"><h2 id="embedded-feedback-heading">"Feedback settings"</h2></div>
			<p class="console-lede">"Collect feedback inside your own website or app, connect an agent that drafts implementation plans, and choose which requests get planned."</p>
			{move || view! { <ActionNotice result=action.value().get() /> }}

			<Suspense fallback=|| view! { <p>"Loading integrations and plans…"</p> }>
				{move || data.get().map(|result| match result {
					Ok(data) => view! { <EmbeddedContent data=data organization=organization.get_value() project=project.get_value() action=action /> }.into_any(),
					Err(error) => view! { <p role="alert">{error.to_string()}</p> }.into_any(),
				})}

			</Suspense>
		</section>
	}
}

#[component]
fn ActionNotice(result: Option<Result<EmbeddedReceipt, ServerFnError>>) -> impl IntoView {
	match result {
		Some(Ok(receipt)) => view! { <div role="status"><p>{receipt.message}</p>{receipt.credential.map(|token| view! { <pre class="command-block"><code>{token}</code></pre> })}</div> }.into_any(),
		Some(Err(error)) => view! { <p role="alert" class="form-error">{error.to_string()}</p> }.into_any(),
		None => ().into_any(),
	}
}

#[component]
fn Fields(
	organization: String,
	project: String,
	command: &'static str,
	id: String,
) -> impl IntoView {
	view! { <input type="hidden" name="organization" value=organization /><input type="hidden" name="project" value=project /><input type="hidden" name="action" value=command />{(!id.is_empty()).then(||view!{<input type="hidden" name="id" value=id />})} }
}

#[component]
fn RepositorySelect(repositories: Vec<String>, selected: String) -> impl IntoView {
	view! { <label class="field"><span>"Repository"</span><select name="repository" required>{repositories.into_iter().map(|repository| { let active = repository == selected; let label = repository.clone(); view! { <option value=repository selected=active>{label}</option> } }).collect::<Vec<_>>()}</select></label> }
}

#[component]
fn EmbeddedContent(
	data: EmbeddedView,
	organization: String,
	project: String,
	action: ServerAction<EmbeddedAction>,
) -> impl IntoView {
	let organization = StoredValue::new(organization);
	let project = StoredValue::new(project);
	let repositories = StoredValue::new(data.repositories.clone());
	let selected = StoredValue::new(data.policy.repository.clone());
	let daily_limit = data.policy.daily_limit;
	let automatic = data.policy.automatic_features;
	let enabled_message = if automatic {
		"New eligible feature requests are planned automatically. Every implementation still needs your approval."
	} else {
		"Plans are made only for the requests you pick below. Turn this on to plan new feature requests as they arrive."
	};

	view! {
		<div class="console-settings">
		<p class="project-id-row"><span>"Project ID"</span><code class="project-id">{data.project_id.to_string()}</code></p>
		<p>"Install the web, React Native, or Flutter SDK with a client token issued by your backend."</p>
		<details class="console-tool"><summary>"Register an app"</summary>
			<div class="console-tool-body">
			<ActionForm action=action attr:class="project-form">
				<Fields organization=organization.get_value() project=project.get_value() command="register" id=String::new() />
				<div class="console-form-row">
					<label class="field"><span>"App name"</span><input name="name" required maxlength="120" /></label>
					<label class="field"><span>"Account namespace"</span><input name="namespace" required maxlength="120" placeholder="customer-accounts" /></label>
				</div>
				<p class="form-note">"Use the same account namespace when web and mobile share user accounts and votes."</p>
				<label class="field"><span>"Surfaces"</span><select name="surfaces"><option value="both">"Web and mobile"</option><option value="web">"Web"</option><option value="mobile">"Mobile"</option></select></label>
				<label class="field"><span>"Allowed website origins " <small>"(one per line)"</small></span><textarea name="origins" rows="3" placeholder="https://app.example.com"></textarea></label>
				<div class="console-form-actions"><button class="button button-brand" type="submit">"Create backend credential"</button></div>
			</ActionForm>
			</div>
		</details>
		{data.integrations.into_iter().map(|app| { let app_id = StoredValue::new(app.id.clone()); view! {
			<article class="console-card"><h3>{app.name}</h3><p>{format!("Account namespace: {} · {}",app.namespace,if app.revoked {"Revoked"} else {"Active"})}</p><p>{app.origins.join(", ")}</p>
				{if app.revoked { ().into_any() } else {view! { <div class="actions">
					<ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="rotate" id=app_id.get_value() /><button class="button button-quiet" type="submit">"Rotate credential and expire sessions"</button></ActionForm>
					<ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="revoke_integration" id=app_id.get_value() /><button class="button button-quiet button-danger-quiet" type="submit">"Revoke app"</button></ActionForm>
				</div> }.into_any()}}
			</article>
		} }).collect::<Vec<_>>()}

		<details class="console-tool"><summary>"Connect a local or self-hosted agent"</summary>
			<div class="console-tool-body">
			<p>"Create a pairing code for your worker. Codes expire after ten minutes and can be used once."</p>
			<ActionForm action=action attr:class="project-form"><Fields organization=organization.get_value() project=project.get_value() command="pair_worker" id=String::new() />
				<div class="console-form-row">
					<label class="field"><span>"Worker name"</span><input name="name" required maxlength="120" /></label>
					<RepositorySelect repositories=repositories.get_value() selected=String::new() />
				</div>
				<div class="console-form-actions"><button class="button button-brand" type="submit">"Create pairing code"</button></div>
			</ActionForm>
			</div>
		</details>
		{data.workers.into_iter().map(|worker| view! {
			<article class="console-card"><h3>{worker.name}</h3><p>{worker.repositories.join(", ")}</p><p>{format!("{} · Last contact {}",if worker.revoked {"Revoked"} else {"Connected worker"}, worker.last_seen)}</p>
				{(!worker.revoked).then(|| view! { <ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="revoke_worker" id=worker.id /><button class="button button-quiet button-danger-quiet" type="submit">"Revoke worker"</button></ActionForm> })}
			</article>
		}).collect::<Vec<_>>()}
		<section class="console-tool" aria-labelledby="embedded-planning-heading">
			<h3 id="embedded-planning-heading">"Planning"</h3>
			<div class="console-tool-body">
			{(!data.assistant_enabled).then(|| view! { <p class="console-tool-lede">"Until an agent is connected, similar requests on the portal are found by basic text matching."</p> })}
			<div class="console-subsection">
				<h4 class="console-subheading">"Automatic planning" <span class="sr-only">", "</span><span class="status-chip" data-state=if automatic {"on"} else {"off"}>{if automatic {"On"} else {"Off"}}</span></h4>
				<p>{enabled_message}</p>
				<ActionForm action=action attr:class="project-form">
					<Fields organization=organization.get_value() project=project.get_value() command="policy" id=String::new() />
					<input type="hidden" name="automatic" value=(!automatic).to_string() />
					<div class="console-form-row">
						<RepositorySelect repositories=repositories.get_value() selected=selected.get_value() />
						<label class="field"><span>"Maximum plans per day"</span><input type="number" name="daily_limit" min="1" max="100" value=daily_limit.to_string() required /></label>
					</div>
					<div class="console-form-actions"><button class=if automatic {"button button-quiet"} else {"button button-brand"} type="submit">{if automatic {"Turn off automatic planning"} else {"Turn on automatic planning"}}</button></div>
					<p class="form-note">"Automatic planning waits for complete triage and skips bugs, held reports, and duplicates."</p>
				</ActionForm>
			</div>
			<div class="console-subsection">
				<h4 class="console-subheading">"Plan one request now"</h4>
				<ActionForm action=action attr:class="project-form">
					<Fields organization=organization.get_value() project=project.get_value() command="plan" id=String::new() />
					<div class="console-form-row">
						<label class="field"><span>"Request"</span><select name="id" required><option value="" disabled selected>"Choose a request…"</option>{data.items.into_iter().map(|(id,title)|{ let label = format!("{id} · {title}"); view! { <option value=id>{label}</option> } }).collect::<Vec<_>>()}</select></label>
						<RepositorySelect repositories=repositories.get_value() selected=selected.get_value() />
					</div>
					<div class="console-form-actions"><button class="button button-quiet" type="submit">"Generate plan"</button></div>
				</ActionForm>
			</div>
			</div>
		</section>
		{data.jobs.into_iter().map(|job|view! { <JobCard job=job organization=organization.get_value() project=project.get_value() action=action /> }).collect::<Vec<_>>()}
		</div>
	}
}

#[component]
fn JobCard(
	job: PlanningJob,
	organization: String,
	project: String,
	action: ServerAction<EmbeddedAction>,
) -> impl IntoView {
	let organization = StoredValue::new(organization);
	let project = StoredValue::new(project);
	let job_id = StoredValue::new(job.id.clone());
	let review = job.status == JobStatus::AwaitingApproval;
	let cancellable = matches!(
		job.status,
		JobStatus::Queued | JobStatus::Running | JobStatus::CancelRequested
	);
	let retryable = matches!(job.status, JobStatus::Cancelled | JobStatus::Failed);
	let stopped = matches!(job.status, JobStatus::Running | JobStatus::CancelRequested);
	view! {
		<article class="console-card"><h3>{format!("{} · {} · {}", job.brief.item, job.id, job_status_label(job.status))}</h3>
			<p>{format!("{} at {}",job.brief.repository,job.brief.commit)}</p>
			{job.reason.map(|reason|view! { <p>{reason}</p> })}
			{job.plan.map(|plan|view! {
				<h4>{plan.summary}</h4>
				<h5>"Acceptance criteria"</h5><ul>{plan.acceptance.into_iter().map(|value|view! { <li>{value}</li> }).collect::<Vec<_>>()}</ul>
				<h5>"Proposed changes"</h5><ul>{plan.changes.into_iter().map(|value|view! { <li>{value}</li> }).collect::<Vec<_>>()}</ul>
				<h5>"Allowed files"</h5><ul>{plan.paths.into_iter().map(|value|view! { <li><code>{value}</code></li> }).collect::<Vec<_>>()}</ul>
				<h5>"Checks"</h5><ul>{plan.checks.into_iter().map(|value|view! { <li>{value}</li> }).collect::<Vec<_>>()}</ul>
				<h5>"Risks"</h5><ul>{plan.risks.into_iter().map(|value|view! { <li>{value}</li> }).collect::<Vec<_>>()}</ul>
			})}
			{review.then(||view! {
				<p>"Accept the request and create its issue before approving implementation. Approval applies to this exact plan revision."</p>
				<ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="approve" id=job_id.get_value() /><button class="button button-brand" type="submit">"Approve and build"</button></ActionForm>
				<ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="changes" id=job_id.get_value() /><label class="field"><span>"Changes needed"</span><textarea name="rationale" maxlength="2000" required></textarea></label><button class="button button-quiet" type="submit">"Request changes"</button></ActionForm>
				<ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="reject" id=job_id.get_value() /><label class="field"><span>"Reason"</span><textarea name="rationale" maxlength="2000" required></textarea></label><button class="button button-quiet" type="submit">"Reject plan"</button></ActionForm>
			})}
			{cancellable.then(||view! { <ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="cancel" id=job_id.get_value() /><button class="button button-quiet" type="submit">"Cancel job"</button></ActionForm> })}
			{retryable.then(||view! { <ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="retry" id=job_id.get_value() /><button class="button button-quiet" type="submit">"Retry this approved scope"</button></ActionForm> })}
			{stopped.then(||view! { <details><summary>"Worker disconnected?"</summary><p>"Wait for its lease to expire, stop the agent on its machine, then confirm before retrying."</p><ActionForm action=action><Fields organization=organization.get_value() project=project.get_value() command="confirm_stopped" id=job_id.get_value() /><label class="field"><span>"How you verified the worker stopped"</span><textarea name="rationale" maxlength="2000" required></textarea></label><button class="button button-quiet" type="submit">"Confirm worker has stopped"</button></ActionForm></details> })}
			{job.pull_request.map(|url|view! { <a class="text-link" href=url>"Review draft pull request"</a> })}
		</article>
	}
}

fn job_status_label(status: JobStatus) -> &'static str {
	match status {
		JobStatus::Queued => "Queued",
		JobStatus::Running => "Running",
		JobStatus::Publishing => "Publishing",
		JobStatus::AwaitingApproval => "Awaiting approval",
		JobStatus::Approved => "Approved",
		JobStatus::ChangesRequested => "Changes requested",
		JobStatus::Rejected => "Rejected",
		JobStatus::CancelRequested => "Cancel requested",
		JobStatus::Cancelled => "Cancelled",
		JobStatus::Failed => "Failed",
		JobStatus::Completed => "Completed",
		JobStatus::Superseded => "Superseded",
	}
}
