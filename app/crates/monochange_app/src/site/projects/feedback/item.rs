//! One feedback item on the maintainer console: a card that opens to its
//! report, triage, discussion, and the decisions it allows.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_app_feedback::Actor;
use monochange_app_feedback::DiscussionMessage;
use monochange_app_feedback::FeedbackItem;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::ReproductionOutcome;
use monochange_app_feedback::Stage;
use monochange_app_feedback::TriageReport;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;
use serde_json::json;

use super::Answer;
use super::Attempt;
use super::ITEMS;
use super::plural;
use super::settings::PLAN_REQUEST;
use crate::server_fns::feedback::ConsoleAction;
use crate::server_fns::feedback::ConsoleItem;
use crate::server_fns::feedback::ConsoleTask;
use crate::server_fns::feedback::ConsoleView;
use crate::server_fns::feedback::Decision;
use crate::server_fns::feedback::TaskForm;
use crate::site::portal::TRACKER_STEPS;
use crate::site::portal::tracker_step;

/// The id of an item's card.
pub(super) fn anchor(item: &str) -> String {
	format!("item-{item}")
}

/// What a card is built from.
#[derive(Clone, Copy)]
pub(super) struct Card<'a> {
	/// The address of the console.
	pub(super) path: &'a str,
	pub(super) view: &'a ConsoleView,
	pub(super) entry: &'a ConsoleItem,
	pub(super) answer: &'a Answer,
}

impl<'a> Card<'a> {
	pub(super) fn render(&self) -> HtmlElement {
		html::details()
			.class("console-card")
			.id(anchor(self.id()))
			.bool_attr("open", self.done().is_some() || self.failed().is_some())
			.child(self.summary())
			.child(self.body())
	}

	fn item(&self) -> &'a FeedbackItem {
		&self.entry.item
	}

	fn id(&self) -> &'a str {
		&self.item().id
	}

	/// What the maintainer just did to this item.
	fn done(&self) -> Option<&'static str> {
		match self.answer {
			Answer::Done(item, message) if item == self.id() => Some(message),
			_ => None,
		}
	}

	/// What the maintainer just tried on this item, and why it wasn't done.
	fn failed(&self) -> Option<(&'a Attempt, &'a str)> {
		match self.answer {
			Answer::NotDone(item, attempt, reason) if item == self.id() => Some((attempt, reason)),
			_ => None,
		}
	}

	/// What the maintainer entered for `action`, if it wasn't done.
	fn entered(&self, action: ConsoleAction) -> Option<&'a Decision> {
		match self.failed() {
			Some((Attempt::Decide(tried, decision), _)) if *tried == action => Some(decision),
			_ => None,
		}
	}

	fn allows(&self, action: ConsoleAction) -> bool {
		self.entry.actions.contains(&action)
	}

	fn title(&self) -> &'a str {
		let item = self.item();

		self.entry
			.portal_title
			.as_deref()
			.or_else(|| item.triage.as_ref().map(|report| &*report.product_summary))
			.unwrap_or(&item.submission.description)
	}

	fn below_threshold(&self) -> bool {
		self.item().votes.total() < self.view.acceptance_threshold
	}

	fn summary(&self) -> HtmlElement {
		let item = self.item();
		let kind = match item.submission.kind {
			FeedbackKind::BugReport => "Bug",
			FeedbackKind::FeatureRequest => "Idea",
		};
		let ready = !self.below_threshold()
			&& self.allows(ConsoleAction::Accept)
			&& item.stage == Stage::Voting;
		let unlisted = matches!(
			item.stage,
			Stage::Received | Stage::Triaging | Stage::Quarantined
		);
		// A reply's or a task's failure shows in its form instead, unless the
		// form went away in the meantime.
		let failure = match self.failed() {
			Some((Attempt::Reply(_), _)) if self.takes_replies() => None,
			Some((Attempt::Share(_), _)) if self.entry.shareable => None,
			failed => failed.map(|(_, reason)| reason),
		};
		let note = |class: &str, text: &str| html::span().class(class).text(text);
		let meta = html::span()
			.class("console-meta meta-row")
			.child(html::span().text(kind))
			.child(html::span().text(plural(item.votes.total() as usize, "vote")))
			.child_opt(ready.then(|| note("console-ready", "Ready to accept")))
			.child(
				html::span()
					.class("console-decision-status")
					.attr("role", "status")
					.text(self.done().unwrap_or_default()),
			)
			.child_opt(
				failure.map(|reason| note("console-decision-error", reason).attr("role", "alert")),
			)
			.child_opt(unlisted.then(|| note("console-public", "Not on the portal yet")));
		let review = html::span()
			.class("console-chevron")
			.attr("aria-hidden", "true")
			.child(html::span().text("Review"))
			.child(icons::svg(
				r#"<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"></path></svg>"#,
			));

		html::summary()
			// A decision can take away the button that made it, so the card
			// that reports it gets the focus.
			.bool_attr("autofocus", self.done().is_some())
			.child(note("console-id", &item.id))
			.child(note("console-title", self.title()))
			.child(
				note("stage-badge", stage_chip(item.stage))
					.attr("data-stage", stage_label(item.stage)),
			)
			.child(meta)
			.child(review)
			.child(track(item.stage))
	}

	fn body(&self) -> HtmlElement {
		let item = self.item();
		let submitter = &*item.submission.submitter.anonymous_id;
		let viewer = html::code()
			.class("console-viewer")
			.attr("title", submitter)
			.text(short_viewer(submitter));
		let report = html::div()
			.class("console-block")
			.child(
				html::h5()
					.text("Report from an anonymous visitor ")
					.child(viewer),
			)
			.child(
				html::p()
					.class("console-quote")
					.text(&*item.submission.description),
			);
		let context =
			block("Context").child(list(&context_lines(item, self.view.acceptance_threshold)));
		let app = item
			.submission
			.page
			.as_ref()
			.and_then(|page| page.app.as_ref())
			.map(|app| {
				block("App data").child(
					html::p()
						.class("console-quote")
						.text(format!("{:#}", json!(app))),
				)
			});
		let discussion = (!item.discussion.is_empty()).then(|| {
			block("Discussion").children(
				item.discussion
					.iter()
					.map(|message| discussed(message, submitter)),
			)
		});
		let timeline = block("Timeline").child(
			html::div().class("console-timeline").children(
				item.events
					.iter()
					.map(|event| html::span().text(event_label(&event.command))),
			),
		);

		html::div()
			.class("console-body")
			.child(
				html::h4()
					.class("sr-only")
					.text(format!("{} · {}", item.id, self.title())),
			)
			.child(report)
			.child(context)
			.child_opt(app)
			.child_opt(item.triage.as_ref().map(triage))
			.child(self.shown())
			.child_opt(discussion)
			.child_opt((!self.entry.actions.is_empty()).then(|| self.decisions()))
			.child_opt(self.tasks())
			.child_opt(self.reply())
			.child(timeline)
	}

	/// What visitors see of the item.
	fn shown(&self) -> HtmlElement {
		let entry = self.entry;
		let block = block("What the portal shows");

		match (&entry.withheld, &entry.portal_title) {
			(Some(reason), _) => {
				block.child(html::p().class("form-error").text(format!(
					"Withheld from visitors: {reason}. Rewrite its public title."
				)))
			}
			(None, Some(title)) => {
				let hidden = (!entry.redacted.is_empty())
					.then(|| html::small().text(format!("Hidden: {}", entry.redacted.join(", "))));

				block.child(
					html::div()
						.class("console-preview")
						.child(html::strong().text(&**title))
						.child_opt(hidden),
				)
			}
			(None, None) => {
				block.child(html::p().class("project-empty").text(format!(
					"Not on the public roadmap while {}.",
					stage_label(entry.item.stage)
				)))
			}
		}
	}

	/// The form that takes `action`, or `None` while the item doesn't allow it.
	fn decide(
		&self,
		action: ConsoleAction,
		fields: impl IntoIterator<Item = HtmlElement>,
		button: Submit<'_>,
	) -> Option<HtmlElement> {
		self.allows(action).then(|| {
			self.form(action.as_str())
				.class("console-action")
				.children(fields)
				.child(forms::submit(button))
		})
	}

	/// A form on this card. An answer can move the card to another group.
	fn form(&self, name: &str) -> HtmlElement {
		let parts = format!("{ITEMS} {PLAN_REQUEST}");

		forms::post(format!("{}/items/{}/{name}", self.path, self.id()), &parts)
	}

	fn decisions(&self) -> HtmlElement {
		let resume = self.decide(
			ConsoleAction::Resume,
			[html::p().text("Screening flagged this text. Vouch for it to let triage run.")],
			Submit {
				class: "button button-brand",
				label: "Vouch and triage",
				pending: "Starting triage…",
				subject: "",
			},
		);
		let voting = self.decide(
			ConsoleAction::OpenVoting,
			[],
			Submit {
				class: "button button-quiet",
				label: "Open voting without waiting",
				pending: "Opening voting…",
				subject: "",
			},
		);
		let close = self.decide(
			ConsoleAction::Close,
			[],
			Submit {
				class: "text-link",
				label: "Close without a decision",
				pending: "Closing…",
				subject: "",
			},
		);

		html::div()
			.class("console-actions")
			.child_opt(resume)
			.child_opt(self.accept())
			.child_opt(voting)
			.child_opt(self.create_issue())
			.child_opt(self.build())
			.child_opt(self.more())
			.child_opt(close)
	}

	fn accept(&self) -> Option<HtmlElement> {
		let entered = self.entered(ConsoleAction::Accept);
		let value = |field: fn(&Decision) -> &Option<String>| {
			entered
				.and_then(|decision| field(decision).as_deref())
				.unwrap_or_default()
		};
		let why = field(
			"Why accept ",
			"(optional, shown in the timeline)",
			html::input()
				.attr("name", "rationale")
				.attr("autocomplete", "off")
				.attr("value", value(|decision| &decision.rationale)),
		);
		let early = self.below_threshold().then(|| {
			let input = format!("{}-override", self.id());
			let hint = format!("{}-threshold-hint", self.id());

			html::div()
				.class("field")
				.child(
					html::label()
						.attr("for", &*input)
						.text("Why accept early ")
						.child(html::small().text("(required)")),
				)
				.child(html::small().class("field-hint").id(&*hint).text(format!(
					"Only {} of {} votes so far.",
					self.item().votes.total(),
					self.view.acceptance_threshold
				)))
				.child(
					html::input()
						.id(&*input)
						.attr("name", "override_rationale")
						.bool_attr("required", true)
						.attr("autocomplete", "off")
						.attr("aria-describedby", &*hint)
						.attr("value", value(|decision| &decision.override_rationale)),
				)
		});

		self.decide(
			ConsoleAction::Accept,
			[Some(why), early].into_iter().flatten(),
			Submit {
				class: "button button-brand",
				label: "Accept",
				pending: "Accepting…",
				subject: "",
			},
		)
	}

	fn create_issue(&self) -> Option<HtmlElement> {
		let chosen = self
			.entered(ConsoleAction::CreateIssue)
			.and_then(|decision| decision.repository.as_deref());
		let options = self.view.repositories.iter().map(|repository| {
			html::option()
				.attr("value", &**repository)
				.bool_attr("selected", chosen == Some(repository))
				.text(&**repository)
		});

		self.decide(
			ConsoleAction::CreateIssue,
			[field(
				"Open the issue in",
				"",
				html::select().attr("name", "repository").children(options),
			)],
			Submit {
				class: "button button-brand",
				label: "Create GitHub issue",
				pending: "Creating…",
				subject: "",
			},
		)
	}

	fn build(&self) -> Option<HtmlElement> {
		let repository = self
			.item()
			.issue
			.as_ref()
			.and_then(|issue| issue.repository.as_deref())
			.unwrap_or_default();

		self.decide(
			ConsoleAction::BuildWithAgent,
			[html::p()
				.text("Runs the agent workflow in ")
				.child(html::code().text(repository))
				.text(
					" from the issue. Its pull request comes back here for review and never merges on its own.",
				)],
			Submit {
				class: "button button-brand",
				label: "Build with an agent",
				pending: "Starting the build…",
				subject: "",
			},
		)
	}

	/// Folding, retitling, and declining sit behind one disclosure, so an
	/// opened card leads with its main decision.
	fn more(&self) -> Option<HtmlElement> {
		let decisions: Vec<_> = [self.duplicate(), self.retitle(), self.decline()]
			.into_iter()
			.flatten()
			.collect();
		let failed = [
			ConsoleAction::Duplicate,
			ConsoleAction::EditSummary,
			ConsoleAction::Decline,
		]
		.into_iter()
		.any(|action| self.entered(action).is_some());

		(!decisions.is_empty()).then(|| {
			html::details()
				.class("console-more-decisions")
				.bool_attr("open", failed)
				.child(
					html::summary()
						.text("More actions")
						.child(
							html::span()
								.class("sr-only")
								.text(format!(" for {}", self.id())),
						)
						.child(icons::chevron()),
				)
				.child(html::div().class("console-more-body").children(decisions))
		})
	}

	fn duplicate(&self) -> Option<HtmlElement> {
		let similar = |id: &str| {
			self.entry
				.similar
				.iter()
				.position(|similar| similar.id == id)
		};
		let mut originals: Vec<(&str, &str)> = self
			.view
			.items
			.iter()
			.filter(|other| other.item.id != self.id() && other.item.stage.is_open())
			.filter_map(|other| Some((&*other.item.id, other.portal_title.as_deref()?)))
			.collect();

		if originals.is_empty() {
			return None;
		}

		originals.sort_by_key(|(id, _)| similar(id).unwrap_or(usize::MAX));

		let chosen = self
			.entered(ConsoleAction::Duplicate)
			.and_then(|decision| decision.duplicate_of.as_deref())
			.unwrap_or_default();
		let options = originals.into_iter().map(|(id, title)| {
			let hint = if similar(id).is_some() {
				"Similar · "
			} else {
				""
			};

			html::option()
				.attr("value", id)
				.bool_attr("selected", chosen == id)
				.text(format!("{hint}{id} · {title}"))
		});
		let select = html::select()
			.attr("name", "duplicate_of")
			.bool_attr("required", true)
			.child(placeholder("Choose the original…", chosen.is_empty()))
			.children(options);

		self.decide(
			ConsoleAction::Duplicate,
			[field("Fold into", "", select)],
			Submit {
				class: "button button-quiet",
				label: "Fold in as duplicate",
				pending: "Folding in…",
				subject: "",
			},
		)
	}

	fn retitle(&self) -> Option<HtmlElement> {
		let item = self.item();
		let title = self
			.entered(ConsoleAction::EditSummary)
			.and_then(|decision| decision.summary.as_deref())
			.or(item.summary_override.as_deref())
			.or_else(|| item.triage.as_ref().map(|report| &*report.product_summary))
			.unwrap_or_default();

		self.decide(
			ConsoleAction::EditSummary,
			[field(
				"Public title",
				"",
				html::input()
					.attr("name", "summary")
					.bool_attr("required", true)
					.attr("autocomplete", "off")
					.attr("value", title),
			)],
			Submit {
				class: "button button-quiet",
				label: "Save public title",
				pending: "Saving…",
				subject: "",
			},
		)
	}

	fn decline(&self) -> Option<HtmlElement> {
		let why = self
			.entered(ConsoleAction::Decline)
			.and_then(|decision| decision.rationale.as_deref())
			.unwrap_or_default();

		self.decide(
			ConsoleAction::Decline,
			[field(
				"Why decline ",
				"(shown to visitors)",
				html::input()
					.attr("name", "rationale")
					.bool_attr("required", true)
					.attr("autocomplete", "off")
					.attr("value", why),
			)],
			Submit {
				class: "button button-danger",
				label: "Decline",
				pending: "Declining…",
				subject: "",
			},
		)
	}

	/// The tasks shared from this item, and the form that shares another.
	fn tasks(&self) -> Option<HtmlElement> {
		let entry = self.entry;

		if !entry.shareable && entry.tasks.is_empty() {
			return None;
		}

		let tasks = (!entry.tasks.is_empty()).then(|| {
			html::ul()
				.class("console-tasks")
				.children(entry.tasks.iter().map(|task| self.task(task)))
		});

		Some(
			block("Contributor tasks")
				.child_opt(tasks)
				.child_opt(entry.shareable.then(|| self.share())),
		)
	}

	fn task(&self, task: &ConsoleTask) -> HtmlElement {
		let reasons =
			(!task.reasons.is_empty()).then(|| list(&task.reasons).class("console-task-reasons"));
		let withdraw = task.withdrawable.then(|| {
			self.form(&format!("tasks/{}/withdraw", task.id))
				.child(forms::submit(Submit {
					class: "text-link",
					label: "Withdraw",
					pending: "Withdrawing…",
					subject: &task.id,
				}))
		});

		html::li()
			.class("console-task")
			.child(
				html::div()
					.child(HtmlElement::new("b").text(&*task.title))
					.child(
						html::small()
							.text(format!("{} · {} · {}", task.id, task.state, task.check)),
					)
					.child_opt(reasons),
			)
			.child_opt(withdraw)
	}

	fn share(&self) -> HtmlElement {
		let blank = TaskForm {
			title: self.title().to_owned(),
			..TaskForm::default()
		};
		let (task, failure) = match self.failed() {
			Some((Attempt::Share(task), reason)) => (task, Some(reason)),
			_ => (&blank, None),
		};
		let text = |name: &str, longest: &str, value: &str| {
			html::input()
				.attr("name", name)
				.bool_attr("required", true)
				.attr("maxlength", longest)
				.attr("autocomplete", "off")
				.attr("value", value)
		};
		let lines = |name: &str, rows: &str, value: &str| {
			html::textarea()
				.attr("name", name)
				.attr("rows", rows)
				.bool_attr("required", true)
				.text(value)
		};

		self.form("tasks")
			.class("console-action console-share")
			.child(html::p().text("Contributors' agents see only what you write here, pinned to the default branch as it is now. Screening refuses anything that reaches beyond the code."))
			.child(field("Task title", "", text("title", "120", &task.title)))
			.child(field(
				"Acceptance criteria ",
				"(one per line)",
				lines("acceptance", "3", &task.acceptance),
			))
			.child(field(
				"Paths it may change ",
				"(one per line, such as src/totals/**)",
				lines("paths", "2", &task.paths),
			))
			.child(field(
				"Check command",
				"",
				text("check", "200", &task.check).attr("placeholder", "cargo test -p invoices"),
			))
			.child(forms::failure(failure))
			.child(forms::submit(Submit {
				class: "button button-brand",
				label: "Share with contributors",
				pending: "Sharing…",
				subject: "",
			}))
	}

	fn takes_replies(&self) -> bool {
		matches!(
			self.item().stage,
			Stage::Discussing
				| Stage::Voting
				| Stage::Accepted
				| Stage::Building
				| Stage::InReview
				| Stage::Merged
		)
	}

	fn reply(&self) -> Option<HtmlElement> {
		let (body, failure) = match self.failed() {
			Some((Attempt::Reply(body), reason)) => (&**body, Some(reason)),
			_ => ("", None),
		};

		self.takes_replies().then(|| {
			self.form("reply")
				.class("console-reply")
				.child(field(
					"Reply to the discussion",
					"",
					html::textarea()
						.attr("name", "body")
						.attr("rows", "2")
						.bool_attr("required", true)
						.text(body),
				))
				.child(forms::failure(failure))
				.child(forms::submit(Submit {
					class: "button button-quiet",
					label: "Post reply",
					pending: "Posting…",
					subject: "",
				}))
		})
	}
}

fn block(title: &str) -> HtmlElement {
	html::div()
		.class("console-block")
		.child(html::h5().text(title))
}

pub(super) fn list(lines: &[String]) -> HtmlElement {
	html::ul().children(lines.iter().map(|line| html::li().text(&**line)))
}

/// `control` below its label, which says more in `note`.
pub(super) fn field(label: &str, note: &str, control: HtmlElement) -> HtmlElement {
	let label = html::span()
		.text(label)
		.child_opt((!note.is_empty()).then(|| html::small().text(note)));

	html::label().class("field").child(label).child(control)
}

/// The option of a list that nothing is chosen from yet.
pub(super) fn placeholder(text: &str, selected: bool) -> HtmlElement {
	html::option()
		.attr("value", "")
		.bool_attr("disabled", true)
		.bool_attr("selected", selected)
		.text(text)
}

pub(super) fn stage_label(stage: Stage) -> &'static str {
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

/// The console's own word for a stage, matching its group heading.
fn stage_chip(stage: Stage) -> &'static str {
	match stage {
		Stage::Received | Stage::Triaging => "New",
		Stage::Quarantined => "Held",
		Stage::Discussing => "Waiting on reporter",
		Stage::Voting => "Open for votes",
		Stage::Accepted => "Planned",
		Stage::Building | Stage::InReview | Stage::Merged => "In progress",
		Stage::Shipped => "Shipped",
		Stage::Declined => "Declined",
		Stage::Closed => "Closed",
	}
}

/// The same five steps that the reporter sees on the public portal. Declined
/// and closed items stop after review.
fn track(stage: Stage) -> HtmlElement {
	let reached = tracker_step(stage).unwrap_or(1);
	let off = matches!(stage, Stage::Declined | Stage::Closed | Stage::Quarantined);
	let steps = TRACKER_STEPS.iter().enumerate().map(|(index, step)| {
		let progress = if index < reached || (index == reached && off) {
			"done"
		} else if index == reached {
			"current"
		} else {
			"todo"
		};
		let count = (progress == "current").then(|| {
			html::span().class("stage-track-count").text(format!(
				" · {} of {}",
				index + 1,
				TRACKER_STEPS.len()
			))
		});

		html::li()
			.attr("data-state", progress)
			.child(html::span().text(*step).child_opt(count))
	});

	html::ol()
		.class("portal-tracker")
		.class(if off { "off" } else { "" })
		.attr("aria-hidden", "true")
		.children(steps)
}

/// An anonymous viewer id short enough to compare at a glance.
fn short_viewer(viewer: &str) -> String {
	let id = viewer.strip_prefix("v-").unwrap_or(viewer);

	format!("#{}", id.chars().take(4).collect::<String>())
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
					element.label.as_deref().unwrap_or_default(),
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
			Some(reason) => format!("{decided} (threshold overridden: {reason})"),
			None => decided,
		});
	}

	if let Some(issue) = &item.issue {
		lines.push(format!(
			"Issue {}#{}",
			issue.repository.as_deref().unwrap_or_default(),
			issue.number
		));
	}

	if item.stage == Stage::Building {
		lines.push("An agent is building this; its pull request moves it to review".to_owned());
	}

	lines
}

fn triage(report: &TriageReport) -> HtmlElement {
	let kind = match report.classification {
		FeedbackKind::BugReport => "bug",
		FeedbackKind::FeatureRequest => "feature",
	};
	let questions = (!report.questions.is_empty())
		.then(|| html::p().text(format!("Open questions: {}", report.questions.join(" "))));
	let findings = (!report.findings.is_empty()).then(|| {
		let findings = report.findings.iter().map(|finding| {
			html::li().child(html::code().text(&*finding.detail)).child(
				html::span()
					.class("sensitivity")
					.text(finding.sensitivity.label()),
			)
		});

		HtmlNode::fragment([
			html::h5().text("Sensitive details found").into(),
			html::ul()
				.class("console-findings")
				.children(findings)
				.into(),
		])
	});

	block(&format!("Triage · {kind}"))
		.child(reproduction(&report.reproduction))
		.child_opt(questions)
		.child_opt(findings)
}

fn reproduction(outcome: &ReproductionOutcome) -> HtmlNode {
	let line = |text: String| html::p().text(text);

	match outcome {
		ReproductionOutcome::Reproduced { steps } => {
			let steps = steps.iter().map(|step| html::li().text(&**step));

			HtmlNode::fragment([
				html::p().text("Reproduced").into(),
				html::ol().class("steps").children(steps).into(),
			])
		}
		ReproductionOutcome::NotReproduced { reasons } => {
			line(format!("Not reproduced: {}", reasons.join("; "))).into()
		}
		ReproductionOutcome::NeedsEnvironment { missing } => {
			line(format!("Needs more context: {}", missing.join("; "))).into()
		}
		ReproductionOutcome::NotApplicable => {
			line("Feature request, nothing to reproduce.".to_owned()).into()
		}
	}
}

fn discussed(message: &DiscussionMessage, submitter: &str) -> HtmlElement {
	let author = match &message.author {
		Actor::User(id) if id == submitter => format!("{id} (reporter)"),
		Actor::User(id) => id.clone(),
		Actor::Maintainer(login) => format!("@{login}"),
		Actor::Ai => "Team · automated".to_owned(),
		Actor::System => "System".to_owned(),
	};
	let held = if message.held {
		" · held by screening"
	} else {
		""
	};

	html::div()
		.class("console-message")
		.class(if message.held { "held" } else { "" })
		.child(HtmlElement::new("b").text(format!("{author}{held}")))
		.child(html::p().text(&*message.body))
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
		"accept" => "Accepted",
		"decline" => "Declined",
		"quarantine" => "Held for review",
		"close" => "Closed",
		other => {
			let words = other.replace('-', " ");
			let mut characters = words.chars();

			return characters
				.next()
				.map(|first| first.to_uppercase().chain(characters).collect())
				.unwrap_or_default();
		}
	};

	label.to_owned()
}

#[cfg(test)]
#[path = "__tests__/item_tests.rs"]
mod tests;
