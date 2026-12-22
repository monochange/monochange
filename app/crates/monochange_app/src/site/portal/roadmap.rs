//! The portal's roadmap: what the team is looking at, building, and shipping,
//! with each item's votes and discussion.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::PublicAuthor;
use monochange_app_feedback::PublicLink;
use monochange_app_feedback::PublicMessage;
use monochange_app_feedback::PublicStatus;
use monochange_app_feedback::RoadmapEntry;
use monochange_app_feedback::ShipWindow;
use monochange_app_feedback::ShippedEntry;
use monochange_app_feedback::StatusFeed;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;

use super::Answer;
use super::Portal;
use super::ROADMAP;
use super::YOURS;
use super::redacted;
use super::reply_status;
use super::share::kind_icon;
use super::votes;
use crate::site::link;

/// The id of the reason a vote didn't count.
const VOTE_FAILURE: &str = "vote-failure";

/// Roadmap groups in the same order as the stats above them, each with the
/// line shown while it is empty.
const GROUPS: [(PublicStatus, &str, &str); 3] = [
	(
		PublicStatus::UnderReview,
		"Under review",
		"Nothing is waiting for votes right now.",
	),
	(PublicStatus::Planned, "Planned", "Nothing is planned yet."),
	(
		PublicStatus::InProgress,
		"In progress",
		"Nothing is in progress yet.",
	),
];

/// The status lines that only repeat a card's group or chip; cards show them
/// as the chip instead of a second line.
const GROUP_STATUS_LINES: [&str; 3] = ["Open for votes", "Accepted and planned", "In development"];

/// The id of an item's card.
pub(super) fn anchor(item: &str) -> String {
	format!("item-{item}")
}

pub(super) fn with_status(
	feed: &StatusFeed,
	status: PublicStatus,
) -> impl Iterator<Item = &RoadmapEntry> {
	feed.roadmap
		.iter()
		.filter(move |entry| entry.status == status)
}

impl Portal<'_> {
	pub(super) fn roadmap(&self) -> HtmlElement {
		let feed = &self.snapshot.feed;
		let introduction = if self.snapshot.maintains {
			html::p()
				.text(
					"Visitors vote for what they want next, so your counts are read-only. Accept requests in the ",
				)
				.child(link(
					&self.console(),
					"text-link-inline",
					"feedback console",
				))
				.text(".")
		} else {
			html::p().text(
				"Vote for what you want next. The team decides what to build, and every step shows here.",
			)
		};
		let failure = match self.answer {
			Answer::NotVoted(reason) => Some(&**reason),
			_ => None,
		};
		let groups = if feed.roadmap.is_empty() {
			html::div()
				.class("portal-empty")
				.child(kind_icon(FeedbackKind::FeatureRequest))
				.child(html::p().text("Nothing on the roadmap yet. Be the first to share an idea."))
		} else {
			html::div()
				.class("portal-groups")
				.children(GROUPS.map(|(status, name, empty)| {
					let cards: Vec<_> = with_status(feed, status)
						.map(|entry| self.card(entry))
						.collect();
					let group = group(status, name, cards.len());

					if cards.is_empty() {
						group.child(html::p().class("portal-group-empty").text(empty))
					} else {
						group.child(html::ul().class("portal-list").children(cards))
					}
				}))
		};

		html::section()
			.id(ROADMAP)
			.class("portal-panel portal-roadmap")
			.attr("aria-labelledby", "roadmap-title")
			.child(
				html::div()
					.class("portal-panel-head")
					.child(html::h2().id("roadmap-title").text("Roadmap"))
					.child(introduction),
			)
			.child(html::div().id(VOTE_FAILURE).child(forms::failure(failure)))
			.child(groups)
			.child(shipped(&feed.shipped))
			.child_opt(self.declined())
	}

	fn declined(&self) -> Option<HtmlElement> {
		let cards: Vec<_> = with_status(&self.snapshot.feed, PublicStatus::Declined)
			.map(|entry| self.card(entry))
			.collect();

		(!cards.is_empty()).then(|| {
			html::details()
				.class("portal-group portal-declined")
				.id("declined")
				.attr("data-status", status_name(PublicStatus::Declined))
				.child(html::summary().child(group_heading("Declined", cards.len())))
				.child(html::ul().class("portal-list").children(cards))
		})
	}

	fn card(&self, entry: &RoadmapEntry) -> HtmlElement {
		let kind = match entry.kind {
			FeedbackKind::BugReport => "Bug",
			FeedbackKind::FeatureRequest => "Idea",
		};
		let chip = self.chip(entry).map(|(label, tone)| {
			html::span()
				.class("portal-ship")
				.attr("data-tone", tone)
				.text(label)
		});
		let status = (!GROUP_STATUS_LINES.contains(&&*entry.status_line)).then(|| {
			html::p()
				.class("portal-card-status")
				.child(redacted(&entry.status_line))
		});
		let links = (!entry.links.is_empty()).then(|| {
			html::div()
				.class("portal-links")
				.children(entry.links.iter().map(|link| {
					let (label, url) = match link {
						PublicLink::Issue(url) => ("Issue", url),
						PublicLink::PullRequest(url) => ("Pull request", url),
						PublicLink::ReleaseNotes(url) => ("Release notes", url),
					};

					html::a()
						.attr("href", &**url)
						.attr("rel", "noopener noreferrer")
						.text(label)
				}))
		});
		let bare = status.is_none() && links.is_none();

		// The title comes first in reading order; the grid places the vote
		// column beside it.
		html::li()
			.class("portal-card")
			.id(anchor(&entry.id))
			.child(
				html::div()
					.class("portal-card-body")
					.class(if bare { "no-status" } else { "" })
					.child(html::h4().child(redacted(&entry.title)))
					.child(
						html::div()
							.class("portal-card-tags")
							.child(
								html::span()
									.class("portal-kind-tag")
									.child(kind_icon(entry.kind))
									.child(html::span().class("portal-kind-word").text(kind)),
							)
							.child_opt(chip),
					)
					.child_opt(status)
					.child_opt(links)
					.child_opt(self.thread(entry)),
			)
			.child(self.vote(entry))
	}

	/// What a card says about when the item ships, or what it waits for, and
	/// the tone it says it in.
	fn chip(&self, entry: &RoadmapEntry) -> Option<(String, &'static str)> {
		if let Some(label) = ship_window(&entry.ship_window) {
			return Some((label, "committed"));
		}

		if entry.status != PublicStatus::UnderReview {
			return None;
		}

		let (label, tone) = if entry.status_line != "We have a follow-up question" {
			("Open for votes", "")
		} else if self.questions().any(|own| own.id == entry.id) {
			("Needs your answer", "signal")
		} else if self.snapshot.maintains {
			("Waiting on reporter", "signal")
		} else {
			("Waiting for an answer", "signal")
		};

		Some((label.to_owned(), tone))
	}

	/// The votes, on a button for anyone who can vote.
	fn vote(&self, entry: &RoadmapEntry) -> HtmlElement {
		let count = votes(entry.votes);
		let total = html::span().text(entry.votes.to_string());

		if self.snapshot.maintains {
			return html::span()
				.class("portal-vote-button portal-vote-count")
				.attr("title", "Maintainers don't vote")
				.child(total.attr("aria-hidden", "true"))
				.child(html::span().class("sr-only").text(count));
		}

		let chevron = || {
			icons::svg(
				r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 14 6-6 6 6"></path></svg>"#,
			)
		};
		let votable = entry.status != PublicStatus::Declined
			&& !matches!(
				entry.ship_window,
				ShipWindow::NextRelease { .. } | ShipWindow::Released { .. }
			);

		if votable && self.visitor.is_none() {
			return html::a()
				.class("portal-vote-button")
				.attr("href", self.sign_in(&anchor(&entry.id)))
				.attr(
					"aria-label",
					format!("Sign in to vote for {} ({count})", entry.title),
				)
				.child(chevron())
				.child(total);
		}

		// One name for both vote states: `aria-pressed` says whether the vote is
		// in, so the label never contradicts it.
		let label = if votable {
			format!("Vote for {} ({count})", entry.title)
		} else {
			format!("Voting closed: {} ({count})", entry.title)
		};
		let voted = self.snapshot.voted.contains(&entry.id);
		let parts = format!("{} {VOTE_FAILURE}", anchor(&entry.id));

		forms::post(self.action(&entry.id, "vote"), &parts)
			.class("portal-vote")
			.child(forms::hidden("on", (!voted).to_string()))
			.child(
				html::button()
					.attr("type", "submit")
					.class("portal-vote-button")
					.attr("aria-pressed", voted.to_string())
					.bool_attr("disabled", !votable)
					.attr("aria-label", label)
					.child(chevron())
					.child(total),
			)
	}

	/// An item's discussion, and the form that adds to it.
	fn thread(&self, entry: &RoadmapEntry) -> Option<HtmlElement> {
		let messages = self
			.snapshot
			.threads
			.get(&entry.id)
			.map_or(&[][..], Vec::as_slice);
		let discussable = entry.status != PublicStatus::Declined;

		if !discussable && messages.is_empty() {
			return None;
		}

		let context = || {
			html::span()
				.class("sr-only")
				.text(format!(" on {}", entry.title))
		};
		// Phones show the count beside the item's tags; the word stays for
		// screen readers.
		let summary = html::summary().child(icons::svg(
			r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 5h16v11H9l-5 4V5Z"></path></svg>"#,
		));
		let word = |word: &str| html::span().class("portal-thread-word").text(word);
		let summary = match messages.len() {
			0 => summary.text("Start the discussion"),
			1 => summary.text("1").child(word(" comment")),
			count => summary.text(count.to_string()).child(word(" comments")),
		};
		let outcome = match self.answer {
			Answer::Commented(item, outcome) if *item == entry.id => Some(outcome),
			_ => None,
		};
		let composer: Option<HtmlNode> = discussable.then(|| {
			if self.visitor.is_none() {
				return link(
					&self.sign_in(&anchor(&entry.id)),
					"text-link portal-thread-sign-in",
					"Continue with GitHub to join the discussion",
				)
				.child(context())
				.into();
			}

			let unsent = outcome.and_then(|outcome| outcome.as_ref().err());
			let posted = matches!(outcome, Some(Ok(()))).then_some("Comment posted.");
			let parts = format!("{} {YOURS}", anchor(&entry.id));

			forms::post(self.action(&entry.id, "comment"), &parts)
				.class("portal-reply")
				.child(
					html::label()
						.class("field")
						.child(html::span().class("sr-only").text("Add to the discussion"))
						.child(
							html::textarea()
								.attr("name", "body")
								.attr("rows", "2")
								.bool_attr("required", true)
								.attr("placeholder", "Add to the discussion")
								.text(unsent.map_or("", |unsent| &*unsent.body)),
						),
				)
				.child(forms::submit(Submit {
					class: "button button-quiet",
					label: "Comment",
					pending: "Posting…",
					subject: "",
				}))
				.child(reply_status(posted))
				.child(forms::failure(unsent.map(|unsent| &*unsent.reason)))
				.into()
		});

		Some(
			html::details()
				.class("portal-thread")
				.id(format!("thread-{}", entry.id))
				.bool_attr("open", outcome.is_some())
				.child(summary.child(context()))
				.child(
					html::div()
						.class("portal-messages")
						.children(messages.iter().map(message)),
				)
				.child_opt(composer),
		)
	}
}

fn message(message: &PublicMessage) -> HtmlElement {
	let (class, author) = match message.author {
		PublicAuthor::Submitter => ("submitter", "Reporter"),
		PublicAuthor::Community => ("community", "Someone else"),
		PublicAuthor::Maintainer => ("team", "Team"),
		PublicAuthor::Assistant => ("assistant", "Team · automated"),
	};

	html::div()
		.class("portal-message")
		.attr("data-author", class)
		.child(HtmlElement::new("b").text(author))
		.child(html::p().child(redacted(&message.body)))
}

fn ship_window(window: &ShipWindow) -> Option<String> {
	match window {
		ShipWindow::Released { version } => Some(format!("Shipped in v{version}")),
		ShipWindow::NextRelease { label: Some(label) } => Some(format!("Ships {label}")),
		ShipWindow::NextRelease { label: None } => Some("Ships in the next release".to_owned()),
		ShipWindow::Planned => Some("Planned · no date yet".to_owned()),
		ShipWindow::Unscheduled => None,
	}
}

/// The name that colours a roadmap group's marker.
fn status_name(status: PublicStatus) -> &'static str {
	match status {
		PublicStatus::InProgress => "in-progress",
		PublicStatus::Planned => "planned",
		PublicStatus::UnderReview => "under-review",
		PublicStatus::Shipped => "shipped",
		PublicStatus::Declined => "declined",
	}
}

fn group(status: PublicStatus, name: &str, count: usize) -> HtmlElement {
	html::div()
		.class("portal-group")
		.attr("data-status", status_name(status))
		.child(group_heading(name, count))
}

fn group_heading(name: &str, count: usize) -> HtmlElement {
	let spoken = match count {
		1 => ", 1 item".to_owned(),
		count => format!(", {count} items"),
	};

	html::h3()
		.child(html::span().class("portal-dot").attr("aria-hidden", "true"))
		.text(name)
		.child(
			html::span()
				.class("portal-count")
				.attr("aria-hidden", "true")
				.text(count.to_string()),
		)
		.child(html::span().class("sr-only").text(spoken))
}

fn shipped(entries: &[ShippedEntry]) -> HtmlElement {
	if entries.is_empty() {
		return group(PublicStatus::Shipped, "Shipped", 0).child(
			html::p()
				.class("portal-group-empty")
				.text("Nothing has shipped yet."),
		);
	}

	let timeline = entries.iter().map(|entry| {
		let notes = link(&entry.notes_url, "text-link", "Release notes")
			.attr("rel", "noopener noreferrer")
			.child(icons::arrow());

		html::li()
			.child(
				html::span()
					.class("portal-version")
					.text(format!("v{}", entry.version)),
			)
			.child(
				html::div()
					.child(html::h4().child(redacted(&entry.title)))
					.child(notes),
			)
	});

	group(PublicStatus::Shipped, "Recently shipped", entries.len())
		.child(html::ol().class("portal-timeline").children(timeline))
}

#[cfg(test)]
#[path = "__tests__/roadmap_tests.rs"]
mod tests;
