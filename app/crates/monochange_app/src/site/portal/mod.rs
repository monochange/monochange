//! `/p/{organization}/{project}`: a project's public feedback portal. Visitors
//! share bugs and ideas, vote on the roadmap, answer follow-up questions, and
//! follow what happens to them.

use std::collections::HashSet;
use std::sync::Arc;

use axum::Form;
use axum::Router;
use axum::extract::Path;
use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware::from_fn_with_state;
use axum::response::Html;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_app_feedback::PublicStatus;
use monochange_app_feedback::Stage;
use monochange_app_feedback::roadmap::public_status_line;
use monochange_projects::site::Account;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::initial;
use monochange_shared::SessionUser;
use monochange_shared::feedback_console_path;
use serde::Deserialize;

use super::link;
use super::projects::unavailable;
use super::shell;
use crate::server_fns::portal;
use crate::server_fns::portal::Member;
use crate::server_fns::portal::OwnItem;
use crate::server_fns::portal::PortalSnapshot;
use crate::server_fns::portal::portal_path;
use crate::server_fns::portal::portal_sign_in_path;

mod roadmap;
mod share;

/// The ids of the page's sections, which its forms renew.
const YOURS: &str = "yours";
const SHARE: &str = "share";
const ROADMAP: &str = "roadmap";

/// Names the item that a redirect back to the page filed.
const SHARED: &str = "shared";
/// Names the item that got the visitor's comment.
const COMMENTED: &str = "commented";
/// Names the visitor's own item that got their answer.
const ANSWERED: &str = "answered";

/// What the form a visitor just submitted did.
#[derive(Default)]
enum Answer {
	#[default]
	Nothing,
	/// The new item's id.
	Shared(String),
	/// Why nothing was shared, and what the visitor wrote.
	NotShared(Feedback, String),
	NotVoted(String),
	/// How a comment on an item's discussion went.
	Commented(String, Result<(), Unsent>),
	/// How an answer to a question about the visitor's own item went.
	Answered(String, Result<(), Unsent>),
}

/// A message that wasn't posted, and why.
struct Unsent {
	body: String,
	reason: String,
}

impl Answer {
	/// What the address of the page reports, so that reloading the page never
	/// submits a form again.
	fn read(visit: &Visit) -> Self {
		if let Some(item) = visit.query(SHARED) {
			Self::Shared(item)
		} else if let Some(item) = visit.query(COMMENTED) {
			Self::Commented(item, Ok(()))
		} else if let Some(item) = visit.query(ANSWERED) {
			Self::Answered(item, Ok(()))
		} else {
			Self::Nothing
		}
	}
}

/// The portal in an address.
#[derive(Clone, Deserialize)]
struct Address {
	organization: String,
	project: String,
}

impl Address {
	/// The address of the page.
	fn path(&self) -> String {
		portal_path(&self.organization, &self.project)
	}

	/// Signs in with GitHub and comes back to `anchor`.
	fn sign_in(&self, anchor: &str) -> String {
		portal_sign_in_path(&self.organization, &self.project, anchor)
	}

	/// A form can only come from someone whose session ended while the page was
	/// open.
	fn signed_out(&self, anchor: &str) -> Response {
		Redirect::to(&self.sign_in(anchor)).into_response()
	}
}

/// The page and the routes its forms and its script post to.
pub(super) fn router(state: &Arc<AppState>) -> Router<Arc<AppState>> {
	let path = "/p/{organization}/{project}";

	Router::new()
		.route(path, get(show))
		.route(&format!("{path}/share"), post(share_feedback))
		.route(&format!("{path}/similar"), post(similar))
		.route(&format!("{path}/preview"), post(preview))
		.route(&format!("{path}/items/{{item}}/vote"), post(vote))
		.route(&format!("{path}/items/{{item}}/comment"), post(comment))
		.route(&format!("{path}/items/{{item}}/answer"), post(answer))
		.route_layer(from_fn_with_state(state.clone(), forms::same_origin))
}

/// Who may share, vote, and discuss.
fn member(visit: &Visit) -> Option<Member<'_>> {
	match (&visit.account, visit.user_id) {
		(Account::SignedIn(account), Some(user_id)) => Some(Member { user_id, account }),
		_ => None,
	}
}

async fn show(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	visit: Visit,
) -> Response {
	let answer = Answer::read(&visit);

	respond(&state, &visit, &address, &answer, StatusCode::OK).await
}

/// A bug report or an idea.
#[derive(Clone, Default, Deserialize)]
struct Feedback {
	#[serde(default)]
	kind: String,
	#[serde(default)]
	description: String,
}

async fn share_feedback(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	visit: Visit,
	Form(feedback): Form<Feedback>,
) -> Response {
	let Some(member) = member(&visit) else {
		return address.signed_out(SHARE);
	};
	let shared = portal::share_feedback(
		&state,
		member,
		&address.organization,
		&address.project,
		&feedback.kind,
		&feedback.description,
	)
	.await;

	match shared {
		Ok(item) => {
			Redirect::to(&format!("{}?{SHARED}={item}#{YOURS}", address.path())).into_response()
		}
		Err(error) => {
			let answer = Answer::NotShared(feedback, error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

/// Some of what the visitor is writing.
#[derive(Deserialize)]
struct Draft {
	text: String,
}

/// The requests that a draft resembles, for the page's script.
async fn similar(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Form(draft): Form<Draft>,
) -> Response {
	let similar =
		portal::similar_requests(&state, &address.organization, &address.project, &draft.text)
			.await;

	match similar {
		Ok(items) => Html(share::similar(&items).to_html_string()).into_response(),
		Err(error) => (StatusCode::SERVICE_UNAVAILABLE, error.to_string()).into_response(),
	}
}

/// A draft as it will look, for the page's script.
async fn preview(Form(draft): Form<Draft>) -> Response {
	match portal::preview_markdown(&draft.text) {
		Ok(preview) => Html(share::preview(&preview).to_html_string()).into_response(),
		Err(error) => (StatusCode::UNPROCESSABLE_ENTITY, error.to_string()).into_response(),
	}
}

/// Whether the visitor votes for an item, or takes their vote back.
#[derive(Deserialize)]
struct Vote {
	on: bool,
}

/// An item in an address.
#[derive(Deserialize)]
struct Item {
	item: String,
}

async fn vote(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Path(Item { item }): Path<Item>,
	visit: Visit,
	Form(Vote { on }): Form<Vote>,
) -> Response {
	let anchor = roadmap::anchor(&item);
	let Some(member) = member(&visit) else {
		return address.signed_out(&anchor);
	};
	let voted = portal::portal_vote(
		&state,
		member,
		&address.organization,
		&address.project,
		&item,
		on,
	)
	.await;

	match voted {
		Ok(()) => Redirect::to(&format!("{}#{anchor}", address.path())).into_response(),
		Err(error) => {
			refuse(
				&state,
				&visit,
				&address,
				&Answer::NotVoted(error.to_string()),
			)
			.await
		}
	}
}

/// A message for an item's discussion.
#[derive(Deserialize)]
struct Message {
	body: String,
}

/// Posts a message, and returns why it wasn't.
async fn post_message(
	state: &AppState,
	member: Member<'_>,
	address: &Address,
	item: &str,
	Message { body }: Message,
) -> Result<(), Unsent> {
	portal::portal_reply(
		state,
		member,
		&address.organization,
		&address.project,
		item,
		&body,
	)
	.await
	.map_err(|error| {
		Unsent {
			reason: error.to_string(),
			body,
		}
	})
}

async fn comment(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Path(Item { item }): Path<Item>,
	visit: Visit,
	Form(message): Form<Message>,
) -> Response {
	let anchor = roadmap::anchor(&item);
	let Some(member) = member(&visit) else {
		return address.signed_out(&anchor);
	};

	match post_message(&state, member, &address, &item, message).await {
		Ok(()) => {
			Redirect::to(&format!("{}?{COMMENTED}={item}#{anchor}", address.path())).into_response()
		}
		Err(unsent) => {
			let answer = Answer::Commented(item, Err(unsent));

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

async fn answer(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Path(Item { item }): Path<Item>,
	visit: Visit,
	Form(message): Form<Message>,
) -> Response {
	let Some(member) = member(&visit) else {
		return address.signed_out(YOURS);
	};

	match post_message(&state, member, &address, &item, message).await {
		Ok(()) => {
			Redirect::to(&format!("{}?{ANSWERED}={item}#{YOURS}", address.path())).into_response()
		}
		Err(unsent) => {
			let answer = Answer::Answered(item, Err(unsent));

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

async fn refuse(state: &AppState, visit: &Visit, address: &Address, answer: &Answer) -> Response {
	respond(
		state,
		visit,
		address,
		answer,
		StatusCode::UNPROCESSABLE_ENTITY,
	)
	.await
}

async fn respond(
	state: &AppState,
	visit: &Visit,
	address: &Address,
	answer: &Answer,
	status: StatusCode,
) -> Response {
	let member = member(visit);
	let snapshot =
		portal::portal_view(state, member, &address.organization, &address.project).await;

	match snapshot {
		Ok(Some(snapshot)) => {
			let portal = Portal {
				snapshot: &snapshot,
				visitor: member.map(|member| member.account),
				answer,
			};

			portal.page().status(status)
		}
		Ok(None) => {
			unavailable(
				StatusCode::NOT_FOUND,
				"Project not found",
				"This feedback portal doesn't exist. Check the link you were given.",
			)
		}
		Err(error) => {
			tracing::warn!(%error, "a feedback portal could not be loaded");

			unavailable(
				StatusCode::SERVICE_UNAVAILABLE,
				"Feedback couldn't be loaded",
				"Please reload the page to try again.",
			)
		}
	}
	.respond(&shell(), visit)
}

/// What the page is built from.
#[derive(Clone, Copy)]
struct Portal<'a> {
	snapshot: &'a PortalSnapshot,
	/// `None` until the visitor signs in with GitHub.
	visitor: Option<&'a SessionUser>,
	answer: &'a Answer,
}

impl Portal<'_> {
	fn path(&self) -> String {
		portal_path(&self.snapshot.organization, &self.snapshot.project_slug)
	}

	/// The address that `form` on the item `item` posts to.
	fn action(&self, item: &str, form: &str) -> String {
		format!("{}/items/{item}/{form}", self.path())
	}

	/// Signs in with GitHub and comes back to `anchor`.
	fn sign_in(&self, anchor: &str) -> String {
		portal_sign_in_path(
			&self.snapshot.organization,
			&self.snapshot.project_slug,
			anchor,
		)
	}

	fn console(&self) -> String {
		feedback_console_path(&self.snapshot.organization, &self.snapshot.project_slug)
	}

	/// The visitor's items that wait for their answer.
	fn questions(&self) -> impl Iterator<Item = &OwnItem> {
		self.snapshot
			.own
			.iter()
			.filter(|own| own.question.is_some())
	}

	fn page(&self) -> Page {
		let name = &self.snapshot.project_name;
		let asked = self.questions().next().is_some();
		let sections = html::div()
			.class("site-width portal-layout")
			.class(if asked { "has-question" } else { "" });
		// When the visitor owes an answer, "Yours" comes first in reading order
		// too.
		let sections = if asked {
			sections
				.child(self.yours())
				.child(self.share())
				.child(self.roadmap())
		} else {
			sections
				.child(self.share())
				.child(self.roadmap())
				.child(self.yours())
		};
		let content = HtmlNode::fragment(
			[
				self.snapshot.maintains.then(|| self.maintainer_bar()),
				Some(self.hero()),
				Some(sections),
			]
			.into_iter()
			.flatten()
			.map(HtmlNode::from),
		);
		// Shared portal links describe the project, not monochange.
		let page = Page::new(format!("{name} feedback — monochange"), content)
			.describe(description(name, &self.snapshot.description))
			.workspace();

		if self.visitor.is_some() {
			page.script(crate::scripts::minified_editor())
		} else {
			page
		}
	}

	fn maintainer_bar(&self) -> HtmlElement {
		html::div().class("portal-maintainer-bar").child(
			html::p()
				.class("site-width")
				.text("You maintain this portal. Visitors don't see this bar. ")
				.child(
					html::a()
						.attr("href", self.console())
						.text("Open the feedback console"),
				),
		)
	}

	fn hero(&self) -> HtmlElement {
		let snapshot = self.snapshot;
		let count = |status| roadmap::with_status(&snapshot.feed, status).count();
		let stats = [
			("Under review", count(PublicStatus::UnderReview)),
			("Planned", count(PublicStatus::Planned)),
			("In progress", count(PublicStatus::InProgress)),
			("Shipped", snapshot.feed.shipped.len()),
		];
		let lede = (!snapshot.description.is_empty())
			.then(|| html::p().class("portal-lede").text(&*snapshot.description));
		let questions = self.questions().count();
		let banner = self.questions().next().map(|first| {
			let asked = if questions == 1 {
				"The team asked you a question about your feedback.".to_owned()
			} else {
				format!("The team asked you {questions} questions about your feedback.")
			};

			html::a()
				.class("portal-hero-banner")
				.attr("href", format!("#{}", own_anchor(&first.id)))
				.child(html::span().text(asked))
				.child(
					HtmlElement::new("b")
						.text("Answer in Yours")
						.child(html::span().attr("aria-hidden", "true").text(" →")),
				)
		});
		let jump = |id: &str, name: &str| html::a().attr("href", format!("#{id}")).text(name);
		let badge = (questions > 0).then(|| {
			html::span()
				.class("portal-jump-badge")
				.text(questions.to_string())
				.child(html::span().class("sr-only").text(if questions == 1 {
					", needs your answer"
				} else {
					", need your answer"
				}))
		});
		let yours = jump(YOURS, "Yours").child_opt(badge);
		let share = jump(SHARE, "Share");
		let roadmap = jump(ROADMAP, "Roadmap");
		// The links follow the page.
		let links = if questions > 0 {
			[yours, share, roadmap]
		} else {
			[share, roadmap, yours]
		};
		let top = html::div()
			.class("portal-hero-top")
			.child(
				html::p()
					.class("portal-eyebrow")
					.text(format!("{} · Feedback", snapshot.organization)),
			)
			.child_opt(self.visitor.map(|visitor| self.identity(visitor)));

		html::section().class("portal-hero").child(
			html::div()
				.class("site-width")
				.child(top)
				.child(html::h1().text(&*snapshot.project_name))
				.child_opt(lede)
				.child(
					html::dl()
						.class("portal-stats")
						.children(stats.map(|(label, value)| {
							html::div()
								.child(html::dt().text(label))
								.child(html::dd().text(value.to_string()))
						})),
				)
				.child_opt(banner)
				.child(
					html::nav()
						.class("portal-jump")
						.attr("aria-label", "Sections")
						.children(links),
				),
		)
	}

	/// The signed-in visitor, as only they see themselves here.
	fn identity(&self, visitor: &SessionUser) -> HtmlElement {
		let login = &*visitor.github_login;
		let picture = if let Some(url) = visitor.github_avatar_url.as_deref() {
			html::img()
				.attr("src", url)
				.attr("alt", "")
				.attr("width", "32")
				.attr("height", "32")
		} else {
			html::span()
				.class("portal-viewer-initial")
				.attr("aria-hidden", "true")
				.text(initial(login))
		};
		let role = if self.snapshot.maintains {
			html::small().class("portal-viewer-role").text("Maintainer")
		} else {
			html::small()
				.child(
					html::span()
						.class("viewer-note-long")
						.text("Your name stays private here"),
				)
				.child(
					html::span()
						.class("viewer-note-short")
						.text("Name kept private"),
				)
		};

		html::div().class("portal-viewer").child(picture).child(
			html::span()
				.child(HtmlElement::new("b").text(format!("@{login}")))
				.child(role),
		)
	}

	/// The visitor's own items, and the ones they follow.
	fn yours(&self) -> HtmlElement {
		let own = &self.snapshot.own;
		let items = if self.visitor.is_none() {
			html::div()
				.class("portal-gate-quiet")
				.child(html::p().text(
					"Sign in to follow what you share, from the first reply to the release that ships it.",
				))
				.child(
					link(
						&self.sign_in(YOURS),
						"button button-quiet button-compact",
						"Continue with GitHub",
					)
					.child(
						html::span()
							.class("sr-only")
							.text(" to follow what you share"),
					),
				)
		} else if own.is_empty() {
			html::p()
				.class("project-empty")
				.text("What you share appears here, with every update until it ships.")
		} else {
			// Items waiting on the visitor's answer lead; the rest keep their order.
			let rest = own.iter().filter(|own| own.question.is_none());

			html::ul()
				.class("portal-own-list")
				.children(self.questions().chain(rest).map(|own| self.own_item(own)))
		};

		html::section()
			.id(YOURS)
			.class("portal-panel portal-yours")
			.attr("aria-labelledby", "yours-title")
			.child(html::h2().id("yours-title").text("Yours"))
			.child(items)
			.child_opt(self.updates())
	}

	/// The newest update for each item the visitor follows, so that an item
	/// never shows two states.
	fn updates(&self) -> Option<HtmlElement> {
		let own: HashSet<&str> = self.snapshot.own.iter().map(|own| &*own.id).collect();
		let mut seen = HashSet::new();
		let updates: Vec<_> = self
			.snapshot
			.updates
			.iter()
			.filter(|update| !own.contains(&*update.item_id) && seen.insert(&*update.item_id))
			.map(|update| {
				html::li()
					.child(
						html::a()
							.class("portal-update-title")
							.attr("href", format!("#{}", roadmap::anchor(&update.item_id)))
							.child(redacted(&update.update.title)),
					)
					.child(html::span().text(update_line(&update.update.body)))
			})
			.collect();

		(!updates.is_empty()).then(|| {
			html::div()
				.class("portal-group")
				.child(html::h3().text("Updates on items you follow"))
				.child(html::ul().class("portal-updates").children(updates))
		})
	}

	fn own_item(&self, own: &OwnItem) -> HtmlElement {
		let outcome = match self.answer {
			Answer::Answered(item, outcome) if *item == own.id => Some(outcome),
			_ => None,
		};
		let sent = matches!(outcome, Some(Ok(())));
		let unsent = outcome.and_then(|outcome| outcome.as_ref().err());
		let needs_you = own.question.as_ref().map(|_| {
			html::span()
				.class("portal-needs-you")
				.text("Needs your answer")
		});
		let question = own.question.as_deref().map(|question| {
			let parts = format!("{YOURS} {}", roadmap::anchor(&own.id));
			let form = forms::post(self.action(&own.id, "answer"), &parts)
				.class("portal-reply")
				.child(
					html::label()
						.class("field")
						.child(html::span().text("Your answer"))
						.child(
							html::textarea()
								.attr("name", "body")
								.attr("rows", "3")
								.bool_attr("required", true)
								.text(unsent.map_or("", |unsent| &*unsent.body)),
						),
				)
				.child(forms::submit(Submit {
					class: "button button-brand",
					label: "Answer",
					pending: "Sending…",
					subject: "",
				}));

			HtmlNode::fragment([
				html::div()
					.class("portal-question")
					.child(HtmlElement::new("b").text("We have a question"))
					.child(html::p().child(redacted(question)))
					.into(),
				form.into(),
			])
		});
		let row = html::li()
			.class("portal-own")
			.class(if own.question.is_some() {
				"awaiting"
			} else {
				""
			})
			.id(own_anchor(&own.id))
			.child(html::div().class("portal-own-head").child_opt(needs_you))
			.child(html::h3().child(redacted(&own.update.title)))
			.child(tracker(own.stage))
			.child(reply_status(sent.then_some(
				"Sent. The team sees it now, and this card follows each step.",
			)))
			.child(forms::failure(unsent.map(|unsent| &*unsent.reason)));

		match question {
			Some(question) => row.child(question),
			None => row,
		}
	}
}

/// The id of the visitor's own item.
fn own_anchor(item: &str) -> String {
	format!("yours-{item}")
}

/// Announces that a message was posted.
fn reply_status(message: Option<&str>) -> HtmlElement {
	html::p()
		.class("portal-reply-status")
		.attr("role", "status")
		.text(message.unwrap_or_default())
}

/// `count` votes in words.
fn votes(count: u32) -> String {
	match count {
		1 => "1 vote".to_owned(),
		count => format!("{count} votes"),
	}
}

/// `text` with every `[redacted]` token drawn as a redaction bar.
pub(super) fn redacted(text: &str) -> HtmlNode {
	let bar = || {
		html::span()
			.class("redaction")
			.attr("title", "Hidden from public view")
			.text("redacted")
	};
	let pieces = text.split("[redacted]").enumerate();

	HtmlNode::fragment(pieces.flat_map(|(index, piece)| {
		[
			(index > 0).then(|| bar().into()),
			(!piece.is_empty()).then(|| HtmlNode::text(piece)),
		]
		.into_iter()
		.flatten()
	}))
}

/// A visitor's own item in the roadmap's words, so one status reads the same
/// everywhere on the portal.
fn own_status(body: &str) -> &str {
	match body {
		"Accepted and planned" => "Planned",
		"In development" => "In progress",
		other => other,
	}
}

/// An update on a followed item as the change it made.
fn update_line(body: &str) -> String {
	match own_status(body) {
		status @ ("Planned" | "In progress" | "Shipped" | "Open for votes") => {
			format!("Now {}", status.to_lowercase())
		}
		other => other.to_owned(),
	}
}

/// The steps a visitor's own item moves through, in order.
pub(super) const TRACKER_STEPS: [&str; 5] = [
	"Shared",
	"Under review",
	"Planned",
	"In progress",
	"Shipped",
];

/// How far along the tracker `stage` is, or `None` once the item was
/// declined or closed and will not move again.
pub(super) fn tracker_step(stage: Stage) -> Option<usize> {
	match stage {
		Stage::Received | Stage::Quarantined | Stage::Triaging => Some(0),
		// The team has looked at it and asked the reporter a question.
		Stage::Discussing | Stage::Voting => Some(1),
		Stage::Accepted => Some(2),
		Stage::Building | Stage::InReview | Stage::Merged => Some(3),
		Stage::Shipped => Some(4),
		Stage::Declined | Stage::Closed => None,
	}
}

/// The progress of one of the visitor's items.
fn tracker(stage: Stage) -> HtmlElement {
	let Some(current) = tracker_step(stage) else {
		return html::p()
			.class("portal-closed")
			.text(public_status_line(stage));
	};
	let steps = TRACKER_STEPS.iter().enumerate().map(|(index, step)| {
		let is_current = index == current;
		let done = index < current;
		let progress = if done {
			"done"
		} else if is_current {
			"current"
		} else {
			"next"
		};
		let name = if is_current {
			format!("{step} · {} of {}", index + 1, TRACKER_STEPS.len())
		} else {
			(*step).to_owned()
		};

		html::li()
			.attr("data-state", progress)
			.attr_opt("aria-current", is_current.then_some("step"))
			.child(html::span().text(name))
			.child_opt(done.then(|| html::span().class("sr-only").text(" (done)")))
	});

	html::ol()
		.class("portal-tracker")
		.attr("aria-label", "Progress")
		.children(steps)
}

/// The description a shared portal link shows: the project's own
/// description, then what visitors can do there.
fn description(project: &str, description: &str) -> String {
	let invitation =
		format!("Share bugs and ideas with the {project} team and follow them until they ship.");
	let description = description.trim();

	if description.is_empty() {
		invitation
	} else if description.ends_with(['.', '!', '?']) {
		format!("{project} — {description} {invitation}")
	} else {
		format!("{project} — {description}. {invitation}")
	}
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
