//! The public feedback portal for a project: share a bug or idea, vote, answer
//! follow-up questions, and follow what happens.
//!
//! Anyone can read a portal. Sharing, voting, and discussing need a GitHub
//! sign-in, because votes decide what gets built and a browser cookie can be
//! minted again by clearing it. The account becomes a per-project id
//! ([`monochange_app_api::feedback::account_viewer_id`]), so stored feedback
//! never names a GitHub login and ids can't be linked across projects.

#[cfg(test)]
#[path = "__tests__/portal_tests.rs"]
mod tests;

use std::collections::BTreeMap;

use monochange_app_feedback::Notification;
use monochange_app_feedback::OutboundUpdate;
use monochange_app_feedback::PublicMessage;
use monochange_app_feedback::RepositoryVisibility;
use monochange_app_feedback::SimilarItem;
use monochange_app_feedback::Stage;
use monochange_app_feedback::StatusFeed;
use monochange_shared::SessionUser;

use super::Refusal;
use super::feedback::feedback_error;
use super::organizations::ProjectRef;

/// How many updates the "yours" section shows.
const UPDATE_LIMIT: u32 = 20;

/// One of the visitor's own submissions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnItem {
	pub id: String,
	pub stage: Stage,
	pub update: OutboundUpdate,
	/// The assistant's open question, while the item waits for an answer.
	pub question: Option<String>,
}

/// Someone signed in with GitHub, who can share, vote, and discuss.
#[derive(Debug, Clone, Copy)]
pub struct Member<'a> {
	pub user_id: i32,
	pub account: &'a SessionUser,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PortalSnapshot {
	pub organization: String,
	pub project_slug: String,
	pub project_name: String,
	pub description: String,
	pub visibility: RepositoryVisibility,
	pub feed: StatusFeed,
	/// Items the visitor has voted for.
	pub voted: Vec<String>,
	/// Public discussion per listed item, redacted for the portal.
	pub threads: BTreeMap<String, Vec<PublicMessage>>,
	/// Newest first.
	pub own: Vec<OwnItem>,
	/// Newest first.
	pub updates: Vec<Notification>,
	/// Whether the signed-in visitor maintains this project, so the portal can
	/// lead them back to the feedback console.
	pub maintains: bool,
}

pub fn portal_path(organization: &str, project: &str) -> String {
	format!("/p/{organization}/{project}")
}

/// Signs in with GitHub and comes back to the portal at `anchor`.
pub fn portal_sign_in_path(organization: &str, project: &str, anchor: &str) -> String {
	sign_in_returning(&format!("{}#{anchor}", portal_path(organization, project)))
}

/// The navigation's sign-in link from `path`: a portal visitor comes back to
/// the portal, and everyone else goes on to the dashboard.
pub fn navigation_sign_in_path(path: &str) -> String {
	if path.starts_with("/p/") {
		sign_in_returning(path)
	} else {
		"/login".to_owned()
	}
}

fn sign_in_returning(next: &str) -> String {
	format!(
		"/login?next={}",
		monochange_shared::routing::form_urlencoded_component(next)
	)
}

/// The portal of `project`, or `None` for an unknown one.
async fn public_project(
	state: &monochange_app_api::AppState,
	organization: &str,
	project: &str,
) -> Result<Option<monochange_app_api::feedback::PublicProject>, Refusal> {
	monochange_app_api::feedback::public_project(state, organization, project)
		.await
		.map_err(feedback_error)
}

/// The id that stands for `member` in the feedback of `project`.
fn viewer_id(
	state: &monochange_app_api::AppState,
	member: Member<'_>,
	project: &monochange_app_api::feedback::PublicProject,
) -> String {
	monochange_app_api::feedback::account_viewer_id(
		&state.jwt_secret,
		monochange_app_db::projects::GITHUB,
		member.account.github_id,
		project.project.id,
	)
}

/// The project and `member`'s id in it, for anything that writes.
async fn participation(
	state: &monochange_app_api::AppState,
	member: Member<'_>,
	organization: &str,
	project: &str,
) -> Result<(monochange_app_api::feedback::PublicProject, String), Refusal> {
	let public = public_project(state, organization, project)
		.await?
		.ok_or_else(|| Refusal::new("That project doesn't exist."))?;
	let viewer = viewer_id(state, member, &public);

	Ok((public, viewer))
}

/// Everything the portal shows `member`, or a visitor who isn't signed in.
/// `None` for an unknown project.
///
/// # Errors
/// Refuses when the project's feedback can't be read.
pub async fn portal_view(
	state: &monochange_app_api::AppState,
	member: Option<Member<'_>>,
	organization: &str,
	project: &str,
) -> Result<Option<PortalSnapshot>, Refusal> {
	use monochange_app_feedback::Actor;
	use monochange_app_feedback::roadmap;

	let Some(public) = public_project(state, organization, project).await? else {
		return Ok(None);
	};
	let viewer = member.map(|member| viewer_id(state, member, &public));
	let viewer = viewer.as_deref();
	let maintains = match member {
		None => false,
		Some(member) => {
			let at = ProjectRef {
				user_id: member.user_id,
				organization,
				project,
			};

			super::organizations::maintained_project(state, at)
				.await
				.ok()
				.flatten()
				.is_some()
		}
	};
	let feedback = monochange_app_api::feedback::load(state, &public.scope)
		.await
		.map_err(feedback_error)?;
	let service = &feedback.service;
	let mut threads = BTreeMap::new();
	let mut voted = Vec::new();
	let mut own = Vec::new();

	for item in service.items() {
		let mine = viewer == Some(item.submission.submitter.anonymous_id.as_str());

		if roadmap::is_listed(item) || mine {
			threads.insert(
				item.id.clone(),
				service
					.public_thread(&item.id)
					.map_err(|error| Refusal::new(error.to_string()))?,
			);
		}

		if viewer.is_some_and(|viewer| item.votes.has_voted(viewer)) {
			voted.push(item.id.clone());
		}

		if mine {
			let question = (item.stage == Stage::Discussing)
				.then(|| {
					item.visible_discussion()
						.into_iter()
						.rev()
						.find(|message| message.author == Actor::Ai)
						.map(|message| message.body.clone())
				})
				.flatten();

			own.push(OwnItem {
				id: item.id.clone(),
				stage: item.stage,
				update: service
					.public_item_update(&item.id)
					.map_err(|error| Refusal::new(error.to_string()))?,
				question,
			});
		}
	}

	own.reverse();
	let updates = match viewer {
		Some(viewer) => {
			monochange_app_api::feedback::notifications_for(
				state,
				&public.scope,
				viewer,
				UPDATE_LIMIT,
			)
			.await
			.map_err(feedback_error)?
		}
		None => Vec::new(),
	};

	Ok(Some(PortalSnapshot {
		organization: public.organization.clone(),
		project_slug: public.project.slug.clone(),
		project_name: public.project.name.clone(),
		description: public.project.description.clone(),
		visibility: service.policy().visibility,
		feed: service.status_feed().feed,
		voted,
		threads,
		own,
		updates,
		maintains,
	}))
}

/// Shares a bug report or feature request through the portal. Returns the id
/// of the new item.
///
/// # Errors
/// Refuses an unknown project or kind, and a description that is empty or too
/// long.
pub async fn share_feedback(
	state: &monochange_app_api::AppState,
	member: Member<'_>,
	organization: &str,
	project: &str,
	kind: &str,
	description: &str,
) -> Result<String, Refusal> {
	use monochange_app_feedback::FeedbackKind;
	use monochange_app_feedback::FeedbackSubmission;
	use monochange_app_feedback::SubmitterIdentity;

	let (public, viewer) = participation(state, member, organization, project).await?;
	let kind = match kind {
		"bug_report" => FeedbackKind::BugReport,
		"feature_request" => FeedbackKind::FeatureRequest,
		_ => return Err(Refusal::new("Choose a bug or an idea.")),
	};
	let submission = FeedbackSubmission {
		kind,
		description: description.to_owned(),
		page: None,
		attachments: Vec::new(),
		submitter: SubmitterIdentity {
			anonymous_id: viewer,
			email: None,
		},
		app_slug: monochange_app_api::feedback::PORTAL_APP.to_owned(),
	};
	let receipt = monochange_app_api::feedback::update(state, &public.scope, |service| {
		service.receive(submission.clone())
	})
	.await
	.map_err(feedback_error)?;

	Ok(receipt.id)
}

/// Adds `member`'s vote, or takes it back.
///
/// # Errors
/// Refuses an unknown project, and an item that isn't open for votes.
pub async fn portal_vote(
	state: &monochange_app_api::AppState,
	member: Member<'_>,
	organization: &str,
	project: &str,
	item: &str,
	on: bool,
) -> Result<(), Refusal> {
	let (public, viewer) = participation(state, member, organization, project).await?;

	monochange_app_api::feedback::update(state, &public.scope, |service| {
		if on {
			service.vote(item, &viewer)
		} else {
			service.retract_vote(item, &viewer)
		}
		.map(|_| ())
	})
	.await
	.map_err(feedback_error)
}

/// Adds `member`'s message to an item's discussion.
///
/// # Errors
/// Refuses an unknown project, an empty message, and an item that isn't being
/// discussed.
pub async fn portal_reply(
	state: &monochange_app_api::AppState,
	member: Member<'_>,
	organization: &str,
	project: &str,
	item: &str,
	body: &str,
) -> Result<(), Refusal> {
	use monochange_app_feedback::Actor;

	let (public, viewer) = participation(state, member, organization, project).await?;
	let author = Actor::User(viewer);

	monochange_app_api::feedback::update(state, &public.scope, |service| {
		service.reply(item, &author, body, Vec::new()).map(|_| ())
	})
	.await
	.map_err(feedback_error)
}

/// Listed requests that look like `text`, so visitors can vote instead of
/// filing a duplicate.
///
/// # Errors
/// Refuses when the project's feedback can't be read.
pub async fn similar_requests(
	state: &monochange_app_api::AppState,
	organization: &str,
	project: &str,
	text: &str,
) -> Result<Vec<SimilarItem>, Refusal> {
	let Some(public) = public_project(state, organization, project).await? else {
		return Ok(Vec::new());
	};
	let feedback = monochange_app_api::feedback::load(state, &public.scope)
		.await
		.map_err(feedback_error)?;

	Ok(feedback.service.similar(text, 3))
}

/// Renders the editor's preview. Anyone may ask for one, so its text is capped
/// at the longest description the pipeline accepts.
///
/// # Errors
/// Refuses longer text.
pub fn preview_markdown(text: &str) -> Result<String, Refusal> {
	if text.chars().count() > monochange_app_feedback::submission::MAX_DESCRIPTION_CHARS {
		return Err(Refusal::new("That's longer than feedback can be."));
	}

	Ok(crate::markdown::render(text))
}
