//! A project's public feedback portal: share bugs and ideas, vote on the
//! roadmap, answer follow-up questions, and follow what happens to them.

#[cfg(test)]
#[path = "__tests__/portal_tests.rs"]
mod tests;

use leptos::prelude::*;
use leptos_meta::Meta;
use leptos_meta::Title;
use leptos_router::LazyRoute;
use leptos_router::hooks::use_params_map;
use leptos_router::hooks::use_query_map;
use leptos_router::lazy_route;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::PublicAuthor;
use monochange_app_feedback::PublicLink;
use monochange_app_feedback::PublicStatus;
use monochange_app_feedback::RoadmapEntry;
use monochange_app_feedback::ShipWindow;
use monochange_app_feedback::SimilarItem;
use monochange_app_feedback::Stage;
use monochange_projects::components::arrow::ArrowIcon;
use monochange_projects::error::action_error;
use monochange_projects::markdown::MarkdownFormat;
use monochange_projects::markdown::apply_format;
use monochange_projects::server_fns::portal::PortalReply;
use monochange_projects::server_fns::portal::PortalSnapshot;
use monochange_projects::server_fns::portal::PortalVote;
use monochange_projects::server_fns::portal::ShareFeedback;
use monochange_projects::server_fns::portal::portal_sign_in_path;
use monochange_projects::server_fns::portal::portal_view;
use monochange_projects::server_fns::portal::preview_markdown;
use monochange_projects::server_fns::portal::similar_requests;

use crate::pages::organization::Unavailable;

/// Roadmap groups in the same order as the stats above them, each with the
/// line shown while it is empty.
const STATUS_ORDER: [(PublicStatus, &str, &str); 3] = [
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

/// A visitor's own item in the roadmap's words, so one status reads the same
/// everywhere on the portal.
pub fn own_status(body: &str) -> &str {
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

/// Draws every `[redacted]` token as a redaction bar.
pub fn with_redaction_bars(text: &str) -> Vec<AnyView> {
	let mut parts = Vec::new();

	for (index, piece) in text.split("[redacted]").enumerate() {
		if index > 0 {
			parts.push(
				view! { <span class="redaction" title="Hidden from public view">"redacted"</span> }
					.into_any(),
			);
		}

		if !piece.is_empty() {
			parts.push(piece.to_owned().into_any());
		}
	}

	parts
}

fn ship_window(window: &ShipWindow) -> Option<String> {
	match window {
		ShipWindow::Released { version } => Some(format!("Shipped in v{version}")),
		ShipWindow::NextRelease { label } => {
			Some(match label {
				Some(label) => format!("Ships {label}"),
				None => "Ships in the next release".to_owned(),
			})
		}
		ShipWindow::Planned => Some("Planned · no date yet".to_owned()),
		ShipWindow::Unscheduled => None,
	}
}

/// The count read after a group heading: ", 1 item" or ", N items".
fn item_count(count: usize) -> String {
	if count == 1 {
		", 1 item".to_owned()
	} else {
		format!(", {count} items")
	}
}

/// "1 vote" or "N votes".
fn vote_count(votes: u32) -> String {
	if votes == 1 {
		"1 vote".to_owned()
	} else {
		format!("{votes} votes")
	}
}

fn link_label(link: &PublicLink) -> (&'static str, String) {
	match link {
		PublicLink::Issue(url) => ("Issue", url.clone()),
		PublicLink::PullRequest(url) => ("Pull request", url.clone()),
		PublicLink::ReleaseNotes(url) => ("Release notes", url.clone()),
	}
}

/// The class that styles a discussion message by who wrote it.
fn author_class(author: PublicAuthor) -> &'static str {
	match author {
		PublicAuthor::Submitter => "submitter",
		PublicAuthor::Community => "community",
		PublicAuthor::Maintainer => "team",
		PublicAuthor::Assistant => "assistant",
	}
}

fn author_label(author: PublicAuthor) -> &'static str {
	match author {
		PublicAuthor::Submitter => "Reporter",
		PublicAuthor::Community => "Someone else",
		PublicAuthor::Maintainer => "Team",
		PublicAuthor::Assistant => "Team · automated",
	}
}

/// Requests similar to a draft, once it is long enough to compare.
async fn similar_to_draft(
	organization: String,
	project: String,
	text: String,
) -> Result<Vec<SimilarItem>, ServerFnError> {
	if text.trim().chars().count() < 8 {
		return Ok(Vec::new());
	}

	similar_requests(organization, project, text).await
}

/// Points at existing requests a draft resembles, so the visitor can vote
/// instead of filing a duplicate.
#[component]
fn SimilarNotice(matches: Vec<SimilarItem>) -> impl IntoView {
	if matches.is_empty() {
		return ().into_any();
	}

	view! {
		<div class="portal-similar" aria-live="polite">
			<p>"Looks familiar — you can vote for these on the roadmap instead"</p>
			<ul>{matches.into_iter().map(|item| view! { <li><a href=format!("#item-{}", item.id)>{with_redaction_bars(&item.title)}</a><span class="chip">{format!("{} votes", item.votes)}</span></li> }).collect::<Vec<_>>()}</ul>
		</div>
	}
	.into_any()
}

/// The editor's rendered preview, or nothing for an empty draft.
async fn preview_draft(text: Option<String>) -> Result<String, ServerFnError> {
	match text {
		Some(text) if !text.trim().is_empty() => preview_markdown(text).await,
		_ => Ok(String::new()),
	}
}

#[component]
fn PreviewPane(result: Result<String, ServerFnError>) -> impl IntoView {
	match result {
		Ok(html) if !html.is_empty() => {
			view! { <div class="editor-preview book-prose" inner_html=html></div> }.into_any()
		}

		Ok(_) => {
			view! { <p class="editor-preview project-empty">"Nothing to preview yet."</p> }
				.into_any()
		}
		Err(error) => view! { <p class="form-error">{action_error(&error)}</p> }.into_any(),
	}
}

/// Public feedback portal data, split into its own WASM chunk.
#[derive(Clone)]
pub struct PortalRoute {
	share: ServerAction<ShareFeedback>,
	vote: ServerAction<PortalVote>,
	reply: ServerAction<PortalReply>,
	snapshot: Resource<
		Result<Option<PortalSnapshot>, server_fn::ServerFnError>,
		crate::resource_codec::JsonSliceCodec,
	>,
	shared: Memo<Option<String>>,
}

/// A project's public feedback portal, loaded as one lazily split route.
#[lazy_route]
impl LazyRoute for PortalRoute {
	fn data() -> Self {
		let params = use_params_map();
		let query = use_query_map();
		let share = ServerAction::<ShareFeedback>::new();
		let vote = ServerAction::<PortalVote>::new();
		let reply = ServerAction::<PortalReply>::new();
		let key = {
			let (share, vote, reply) = (share, vote, reply);
			move || {
				let params = params.read();
				(
					params.get("organization").unwrap_or_default(),
					params.get("project").unwrap_or_default(),
					share.version().get() + vote.version().get() + reply.version().get(),
				)
			}
		};
		let snapshot = Resource::new_with_options(
			key,
			|(organization, project, _)| portal_view(organization, project),
			true,
		);
		let shared = Memo::new(move |_| query.read().get("shared"));

		Self {
			share,
			vote,
			reply,
			snapshot,
			shared,
		}
	}

	fn view(this: Self) -> AnyView {
		let PortalRoute {
			share,
			vote,
			reply,
			snapshot,
			shared,
		} = this;
		let last = LastReply(RwSignal::new(None));
		// patch-coverage:ignore-start -- action input only changes after a browser submit.
		Effect::new(move |_| {
			if let Some(input) = reply.input().get() {
				last.0.set(Some(input.item));
			}
		});
		// patch-coverage:ignore-end
		provide_context(last);
		view! {
			<Suspense fallback=|| view! { <p class="site-width dashboard-section" role="status">"Loading feedback…"</p> }>
				{move || snapshot.get().map(|result| match result {
					Ok(Some(snapshot)) => view! { <PortalContent snapshot=snapshot share=share vote=vote reply=reply shared=shared.get() /> }.into_any(),
					Ok(None) => view! { <section class="site-width"><Unavailable title="Project not found" message="This feedback portal doesn't exist. Check the link you were given." /></section> }.into_any(),
					Err(_) => view! { <section class="site-width"><Unavailable title="Feedback couldn't be loaded" message="Please reload the page to try again." /></section> }.into_any(),
				})}

			</Suspense>
		}
		.into_any()
	}
}

/// The steps a visitor's own item moves through, in order.
pub(crate) const TRACKER_STEPS: [&str; 5] = [
	"Shared",
	"Under review",
	"Planned",
	"In progress",
	"Shipped",
];

/// How far along the tracker `stage` is, or `None` once the item was
/// declined or closed and will not move again.
pub(crate) fn tracker_step(stage: Stage) -> Option<usize> {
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

/// The class that colours a roadmap group's marker.
fn status_class(status: PublicStatus) -> &'static str {
	match status {
		PublicStatus::InProgress => "in-progress",
		PublicStatus::Planned => "planned",
		PublicStatus::UnderReview => "under-review",
		PublicStatus::Shipped => "shipped",
		PublicStatus::Declined => "declined",
	}
}

fn count(roadmap: &[RoadmapEntry], status: PublicStatus) -> usize {
	roadmap
		.iter()
		.filter(|entry| entry.status == status)
		.count()
}

#[component]
fn GitHubMark() -> impl IntoView {
	view! {
		<svg class="github-mark" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z" /></svg>
	}
}

/// A bug or a lightbulb, matching what was shared.
#[component]
fn KindIcon(kind: FeedbackKind) -> impl IntoView {
	let path = match kind {
		FeedbackKind::BugReport => {
			"M8 9a4 4 0 1 1 8 0v5a4 4 0 0 1-8 0V9Zm4-4V3M9 4l1.5 2M15 4l-1.5 2M4 10h4m8 0h4M4 15h4m8 0h4M12 13v6"
		}
		FeedbackKind::FeatureRequest => {
			"M9 18h6m-5 3h4M12 3a6 6 0 0 0-3.6 10.8c.6.5 1 1.2 1 2V16h5.2v-.2c0-.8.4-1.5 1-2A6 6 0 0 0 12 3Z"
		}
	};

	view! {
		<svg class="kind-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d=path /></svg>
	}
}

/// Asks a signed-out visitor to continue with GitHub, and comes back to
/// `anchor` afterwards. Sign-in lives on the website entry, so the link is a
/// document navigation.
#[component]
fn SignInButton(href: String, #[prop(into)] label: String, class: &'static str) -> impl IntoView {
	view! { <a href=href.clone() target=monochange_shared::routing::cross_surface_target("/p", &href) class=format!("button {class}")><GitHubMark />{label}<ArrowIcon /></a> }
}

#[component]
fn PortalContent(
	snapshot: PortalSnapshot,
	share: ServerAction<ShareFeedback>,
	vote: ServerAction<PortalVote>,
	reply: ServerAction<PortalReply>,
	shared: Option<String>,
) -> impl IntoView {
	let organization = snapshot.organization.clone();
	let project = snapshot.project_slug.clone();
	let signed_in = snapshot.viewer.is_some();
	let sign_in = |anchor: &str| portal_sign_in_path(&organization, &project, anchor);
	let roadmap = snapshot.feed.roadmap.clone();
	let entries_for = |status: PublicStatus| -> Vec<RoadmapEntry> {
		roadmap
			.iter()
			.filter(|entry| entry.status == status)
			.cloned()
			.collect()
	};
	let groups = STATUS_ORDER
		.iter()
		.map(|(status, heading, empty)| (*status, *heading, *empty, entries_for(*status)))
		.collect::<Vec<_>>();
	let declined = entries_for(PublicStatus::Declined);
	let has_roadmap = !roadmap.is_empty();
	let stats = [
		("Under review", count(&roadmap, PublicStatus::UnderReview)),
		("Planned", count(&roadmap, PublicStatus::Planned)),
		("In progress", count(&roadmap, PublicStatus::InProgress)),
		("Shipped", snapshot.feed.shipped.len()),
	];

	let maintains = snapshot.maintains;
	let identity = match snapshot.viewer.clone() {
		Some(viewer) => {
			view! {
				<div class="portal-viewer">
					{match viewer.avatar_url {
						Some(url) => view! { <img src=url alt="" width="32" height="32" /> }.into_any(),
						None => view! { <span class="portal-viewer-initial" aria-hidden="true">{viewer.login.chars().next().map_or('?', |c| c.to_ascii_uppercase())}</span> }.into_any(),
					}}
					<span><b>{format!("@{}", viewer.login)}</b><small class:portal-viewer-role=maintains>{if maintains { view! { "Maintainer" }.into_any() } else { view! { <span class="viewer-note-long">"Your name stays private here"</span><span class="viewer-note-short">"Name kept private"</span> }.into_any() }}</small></span>
				</div>
			}
			.into_any()
		}
		None => ().into_any(),
	};

	let awaiting_answers = snapshot
		.own
		.iter()
		.filter(|own| own.question.is_some())
		.count();
	let layout_class = if awaiting_answers == 0 {
		"site-width portal-layout"
	} else {
		"site-width portal-layout has-question"
	};
	// Items waiting on the visitor's answer lead "Yours"; the rest keep their order.
	let mut own_items = snapshot.own.clone();
	own_items.sort_by_key(|own| own.question.is_none());
	let first_question = own_items
		.iter()
		.find(|own| own.question.is_some())
		.map_or_else(|| "#yours".to_owned(), |own| format!("#yours-{}", own.id));
	let own_ids: std::collections::HashSet<String> =
		own_items.iter().map(|own| own.id.clone()).collect();
	let asked_ids: std::collections::HashSet<String> = own_items
		.iter()
		.filter(|own| own.question.is_some())
		.map(|own| own.id.clone())
		.collect();
	let row = {
		let (organization, project, voted, threads) = (
			organization.clone(),
			project.clone(),
			snapshot.voted.clone(),
			snapshot.threads.clone(),
		);
		move |entry: RoadmapEntry| {
			let asks_you = asked_ids.contains(&entry.id);
			let voted = voted.contains(&entry.id);
			let thread = threads.get(&entry.id).cloned().unwrap_or_default();
			let sign_in = (!signed_in).then(|| {
				portal_sign_in_path(&organization, &project, &format!("item-{}", entry.id))
			});
			view! { <RoadmapRow entry=entry asks_you=asks_you maintains=maintains voted=voted thread=thread organization=organization.clone() project=project.clone() vote=vote reply=reply sign_in=sign_in /> }
		}
	};
	// The newest update for each item, so an item never shows two states.
	let mut seen = std::collections::HashSet::new();
	let updates = snapshot
		.updates
		.iter()
		.filter(|notification| {
			!own_ids.contains(&notification.item_id) && seen.insert(notification.item_id.clone())
		})
		.cloned()
		.collect::<Vec<_>>();

	// The pills follow the page: "Yours" leads both when an answer is owed.
	let yours_leads = awaiting_answers > 0;
	let yours_pill = move || {
		view! {
			<a href="#yours">"Yours"{(awaiting_answers > 0).then(|| view! { <span class="portal-jump-badge">{awaiting_answers}<span class="sr-only">{if awaiting_answers == 1 { ", needs your answer" } else { ", need your answer" }}</span></span> })}</a>
		}
	};
	let maintainer_bar = maintains.then(|| {
		let console = format!("/projects/{organization}/projects/{project}/feedback");
		view! {
			<div class="portal-maintainer-bar">
				<p class="site-width">"You maintain this portal. Visitors don't see this bar." <a href=console.clone() target=monochange_shared::routing::cross_surface_target("/p", &console)>"Open the feedback console"</a></p>
			</div>
		}
	});

	// A reply's outcome shows beside the form that sent it; this slot only
	// catches errors before the browser knows which form that was.
	let last_reply = use_context::<LastReply>();
	// When the visitor owes an answer, "Yours" comes first in reading order too.
	let yours = view! {
		<section id="yours" class="portal-panel portal-yours" aria-labelledby="yours-title">
			<h2 id="yours-title">"Yours"</h2>
			{move || last_reply.is_none_or(|last| last.0.get().is_none()).then(|| reply.value().get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{action_error(&error)}</p> })).flatten()}

			{if !signed_in {
				view! {
					<div class="portal-gate-quiet">
						<p>"Sign in to follow what you share, from the first reply to the release that ships it."</p>
						{let href = sign_in("yours"); view! { <a class="button button-quiet button-compact" href=href.clone() target=monochange_shared::routing::cross_surface_target("/p", &href)>"Continue with GitHub"<span class="sr-only">" to follow what you share"</span></a> }}
					</div>
				}.into_any()
			} else if snapshot.own.is_empty() {
				view! { <p class="project-empty">"What you share appears here, with every update until it ships."</p> }.into_any()
			} else {
				view! {
					<ul class="portal-own-list">
						{own_items.iter().cloned().map(|own| view! { <OwnRow own=own organization=organization.clone() project=project.clone() reply=reply /> }).collect::<Vec<_>>()}
					</ul>
				}.into_any()
			}}
			{(!updates.is_empty()).then(|| view! {
				<div class="portal-group">
					<h3>"Updates on items you follow"</h3>
					<ul class="portal-updates">
						{updates.iter().map(|notification| view! {
							<li><a class="portal-update-title" href=format!("#item-{}", notification.item_id)>{with_redaction_bars(&notification.update.title)}</a><span>{update_line(&notification.update.body)}</span></li>
						}).collect::<Vec<_>>()}
					</ul>
				</div>
			})}

		</section>
	};
	// Shared portal links describe the project, not monochange.
	let page_description = portal_description(&snapshot.project_name, &snapshot.description);
	let (yours_first, yours_last) = if awaiting_answers > 0 {
		(Some(yours), None)
	} else {
		(None, Some(yours))
	};

	view! {
		<Title text=format!("{} feedback — monochange", snapshot.project_name) />
		<Meta name="description" content=page_description.clone() />
		<Meta property="og:description" content=page_description />
		{maintainer_bar}
		<section class="portal-hero">
			<div class="site-width">
				<div class="portal-hero-top">
					<p class="portal-eyebrow">{format!("{organization} · Feedback")}</p>
					{identity}
				</div>
				<h1>{snapshot.project_name.clone()}</h1>
				{(!snapshot.description.is_empty()).then(|| view! { <p class="portal-lede">{snapshot.description.clone()}</p> })}
				<dl class="portal-stats">
					{stats.into_iter().map(|(label, value)| view! { <div><dt>{label}</dt><dd>{value}</dd></div> }).collect::<Vec<_>>()}
				</dl>
				{(awaiting_answers > 0).then(|| view! {
					<a class="portal-hero-banner" href=first_question.clone()>
						<span>{if awaiting_answers == 1 { "The team asked you a question about your feedback.".to_owned() } else { format!("The team asked you {awaiting_answers} questions about your feedback.") }}</span>
						<b>"Answer in Yours"<span aria-hidden="true">" →"</span></b>
					</a>
				})}
				<nav class="portal-jump" aria-label="Sections">{yours_leads.then(yours_pill)}<a href="#share">"Share"</a><a href="#roadmap">"Roadmap"</a>{(!yours_leads).then(yours_pill)}</nav>
			</div>
		</section>
		<div class=layout_class>
			{yours_first}
			<section id="share" class="portal-panel portal-share" aria-labelledby="share-title">
				<h2 id="share-title">"Share a bug or an idea"</h2>
				{shared.map(|id| view! { <p class="portal-thanks" role="status"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m5 12.5 4.5 4.5L19 7.5" /></svg>{format!("Thanks! It's filed as {id}. Follow it under ")}<strong>"Yours"</strong>"."</p> })}

				{if signed_in {
					view! { <ShareForm organization=organization.clone() project=project.clone() share=share maintains=maintains /> }.into_any()
				} else {
					view! {
						<div class="portal-gate">
							<div class="portal-gate-icons" aria-hidden="true"><span><KindIcon kind=FeedbackKind::BugReport /><b>"Something's wrong"</b></span><span><KindIcon kind=FeedbackKind::FeatureRequest /><b>"I have an idea"</b></span></div>
							<p>"Sign in with GitHub to share, vote, and hear about every step until it ships. One account counts once, and your GitHub name isn't shown on this page."</p>
							<SignInButton href=sign_in("share") label="Continue with GitHub" class="button-brand" />
						</div>
					}.into_any()
				}}

			</section>
			<section id="roadmap" class="portal-panel portal-roadmap" aria-labelledby="roadmap-title">
				<div class="portal-panel-head">
					<h2 id="roadmap-title">"Roadmap"</h2>
					{if maintains {
						let console = format!("/projects/{organization}/projects/{project}/feedback");
						view! { <p>"Visitors vote for what they want next, so your counts are read-only. Accept requests in the " <a class="text-link-inline" href=console.clone() target=monochange_shared::routing::cross_surface_target("/p", &console)>"feedback console"</a> "."</p> }.into_any()
					} else {
						view! { <p>"Vote for what you want next. The team decides what to build, and every step shows here."</p> }.into_any()
					}}
				</div>
				{move || vote.value().get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{action_error(&error)}</p> })}

				{if has_roadmap {
					view! {
						<div class="portal-groups">{groups.into_iter().map(|(status, heading, empty, entries)| {
							let rows = entries.iter().cloned().map(&row).collect::<Vec<_>>();
							view! {
								<div class="portal-group" data-status=status_class(status)>
									<h3><span class="portal-dot" aria-hidden="true"></span>{heading}<span class="portal-count" aria-hidden="true">{entries.len()}</span><span class="sr-only">{item_count(entries.len())}</span></h3>
									{if entries.is_empty() {
										view! { <p class="portal-group-empty">{empty}</p> }.into_any()
									} else {
										view! { <ul class="portal-list">{rows}</ul> }.into_any()
									}}
								</div>
							}
						}).collect::<Vec<_>>()}
						</div>
					}.into_any()
				} else {
					view! { <div class="portal-empty"><KindIcon kind=FeedbackKind::FeatureRequest /><p>"Nothing on the roadmap yet. Be the first to share an idea."</p></div> }.into_any()
				}}
				{snapshot.feed.shipped.is_empty().then(|| view! {
					<div class="portal-group" data-status="shipped">
						<h3><span class="portal-dot" aria-hidden="true"></span>"Shipped"<span class="portal-count" aria-hidden="true">"0"</span><span class="sr-only">", 0 items"</span></h3>
						<p class="portal-group-empty">"Nothing has shipped yet."</p>
					</div>
				})}
				{(!snapshot.feed.shipped.is_empty()).then(|| view! {
					<div class="portal-group" data-status="shipped">
						<h3><span class="portal-dot" aria-hidden="true"></span>"Recently shipped"<span class="portal-count" aria-hidden="true">{snapshot.feed.shipped.len()}</span><span class="sr-only">{item_count(snapshot.feed.shipped.len())}</span></h3>
						<ol class="portal-timeline">
							{snapshot.feed.shipped.iter().map(|entry| view! {
								<li>
									<span class="portal-version">{format!("v{}", entry.version)}</span>
									<div><h4>{with_redaction_bars(&entry.title)}</h4><a class="text-link" href=entry.notes_url.clone() rel="noopener noreferrer">"Release notes"<ArrowIcon /></a></div>
								</li>
							}).collect::<Vec<_>>()}
						</ol>
					</div>
				})}
				{(!declined.is_empty()).then(|| view! {
					<details class="portal-group portal-declined" data-status="declined">
						<summary><h3><span class="portal-dot" aria-hidden="true"></span>"Declined"<span class="portal-count" aria-hidden="true">{declined.len()}</span><span class="sr-only">{item_count(declined.len())}</span></h3></summary>
						<ul class="portal-list">{declined.iter().cloned().map(&row).collect::<Vec<_>>()}</ul>
					</details>
				})}

			</section>
			{yours_last}
		</div>
	}
}

#[component]
#[allow(clippy::too_many_arguments)]
fn RoadmapRow(
	entry: RoadmapEntry,
	/// The visitor reported this item and the team is waiting on their answer.
	asks_you: bool,
	/// The visitor maintains this project: they see counts, not vote buttons.
	maintains: bool,
	voted: bool,
	thread: Vec<monochange_app_feedback::PublicMessage>,
	organization: String,
	project: String,
	vote: ServerAction<PortalVote>,
	reply: ServerAction<PortalReply>,
	/// Where a signed-out visitor goes to sign in; `None` once signed in.
	sign_in: Option<String>,
) -> impl IntoView {
	let votable = entry.status != PublicStatus::Declined
		&& !matches!(
			entry.ship_window,
			ShipWindow::NextRelease { .. } | ShipWindow::Released { .. }
		);
	let discussable = entry.status != PublicStatus::Declined;

	let kind = match entry.kind {
		FeedbackKind::BugReport => "Bug",
		FeedbackKind::FeatureRequest => "Idea",
	};

	let chevron = view! { <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 14 6-6 6 6" /></svg> };

	let vote_control = match &sign_in {
		_ if maintains => view! {
			<span class="portal-vote-button portal-vote-count" title="Maintainers don't vote"><span aria-hidden="true">{entry.votes}</span><span class="sr-only">{vote_count(entry.votes)}</span></span>
		}
		.into_any(),
		Some(href) if votable => {
			// The sign-in href leaves the projects entry for the website's
			// /login screen.
			view! {
				<a class="portal-vote-button" href=href.clone() target=monochange_shared::routing::cross_surface_target("/p", href) aria-label=format!("Sign in to vote for {} ({})", entry.title, vote_count(entry.votes))>{chevron}<span>{entry.votes}</span></a>
			}
			.into_any()
		}

		_ => {
			// One name for both vote states: `aria-pressed` says whether the
			// vote is in, so the label never contradicts it.
			let vote_label = if votable {
				format!("Vote for {} ({})", entry.title, vote_count(entry.votes))
			} else {
				format!(
					"Voting closed: {} ({})",
					entry.title,
					vote_count(entry.votes)
				)
			};

			let (organization, project, item) =
				(organization.clone(), project.clone(), entry.id.clone());
			view! {
				<ActionForm action=vote attr:class="portal-vote">
					<input type="hidden" name="organization" value=organization />
					<input type="hidden" name="project" value=project />
					<input type="hidden" name="item" value=item />
					<input type="hidden" name="on" value=(!voted).to_string() />
					<button type="submit" class="portal-vote-button" aria-pressed=voted.to_string() disabled=!votable aria-label=vote_label>{chevron}<span>{entry.votes}</span></button>
				</ActionForm>
			}
			.into_any()
		}
	};

	let anchor = format!("item-{}", entry.id);
	let asked = entry.status_line == "We have a follow-up question";
	let chip = ship_window(&entry.ship_window)
		.map(|label| (label, "committed"))
		.or_else(|| {
			(entry.status == PublicStatus::UnderReview).then(|| {
				match (asked, asks_you) {
					(true, true) => ("Needs your answer".to_owned(), "signal"),
					(true, false) if maintains => ("Waiting on reporter".to_owned(), "signal"),
					(true, false) => ("Waiting for an answer".to_owned(), "signal"),
					_ => ("Open for votes".to_owned(), ""),
				}
			})
		});
	let show_status = !GROUP_STATUS_LINES.contains(&entry.status_line.as_str());
	let body_class = if show_status || !entry.links.is_empty() {
		"portal-card-body"
	} else {
		"portal-card-body no-status"
	};
	let thread_view = (discussable || !thread.is_empty()).then(|| {
		view! { <Thread thread=thread item=entry.id.clone() organization=organization.clone() project=project.clone() reply=reply discussable=discussable sign_in=sign_in.clone() title=entry.title.clone() /> }
	});

	// The title comes first in reading order; the grid places the vote
	// column beside it.
	view! {
		<li class="portal-card" id=anchor>
			<div class=body_class>
				<h4>{with_redaction_bars(&entry.title)}</h4>
				<div class="portal-card-tags">
					<span class="portal-kind-tag"><KindIcon kind=entry.kind /><span class="portal-kind-word">{kind}</span></span>
					{chip.map(|(label, tone)| view! { <span class="portal-ship" data-tone=tone>{label}</span> })}
				</div>
				{show_status.then(|| view! { <p class="portal-card-status">{with_redaction_bars(&entry.status_line)}</p> })}
				{(!entry.links.is_empty()).then(|| view! {
					<div class="portal-links">
						{entry.links.iter().map(|link| { let (label, url) = link_label(link); view! { <a href=url rel="noopener noreferrer">{label}</a> } }).collect::<Vec<_>>()}
					</div>
				})}
				{thread_view}
			</div>
			{vote_control}
		</li>
	}
}

#[component]
fn Thread(
	thread: Vec<monochange_app_feedback::PublicMessage>,
	item: String,
	organization: String,
	project: String,
	reply: ServerAction<PortalReply>,
	discussable: bool,
	sign_in: Option<String>,
	/// The item's public title, read after the link text by screen readers.
	#[prop(optional, into)]
	title: String,
) -> impl IntoView {
	let context = format!(" on {title}");
	// Phones show the count beside the item's tags; the word stays for screen readers.
	let summary = match thread.len() {
		0 => view! { "Start the discussion" }.into_any(),
		1 => view! { "1"<span class="portal-thread-word">" comment"</span> }.into_any(),
		count => {
			view! { {count.to_string()}<span class="portal-thread-word">" comments"</span> }
				.into_any()
		}
	};
	let outcome = reply_outcome(reply, item.clone());
	let open = use_context::<LastReply>()
		.is_some_and(|last| last.0.get_untracked().as_deref() == Some(item.as_str()));
	let composer = discussable.then(|| match sign_in {
		Some(href) => view! { <a class="text-link portal-thread-sign-in" href=href.clone() target=monochange_shared::routing::cross_surface_target("/p", &href)>"Continue with GitHub to join the discussion"<span class="sr-only">{context.clone()}</span></a> }.into_any(),
		None => {
			view! {
				<ActionForm action=reply attr:class="portal-reply">
					<input type="hidden" name="organization" value=organization />
					<input type="hidden" name="project" value=project />
					<input type="hidden" name="item" value=item />
					<label class="field"><span class="sr-only">"Add to the discussion"</span><textarea name="body" rows="2" required placeholder="Add to the discussion"></textarea></label>
					<button type="submit" class="button button-quiet">"Comment"</button>
					<p class="portal-reply-status" role="status">{move || matches!(outcome.get(), Some(Ok(()))).then_some("Comment posted.")}</p>
					{move || outcome.get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{error}</p> })}
				</ActionForm>
			}
			.into_any()
		}
	});

	view! {
		<details class="portal-thread" open=open>
			<summary><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 5h16v11H9l-5 4V5Z" /></svg>{summary}<span class="sr-only">{context}</span></summary>
			<div class="portal-messages">
				{thread.iter().map(|message| view! {
					<div class="portal-message" data-author=author_class(message.author)><b>{author_label(message.author)}</b><p>{with_redaction_bars(&message.body)}</p></div>
				}).collect::<Vec<_>>()}
			</div>
			{composer}
		</details>
	}
}

/// The tracker under one of the visitor's items.
#[component]
fn PortalTracker(stage: Stage) -> impl IntoView {
	let Some(current) = tracker_step(stage) else {
		return view! { <p class="portal-closed">{monochange_app_feedback::roadmap::public_status_line(stage)}</p> }.into_any();
	};

	view! {
		<ol class="portal-tracker" aria-label="Progress">
			{TRACKER_STEPS.iter().enumerate().map(|(index, step)| {
				let progress = match index.cmp(&current) {
					std::cmp::Ordering::Less => "done",
					std::cmp::Ordering::Equal => "current",
					std::cmp::Ordering::Greater => "next",
				};

				view! { <li data-state=progress aria-current=(index == current).then_some("step")><span>{*step}{(index == current).then(|| format!(" · {} of {}", index + 1, TRACKER_STEPS.len()))}</span>{(progress == "done").then(|| view! { <span class="sr-only">" (done)"</span> })}</li> }
			}).collect::<Vec<_>>()}
		</ol>
	}
	.into_any()
}

#[component]
fn OwnRow(
	own: monochange_projects::server_fns::portal::OwnItem,
	organization: String,
	project: String,
	reply: ServerAction<PortalReply>,
) -> impl IntoView {
	let anchor = format!("yours-{}", own.id);
	let awaiting = own.question.is_some();
	let item_id = own.id.clone();
	let outcome = reply_outcome(reply, own.id.clone());
	let question = own.question.clone().map(|question| {
		view! {
			<div class="portal-question"><b>"We have a question"</b><p>{with_redaction_bars(&question)}</p></div>
			<ActionForm action=reply attr:class="portal-reply">
				<input type="hidden" name="organization" value=organization />
				<input type="hidden" name="project" value=project />
				<input type="hidden" name="item" value=item_id />
				<label class="field"><span>"Your answer"</span><textarea name="body" rows="3" required></textarea></label>
				<button type="submit" class="button button-brand">"Answer"</button>
			</ActionForm>
		}
	});
	view! {
		<li class="portal-own" class:awaiting=awaiting id=anchor>
			<div class="portal-own-head">{awaiting.then(|| view! { <span class="portal-needs-you">"Needs your answer"</span> })}</div>
			<h3>{with_redaction_bars(&own.update.title)}</h3>
			<PortalTracker stage=own.stage />
			<p class="portal-reply-status" role="status">{move || matches!(outcome.get(), Some(Ok(()))).then_some("Sent. The team sees it now, and this card follows each step.")}</p>
			{move || outcome.get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{error}</p> })}
			{question}
		</li>
	}
}

#[component]
fn ShareForm(
	organization: String,
	project: String,
	share: ServerAction<ShareFeedback>,
	/// The visitor maintains this project, so their post is filed as a visitor's.
	#[prop(optional)]
	maintains: bool,
) -> impl IntoView {
	let (text, set_text) = signal(String::new());
	let (debounced_text, set_debounced_text) = signal(String::new());
	// patch-coverage:ignore-start -- Debounce timer only runs in a hydrated browser while typing; `similar_to_draft` length gating is covered by unit tests.
	#[cfg(target_arch = "wasm32")]
	{
		let pending = StoredValue::new(None::<TimeoutHandle>);
		Effect::new(move || {
			let current = text.get();
			if let Some(handle) = pending.get_value() {
				handle.clear();
			}
			if current.trim().chars().count() < 8 {
				set_debounced_text.set(String::new());
				return;
			}
			let handle = set_timeout(
				move || set_debounced_text.set(current),
				std::time::Duration::from_millis(300),
			);
			pending.set_value(handle.ok());
		});
		on_cleanup(move || {
			if let Some(handle) = pending.get_value() {
				handle.clear();
			}
		});
	}
	#[cfg(not(target_arch = "wasm32"))]
	let _ = set_debounced_text;
	// patch-coverage:ignore-end
	let similar = {
		let organization = organization.clone();
		let project = project.clone();
		Resource::new(
			move || debounced_text.get(),
			move |text| similar_to_draft(organization.clone(), project.clone(), text),
		)
	};

	let console = format!("/projects/{organization}/projects/{project}/feedback");
	view! {
		<ActionForm action=share attr:class="portal-form">
			<input type="hidden" name="organization" value=organization />
			<input type="hidden" name="project" value=project />
			<fieldset class="portal-kind">
				<legend class="sr-only">"What are you sharing?"</legend>
				<label><input type="radio" name="kind" value="bug_report" checked /><span><KindIcon kind=FeedbackKind::BugReport /><b>"Something's wrong"</b><small>"Report a bug"</small></span></label>
				<label><input type="radio" name="kind" value="feature_request" /><span><KindIcon kind=FeedbackKind::FeatureRequest /><b>"I have an idea"</b><small>"Suggest a feature"</small></span></label>
			</fieldset>
			<MarkdownEditor name="description" label="Tell us more" text=text set_text=set_text />
			<Suspense fallback=|| ()>
				{move || similar.get().and_then(Result::ok).map(|matches| view! { <SimilarNotice matches=matches /> })}
			</Suspense>
			{move || share.value().get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{action_error(&error)}</p> })}
			<div class="portal-form-foot">
				{if maintains {
					view! { <p>"Anything you send here is filed as visitor feedback. Triage it in the " <a class="text-link-inline" href=console.clone() target=monochange_shared::routing::cross_surface_target("/p", &console)>"feedback console"</a> "."</p> }.into_any()
				} else {
					view! { <p>"The team reads everything. You'll see each step under " <strong>"Yours"</strong> "."</p> }.into_any()
				}}
				<button type="submit" class="button button-brand" disabled=move || share.pending().get()>{move || if share.pending().get() { "Sending…" } else { "Send feedback" }}</button>
			</div>
		</ActionForm>
	}
}

/// A Markdown textarea with a formatting toolbar and a preview. The textarea
/// is a normal form field, so the form works before hydration; the toolbar
/// and preview need the page to be interactive. It isn't `required`: while
/// previewing it is hidden, and a hidden required field would block the form
/// silently, so the server's validation message reports an empty one.
#[component]
pub fn MarkdownEditor(
	name: &'static str,
	label: &'static str,
	text: ReadSignal<String>,
	set_text: WriteSignal<String>,
) -> impl IntoView {
	let textarea = NodeRef::<leptos::html::Textarea>::new();
	let (previewing, set_previewing) = signal(false);
	let preview = Resource::new(move || previewing.get().then(|| text.get()), preview_draft);
	// patch-coverage:ignore-start -- Toolbar clicks only run in the browser on a hydrated textarea; the edit itself is `apply_format`, covered by the markdown tests.
	let format = move |format: MarkdownFormat| {
		let Some(element) = textarea.get() else {
			return;
		};
		let start = element.selection_start().ok().flatten().unwrap_or(0);
		let end = element.selection_end().ok().flatten().unwrap_or(start);
		let result = apply_format(&element.value(), start, end, format);
		element.set_value(&result.text);
		set_text.set(result.text);
		let _ = element.focus();
		let _ = element.set_selection_range(result.selection_start, result.selection_end);
	};
	// patch-coverage:ignore-end
	view! {
		<div class="editor">
			<div class="editor-bar">
				<span class="editor-label" id=format!("{name}-label")>{label}</span>
				<div class="editor-tabs" role="group" aria-label="Editor mode">
					<button type="button" aria-pressed=move || (!previewing.get()).to_string() on:click=move |_| set_previewing.set(false)>"Write"</button>
					<button type="button" aria-pressed=move || previewing.get().to_string() on:click=move |_| set_previewing.set(true)>"Preview"</button>
				</div>
			</div>
			<div class="editor-toolbar" role="toolbar" aria-label="Formatting" hidden=move || previewing.get()>
				{MarkdownFormat::TOOLBAR.into_iter().map(|action| view! {
					<button type="button" title=action.label() aria-label=action.label() on:click=move |_| format(action)><svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d=action.icon_path() /></svg></button>
				}).collect::<Vec<_>>()}
			</div>
			<textarea
				node_ref=textarea
				name=name
				rows="7"
				maxlength=monochange_app_feedback::submission::MAX_DESCRIPTION_CHARS
				aria-labelledby=format!("{name}-label")
				placeholder="What happened, or what would you love to see? Markdown works: **bold**, lists, `code`."
				hidden=move || previewing.get()
				on:input=move |event| set_text.set(event_target_value(&event))
			></textarea>
			<Suspense fallback=|| view! { <p class="editor-preview" role="status">"Rendering preview…"</p> }>
				{move || previewing.get().then(|| preview.get().map(|result| view! { <PreviewPane result=result /> }))}
			</Suspense>
		</div>
	}
}

/// The description a shared portal link shows: the project's own
/// description, then what visitors can do there.
fn portal_description(project_name: &str, description: &str) -> String {
	let invitation = format!(
		"Share bugs and ideas with the {project_name} team and follow them until they ship."
	);
	let description = description.trim();
	if description.is_empty() {
		invitation
	} else if description.ends_with(['.', '!', '?']) {
		format!("{project_name} — {description} {invitation}")
	} else {
		format!("{project_name} — {description}. {invitation}")
	}
}

/// The item the visitor last replied to, so that item's own form can say
/// how the reply went after the page refreshes.
#[derive(Clone, Copy)]
struct LastReply(RwSignal<Option<String>>);

/// How the latest reply went, when it was sent from `item`'s forms.
fn reply_outcome(
	reply: ServerAction<PortalReply>,
	item: String,
) -> Signal<Option<Result<(), String>>> {
	let last = use_context::<LastReply>();
	Signal::derive(move || {
		let replied_here = last.is_some_and(|last| last.0.get().as_deref() == Some(item.as_str()));
		if !replied_here {
			return None;
		}
		reply
			.value()
			.get()
			.map(|outcome| outcome.map_err(|error| action_error(&error)))
	})
}
