//! Read-only lookup of a release cohort's open frozen cut.

use monochange_core::ActiveCutPullRequest;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::render_cohort_template;
use monochange_hosting::cohort::COHORT_META_START;
use monochange_hosting::cohort::parse_cohort_metadata;
use monochange_hosting::cut::CUT_META_END;
use monochange_hosting::cut::CUT_META_START;
use monochange_hosting::cut::CohortCutMetadata;
use monochange_hosting::cut::parse_cohort_cut_metadata_comment;
use regex::Regex;
use serde::Deserialize;

use crate::GitHubExistingPullRequestRepository;
use crate::get_json;
use crate::get_optional_json;
use crate::github_client_from_env;

const PAGE_SIZE: usize = 100;

/// The open pull request of a cohort's frozen cut, with its checked metadata.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ActiveCohortCutPullRequest {
	/// The pull request as GitHub reports it.
	pub pull_request: ActiveCutPullRequest,
	/// Metadata from the pull request body.
	///
	/// See [`find_active_cohort_cut_pull_request`] and
	/// [`find_active_cohort_cut_pull_request_by_number`] for the fields that
	/// were checked against GitHub and the configuration.
	pub metadata: CohortCutMetadata,
}

#[derive(Debug, Deserialize)]
struct OpenPullRequest {
	number: u64,
	state: String,
	title: String,
	body: Option<String>,
	html_url: String,
	head: PullRequestBranch,
	base: PullRequestBranch,
}

#[derive(Debug, Deserialize)]
struct PullRequestBranch {
	#[serde(rename = "ref")]
	name: String,
	sha: String,
	/// `null` for the head of a deleted fork.
	repo: Option<GitHubExistingPullRequestRepository>,
}

impl PullRequestBranch {
	fn is_in(&self, repository: &str) -> bool {
		self.repo
			.as_ref()
			.is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(repository))
	}
}

/// Find the open frozen cut of one release cohort.
///
/// `source` must hold the cohort's effective settings. Every page of open pull
/// requests is read, so a second cut is noticed wherever it is listed. Drafts
/// count as open.
///
/// Only pull requests whose head is in the same repository and is exactly
/// `{branch_prefix}/{cohort}/{name}`, or `{branch_prefix}/{name}` for the
/// `default` cohort, are considered. Forks, other cohorts, and rolling release
/// pull requests are ignored. Rolling pull requests of the `default` cohort have
/// the same kind of head, so there a pull request without cut metadata is
/// ignored unless its branches are those of a cut.
///
/// The returned cut satisfies all of these:
///
/// - Its metadata passes [`parse_cohort_cut_metadata_comment`] with `cohort` as
///   the only accepted owner.
/// - The metadata names the pull request's real head and base, and the
///   configured source branch.
/// - The head is the one that monochange derives from the cut id, or from the
///   template if that has no placeholders.
/// - The frozen base is not the source branch and fits `cut.branch_template`.
///   `{{ cohort }}` and `{{ cut_id }}` must match exactly. The metadata does not
///   record the values of `{{ tag }}`, `{{ version }}`, `{{ major }}`, and
///   `{{ minor }}`, so for those only the form and the text around them are
///   checked.
/// - The recorded commits look like commit SHAs.
///
/// Anyone who can edit the pull request can change its body. The lookup does not
/// check who created the cut, whether `cut_base_commit` exists or is where the
/// frozen base was created, what the branches contain, or `targets` and
/// `release_commit`. Check those with Git before relying on them.
///
/// GitHub has no snapshot of the list. If a pull request is closed while the
/// pages are read, one from the start of the next page can be missed.
///
/// This only sends `GET` requests.
///
/// # Errors
///
/// Returns [`MonochangeError::Diagnostic`] when the cohort has more than one open
/// cut, or when one of its cuts has missing, malformed, or contradicting
/// metadata. This includes a cut that was opened before `branch_template` or the
/// source branch changed. Returns [`MonochangeError::Config`] when
/// `branch_template` has an unsupported placeholder, no GitHub token is
/// available, or a page cannot be read. An error never means that there is no
/// open cut, so do not open one.
pub async fn find_active_cohort_cut_pull_request(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
) -> MonochangeResult<Option<ActiveCohortCutPullRequest>> {
	let template = &source.pull_requests.cut.branch_template;

	// Such a template fits no branch, so a cut without metadata would look like an
	// unrelated pull request.
	if base_template_pattern(template, cohort, "").is_none() {
		return Err(MonochangeError::Config(format!(
			"cut `branch_template` `{template}` of cohort `{cohort}` has an unsupported placeholder"
		)));
	}

	let client = github_client_from_env(source).await?;
	let mut active: Option<ActiveCohortCutPullRequest> = None;
	let mut page = 1_u32;

	loop {
		// Oldest first, so a pull request opened between two requests cannot move
		// others to a page that was already read.
		let path = format!(
			"/repos/{}/{}/pulls?state=open&sort=created&direction=asc&per_page={PAGE_SIZE}&page={page}",
			source.owner, source.repo
		);
		let pulls: Vec<OpenPullRequest> = get_json(&client, &path).await?;
		let has_next_page = pulls.len() >= PAGE_SIZE;

		for pull in pulls {
			let number = pull.number;
			let Some(cut) = read_cohort_cut(source, cohort, &pull).map_err(|reason| {
				MonochangeError::Diagnostic(format!(
					"cannot use pull request #{number} as the release cut of cohort `{cohort}`: {reason}"
				))
			})?
			else {
				continue;
			};

			// Reopening an older pull request can list the same one twice.
			if let Some(other) = &active
				&& other.pull_request.number != number
			{
				return Err(MonochangeError::Diagnostic(format!(
					"cohort `{cohort}` has more than one open release cut: pull requests #{} and #{number}; close all but one",
					other.pull_request.number
				)));
			}

			active = Some(cut);
		}

		if !has_next_page {
			return Ok(active);
		}

		page += 1;
	}
}

/// Read one explicitly numbered open pull request as a configured release
/// cohort's frozen cut.
///
/// `source` identifies the repository and GitHub client. `candidates` pairs
/// each release cohort with its effective settings; every candidate must use
/// the same provider and repository as `source`, and only candidates whose
/// effective `strategy = "cut"` are considered. The pull request's metadata and
/// branches are checked with [`read_cohort_cut`] against each cut candidate,
/// and exactly one match is required.
///
/// This sends one `GET /repos/{owner}/{repo}/pulls/{number}` request, apart
/// from retries, and never writes. It accepts only an open pull request whose
/// head and base are in the configured repository.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] when `number` is zero, no candidate is
/// supplied, a candidate refers to another provider or repository, or GitHub
/// rejects the request. Returns [`MonochangeError::Diagnostic`] when the pull
/// request is missing, closed, from a fork, reports another number, has
/// malformed or conflicting metadata, does not match exactly one configured
/// cut, or the configured cut metadata is invalid. Errors never include the
/// pull request body.
pub async fn find_active_cohort_cut_pull_request_by_number(
	source: &SourceConfiguration,
	number: u64,
	candidates: &[(CohortSelector, SourceConfiguration)],
) -> MonochangeResult<ActiveCohortCutPullRequest> {
	validate_numbered_cut_request(source, number, candidates)?;

	let client = github_client_from_env(source).await?;
	let path = format!("/repos/{}/{}/pulls/{number}", source.owner, source.repo);
	let Some(pull) = get_optional_json::<OpenPullRequest>(&client, &path).await? else {
		return Err(MonochangeError::Diagnostic(format!(
			"pull request #{number} was not found in repository `{}`",
			repository_name(source)
		)));
	};

	validate_numbered_cut_pull_request(source, number, &pull)?;

	let mut matched = None;
	let mut cut_candidate_error = None;
	let mut has_cut_candidate = false;

	for (cohort, candidate_source) in candidates {
		if !candidate_source.pull_requests.strategy.is_cut() {
			continue;
		}

		has_cut_candidate = true;
		match read_cohort_cut(candidate_source, cohort, &pull) {
			Ok(Some(cut)) => {
				if matched.is_some() {
					return Err(MonochangeError::Diagnostic(format!(
						"pull request #{number} matches more than one configured frozen release cut; supplied cohort settings are ambiguous"
					)));
				}
				matched = Some(cut);
			}
			Ok(None) => {}
			Err(reason) => {
				if cut_candidate_error.is_none() {
					cut_candidate_error = Some((cohort.id().to_string(), reason));
				}
			}
		}
	}

	if let Some(cut) = matched {
		return Ok(cut);
	}

	if let Some((cohort, reason)) = cut_candidate_error {
		return Err(MonochangeError::Diagnostic(format!(
			"cannot use pull request #{number} as the release cut of cohort `{cohort}`: {reason}"
		)));
	}

	if !has_cut_candidate {
		return Err(MonochangeError::Config(format!(
			"pull request #{number} cannot be resolved to a release cut because no configured release cohort uses `strategy = \"cut\"`"
		)));
	}

	Err(MonochangeError::Diagnostic(format!(
		"pull request #{number} is not an open frozen release cut of any configured release cohort; check that it is an open cut pull request whose metadata and branches match one cohort"
	)))
}

fn validate_numbered_cut_request(
	source: &SourceConfiguration,
	number: u64,
	candidates: &[(CohortSelector, SourceConfiguration)],
) -> MonochangeResult<()> {
	if number == 0 {
		return Err(MonochangeError::Config(
			"GitHub pull request number must be greater than 0".to_string(),
		));
	}

	if source.provider != SourceProvider::GitHub {
		return Err(MonochangeError::Config(format!(
			"numbered release cut lookup requires the GitHub provider, but the source uses `{}`",
			source.provider
		)));
	}

	if candidates.is_empty() {
		return Err(MonochangeError::Config(format!(
			"cannot look up pull request #{number} as a release cut: no release cohort candidates were supplied"
		)));
	}

	for (cohort, candidate_source) in candidates {
		if candidate_source.provider != source.provider {
			return Err(MonochangeError::Config(format!(
				"release cohort `{cohort}` candidate uses provider `{}`, but the request targets `{}`",
				candidate_source.provider, source.provider
			)));
		}

		if !candidate_source.owner.eq_ignore_ascii_case(&source.owner)
			|| !candidate_source.repo.eq_ignore_ascii_case(&source.repo)
		{
			return Err(MonochangeError::Config(format!(
				"release cohort `{cohort}` candidate targets `{}/{}`, but the request targets `{}`",
				candidate_source.owner,
				candidate_source.repo,
				repository_name(source)
			)));
		}
	}

	Ok(())
}

fn validate_numbered_cut_pull_request(
	source: &SourceConfiguration,
	number: u64,
	pull: &OpenPullRequest,
) -> MonochangeResult<()> {
	if pull.number != number {
		return Err(MonochangeError::Diagnostic(format!(
			"GitHub returned pull request #{} for requested pull request #{number}",
			pull.number
		)));
	}

	if pull.state != "open" {
		return Err(MonochangeError::Diagnostic(format!(
			"pull request #{number} is not open (state `{}`), so it is not an active release cut",
			pull.state
		)));
	}

	let repository = repository_name(source);
	if !pull.base.is_in(&repository) {
		return Err(MonochangeError::Diagnostic(format!(
			"pull request #{number} does not target the configured repository `{repository}`"
		)));
	}

	if !pull.head.is_in(&repository) {
		return Err(MonochangeError::Diagnostic(format!(
			"pull request #{number} head is not in the configured repository `{repository}`; forks are not release cuts"
		)));
	}

	Ok(())
}

fn repository_name(source: &SourceConfiguration) -> String {
	format!("{}/{}", source.owner, source.repo)
}

/// Return the checked cut in `pull`, or `None` when it is not a cut of `cohort`.
///
/// The error is the reason why the cohort's own cut cannot be used.
fn read_cohort_cut(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	pull: &OpenPullRequest,
) -> Result<Option<ActiveCohortCutPullRequest>, String> {
	let settings = &source.pull_requests;
	let head = pull.head.name.as_str();
	let base = pull.base.name.as_str();
	let body = pull.body.clone().unwrap_or_default();

	let is_same_repository = pull
		.base
		.repo
		.as_ref()
		.is_some_and(|repo| pull.head.is_in(&repo.full_name));
	let Some(head_name) = cut_head_name(&settings.branch_prefix, cohort, head) else {
		return Ok(None);
	};

	if pull.state != "open" || !is_same_repository {
		return Ok(None);
	}

	let has_metadata = body.contains(CUT_META_START) || body.contains(CUT_META_END);
	let is_unrelated = if has_metadata {
		is_named_rolling_pull_request(source, cohort, head_name, base, &body)
	} else {
		cohort.is_default() && !is_cut_branch_pair(source, cohort, head_name, head_name, base)
	};

	if is_unrelated {
		return Ok(None);
	}

	// GitHub redirects requests for a renamed repository, so the names can differ
	// even though the pull request is real.
	let repository = format!("{}/{}", source.owner, source.repo);

	if !pull.base.is_in(&repository) {
		return Err(format!(
			"it is not in the configured repository `{repository}`"
		));
	}

	let metadata = parse_cohort_cut_metadata_comment(
		&body,
		&settings.branch_prefix,
		std::slice::from_ref(cohort),
	)
	.map_err(|error| error.to_string())?
	.ok_or("its body has no release cut metadata")?;
	let cut = &metadata.cut;

	for (branch, recorded, actual) in [
		("source branch", &cut.base_branch, settings.base.as_str()),
		("frozen base branch", &cut.cut_base_branch, base),
		("head branch", &cut.head_branch, head),
	] {
		if recorded != actual {
			return Err(format!(
				"its metadata names the {branch} `{recorded}` instead of `{actual}`"
			));
		}
	}

	if !is_cut_branch_pair(source, cohort, &cut.cut_id, head_name, base) {
		return Err(format!(
			"branches `{head}` and `{base}` do not belong to cut `{}` with the cut `branch_template` `{}`",
			cut.cut_id, settings.cut.branch_template
		));
	}

	for commit in std::iter::once(&cut.cut_base_commit).chain(&cut.release_commit) {
		if commit.is_empty() || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
			return Err(format!("its metadata has an invalid commit SHA `{commit}`"));
		}
	}

	Ok(Some(ActiveCohortCutPullRequest {
		pull_request: ActiveCutPullRequest {
			number: pull.number,
			head_branch: pull.head.name.clone(),
			base_branch: pull.base.name.clone(),
			title: pull.title.clone(),
			body,
			url: pull.html_url.clone(),
			head_sha: Some(pull.head.sha.clone()),
		},
		metadata,
	}))
}

/// Return the last segment of `head` when it is directly in the namespace of
/// `cohort`'s cuts.
fn cut_head_name<'a>(
	branch_prefix: &str,
	cohort: &CohortSelector,
	head: &'a str,
) -> Option<&'a str> {
	let name = head
		.strip_prefix(branch_prefix.trim_end_matches('/'))?
		.strip_prefix('/')?;
	let name = match cohort.as_named() {
		Some(id) => name.strip_prefix(id)?.strip_prefix('/')?,
		None => name,
	};

	(!name.is_empty() && !name.contains('/')).then_some(name)
}

/// Whether this is the rolling release pull request of a named cohort, seen from
/// the `default` cohort.
///
/// Its head `{branch_prefix}/{cohort}` looks like a cut of the `default` cohort,
/// and its release notes can quote cut metadata. Heads below a named cohort's
/// branch are never rolling, so a named lookup has no such exception.
fn is_named_rolling_pull_request(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	head_name: &str,
	base: &str,
	body: &str,
) -> bool {
	// With more than one marker, it is unclear which cohort owns the pull request.
	let has_one_marker = body.matches(COHORT_META_START).count() == 1;

	cohort.is_default()
		&& base == source.pull_requests.base
		&& has_one_marker
		&& parse_cohort_metadata(body)
			.and_then(|marker| CohortSelector::named(marker.cohort).ok())
			.is_some_and(|owner| owner.id() == head_name)
}

/// Whether monochange could have named the branches of cut `cut_id` like this.
fn is_cut_branch_pair(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	cut_id: &str,
	head_name: &str,
	base: &str,
) -> bool {
	let settings = &source.pull_requests;
	let template = settings.cut.branch_template.as_str();

	// A template without placeholders also names the default cohort's head.
	let expected_name = if cohort.is_default() && !template.contains("{{") {
		base.rsplit('/').next().unwrap_or(base)
	} else {
		cut_id
	};

	base != settings.base
		&& head_name == expected_name
		&& fits_base_template(template, cohort, cut_id, base)
}

/// Whether `base` can be `template` rendered for cut `cut_id` of `cohort`.
fn fits_base_template(template: &str, cohort: &CohortSelector, cut_id: &str, base: &str) -> bool {
	base_template_pattern(template, cohort, cut_id)
		.and_then(|pattern| Regex::new(&format!(r"\A{pattern}\z")).ok())
		.is_some_and(|pattern| pattern.is_match(base))
}

/// One part of a branch name segment.
enum SegmentPart {
	/// Text that must match exactly.
	Text(String),
	/// Pattern for a value that cut metadata does not record.
	Unknown(String),
}

/// Build the pattern of the branches that `template` can render for `cut_id`.
///
/// Placeholders are read from the template before any value is filled in, so
/// text in the template or the cut id never becomes a wildcard. Returns `None`
/// when the template has a placeholder that cut branches do not support, or a
/// brace that is not part of one.
fn base_template_pattern(template: &str, cohort: &CohortSelector, cut_id: &str) -> Option<String> {
	let template = render_cohort_template(template, cohort.id());
	let mut segments = Vec::new();

	for segment in template.split('/') {
		let mut parts = parse_segment(segment, cut_id)?;

		// Branch names are normalized after the values are filled in. That drops
		// dashes around a segment, and then empty segments.
		if let Some(SegmentPart::Text(text)) = parts.first_mut() {
			*text = text.trim_start_matches('-').to_string();
		}

		if let Some(SegmentPart::Text(text)) = parts.last_mut() {
			*text = text.trim_end_matches('-').to_string();
		}

		let pattern = parts
			.into_iter()
			.map(|part| {
				match part {
					SegmentPart::Text(text) => regex::escape(&text),
					SegmentPart::Unknown(pattern) => pattern,
				}
			})
			.collect::<String>();

		if !pattern.is_empty() {
			segments.push(pattern);
		}
	}

	Some(segments.join("/"))
}

/// Split one template segment at its placeholders, and fill in `cut_id`.
///
/// Consecutive text is merged, so only the first and last part touch the ends of
/// the segment.
fn parse_segment(segment: &str, cut_id: &str) -> Option<Vec<SegmentPart>> {
	let mut parts = Vec::new();
	let mut text = String::new();
	let mut remaining = segment;

	while let Some((literal, rest)) = remaining.split_once("{{") {
		let (placeholder, after) = rest.split_once("}}")?;
		text.push_str(&normalize_literal(literal)?);
		remaining = after;

		// Cut branches support one optional space on both sides.
		let name = placeholder
			.strip_prefix(' ')
			.and_then(|name| name.strip_suffix(' '))
			.unwrap_or(placeholder);
		let pattern = match name {
			"cut_id" => {
				text.push_str(cut_id);
				continue;
			}
			"tag" => "[A-Za-z0-9._/-]+".to_string(),
			// Without a release version, this renders from the cut id.
			"version" => {
				let fallback = regex::escape(cut_id.strip_prefix('v').unwrap_or(cut_id));
				format!("(?:[0-9][A-Za-z0-9._-]*|{fallback})")
			}
			"major" | "minor" => "[0-9]+".to_string(),
			_ => return None,
		};

		parts.push(SegmentPart::Text(std::mem::take(&mut text)));
		parts.push(SegmentPart::Unknown(pattern));
	}

	text.push_str(&normalize_literal(remaining)?);
	parts.push(SegmentPart::Text(text));

	Some(parts)
}

/// Replace the characters that monochange does not use in branch names.
fn normalize_literal(literal: &str) -> Option<String> {
	if literal.contains(['{', '}']) {
		return None;
	}

	let normalized = literal
		.chars()
		.map(|character| {
			if character.is_ascii_alphanumeric() || "._-".contains(character) {
				character
			} else {
				'-'
			}
		})
		.collect();

	Some(normalized)
}

#[cfg(test)]
#[path = "__tests__/cut_tests.rs"]
mod tests;
