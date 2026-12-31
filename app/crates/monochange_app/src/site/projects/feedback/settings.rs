//! The settings on the maintainer console: apps that collect feedback, agents
//! that draft implementation plans, and the plans waiting for a review.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_app_feedback::planning::ImplementationPlan;
use monochange_app_feedback::planning::JobStatus;
use monochange_app_feedback::planning::PlanningJob;
use monochange_projects::server_fns::Refusal;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;

use super::Answer;
use super::ITEMS;
use super::SETTINGS;
use super::item::field;
use super::item::list;
use super::item::placeholder;
use crate::server_fns::embedded::EmbeddedInput;
use crate::server_fns::embedded::EmbeddedReceipt;
use crate::server_fns::embedded::EmbeddedView;
use crate::server_fns::embedded::IntegrationView;
use crate::server_fns::embedded::WorkerView;
use crate::site::link;

/// The id of the form that plans one request. Its choices follow the items.
pub(super) const PLAN_REQUEST: &str = "plan-request";

/// The settings of the console at `path`, or why they couldn't be loaded.
pub(super) fn section(
	path: &str,
	view: Result<&EmbeddedView, &Refusal>,
	answer: &Answer,
) -> HtmlElement {
	let receipt = match answer {
		Answer::Changed(receipt) => Some(notice(receipt)),
		_ => None,
	};
	let content = match view {
		Ok(view) => Settings { path, view, answer }.render(),
		Err(error) => html::p().attr("role", "alert").text(error.to_string()),
	};

	html::section()
		.class("repository-section")
		.id(SETTINGS)
		.attr("aria-labelledby", "embedded-feedback-heading")
		.child(
			html::div().class("repository-heading").child(
				html::h2()
					.id("embedded-feedback-heading")
					.text("Feedback settings"),
			),
		)
		.child(html::p().class("console-lede").text("Collect feedback inside your own website or app, connect an agent that drafts implementation plans, and choose which requests get planned."))
		.child_opt(receipt)
		.child(content)
}

/// Says what changed. The form that changed it may be gone, so this gets the
/// focus.
fn notice(receipt: &EmbeddedReceipt) -> HtmlElement {
	let credential = receipt.credential.as_deref().map(|credential| {
		html::pre()
			.class("command-block")
			.child(html::code().text(credential))
	});

	html::div()
		.attr("role", "status")
		.attr("tabindex", "-1")
		.bool_attr("autofocus", true)
		.child(html::p().text(&*receipt.message))
		.child_opt(credential)
}

/// What the settings are built from.
#[derive(Clone, Copy)]
struct Settings<'a> {
	/// The address of the console.
	path: &'a str,
	view: &'a EmbeddedView,
	answer: &'a Answer,
}

impl<'a> Settings<'a> {
	fn render(&self) -> HtmlElement {
		let view = self.view;

		html::div()
			.class("console-settings")
			.child(
				html::p()
					.class("project-id-row")
					.child(html::span().text("Project ID"))
					.child(
						html::code()
							.class("project-id")
							.text(view.project_id.to_string()),
					),
			)
			.child(html::p().text(
				"Install the web, React Native, or Flutter SDK with a client token issued by your backend.",
			))
			.child(self.register())
			.children(view.integrations.iter().map(|app| self.app(app)))
			.child(self.connect())
			.children(view.workers.iter().map(|worker| self.worker(worker)))
			.child(self.planning())
			.children(view.jobs.iter().map(|job| self.job(job)))
	}

	/// What the maintainer entered to make the change `action`, and why it
	/// wasn't made. `id` names what it was to change, if the form's address
	/// does.
	fn failed(&self, action: &str, id: Option<&str>) -> Option<(&'a EmbeddedInput, &'a str)> {
		match self.answer {
			Answer::NotChanged(input, reason)
				if input.action == action && (id.is_none() || input.id.as_deref() == id) =>
			{
				Some((input, reason))
			}
			_ => None,
		}
	}

	/// Why the change to the app, agent, or plan `id` wasn't made.
	fn failure(&self, id: &str) -> HtmlNode {
		forms::failure(match self.answer {
			Answer::NotChanged(input, reason) if input.id.as_deref() == Some(id) => Some(reason),
			_ => None,
		})
	}

	/// The form that makes the change `action`, to `id` if it names something.
	fn form(
		&self,
		action: &str,
		id: Option<&str>,
		fields: impl IntoIterator<Item = HtmlElement>,
		button: Submit<'_>,
	) -> HtmlElement {
		let address = match id {
			Some(id) => format!("{}/settings/{action}/{id}", self.path),
			None => format!("{}/settings/{action}", self.path),
		};
		// A form that names something shows its failure on that thing's card,
		// which stays when the form goes away.
		let failure = match id {
			Some(_) => None,
			None => self.failed(action, None).map(|(_, reason)| reason),
		};
		// Approving a plan starts its item's build.
		let parts = format!("{SETTINGS} {ITEMS}");

		forms::post(address, &parts)
			.children(fields)
			.child(forms::failure(failure))
			.child(forms::submit(button))
	}

	/// A form with fields of its own, laid out like the project's.
	fn panel(
		&self,
		action: &str,
		fields: impl IntoIterator<Item = HtmlElement>,
		button: Submit<'_>,
	) -> HtmlElement {
		self.form(action, None, fields, button)
			.class("project-form")
	}

	/// A panel that stays closed until the maintainer needs it.
	fn tool(
		&self,
		title: &str,
		action: &str,
		about: Option<&str>,
		form: HtmlElement,
	) -> HtmlElement {
		html::details()
			.class("console-tool")
			.bool_attr("open", self.failed(action, None).is_some())
			.child(html::summary().text(title))
			.child(
				html::div()
					.class("console-tool-body")
					.child_opt(about.map(|about| html::p().text(about)))
					.child(form),
			)
	}

	fn register(&self) -> HtmlElement {
		let action = "register";
		let blank = EmbeddedInput::default();
		let entered = self.failed(action, None).map_or(&blank, |(input, _)| input);
		let chosen = entered.surfaces.as_deref().unwrap_or("both");
		let surfaces = [
			("both", "Web and mobile"),
			("web", "Web"),
			("mobile", "Mobile"),
			("desktop", "Desktop"),
			("all", "Web, mobile, and desktop"),
		]
		.map(|(value, label)| option(value, label, chosen == value));
		let row = html::div()
			.class("console-form-row")
			.child(field("App name", "", name("name", entered.name.as_deref())))
			.child(field(
				"Account namespace",
				"",
				name("namespace", entered.namespace.as_deref())
					.attr("placeholder", "customer-accounts"),
			));
		let form = self.panel(
			action,
			[
				row,
				html::p().class("form-note").text(
					"Use the same account namespace when your apps share user accounts and votes.",
				),
				field(
					"Surfaces",
					"",
					html::select().attr("name", "surfaces").children(surfaces),
				),
				field(
					"Allowed website origins ",
					"(one per line)",
					html::textarea()
						.attr("name", "origins")
						.attr("rows", "3")
						.attr("placeholder", "https://app.example.com")
						.text(entered.origins.as_deref().unwrap_or_default()),
				),
			],
			Submit {
				class: "button button-brand",
				label: "Create backend credential",
				pending: "Creating…",
				subject: "",
			},
		);

		self.tool("Register an app", action, None, form)
	}

	fn app(&self, app: &IntegrationView) -> HtmlElement {
		let state = if app.revoked { "Revoked" } else { "Active" };
		let actions = (!app.revoked).then(|| {
			html::div()
				.class("actions")
				.child(self.form(
					"rotate",
					Some(&app.id),
					[],
					Submit {
						class: "button button-quiet",
						label: "Rotate credential and expire sessions",
						pending: "Rotating…",
						subject: &format!("for {}", app.name),
					},
				))
				.child(self.form(
					"revoke_integration",
					Some(&app.id),
					[],
					Submit {
						class: "button button-quiet button-danger-quiet",
						label: "Revoke app",
						pending: "Revoking…",
						subject: &app.name,
					},
				))
		});

		html::article()
			.class("console-card")
			.child(html::h3().text(&*app.name))
			.child(html::p().text(format!("Account namespace: {} · {state}", app.namespace)))
			.child(html::p().text(app.origins.join(", ")))
			.child(self.failure(&app.id))
			.child_opt(actions)
	}

	fn connect(&self) -> HtmlElement {
		let action = "pair_worker";
		let blank = EmbeddedInput::default();
		let entered = self.failed(action, None).map_or(&blank, |(input, _)| input);
		let row = html::div()
			.class("console-form-row")
			.child(field(
				"Worker name",
				"",
				name("name", entered.name.as_deref()),
			))
			.child(self.repository(entered.repository.as_deref().unwrap_or_default()));
		let form = self.panel(
			action,
			[row],
			Submit {
				class: "button button-brand",
				label: "Create pairing code",
				pending: "Creating…",
				subject: "",
			},
		);

		self.tool(
			"Connect a local or self-hosted agent",
			action,
			Some(
				"Create a pairing code for your worker. Codes expire after ten minutes and can be used once.",
			),
			form,
		)
	}

	/// Chooses one of the project's repositories.
	fn repository(&self, chosen: &str) -> HtmlElement {
		let options = self
			.view
			.repositories
			.iter()
			.map(|repository| option(repository, repository, repository == chosen));

		field(
			"Repository",
			"",
			html::select()
				.attr("name", "repository")
				.bool_attr("required", true)
				.children(options),
		)
	}

	fn worker(&self, worker: &WorkerView) -> HtmlElement {
		let state = if worker.revoked {
			"Revoked"
		} else {
			"Connected worker"
		};
		let revoke = (!worker.revoked).then(|| {
			self.form(
				"revoke_worker",
				Some(&worker.id),
				[],
				Submit {
					class: "button button-quiet button-danger-quiet",
					label: "Revoke worker",
					pending: "Revoking…",
					subject: &worker.name,
				},
			)
		});

		html::article()
			.class("console-card")
			.child(html::h3().text(&*worker.name))
			.child(html::p().text(worker.repositories.join(", ")))
			.child(html::p().text(format!("{state} · Last contact {}", worker.last_seen)))
			.child(self.failure(&worker.id))
			.child_opt(revoke)
	}

	fn planning(&self) -> HtmlElement {
		let unassisted = (!self.view.assistant_enabled).then(|| {
			html::p().class("console-tool-lede").text(
				"Until an agent is connected, similar requests on the portal are found by basic text matching.",
			)
		});

		html::section()
			.class("console-tool")
			.attr("aria-labelledby", "embedded-planning-heading")
			.child(html::h3().id("embedded-planning-heading").text("Planning"))
			.child(
				html::div()
					.class("console-tool-body")
					.child_opt(unassisted)
					.child(self.automatic())
					.child(self.plan_one()),
			)
	}

	fn automatic(&self) -> HtmlElement {
		let action = "policy";
		let policy = &self.view.policy;
		let enabled = policy.automatic_features;
		let entered = self.failed(action, None).map(|(input, _)| input);
		let repository = entered
			.and_then(|input| input.repository.as_deref())
			.unwrap_or(&policy.repository);
		let limit = entered
			.and_then(|input| input.daily_limit)
			.unwrap_or(policy.daily_limit);
		let (state, name, about, button) = if enabled {
			(
				"on",
				"On",
				"New eligible feature requests are planned automatically. Every implementation still needs your approval.",
				Submit {
					class: "button button-quiet",
					label: "Turn off automatic planning",
					pending: "Turning off…",
					subject: "",
				},
			)
		} else {
			(
				"off",
				"Off",
				"Plans are made only for the requests you pick below. Turn this on to plan new feature requests as they arrive.",
				Submit {
					class: "button button-brand",
					label: "Turn on automatic planning",
					pending: "Turning on…",
					subject: "",
				},
			)
		};
		let limit = field(
			"Maximum plans per day",
			"",
			html::input()
				.attr("type", "number")
				.attr("name", "daily_limit")
				.attr("min", "1")
				.attr("max", "100")
				.attr("value", limit.to_string())
				.bool_attr("required", true),
		);
		let form = self
			.panel(
				action,
				[
					forms::hidden("automatic", (!enabled).to_string()),
					html::div()
						.class("console-form-row")
						.child(self.repository(repository))
						.child(limit),
				],
				button,
			)
			.child(html::p().class("form-note").text(
				"Automatic planning waits for complete triage and skips bugs, held reports, and duplicates.",
			));

		html::div()
			.class("console-subsection")
			.child(
				html::h4()
					.class("console-subheading")
					.text("Automatic planning ")
					.child(html::span().class("sr-only").text(", "))
					.child(
						html::span()
							.class("status-chip")
							.attr("data-state", state)
							.text(name),
					),
			)
			.child(html::p().text(about))
			.child(form)
	}

	fn plan_one(&self) -> HtmlElement {
		let action = "plan";
		let entered = self.failed(action, None).map(|(input, _)| input);
		let chosen = entered
			.and_then(|input| input.id.as_deref())
			.unwrap_or_default();
		let repository = entered
			.and_then(|input| input.repository.as_deref())
			.unwrap_or(&self.view.policy.repository);
		let requests = self
			.view
			.items
			.iter()
			.map(|(id, title)| option(id, &format!("{id} · {title}"), chosen == id));
		let request = html::select()
			.attr("name", "id")
			.bool_attr("required", true)
			.child(placeholder("Choose a request…", chosen.is_empty()))
			.children(requests);

		html::div()
			.class("console-subsection")
			.id(PLAN_REQUEST)
			.child(
				html::h4()
					.class("console-subheading")
					.text("Plan one request now"),
			)
			.child(
				self.panel(
					action,
					[html::div()
						.class("console-form-row")
						.child(field("Request", "", request))
						.child(self.repository(repository))],
					Submit {
						class: "button button-quiet",
						label: "Generate plan",
						pending: "Queueing…",
						subject: "",
					},
				),
			)
	}

	/// One plan, and what its status allows.
	fn job(&self, job: &PlanningJob) -> HtmlElement {
		let status = job.status;
		let brief = &job.brief;
		let subject = format!("{} for {}", job.id, brief.item);
		let quiet = |label, pending| {
			Submit {
				class: "button button-quiet",
				label,
				pending,
				subject: &subject,
			}
		};
		let simple = |action: &str, button| self.form(action, Some(&job.id), [], button);
		let explained = |action: &str, label: &str, button| {
			let entered = self
				.failed(action, Some(&job.id))
				.and_then(|(input, _)| input.rationale.as_deref())
				.unwrap_or_default();
			let why = html::textarea()
				.attr("name", "rationale")
				.attr("maxlength", "2000")
				.bool_attr("required", true)
				.text(entered);

			self.form(action, Some(&job.id), [field(label, "", why)], button)
		};
		let review = (status == JobStatus::AwaitingApproval).then(|| {
			HtmlNode::fragment([
				html::p()
					.text("Accept the request and create its issue before approving implementation. Approval applies to this exact plan revision.")
					.into(),
				simple(
					"approve",
					Submit {
						class: "button button-brand",
						label: "Approve and build",
						pending: "Approving…",
						subject: &subject,
					},
				)
				.into(),
				explained(
					"changes",
					"Changes needed",
					quiet("Request changes", "Sending…"),
				)
				.into(),
				explained("reject", "Reason", quiet("Reject plan", "Rejecting…")).into(),
			])
		});
		let cancel = matches!(
			status,
			JobStatus::Queued | JobStatus::Running | JobStatus::CancelRequested
		)
		.then(|| simple("cancel", quiet("Cancel job", "Cancelling…")));
		let retry = matches!(status, JobStatus::Cancelled | JobStatus::Failed)
			.then(|| simple("retry", quiet("Retry this approved scope", "Retrying…")));
		let stopped =
			matches!(status, JobStatus::Running | JobStatus::CancelRequested).then(|| {
				let action = "confirm_stopped";

				html::details()
					.bool_attr("open", self.failed(action, Some(&job.id)).is_some())
					.child(html::summary().text("Worker disconnected?"))
					.child(html::p().text(
						"Wait for its lease to expire, stop the agent on its machine, then confirm before retrying.",
					))
					.child(explained(
						action,
						"How you verified the worker stopped",
						quiet("Confirm worker has stopped", "Confirming…"),
					))
			});
		let pull_request = job
			.pull_request
			.as_deref()
			.map(|url| link(url, "text-link", "Review draft pull request"));

		html::article()
			.class("console-card")
			.child(html::h3().text(format!(
				"{} · {} · {}",
				brief.item,
				job.id,
				status_label(status)
			)))
			.child(html::p().text(format!("{} at {}", brief.repository, brief.commit)))
			.child_opt(job.reason.as_deref().map(|reason| html::p().text(reason)))
			.child_opt(job.plan.as_ref().map(plan))
			.child(self.failure(&job.id))
			.child_opt(review)
			.child_opt(cancel)
			.child_opt(retry)
			.child_opt(stopped)
			.child_opt(pull_request)
	}
}

fn plan(plan: &ImplementationPlan) -> HtmlNode {
	let part = |title: &str, lines: HtmlElement| [html::h5().text(title), lines];
	let paths = html::ul().children(
		plan.paths
			.iter()
			.map(|path| html::li().child(html::code().text(&**path))),
	);
	let parts = [
		part("Acceptance criteria", list(&plan.acceptance)),
		part("Proposed changes", list(&plan.changes)),
		part("Allowed files", paths),
		part("Checks", list(&plan.checks)),
		part("Risks", list(&plan.risks)),
	];

	HtmlNode::fragment(
		[html::h4().text(&*plan.summary)]
			.into_iter()
			.chain(parts.into_iter().flatten())
			.map(HtmlNode::from),
	)
}

/// A required text field for a name.
fn name(field: &str, value: Option<&str>) -> HtmlElement {
	html::input()
		.attr("name", field)
		.bool_attr("required", true)
		.attr("maxlength", "120")
		.attr("value", value.unwrap_or_default())
}

fn option(value: &str, label: &str, selected: bool) -> HtmlElement {
	html::option()
		.attr("value", value)
		.bool_attr("selected", selected)
		.text(label)
}

fn status_label(status: JobStatus) -> &'static str {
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

#[cfg(test)]
#[path = "__tests__/settings_tests.rs"]
mod tests;
