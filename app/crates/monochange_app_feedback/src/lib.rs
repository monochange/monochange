//! Feedback pipeline for the monochange web app.
//!
//! This crate models the loop between users of third-party apps and the
//! maintainers who build them:
//!
//! 1. **Intake** — a [`RegisteredApp`] submits a bug report or feature
//!    request with a description, the page and element the user pointed at,
//!    and screenshots ([`FeedbackSubmission`]). Similar open items come back
//!    with the receipt so the widget can offer "vote for this instead".
//! 2. **Screening** — untrusted text is checked for prompt-injection markers
//!    before any automated processing; suspect items are quarantined until a
//!    maintainer vouches for them ([`screen_untrusted`]).
//! 3. **Triage** — a [`TriageEngine`] classifies the report, attempts a
//!    reproduction, and asks follow-up questions. The submitter's reply
//!    re-runs triage; once nothing is missing the item opens for votes.
//! 4. **Voting** — votes signal demand but never accept work on their own.
//! 5. **Decision** — only maintainers accept, decline, or fold duplicates;
//!    accepting below the vote threshold requires a recorded override
//!    rationale ([`MaintainerDecision`]).
//! 6. **Handoff** — an accepted item renders a `GitHub` issue, a brief for
//!    the coding agent, and a monochange changeset ([`handoff`]). The
//!    pipeline has no merge or push command: it observes merges and releases
//!    ([`FeedbackService::observe_merge`], [`FeedbackService::observe_release`]).
//! 7. **Status** — every user-facing word passes the [`DisclosureGate`]
//!    under the repository's [`DisclosurePolicy`], so private codebases never
//!    leak internals. Subscribers get a [`Notification`] whenever an item's
//!    public status changes, and [`FeedbackService::status_feed`] answers
//!    "what changed, what is being built, and when will it ship".
//!
//! The crate is free of network, database, and AI client code: the app
//! supplies the engine and the `GitHub` client, which keeps the whole loop
//! testable in-process.

pub mod disclosure;
pub mod discussion;
pub mod embedded;
pub mod handoff;
pub mod pipeline;
pub mod planning;
pub mod roadmap;
pub mod similarity;

pub mod submission;
pub mod tasks;
pub mod triage;

pub mod voting;

use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub use disclosure::DisclosureError;
pub use disclosure::DisclosureGate;
pub use disclosure::DisclosurePolicy;
pub use disclosure::OutboundDraft;
pub use disclosure::OutboundUpdate;
pub use disclosure::PublicLink;
pub use disclosure::Redaction;
pub use disclosure::RepositoryVisibility;
pub use disclosure::Sensitivity;
pub use disclosure::Surface;
pub use discussion::Actor;
pub use discussion::DiscussionMessage;
pub use handoff::AgentBrief;
pub use handoff::BuildRequest;
pub use handoff::ChangesetDraft;
pub use handoff::ChangesetTarget;
pub use handoff::HandoffError;
pub use handoff::IssueDraft;
pub use handoff::closing_issue_numbers;
pub use handoff::feedback_trailers;
pub use pipeline::Command;
pub use pipeline::FeedbackEvent;
pub use pipeline::FeedbackItem;
pub use pipeline::IssueRef;
pub use pipeline::MaintainerDecision;
pub use pipeline::PullRequestRef;
pub use pipeline::ReleaseLink;
pub use pipeline::Stage;
pub use pipeline::TransitionError;
pub use roadmap::CadenceSnapshot;
pub use roadmap::FeedRender;
pub use roadmap::PublicStatus;
pub use roadmap::RoadmapEntry;
pub use roadmap::ShipWindow;
pub use roadmap::ShippedEntry;
pub use roadmap::StatusFeed;
pub use roadmap::Withheld;
use serde::Deserialize;
use serde::Serialize;
pub use submission::Attachment;
pub use submission::FeedbackKind;
pub use submission::FeedbackSubmission;
pub use submission::IntakeError;
pub use submission::MAX_APP_BYTES;
pub use submission::PageContext;
pub use submission::PinnedElement;
pub use submission::RegisteredApp;
pub use submission::SubmitterIdentity;
pub use tasks::ContributorTask;
pub use tasks::PublicTask;
pub use tasks::TaskDraft;
pub use tasks::TaskError;
pub use tasks::TaskRejection;
pub use tasks::TaskStatus;
pub use tasks::TaskTarget;
use thiserror::Error;
pub use triage::ReproductionOutcome;
pub use triage::RuleBasedTriage;
pub use triage::ScreeningVerdict;
pub use triage::TriageEngine;
pub use triage::TriageFinding;
pub use triage::TriageReport;
pub use triage::screen_untrusted;
pub use voting::VoteTally;
pub use voting::VotingOutcome;
pub use voting::VotingRules;

/// Items at least this similar to a new description are offered as
/// "vote for this instead" suggestions.
pub const SIMILARITY_THRESHOLD_PERCENT: u8 = 30;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ServiceError {
	#[error(transparent)]
	Embedded(#[from] embedded::EmbeddedError),
	#[error(transparent)]
	Planning(#[from] planning::PlanningError),
	#[error("feedback item {0} does not exist")]
	NotFound(String),
	#[error("no app is registered with the slug {0}")]
	UnknownApp(String),
	#[error("{0} cannot absorb duplicates")]
	InvalidDuplicateTarget(String),
	#[error(transparent)]
	Intake(#[from] IntakeError),
	#[error(transparent)]
	Transition(#[from] TransitionError),
	#[error(transparent)]
	Disclosure(#[from] DisclosureError),
	#[error(transparent)]
	Handoff(#[from] HandoffError),
	#[error(transparent)]
	Task(#[from] TaskError),
}

/// What the widget learns right after submitting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Receipt {
	pub id: String,
	pub stage: Stage,
	/// Open items that look like the same request, most similar first.
	pub similar: Vec<SimilarItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SimilarItem {
	pub id: String,
	pub title: String,
	pub status: PublicStatus,
	pub votes: u32,
	pub similarity_percent: u8,
}

/// A status change addressed to one subscriber, already through the gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Notification {
	pub recipient: String,
	pub item_id: String,
	pub status: PublicStatus,
	pub update: OutboundUpdate,
}

/// Who wrote a public discussion message, without revealing identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PublicAuthor {
	Submitter,
	Community,
	Maintainer,
	Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PublicMessage {
	pub author: PublicAuthor,
	pub body: String,
	pub attachments: usize,
}

/// A release seen by the release automation, listing the pull requests it
/// contains. monochange release records carry exactly this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReleaseObservation {
	/// The repository that released, when known.
	#[serde(default)]
	pub repository: Option<String>,
	pub version: String,
	pub notes_url: String,
	pub pull_requests: Vec<u64>,
}

/// Everything about a project's feedback that must outlive a request: the
/// voting rules, registered apps, and items. The triage engine, disclosure
/// policy, and release cadence come from the deployment and the current state
/// of the project's repositories, so they are supplied when restoring.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FeedbackState {
	#[serde(default)]
	pub embedded: embedded::EmbeddedState,
	#[serde(default)]
	pub planning: planning::PlanningState,
	pub rules: VotingRules,
	pub apps: Vec<RegisteredApp>,
	pub items: Vec<FeedbackItem>,
	/// Whether the project opted into the shared compute experiment.
	#[serde(default)]
	pub shared_compute: bool,
	/// Every task ever shared, listed or not. Tasks are never deleted.
	#[serde(default)]
	pub tasks: Vec<ContributorTask>,
}

/// In-process orchestrator for one repository's feedback loop. The hosted
/// app backs this with the database and drives the same methods from HTTP
/// handlers and `GitHub` webhooks; the state machine guarantees stay
/// identical.
pub struct FeedbackService<T: TriageEngine> {
	embedded: embedded::EmbeddedState,
	planning: planning::PlanningState,
	triage: T,
	policy: DisclosurePolicy,
	rules: VotingRules,
	cadence: CadenceSnapshot,
	apps: BTreeMap<String, RegisteredApp>,
	items: Vec<FeedbackItem>,
	shared_compute: bool,
	tasks: Vec<ContributorTask>,
	notifications: Vec<Notification>,
}

impl<T: TriageEngine> FeedbackService<T> {
	pub fn new(
		triage: T,
		policy: DisclosurePolicy,
		rules: VotingRules,
		cadence: CadenceSnapshot,
	) -> Self {
		Self {
			embedded: embedded::EmbeddedState::default(),
			planning: planning::PlanningState::default(),
			triage,
			policy,
			rules,
			cadence,
			apps: BTreeMap::new(),
			items: Vec::new(),
			shared_compute: false,
			tasks: Vec::new(),
			notifications: Vec::new(),
		}
	}

	/// Restores a service from stored state.
	pub fn from_state(
		triage: T,
		policy: DisclosurePolicy,
		cadence: CadenceSnapshot,
		state: FeedbackState,
	) -> Self {
		Self {
			embedded: state.embedded,
			planning: state.planning,
			triage,
			policy,
			rules: state.rules,
			cadence,
			apps: state
				.apps
				.into_iter()
				.map(|app| (app.slug.clone(), app))
				.collect(),
			items: state.items,
			shared_compute: state.shared_compute,
			tasks: state.tasks,
			notifications: Vec::new(),
		}
	}

	/// The state to store. Pending notifications are not part of it; drain
	/// and deliver them separately.
	pub fn state(&self) -> FeedbackState {
		FeedbackState {
			embedded: self.embedded.clone(),
			planning: self.planning.clone(),
			rules: self.rules,
			apps: self.apps.values().cloned().collect(),
			items: self.items.clone(),
			shared_compute: self.shared_compute,
			tasks: self.tasks.clone(),
		}
	}

	pub fn policy(&self) -> DisclosurePolicy {
		self.policy
	}

	/// Persistent integration state shares feedback's transaction and retry boundary.
	pub fn embedded(&self) -> &embedded::EmbeddedState {
		&self.embedded
	}

	pub fn embedded_mut(&mut self) -> &mut embedded::EmbeddedState {
		&mut self.embedded
	}

	pub fn planning(&self) -> &planning::PlanningState {
		&self.planning
	}

	pub fn planning_mut(&mut self) -> &mut planning::PlanningState {
		&mut self.planning
	}

	/// Applies a repository visibility change, such as the `GitHub`
	/// `repository.privatized` webhook. Every later render uses the new
	/// policy; nothing already rendered is cached.
	pub fn set_policy(&mut self, policy: DisclosurePolicy) {
		self.policy = policy;
	}

	pub fn cadence(&self) -> &CadenceSnapshot {
		&self.cadence
	}

	pub fn set_cadence(&mut self, cadence: CadenceSnapshot) {
		self.cadence = cadence;
	}

	pub fn register_app(&mut self, app: RegisteredApp) {
		self.apps.insert(app.slug.clone(), app);
	}

	pub fn app(&self, slug: &str) -> Option<&RegisteredApp> {
		self.apps.get(slug)
	}

	pub fn apps(&self) -> impl Iterator<Item = &RegisteredApp> {
		self.apps.values()
	}

	/// Stops an app from submitting. Its earlier feedback stays.
	pub fn remove_app(&mut self, slug: &str) -> bool {
		self.apps.remove(slug).is_some()
	}

	pub fn items(&self) -> &[FeedbackItem] {
		&self.items
	}

	pub fn item(&self, id: &str) -> Option<&FeedbackItem> {
		self.items.iter().find(|item| item.id == id)
	}

	/// Listed items whose words overlap `text`, most similar first. Only
	/// gated titles are returned, so suggestions are safe to show anyone.
	pub fn similar(&self, text: &str, limit: usize) -> Vec<SimilarItem> {
		let wanted = similarity::keywords(text);
		let mut matches: Vec<SimilarItem> = self
			.items
			.iter()
			.filter(|item| {
				roadmap::is_listed(item) && !matches!(item.stage, Stage::Declined | Stage::Closed)
			})
			.filter_map(|item| {
				let percent = similarity::similarity_percent(
					&wanted,
					&similarity::keywords(&item.submission.description),
				);
				if percent < SIMILARITY_THRESHOLD_PERCENT {
					return None;
				}

				let entry = roadmap::roadmap_entry(item, self.policy, &self.cadence).ok()?;
				Some(SimilarItem {
					id: entry.id,
					title: entry.title,
					status: entry.status,
					votes: entry.votes,
					similarity_percent: percent,
				})
			})
			.collect();
		matches.sort_by(|left, right| {
			right
				.similarity_percent
				.cmp(&left.similarity_percent)
				.then(right.votes.cmp(&left.votes))
		});
		matches.truncate(limit);
		matches
	}

	/// Precomputes [`Self::similar`] for every item in a single pass, tokenizing
	/// each description and evaluating disclosure gates once instead of O(M^2)
	/// times. Results match calling `self.similar(&item.submission.description, limit)`
	/// per item identically.
	pub fn similar_for_all_items(
		&self,
		limit: usize,
	) -> std::collections::HashMap<String, Vec<SimilarItem>> {
		use std::collections::HashMap;

		struct ListedCandidate {
			entry: SimilarItem,
			keyword_count: usize,
		}

		let mut results = HashMap::with_capacity(self.items.len());
		if self.items.is_empty() || limit == 0 {
			return results;
		}

		let item_keywords: Vec<std::collections::BTreeSet<String>> = self
			.items
			.iter()
			.map(|item| similarity::keywords(&item.submission.description))
			.collect();

		let mut candidates: Vec<ListedCandidate> = Vec::new();
		let mut inverted: HashMap<&str, Vec<usize>> = HashMap::new();

		for (item, keywords) in self.items.iter().zip(item_keywords.iter()) {
			if !roadmap::is_listed(item) || matches!(item.stage, Stage::Declined | Stage::Closed) {
				continue;
			}
			let Ok(entry) = roadmap::roadmap_entry(item, self.policy, &self.cadence) else {
				continue;
			};
			let candidate_index = candidates.len();
			for word in keywords {
				inverted
					.entry(word.as_str())
					.or_default()
					.push(candidate_index);
			}
			candidates.push(ListedCandidate {
				entry: SimilarItem {
					id: entry.id,
					title: entry.title,
					status: entry.status,
					votes: entry.votes,
					similarity_percent: 0,
				},
				keyword_count: keywords.len(),
			});
		}

		let mut stamp_for_candidate = vec![0_u32; candidates.len()];
		let mut shared_for_candidate = vec![0_usize; candidates.len()];
		let mut touched: Vec<usize> = Vec::new();
		let mut current_stamp: u32 = 0;

		for (item, wanted) in self.items.iter().zip(item_keywords.iter()) {
			if wanted.is_empty() || candidates.is_empty() {
				results.insert(item.id.clone(), Vec::new());
				continue;
			}

			current_stamp = current_stamp.wrapping_add(1);
			if current_stamp == 0 {
				stamp_for_candidate.fill(0);
				current_stamp = 1;
			}
			touched.clear();

			for word in wanted {
				if let Some(posting) = inverted.get(word.as_str()) {
					for &candidate_index in posting {
						if let (Some(stamp), Some(shared)) = (
							stamp_for_candidate.get_mut(candidate_index),
							shared_for_candidate.get_mut(candidate_index),
						) {
							if *stamp == current_stamp {
								*shared += 1;
							} else {
								*stamp = current_stamp;
								*shared = 1;
								touched.push(candidate_index);
							}
						}
					}
				}
			}

			let mut scored: Vec<(u8, u32, usize)> = Vec::new();
			for &candidate_index in &touched {
				let Some(candidate) = candidates.get(candidate_index) else {
					continue;
				};
				let shared = shared_for_candidate
					.get(candidate_index)
					.copied()
					.unwrap_or(0);
				let union = wanted.len() + candidate.keyword_count - shared;
				if union == 0 {
					continue;
				}
				let percent = u8::try_from(shared * 100 / union).unwrap_or(100);
				if percent >= SIMILARITY_THRESHOLD_PERCENT {
					scored.push((percent, candidate.entry.votes, candidate_index));
				}
			}

			scored.sort_by(|left, right| {
				right
					.0
					.cmp(&left.0)
					.then(right.1.cmp(&left.1))
					.then(left.2.cmp(&right.2))
			});
			scored.truncate(limit);

			let matches = scored
				.into_iter()
				.filter_map(|(percent, _, candidate_index)| {
					candidates.get(candidate_index).map(|candidate| {
						let mut similar = candidate.entry.clone();
						similar.similarity_percent = percent;
						similar
					})
				})
				.collect();
			results.insert(item.id.clone(), matches);
		}

		results
	}

	/// Stores a submission and runs the automated prefix of the pipeline:
	/// screening, triage, then either a follow-up question or open voting.
	/// Quarantined items stop until [`Self::resume_triage`].
	pub fn receive(&mut self, submission: FeedbackSubmission) -> Result<Receipt, ServiceError> {
		submission.validate()?;

		if !self.apps.contains_key(&submission.app_slug) {
			return Err(ServiceError::UnknownApp(submission.app_slug));
		}

		let similar = self.similar(&submission.description, 3);
		// Items are never deleted, so the count names the next one.
		let id = format!("fb-{}", self.items.len() + 1);
		let mut item = FeedbackItem::new(id.clone(), submission, self.rules);

		if let ScreeningVerdict::InjectionSuspected { .. } =
			screen_untrusted(&item.submission.untrusted_text())
		{
			item.apply(Command::Quarantine, &Actor::System)?;
		} else {
			item.apply(Command::StartTriage, &Actor::System)?;
			run_triage(&self.triage, &mut item)?;
		}
		let stage = item.stage;

		self.items.push(item);
		Ok(Receipt { id, stage, similar })
	}

	/// A maintainer vouches for a quarantined item and triage proceeds.
	pub fn resume_triage(&mut self, id: &str, maintainer: &str) -> Result<Stage, ServiceError> {
		self.mutate(id, |item, triage| {
			item.apply(
				Command::StartTriage,
				&Actor::Maintainer(maintainer.to_owned()),
			)?;
			run_triage(triage, item)
		})
	}

	/// Adds a message to the item's thread. When the submitter answers
	/// follow-up questions, triage re-runs with the answer and the item opens
	/// for votes once nothing is missing.
	pub fn reply(
		&mut self,
		id: &str,
		author: &Actor,
		body: &str,
		attachments: Vec<Attachment>,
	) -> Result<Stage, ServiceError> {
		self.mutate(id, |item, triage| {
			item.apply(
				Command::PostMessage {
					body: body.to_owned(),
					attachments,
				},
				author,
			)?;
			let submitter_answered = *author
				== Actor::User(item.submission.submitter.anonymous_id.clone())
				&& item.discussion.last().is_some_and(|message| !message.held);
			if item.stage == Stage::Discussing && submitter_answered {
				let report = triage.triage(&item.submission, &item.visible_discussion());
				let ready = report.questions.is_empty();
				item.apply(Command::CompleteTriage(report), &Actor::Ai)?;
				if ready {
					item.apply(Command::OpenVoting, &Actor::System)?;
				}
			}

			Ok(item.stage)
		})
	}

	/// A maintainer opens voting without waiting for the submitter.
	pub fn open_voting(&mut self, id: &str, maintainer: &str) -> Result<Stage, ServiceError> {
		self.apply(
			id,
			Command::OpenVoting,
			&Actor::Maintainer(maintainer.to_owned()),
		)
	}

	pub fn vote(&mut self, id: &str, voter: &str) -> Result<u32, ServiceError> {
		self.mutate(id, |item, _| {
			item.apply(Command::RecordVote, &Actor::User(voter.to_owned()))?;
			Ok(item.votes.total())
		})
	}

	pub fn retract_vote(&mut self, id: &str, voter: &str) -> Result<u32, ServiceError> {
		self.mutate(id, |item, _| {
			item.apply(Command::RetractVote, &Actor::User(voter.to_owned()))?;
			Ok(item.votes.total())
		})
	}

	pub fn edit_summary(
		&mut self,
		id: &str,
		maintainer: &str,
		summary: &str,
	) -> Result<Stage, ServiceError> {
		self.apply(
			id,
			Command::EditSummary(summary.to_owned()),
			&Actor::Maintainer(maintainer.to_owned()),
		)
	}

	pub fn accept(
		&mut self,
		id: &str,
		decision: MaintainerDecision,
	) -> Result<Stage, ServiceError> {
		let actor = Actor::Maintainer(decision.maintainer.clone());
		self.apply(id, Command::Accept(decision), &actor)
	}

	pub fn decline(
		&mut self,
		id: &str,
		decision: MaintainerDecision,
	) -> Result<Stage, ServiceError> {
		let actor = Actor::Maintainer(decision.maintainer.clone());
		self.apply(id, Command::Decline(decision), &actor)
	}

	pub fn close(&mut self, id: &str, maintainer: &str) -> Result<Stage, ServiceError> {
		self.apply(
			id,
			Command::Close,
			&Actor::Maintainer(maintainer.to_owned()),
		)
	}

	/// Folds `id` into `canonical`: the duplicate closes, and its submitter
	/// and voters become votes and subscribers on the canonical item.
	pub fn mark_duplicate(
		&mut self,
		id: &str,
		canonical: &str,
		maintainer: &str,
	) -> Result<Stage, ServiceError> {
		let target = self
			.item(canonical)
			.ok_or_else(|| ServiceError::NotFound(canonical.to_owned()))?;

		if !target.stage.is_open() || target.duplicate_of.is_some() {
			return Err(ServiceError::InvalidDuplicateTarget(canonical.to_owned()));
		}

		let actor = Actor::Maintainer(maintainer.to_owned());
		let duplicate = self.mutate(id, |item, _| {
			item.apply(
				Command::MarkDuplicate {
					of: canonical.to_owned(),
				},
				&actor,
			)?;
			Ok(item.clone())
		})?;
		self.mutate(canonical, |item, _| {
			item.absorb_duplicate(&duplicate, &actor);
			Ok(())
		})?;
		Ok(duplicate.stage)
	}

	pub fn link_issue(&mut self, id: &str, issue: IssueRef) -> Result<Stage, ServiceError> {
		self.apply(id, Command::LinkIssue(issue), &Actor::System)
	}

	pub fn start_build(&mut self, id: &str) -> Result<Stage, ServiceError> {
		self.apply(id, Command::StartBuild, &Actor::System)
	}

	pub fn open_pull_request(
		&mut self,
		id: &str,
		pull_request: PullRequestRef,
	) -> Result<Stage, ServiceError> {
		self.apply(id, Command::OpenPullRequest(pull_request), &Actor::System)
	}

	/// Handles an opened pull request (the `pull_request` webhook). Each
	/// accepted item it delivers moves to review: items whose issue in the
	/// same repository it closes (`Fixes #12`), and items it names with a
	/// `Feedback-Item:` trailer whose issue lives in that repository. Item ids
	/// are per project and a repository can belong to several projects, so
	/// the issue's repository is what makes a trailer unambiguous. Returns the
	/// advanced item ids.
	pub fn observe_pull_request(
		&mut self,
		pull_request: &PullRequestRef,
		body: &str,
	) -> Result<Vec<String>, ServiceError> {
		let repository = pull_request.repository.as_deref();
		let closes = repository
			.map(|repository| closing_issue_numbers(body, repository))
			.unwrap_or_default();
		let named = feedback_trailers(body);
		let delivered: Vec<(String, Stage)> = self
			.items
			.iter()
			.filter(|item| {
				matches!(item.stage, Stage::Accepted | Stage::Building)
					&& item.issue.as_ref().is_some_and(|issue| {
						issue.is_in(repository)
							&& (closes.contains(&issue.number) || named.contains(&item.id))
					})
			})
			.map(|item| (item.id.clone(), item.stage))
			.collect();

		for (id, stage) in &delivered {
			if *stage == Stage::Accepted {
				self.start_build(id)?;
			}

			self.open_pull_request(id, pull_request.clone())?;
		}

		Ok(delivered.into_iter().map(|(id, _)| id).collect())
	}

	/// Handles a merged pull request (the `pull_request.closed` webhook with
	/// `merged = true`). Returns the item it belonged to, if any.
	pub fn observe_merge(
		&mut self,
		repository: Option<&str>,
		pull_request: u64,
	) -> Result<Option<String>, ServiceError> {
		let Some(id) = self.item_in_review(repository, pull_request, &[Stage::InReview]) else {
			return Ok(None);
		};
		self.apply(&id, Command::MarkMerged, &Actor::System)?;
		Ok(Some(id))
	}

	/// Handles a published release: every item whose pull request the release
	/// contains is marked shipped. Returns the shipped item ids.
	pub fn observe_release(
		&mut self,
		release: &ReleaseObservation,
	) -> Result<Vec<String>, ServiceError> {
		let mut shipped = Vec::new();

		for &number in &release.pull_requests {
			let Some(id) = self.item_in_review(
				release.repository.as_deref(),
				number,
				&[Stage::InReview, Stage::Merged],
			) else {
				continue;
			};
			let link = ReleaseLink {
				version: release.version.clone(),
				notes_url: release.notes_url.clone(),
			};
			self.apply(&id, Command::MarkShipped(link), &Actor::System)?;
			shipped.push(id);
		}

		Ok(shipped)
	}

	/// Handles a release published without a list of pull requests (the
	/// `release.published` webhook): every merged item whose pull request
	/// belongs to `repository` shipped in it. Returns the shipped item ids.
	pub fn ship_merged(
		&mut self,
		repository: Option<&str>,
		release: &ReleaseLink,
	) -> Result<Vec<String>, ServiceError> {
		self.ship_merged_where(release, |pull_request| {
			pull_request.matches(repository, pull_request.number)
		})
	}

	/// Handles a release that names the pull requests it contains: every merged
	/// item whose pull request is one of `numbers` in `repository` shipped in
	/// it. Returns the shipped item ids.
	///
	/// An item whose pull request has no known repository stays merged, because
	/// its number may belong to another repository.
	pub fn ship_merged_pull_requests(
		&mut self,
		repository: &str,
		numbers: &BTreeSet<u64>,
		release: &ReleaseLink,
	) -> Result<Vec<String>, ServiceError> {
		self.ship_merged_where(release, |pull_request| {
			pull_request.repository.is_some()
				&& numbers.contains(&pull_request.number)
				&& pull_request.matches(Some(repository), pull_request.number)
		})
	}

	fn ship_merged_where(
		&mut self,
		release: &ReleaseLink,
		is_released: impl Fn(&PullRequestRef) -> bool,
	) -> Result<Vec<String>, ServiceError> {
		let merged: Vec<String> = self
			.items
			.iter()
			.filter(|item| {
				item.stage == Stage::Merged && item.pull_request.as_ref().is_some_and(&is_released)
			})
			.map(|item| item.id.clone())
			.collect();

		for id in &merged {
			self.apply(id, Command::MarkShipped(release.clone()), &Actor::System)?;
		}

		Ok(merged)
	}

	pub fn issue_draft(&self, id: &str) -> Result<IssueDraft, ServiceError> {
		Ok(handoff::issue_draft(
			self.find(id)?,
			self.policy.visibility,
		)?)
	}

	pub fn build_request(&self, id: &str) -> Result<BuildRequest, ServiceError> {
		Ok(handoff::build_request(self.find(id)?)?)
	}

	pub fn agent_brief(
		&self,
		id: &str,
		target: &ChangesetTarget,
	) -> Result<AgentBrief, ServiceError> {
		Ok(handoff::agent_brief(
			self.find(id)?,
			self.policy.visibility,
			target,
		)?)
	}

	pub fn shared_compute(&self) -> bool {
		self.shared_compute
	}

	/// Minimum score required to accept a feedback item without cloning full state.
	pub fn acceptance_threshold(&self) -> u32 {
		self.rules.acceptance_threshold
	}

	/// Opts the project into, or out of, the shared compute experiment.
	/// Opting out stops every task listing; nothing is withdrawn, so opting
	/// back in lists the unexpired ones again.
	pub fn set_shared_compute(&mut self, enabled: bool) {
		self.shared_compute = enabled;
	}

	/// Every task shared so far, oldest first.
	pub fn tasks(&self) -> &[ContributorTask] {
		&self.tasks
	}

	/// Shares an accepted item as a task pinned to `commit`, and screens it.
	/// A task that fails screening is kept as rejected so the maintainer sees
	/// why, but never lists. Returns the stored task.
	pub fn share_task(
		&mut self,
		item_id: &str,
		commit: &str,
		draft: &TaskDraft,
		maintainer: &str,
		now: i64,
		expires_at: i64,
	) -> Result<ContributorTask, ServiceError> {
		let (repository, issue_number) = self.task_issue(item_id)?;
		let draft = draft.normalized();
		let target = TaskTarget {
			repository,
			commit: commit.trim().to_ascii_lowercase(),
			issue_number,
		};
		let reasons = tasks::screen_task(&target, &draft);

		if reasons.is_empty() && self.open_tasks(now).len() >= tasks::MAX_LISTED_TASKS {
			return Err(TaskError::TooManyListed.into());
		}

		let task = ContributorTask {
			// Tasks are never deleted, so the count names the next one.
			id: format!("task-{}", self.tasks.len() + 1),
			item: item_id.to_owned(),
			target,
			draft,
			shared_by: maintainer.to_owned(),
			created_at: now,
			expires_at,

			status: if reasons.is_empty() {
				TaskStatus::Listed
			} else {
				TaskStatus::Rejected { reasons }
			},
		};
		self.tasks.push(task.clone());
		Ok(task)
	}

	/// The repository a task on `item_id` would run in, when the item can be
	/// shared at all. Callers resolve the commit to pin there before calling
	/// [`Self::share_task`].
	pub fn task_repository(&self, item_id: &str) -> Result<String, ServiceError> {
		self.task_issue(item_id).map(|(repository, _)| repository)
	}

	fn task_issue(&self, item_id: &str) -> Result<(String, u64), ServiceError> {
		if !self.shared_compute {
			return Err(TaskError::NotEnabled.into());
		}

		if self.policy.visibility != RepositoryVisibility::Public {
			return Err(TaskError::PrivateProject.into());
		}

		let item = self.find(item_id)?;

		if item.stage != Stage::Accepted {
			return Err(TaskError::NotAccepted(item.stage).into());
		}

		Ok(item
			.issue
			.as_ref()
			.and_then(|issue| Some((issue.repository.clone()?, issue.number)))
			.ok_or(TaskError::IssueRequired)?)
	}

	/// Takes a task down, listed or rejected.
	pub fn withdraw_task(&mut self, task_id: &str) -> Result<(), ServiceError> {
		let task = self
			.tasks
			.iter_mut()
			.find(|task| task.id == task_id)
			.ok_or_else(|| TaskError::NotFound(task_id.to_owned()))?;

		if task.status == TaskStatus::Withdrawn {
			return Err(TaskError::AlreadyWithdrawn(task_id.to_owned()).into());
		}

		task.status = TaskStatus::Withdrawn;
		Ok(())
	}

	/// The tasks contributors can run at `now`, oldest first. A task lists
	/// while it is unexpired, its item is still accepted, and the project is
	/// public and opted in.
	pub fn open_tasks(&self, now: i64) -> Vec<PublicTask> {
		self.tasks
			.iter()
			.filter(|task| self.is_open(task, now))
			.map(PublicTask::of)
			.collect()
	}

	/// One task a contributor can run at `now`.
	pub fn open_task(&self, task_id: &str, now: i64) -> Option<PublicTask> {
		self.tasks
			.iter()
			.find(|task| task.id == task_id && self.is_open(task, now))
			.map(PublicTask::of)
	}

	fn is_open(&self, task: &ContributorTask, now: i64) -> bool {
		self.shared_compute
			&& self.policy.visibility == RepositoryVisibility::Public
			&& task.status == TaskStatus::Listed
			&& now < task.expires_at
			&& self
				.item(&task.item)
				.is_some_and(|item| item.stage == Stage::Accepted)
	}

	/// The public roadmap and shipped list, plus what was withheld.
	pub fn status_feed(&self) -> FeedRender {
		roadmap::status_feed(&self.items, self.policy, &self.cadence)
	}

	/// The per-item "what happened to my feedback" view for the widget.
	pub fn public_item_update(&self, id: &str) -> Result<OutboundUpdate, ServiceError> {
		Ok(roadmap::public_item_update(self.find(id)?, self.policy)?)
	}

	/// The discussion as other users see it: held messages are left out and
	/// every body is redacted for the portal.
	pub fn public_thread(&self, id: &str) -> Result<Vec<PublicMessage>, ServiceError> {
		let item = self.find(id)?;
		let submitter = Actor::User(item.submission.submitter.anonymous_id.clone());
		Ok(item
			.visible_discussion()
			.into_iter()
			.map(|message| {
				let author = match &message.author {
					author if *author == submitter => PublicAuthor::Submitter,
					Actor::User(_) => PublicAuthor::Community,
					Actor::Maintainer(_) => PublicAuthor::Maintainer,
					Actor::Ai | Actor::System => PublicAuthor::Assistant,
				};

				PublicMessage {
					author,
					body: disclosure::redact(
						&message.body,
						Surface::Portal,
						self.policy.visibility,
					)
					.text,
					attachments: message.attachments.len(),
				}
			})
			.collect())
	}

	/// Notifications queued since the last drain, oldest first.
	pub fn drain_notifications(&mut self) -> Vec<Notification> {
		std::mem::take(&mut self.notifications)
	}

	fn find(&self, id: &str) -> Result<&FeedbackItem, ServiceError> {
		self.item(id)
			.ok_or_else(|| ServiceError::NotFound(id.to_owned()))
	}

	fn item_in_review(
		&self,
		repository: Option<&str>,
		pull_request: u64,
		stages: &[Stage],
	) -> Option<String> {
		self.items
			.iter()
			.find(|item| {
				stages.contains(&item.stage)
					&& item
						.pull_request
						.as_ref()
						.is_some_and(|reference| reference.matches(repository, pull_request))
			})
			.map(|item| item.id.clone())
	}

	fn apply(&mut self, id: &str, command: Command, actor: &Actor) -> Result<Stage, ServiceError> {
		self.mutate(id, |item, _| {
			item.apply(command, actor)?;
			Ok(item.stage)
		})
	}

	/// Runs `change` against one item and notifies its subscribers when the
	/// item's public status line changed.
	///
	/// A notification the gate refuses is not sent: the same item is then
	/// withheld from the feed, which surfaces it to maintainers, and nothing
	/// unscreened reaches users.
	fn mutate<R>(
		&mut self,
		id: &str,
		change: impl FnOnce(&mut FeedbackItem, &T) -> Result<R, ServiceError>,
	) -> Result<R, ServiceError> {
		let item = self
			.items
			.iter_mut()
			.find(|item| item.id == id)
			.ok_or_else(|| ServiceError::NotFound(id.to_owned()))?;
		let before = roadmap::public_status_line(item.stage);
		let result = change(item, &self.triage)?;

		if roadmap::public_status_line(item.stage) != before
			&& let Ok(update) = roadmap::public_item_update(item, self.policy)
		{
			let status = roadmap::public_status(item.stage);
			self.notifications
				.extend(item.subscribers.iter().map(|recipient| {
					Notification {
						recipient: recipient.clone(),
						item_id: item.id.clone(),
						status,
						update: update.clone(),
					}
				}));
		}
		Ok(result)
	}
}

/// Triages a freshly triaging item, then moves it into discussion (when
/// questions remain) or opens voting. Shared by intake and the quarantine
/// resume so both agree on "what happens after triage".
fn run_triage<T: TriageEngine>(triage: &T, item: &mut FeedbackItem) -> Result<Stage, ServiceError> {
	let report = triage.triage(&item.submission, &item.visible_discussion());
	let has_questions = !report.questions.is_empty();
	item.apply(Command::CompleteTriage(report), &Actor::Ai)?;

	if has_questions {
		item.apply(Command::AskUser, &Actor::Ai)?;
	} else {
		item.apply(Command::OpenVoting, &Actor::System)?;
	}

	Ok(item.stage)
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
