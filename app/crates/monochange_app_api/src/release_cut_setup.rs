//! High-velocity release cut detection, agent prompt generation, and one-click
//! setup pull requests for `monochange.dev`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use chrono::DateTime;
use monochange_app_db::velocity::VELOCITY_LOOKBACK_SECS;
use monochange_app_db::velocity::detect_high_velocity_burst;
use monochange_app_db::velocity::recent_merged_timestamps;
use monochange_app_db::velocity::recent_merged_timestamps_batch;
use monochange_app_db::velocity::record_merged_pull_requests_batch;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::validate_cohort_id;
use monochange_shared::ReleaseCutSetupResult;
use monochange_shared::ReleaseCutSuggestion;
use serde::Deserialize;
use thiserror::Error;
use toml_edit::Array;
use toml_edit::DocumentMut;
use toml_edit::Item;
use toml_edit::Table;
use toml_edit::TableLike;
use toml_edit::value;

use crate::AppState;
use crate::github_app::GitHubAppError;

/// How long a repository's release-cut detection result (positive or negative)
/// stays cached before re-checking GitHub. New merged-PR webhooks invalidate
/// the affected repository immediately.
const RELEASE_CUT_CACHE_TTL: Duration = Duration::from_secs(5 * 60);

/// Maximum concurrent GitHub API inspections when scanning many repositories
/// for high-velocity merge bursts on `/dashboard`.
const MAX_CONCURRENT_VELOCITY_CHECKS: usize = 8;

/// Cached per-repository release-cut detection outcome.
#[derive(Debug, Clone)]
pub struct CachedReleaseCutSuggestion {
	pub suggestion: Option<ReleaseCutSuggestion>,
	pub expires_at: Instant,
}

/// Shared per-repository cache for release-cut suggestions stored on [`AppState`].
pub type ReleaseCutSuggestionCache = Arc<Mutex<HashMap<i64, CachedReleaseCutSuggestion>>>;

/// Input descriptor for batch release-cut velocity detection.
#[derive(Debug, Clone)]
pub struct ReleaseCutCandidate {
	pub github_repo_id: i64,
	pub github_installation_id: i64,
	pub full_name: String,
}

/// Evict any cached release-cut suggestion for `github_repo_id` (called when a
/// new PR merges or a setup PR is opened).
pub fn invalidate_release_cut_suggestion_cache(state: &AppState, github_repo_id: i64) {
	if let Ok(mut cache) = state.release_cut_suggestion_cache.lock() {
		cache.remove(&github_repo_id);
	}
}

/// Relative path to the frozen release cuts guide in the embedded book.
pub const GUIDE_URL: &str = "/book/guide/16-frozen-release-cuts";

/// A complete release workflow for a repository with release cohorts.
const COHORT_WORKFLOW_URL: &str = "https://github.com/monochange/monochange/blob/main/examples/release-cohorts/.github/workflows/release.yml";

/// Branch name used by the one-click setup pull request action.
pub const SETUP_BRANCH: &str = "monochange/enable-release-cuts";

/// Title for the one-click setup pull request.
pub const SETUP_PR_TITLE: &str =
	"chore(release): adopt frozen release cuts for high-velocity merges";

/// Workflow file path created by the one-click setup pull request.
pub const SETUP_WORKFLOW_PATH: &str = ".github/workflows/release-cut.yml";

/// Errors returned by the one-click release-cut setup flow.
#[derive(Debug, Error)]
pub enum ReleaseCutSetupError {
	#[error("GitHub App is not configured on this deployment")]
	AppUnavailable,
	#[error("invalid repository name `{0}`")]
	InvalidRepository(String),
	#[error("`{0}` already enables `strategy = \"cut\"` in `monochange.toml`")]
	AlreadyEnabled(String),
	#[error("could not update `monochange.toml`: {0}")]
	InvalidConfig(String),
	#[error("GitHub API error: {0}")]
	GitHub(#[from] GitHubAppError),
}

#[derive(Debug, Deserialize)]
struct RepoMeta {
	default_branch: String,
}

#[derive(Debug, Deserialize)]
struct RefObj {
	object: GitObjectRef,
}

#[derive(Debug, Deserialize)]
struct GitObjectRef {
	sha: String,
}

#[derive(Debug, Deserialize)]
struct CommitObj {
	tree: GitObjectRef,
}

#[derive(Debug, Deserialize)]
struct CreatedSha {
	sha: String,
}

#[derive(Debug, Deserialize)]
struct PullSummary {
	number: u64,
	html_url: String,
	#[serde(default)]
	merged_at: Option<String>,
	#[serde(default)]
	head: Option<PullHead>,
}

#[derive(Debug, Deserialize)]
struct PullHead {
	#[serde(rename = "ref", default)]
	ref_name: String,
}

/// Return `true` when `monochange_toml` already configures
/// `[source.pull_requests].strategy = "cut"`.
#[must_use]
pub fn already_uses_release_cuts(monochange_toml: &str) -> bool {
	let Ok(document) = monochange_toml.parse::<DocumentMut>() else {
		return false;
	};
	document
		.get("source")
		.and_then(Item::as_table)
		.and_then(|source| source.get("pull_requests"))
		.and_then(Item::as_table)
		.and_then(|pull_requests| pull_requests.get("strategy"))
		.and_then(Item::as_str)
		.is_some_and(|strategy| strategy.eq_ignore_ascii_case("cut"))
}

/// Patch an existing `monochange.toml` (or generate a starter configuration)
/// to enable sticky frozen release cuts (`strategy = "cut"`) while preserving
/// existing sections, packages, groups, and comments.
pub fn enable_release_cuts_in_monochange_toml(
	existing_toml: Option<&str>,
	owner: &str,
	repo: &str,
	default_branch: &str,
) -> Result<String, String> {
	let mut document = match existing_toml {
		Some(content) => {
			content
				.parse::<DocumentMut>()
				.map_err(|error| format!("parse error: {error}"))?
		}
		None => DocumentMut::new(),
	};

	let source = ensure_table(document.as_table_mut(), "source");
	if !source.contains_key("provider") {
		source["provider"] = value("github");
	}
	if !source.contains_key("owner") {
		source["owner"] = value(owner);
	}
	if !source.contains_key("repo") {
		source["repo"] = value(repo);
	}

	let releases = ensure_table(source, "releases");
	if !releases.contains_key("enabled") {
		releases["enabled"] = value(true);
	}
	ensure_branch_pattern(releases, "release/*");
	if !releases.contains_key("enforce_for_tags") {
		releases["enforce_for_tags"] = value(true);
	}
	if !releases.contains_key("enforce_for_publish") {
		releases["enforce_for_publish"] = value(true);
	}

	let pull_requests = ensure_table(source, "pull_requests");
	if !pull_requests.contains_key("enabled") {
		pull_requests["enabled"] = value(true);
	}
	pull_requests["strategy"] = value("cut");
	if !pull_requests.contains_key("base") {
		pull_requests["base"] = value(default_branch);
	}
	if !pull_requests.contains_key("branch_prefix") {
		pull_requests["branch_prefix"] = value("monochange/release");
	}
	if !pull_requests.contains_key("title") {
		pull_requests["title"] = value("chore(release): prepare release {{ cut_id }}");
	}

	let cut = ensure_table(pull_requests, "cut");
	if !cut.contains_key("branch_template") {
		cut["branch_template"] = value("release/{{ cut_id }}");
	}
	if !cut.contains_key("trigger") {
		cut["trigger"] = value("sticky");
	}
	if !cut.contains_key("source_commit") {
		// The release job is a pending check on the pushed commit, so the CLI's
		// default, `latest_green`, would skip that commit.
		cut["source_commit"] = value("head");
	}
	if !cut.contains_key("refresh_command") {
		cut["refresh_command"] = value("/refresh");
	}
	if !cut.contains_key("status_banner") {
		cut["status_banner"] = value(true);
	}
	if !cut.contains_key("retention") {
		cut["retention"] = value("delete");
	}

	let sync = ensure_table(pull_requests, "sync");
	if !sync.contains_key("mode") {
		sync["mode"] = value("semantic_pr");
	}
	if !sync.contains_key("branch") {
		sync["branch"] = value("monochange/sync-release");
	}
	if !sync.contains_key("title") {
		sync["title"] = value("chore(release): sync {{ cut_id }} to {{ base }}");
	}
	if !sync.contains_key("auto_merge") {
		// GitHub refuses auto-merge unless the repository allows it, and the
		// publish job would fail after the release is out.
		sync["auto_merge"] = value(false);
	}

	let mut rendered = document.to_string();
	if !rendered.ends_with('\n') {
		rendered.push('\n');
	}
	Ok(rendered)
}

/// The release cohorts of `monochange_toml`, `default` first, and whether each
/// one uses `strategy = "cut"`. Empty without `[cohort.*]` tables.
#[must_use]
pub fn release_cohorts(monochange_toml: &str) -> Vec<(String, bool)> {
	monochange_toml
		.parse::<DocumentMut>()
		.map(|document| cohort_strategies(&document))
		.unwrap_or_default()
}

fn cohort_strategies(document: &DocumentMut) -> Vec<(String, bool)> {
	let Some(named) = document
		.get("cohort")
		.and_then(Item::as_table_like)
		.filter(|named| !named.is_empty())
	else {
		return Vec::new();
	};
	let inherited = document
		.get("source")
		.and_then(explicit_strategy)
		.is_some_and(|strategy| strategy == "cut");
	let named = named.iter().map(|(id, cohort)| {
		let cut = explicit_strategy(cohort).map_or(inherited, |strategy| strategy == "cut");

		(id.to_owned(), cut)
	});

	std::iter::once((DEFAULT_COHORT_ID.to_owned(), inherited))
		.chain(named)
		.collect()
}

/// The `pull_requests.strategy` that `owner` sets itself.
fn explicit_strategy(owner: &Item) -> Option<&str> {
	setting(owner, &["pull_requests", "strategy"])?.as_str()
}

fn setting<'a>(owner: &'a Item, path: &[&str]) -> Option<&'a Item> {
	path.iter()
		.try_fold(owner, |item, key| item.as_table_like()?.get(key))
}

/// Enable `strategy = "cut"` for one release cohort of `monochange_toml`, with
/// `source_commit = "head"` and `auto_merge = false` for the sync unless they
/// are set already. The other cohorts release as before.
///
/// # Errors
/// Refuses when `cohort` is missing, unknown, or already uses cuts, and when
/// the configuration can't be patched.
pub fn enable_release_cuts_for_cohort(
	monochange_toml: &str,
	cohort: Option<&str>,
) -> Result<String, String> {
	let mut document = monochange_toml
		.parse::<DocumentMut>()
		.map_err(|error| format!("parse error: {error}"))?;
	let cohorts = cohort_strategies(&document);
	let choices = quoted_ids(cohorts.iter().map(|(id, _)| id));
	let Some(cohort) = cohort else {
		return Err(format!(
			"this repository has release cohorts, so choose the one to switch: {choices}"
		));
	};
	let Some((_, cut)) = cohorts.iter().find(|(id, _)| id == cohort) else {
		return Err(format!(
			"there is no release cohort `{cohort}`; choose one of: {choices}"
		));
	};

	if *cut {
		return Err(format!(
			"the release cohort `{cohort}` already uses `strategy = \"cut\"`"
		));
	}

	let Some(source) = document.get_mut("source") else {
		return Err("a release pull request needs a `[source]` table".to_owned());
	};

	let is_default = cohort == DEFAULT_COHORT_ID;
	let sets_source_commit = setting(source, SOURCE_COMMIT).is_some();

	if is_default {
		pull_requests_table("source", source, None)?.insert("strategy", value("cut"));
		set_missing("source", source, "cut", "source_commit", value("head"))?;
	}

	// The sync belongs to the whole repository. If a cohort uses cuts already,
	// its sync keeps the auto-merge setting that it has.
	if cohorts.iter().all(|(_, cut)| !cut) {
		set_missing("source", source, "sync", "auto_merge", value(false))?;
	}

	let named = document
		.get_mut("cohort")
		.and_then(Item::as_table_like_mut)
		.into_iter()
		.flat_map(TableLike::iter_mut);

	for (id, item) in named {
		if id == cohort {
			pull_requests_table(&id, item, None)?.insert("strategy", value("cut"));

			if !sets_source_commit {
				set_missing(&id, item, "cut", "source_commit", value("head"))?;
			}
		} else if is_default && explicit_strategy(item).is_none() {
			// It inherited the strategy that `[source.pull_requests]` just changed.
			pull_requests_table(&id, item, None)?.insert("strategy", value("rolling"));
		} else if is_default && !sets_source_commit && explicit_strategy(item) == Some("cut") {
			// It inherited the CLI's default, which `[source.pull_requests.cut]` now changes.
			set_missing(&id, item, "cut", "source_commit", value(LATEST_GREEN))?;
		}
	}

	Ok(document.to_string())
}

const LATEST_GREEN: &str = "latest_green";

/// Where `[source]` or a cohort sets the commit that its cuts start at.
const SOURCE_COMMIT: &[&str] = &["pull_requests", "cut", "source_commit"];

/// Set `[<id>.pull_requests.<section>].<key>` unless it is set already.
fn set_missing(
	id: &str,
	owner: &mut Item,
	section: &str,
	key: &str,
	setting: Item,
) -> Result<(), String> {
	let section = pull_requests_table(id, owner, Some(section))?;

	if !section.contains_key(key) {
		section.insert(key, setting);
	}

	Ok(())
}

/// The `pull_requests` table of `owner`, or one `section` of it. Creates the
/// tables that are missing.
fn pull_requests_table<'a>(
	id: &str,
	owner: &'a mut Item,
	section: Option<&str>,
) -> Result<&'a mut dyn TableLike, String> {
	let mut item = owner;
	let mut parent = id;

	for key in std::iter::once("pull_requests").chain(section) {
		let table = item
			.as_table_like_mut()
			.ok_or_else(|| format!("`{parent}` isn't a table"))?;

		if !table.contains_key(key) {
			let mut missing = Table::new();
			// Without settings of its own, it doesn't need a header.
			missing.set_implicit(true);
			table.insert(key, Item::Table(missing));
		}

		item = table
			.get_mut(key)
			.unwrap_or_else(|| unreachable!("table was just inserted"));
		parent = key;
	}

	item.as_table_like_mut()
		.ok_or_else(|| format!("`{parent}` isn't a table in `{id}`"))
}

fn quoted_ids<'a>(ids: impl Iterator<Item = &'a String>) -> String {
	ids.map(|id| format!("`{id}`"))
		.collect::<Vec<_>>()
		.join(", ")
}

fn ensure_table<'a>(parent: &'a mut Table, key: &str) -> &'a mut Table {
	if !parent.get(key).is_some_and(Item::is_table) {
		// An inline table becomes a `[table]` with the same settings.
		let mut table = parent
			.remove(key)
			.and_then(|item| item.into_table().ok())
			.unwrap_or_default();
		table.set_implicit(false);
		parent.insert(key, Item::Table(table));
	}
	parent
		.get_mut(key)
		.and_then(Item::as_table_mut)
		.unwrap_or_else(|| unreachable!("table was just inserted"))
}

fn ensure_branch_pattern(releases: &mut Table, pattern: &str) {
	if let Some(existing) = releases.get_mut("branches").and_then(Item::as_array_mut) {
		let has_pattern = existing.iter().any(|entry| entry.as_str() == Some(pattern));
		if !has_pattern {
			existing.push(pattern);
		}
		return;
	}
	let mut array = Array::new();
	array.push(pattern);
	releases["branches"] = value(array);
}

/// Render a ready-to-commit GitHub Actions workflow for a repository without
/// release cohorts. It cuts from `default_branch`, cuts again on `/refresh`,
/// publishes from `release/**`, and syncs the release back.
///
/// `examples/frozen-release-cuts` contains the same workflow for `main`.
#[must_use]
pub fn render_release_cut_workflow_yaml(default_branch: &str) -> String {
	// Git allows these characters in a branch name, but they mean something in a
	// YAML string, in a branch filter, or in a string of an expression.
	let checkout_ref = default_branch.replace('"', r#"\""#);
	let branch_filter = checkout_ref.replace('+', r"\\+").replace('!', r"\\!");
	let expression = default_branch.replace('\'', "''");

	format!(
		r#"name: release cuts

on:
  push:
    branches: ["{branch_filter}", "release/**"]
  issue_comment:
    types: [created]
  workflow_dispatch:
    inputs:
      refresh:
        description: Re-cut the open release
        type: boolean
        default: false
      from:
        description: Optional commit or ref to cut from
        type: string
        default: ""

permissions: {{}}

# A maintainer has to approve the checks of a pull request that `github.token`
# opens. To run them right away, save a GitHub App or personal access token as the
# MONOCHANGE_GITHUB_TOKEN secret.
jobs:
  # Open a cut, update the banner of the open one, or re-cut it on `/refresh`.
  cut:
    if: >-
      (github.event_name == 'push' && github.ref == 'refs/heads/{expression}') ||
      github.event_name == 'workflow_dispatch' ||
      (github.event_name == 'issue_comment' &&
        github.event.issue.pull_request &&
        github.event.issue.state == 'open' &&
        github.event.comment.body == '/refresh')
    runs-on: ubuntu-latest
    concurrency:
      # Shared with `publish`: until a merged cut is tagged, a new cut can overwrite
      # it. `queue: max` keeps every waiting job instead of only the newest.
      group: release
      queue: max
    permissions:
      contents: write
      issues: write # creates missing labels
      pull-requests: write
    steps:
      - uses: actions/checkout@v5
        with:
          ref: "{checkout_ref}"
          fetch-depth: 0
          token: ${{{{ secrets.MONOCHANGE_GITHUB_TOKEN || github.token }}}}
      - uses: monochange/actions@v0
        with:
          name: release-pr
          github-token: ${{{{ secrets.MONOCHANGE_GITHUB_TOKEN || github.token }}}}
          refresh: ${{{{ inputs.refresh || false }}}} # a `/refresh` comment always re-cuts
          from: ${{{{ inputs.from }}}}
          minimum-reviewer-permission: write

  # Tag and publish a merged cut, copy it back to `{default_branch}`, and open the next one.
  publish:
    # Skip the push that creates a release branch and the one that deletes it.
    if: >-
      github.event_name == 'push' &&
      startsWith(github.ref, 'refs/heads/release/') &&
      !github.event.created &&
      !github.event.deleted
    runs-on: ubuntu-latest
    concurrency:
      group: release
      queue: max
    permissions:
      contents: write
      issues: write
      pull-requests: write
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
          token: ${{{{ secrets.MONOCHANGE_GITHUB_TOKEN || github.token }}}}
      - name: find the merged release
        id: release
        run: |
          set -euo pipefail
          # `/refresh` also moves the release branch, but adds no release record.
          for record in $(git diff-tree --no-commit-id --name-only -r --diff-filter=A HEAD^1 HEAD -- '.monochange/releases/*/release.json'); do
            if jq -e 'has("synced_from_commit") | not' "$record" >/dev/null; then
              echo "released=true" >> "$GITHUB_OUTPUT"
            fi
          done
      - if: steps.release.outputs.released
        uses: monochange/actions@v0
        with:
          name: post-merge-release
          github-token: ${{{{ secrets.MONOCHANGE_GITHUB_TOKEN || github.token }}}}
          # This creates the tags and the GitHub release. To publish to package
          # registries too, set `publish-packages: true` and set up their credentials.
          sync-release: true
          open-next-cut: true
"#
	)
}

/// Build a self-contained prompt that developers can copy and paste into their
/// coding agent to migrate `full_name` onto frozen release cuts.
#[must_use]
pub fn build_release_cut_agent_prompt(
	full_name: &str,
	burst_summary: &str,
	default_branch: &str,
) -> String {
	let (owner, repo) = full_name.split_once('/').unwrap_or((full_name, full_name));
	let workflow = render_release_cut_workflow_yaml(default_branch);

	format!(
		r#"Switch `{full_name}` from rolling release PRs to monochange's frozen release cut workflow (`strategy = "cut"`).

Why: monochange.dev observed high merge velocity on `{default_branch}` ({burst_summary}). With rolling release PRs, frequent merges onto `{default_branch}` overwrite the release PR head, restart CI, and block fast-forward merges before CI completes.

Please make the following changes in this repository:

1. Update `monochange.toml` so releases cut from a frozen commit onto `release/{{{{ cut_id }}}}`, stay frozen while open (only updating a status banner on subsequent pushes to `{default_branch}`), support `/refresh` comments, and sync cleanly back to `{default_branch}` after publish:

```toml
[source]
provider = "github"
owner = "{owner}"
repo = "{repo}"

[source.releases]
enabled = true
branches = ["release/*"]
enforce_for_tags = true
enforce_for_publish = true

[source.pull_requests]
enabled = true
strategy = "cut"
base = "{default_branch}"
branch_prefix = "monochange/release"
title = "chore(release): prepare release {{{{ cut_id }}}}"

[source.pull_requests.cut]
branch_template = "release/{{{{ cut_id }}}}"
trigger = "sticky"
source_commit = "head" # "latest_green" skips the pushed commit, because the release job is a pending check on it
refresh_command = "/refresh"
status_banner = true
retention = "delete"

[source.pull_requests.sync]
mode = "semantic_pr" # Or "merge_pr" to put tags in `git log {default_branch}`, or "bookkeeping_only" with `[defaults].version_source = "tag"`
branch = "monochange/sync-release"
title = "chore(release): sync {{{{ cut_id }}}} to {{{{ base }}}}"
auto_merge = false # GitHub only accepts `true` if the repository allows auto-merge
```

2. Add `.github/workflows/release-cut.yml` with the workflow below. Remove the workflow that opens the rolling release PR, and keep every other job. `release-pr` prepares, commits, and opens the cut, and `post-merge-release` tags it, creates the GitHub release, syncs it to `{default_branch}`, and opens the next cut.
   - If this repository publishes packages with monochange, set `publish-packages: true` on the `post-merge-release` step, and give the job what the registries need, such as `id-token: write` for trusted publishing.
   - Keep both jobs in the same concurrency group. Otherwise a new cut can overwrite a merged one before it is tagged.

```yaml
{workflow}```

3. Keep existing package/group definitions, publish steps, and lockfile commands intact.
4. Run `monochange step validate` and `monochange preview --diff` to confirm that the configuration is valid and the release looks right.

Reference guide: https://monochange.dev{GUIDE_URL}
"#
	)
}

/// The prompt for a repository with release cohorts. It leaves the choice of
/// the cohort to the agent, which can see the paths that each merge changed.
fn build_cohort_release_cut_agent_prompt(
	full_name: &str,
	burst_summary: &str,
	default_branch: &str,
	cohorts: &[String],
) -> String {
	let choices = quoted_ids(cohorts.iter());
	format!(
		r#"Switch the busy release cohort of `{full_name}` from rolling release PRs to monochange's frozen release cut workflow (`strategy = "cut"`).

Why: monochange.dev observed high merge velocity on `{default_branch}` ({burst_summary}). It counts merges for the whole repository, so it can't tell which release cohort they belong to. The cohorts are {choices}.

1. Compare the paths that the recent merges changed with the members of each cohort. Pick the one cohort that most merges belong to, and stop if none stands out.
2. Change only that cohort in `monochange.toml`:
   - For a named cohort, set `strategy = "cut"` in `[cohort.<id>.pull_requests]`. Don't change `[source.pull_requests]`, because the other cohorts inherit from it.
   - For `default`, set `strategy = "cut"` in `[source.pull_requests]`, and set `strategy = "rolling"` in `[cohort.<id>.pull_requests]` for each cohort without a strategy of its own.
   - Set `source_commit = "head"` in the `cut` table next to that `strategy`. The default, `latest_green`, skips the pushed commit, because the release job is a pending check on it.
   - Set `auto_merge = false` in `[source.pull_requests.sync]`, unless the repository allows auto-merge. Otherwise publishing fails after the release is out.
3. Allow the cohort's cut branches in `[source.releases].branches`, and keep the branches that are already there.
4. Update the release workflows, and leave the jobs of the other cohorts as they are. {COHORT_WORKFLOW_URL} already handles frozen and rolling cohorts. In a different workflow:
   - Run it on pushes to the cohort's cut branches: `release/<id>/**` for a named cohort, or `release/*` for `default`. In a GitHub Actions filter, `*` stops at a slash.
   - Cut with `--cohort <id>`, or with `cohort: <id>` for the `release-pr` and `post-merge-release` variants of `monochange/actions`. Those use the monochange on `PATH`, so install a version with release cohorts first.
   - Skip the push that creates a cut branch and the one that deletes it, and publish only if the pushed commit adds a release record without `synced_from_commit`.
   - Give the jobs that cut and publish this cohort the concurrency group `release-<id>` with `queue: max`. Otherwise a new cut can overwrite a merged one before it is tagged.
5. If the cohort has an open rolling release PR, tell me to merge or close it and to delete its branch before this change is merged. Git can't store `<branch_prefix>/<id>` next to `<branch_prefix>/<id>/<cut_id>`.
6. Run `monochange step validate` and `monochange cohorts list`, and check that only this cohort uses `cut`. If monochange can't parse `[cohort]`, stop and update it first. Versions 0.27.0 and earlier don't support cohorts.

Reference guide: https://monochange.dev{GUIDE_URL}
"#
	)
}

enum CacheLookup {
	Hit(Option<ReleaseCutSuggestion>),
	Miss,
}

/// Evaluate whether `full_name` crossed the high-velocity merge threshold in
/// the last 24 hours and is not yet using `strategy = "cut"`.
pub async fn detect_repository_release_cut_suggestion(
	state: &AppState,
	github_repo_id: i64,
	github_installation_id: i64,
	full_name: &str,
	now_unix: i64,
) -> Option<ReleaseCutSuggestion> {
	if let CacheLookup::Hit(cached) = cached_release_cut_suggestion(state, github_repo_id) {
		return cached;
	}

	let since_unix = now_unix.saturating_sub(VELOCITY_LOOKBACK_SECS);
	let timestamps = recent_merged_timestamps(&state.db, github_repo_id, since_unix)
		.await
		.unwrap_or_default();

	detect_repository_release_cut_suggestion_with_timestamps(
		state,
		github_repo_id,
		github_installation_id,
		full_name,
		now_unix,
		timestamps,
	)
	.await
}

/// Evaluate many connected repositories for high-velocity release-cut
/// suggestions using the in-memory cooldown cache, one batched `SQLite` query
/// for local merge timestamps, and bounded concurrent GitHub API inspections.
pub async fn detect_repositories_release_cut_suggestions(
	state: &AppState,
	candidates: &[ReleaseCutCandidate],
	now_unix: i64,
) -> Vec<ReleaseCutSuggestion> {
	if candidates.is_empty() {
		return Vec::new();
	}

	let mut suggestions = Vec::new();
	let mut uncached = Vec::new();
	for candidate in candidates {
		match cached_release_cut_suggestion(state, candidate.github_repo_id) {
			CacheLookup::Hit(Some(suggestion)) => suggestions.push(suggestion),
			CacheLookup::Hit(None) => {}
			CacheLookup::Miss => uncached.push(candidate.clone()),
		}
	}

	if uncached.is_empty() {
		return suggestions;
	}

	let since_unix = now_unix.saturating_sub(VELOCITY_LOOKBACK_SECS);
	let repo_ids: Vec<i64> = uncached
		.iter()
		.map(|candidate| candidate.github_repo_id)
		.collect();
	let mut timestamps_by_repo = recent_merged_timestamps_batch(&state.db, &repo_ids, since_unix)
		.await
		.unwrap_or_default();

	let semaphore = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_VELOCITY_CHECKS));
	let mut join_set = tokio::task::JoinSet::new();

	for candidate in uncached {
		let state = state.clone();
		let semaphore = Arc::clone(&semaphore);
		let timestamps = timestamps_by_repo
			.remove(&candidate.github_repo_id)
			.unwrap_or_default();
		join_set.spawn(async move {
			let Ok(_permit) = semaphore.acquire_owned().await else {
				return None;
			};
			detect_repository_release_cut_suggestion_with_timestamps(
				&state,
				candidate.github_repo_id,
				candidate.github_installation_id,
				&candidate.full_name,
				now_unix,
				timestamps,
			)
			.await
		});
	}

	while let Some(joined) = join_set.join_next().await {
		if let Ok(Some(suggestion)) = joined {
			suggestions.push(suggestion);
		}
	}

	suggestions
}

fn cached_release_cut_suggestion(state: &AppState, github_repo_id: i64) -> CacheLookup {
	let now_instant = Instant::now();
	let Ok(guard) = state.release_cut_suggestion_cache.lock() else {
		return CacheLookup::Miss;
	};
	let Some(entry) = guard.get(&github_repo_id) else {
		return CacheLookup::Miss;
	};
	if now_instant < entry.expires_at {
		CacheLookup::Hit(entry.suggestion.clone())
	} else {
		CacheLookup::Miss
	}
}

fn store_release_cut_suggestion_cache(
	state: &AppState,
	github_repo_id: i64,
	suggestion: Option<ReleaseCutSuggestion>,
) {
	if let Ok(mut guard) = state.release_cut_suggestion_cache.lock() {
		guard.insert(
			github_repo_id,
			CachedReleaseCutSuggestion {
				suggestion,
				expires_at: Instant::now() + RELEASE_CUT_CACHE_TTL,
			},
		);
	}
}

async fn detect_repository_release_cut_suggestion_with_timestamps(
	state: &AppState,
	github_repo_id: i64,
	github_installation_id: i64,
	full_name: &str,
	now_unix: i64,
	mut timestamps: Vec<i64>,
) -> Option<ReleaseCutSuggestion> {
	let since_unix = now_unix.saturating_sub(VELOCITY_LOOKBACK_SECS);
	let mut burst = detect_high_velocity_burst(&timestamps, now_unix);
	let mut default_branch = "main".to_owned();
	let mut default_branch_fetched = false;
	let mut cached_token: Option<String> = None;

	// If local webhook rows don't show a burst yet and GitHub App credentials are
	// available, inspect recent merged PRs from GitHub and persist them locally
	// in a single SQLite transaction.
	if burst.is_none()
		&& let Some(app) = state.github_app.as_ref()
		&& let Ok(token) = app
			.installation_token(&state.http, github_installation_id)
			.await
	{
		if let Ok(branch) =
			fetch_default_branch(&state.http, &state.github_api_origin, &token, full_name).await
		{
			default_branch = branch;
			default_branch_fetched = true;
		}
		if let Ok(github_merges) = recent_merged_prs_from_github(
			&state.http,
			&state.github_api_origin,
			&token,
			full_name,
			&default_branch,
			since_unix,
		)
		.await && !github_merges.is_empty()
		{
			let _ = record_merged_pull_requests_batch(
				&state.db,
				github_repo_id,
				&default_branch,
				&github_merges,
			)
			.await;
			timestamps.extend(github_merges.into_iter().map(|(_, merged_at)| merged_at));
			burst = detect_high_velocity_burst(&timestamps, now_unix);
		}
		cached_token = Some(token);
	}

	let Some(burst) = burst else {
		store_release_cut_suggestion_cache(state, github_repo_id, None);
		return None;
	};

	// Skip repositories that already adopted `strategy = "cut"` in `monochange.toml`.
	// One cohort is enough: the merges may all belong to it.
	let mut cohorts = Vec::new();
	if let Some(app) = state.github_app.as_ref() {
		let token = match cached_token {
			Some(token) => Some(token),
			None => {
				app.installation_token(&state.http, github_installation_id)
					.await
					.ok()
			}
		};
		if let Some(token) = token {
			if !default_branch_fetched
				&& let Ok(branch) =
					fetch_default_branch(&state.http, &state.github_api_origin, &token, full_name)
						.await
			{
				default_branch = branch;
			}
			if let Ok(Some(config)) = read_repository_file(
				&state.http,
				&state.github_api_origin,
				&token,
				full_name,
				"monochange.toml",
				&default_branch,
			)
			.await
			{
				let strategies = release_cohorts(&config);

				if already_uses_release_cuts(&config) || strategies.iter().any(|(_, cut)| *cut) {
					store_release_cut_suggestion_cache(state, github_repo_id, None);
					return None;
				}

				cohorts = strategies.into_iter().map(|(id, _)| id).collect();
			}
		}
	}

	let burst_summary = burst.format_summary();
	let agent_prompt = if cohorts.is_empty() {
		build_release_cut_agent_prompt(full_name, &burst_summary, &default_branch)
	} else {
		build_cohort_release_cut_agent_prompt(full_name, &burst_summary, &default_branch, &cohorts)
	};

	let suggestion = ReleaseCutSuggestion {
		repository: full_name.to_owned(),
		peak_prs_in_hour: burst.peak_prs_in_hour,
		merged_prs_24h: burst.merged_prs_24h,
		burst_summary,
		guide_url: GUIDE_URL.to_owned(),
		agent_prompt,
		cohorts,
	};
	store_release_cut_suggestion_cache(state, github_repo_id, Some(suggestion.clone()));
	Some(suggestion)
}

/// The branch and title of a setup pull request.
struct SetupPullRequest {
	branch: String,
	title: String,
}

impl SetupPullRequest {
	/// Each cohort has a branch of its own, so that setting up one doesn't
	/// overwrite the open pull request of another.
	fn new(cohort: Option<&str>) -> Self {
		let Some(cohort) = cohort else {
			return Self {
				branch: SETUP_BRANCH.to_owned(),
				title: SETUP_PR_TITLE.to_owned(),
			};
		};

		Self {
			branch: format!("{SETUP_BRANCH}-{cohort}"),
			title: format!("chore(release): adopt frozen release cuts for the {cohort} cohort"),
		}
	}
}

/// Open (or update) a pull request enabling `strategy = "cut"` on `full_name`.
/// A repository with release cohorts switches only `cohort`, on a branch of its
/// own, and keeps its workflows.
pub async fn open_release_cut_setup_pull_request(
	state: &AppState,
	github_installation_id: i64,
	full_name: &str,
	cohort: Option<&str>,
) -> Result<ReleaseCutSetupResult, ReleaseCutSetupError> {
	let Some(app) = state.github_app.as_ref() else {
		return Err(ReleaseCutSetupError::AppUnavailable);
	};
	let Some((owner, repo)) = full_name.split_once('/') else {
		return Err(ReleaseCutSetupError::InvalidRepository(
			full_name.to_owned(),
		));
	};
	if owner.is_empty() || repo.is_empty() || repo.contains('/') {
		return Err(ReleaseCutSetupError::InvalidRepository(
			full_name.to_owned(),
		));
	}

	// Security: the id becomes part of a branch name in GitHub API paths. A
	// repository can quote anything into a `[cohort."..."]` key, so an id that
	// was only looked up there could still point the write at another ref.
	if let Some(id) = cohort.filter(|cohort| *cohort != DEFAULT_COHORT_ID) {
		validate_cohort_id(id)
			.map_err(|error| ReleaseCutSetupError::InvalidConfig(error.to_string()))?;
	}

	let token = app
		.installation_token(&state.http, github_installation_id)
		.await?;
	let api_url = state.github_api_origin.trim_end_matches('/');
	let default_branch = fetch_default_branch(&state.http, api_url, &token, full_name).await?;
	let base_sha = fetch_branch_sha(&state.http, api_url, &token, full_name, &default_branch)
		.await?
		.ok_or_else(|| {
			GitHubAppError::Status(
				"read default branch",
				reqwest::StatusCode::NOT_FOUND,
				format!("branch `{default_branch}` not found"),
			)
		})?;
	let existing_config = read_repository_file(
		&state.http,
		api_url,
		&token,
		full_name,
		"monochange.toml",
		&default_branch,
	)
	.await?;
	let cohort_config = existing_config
		.as_deref()
		.filter(|config| !release_cohorts(config).is_empty());
	let patched = if let Some(config) = cohort_config {
		enable_release_cuts_for_cohort(config, cohort)
	} else if let Some(cohort) = cohort.filter(|cohort| *cohort != DEFAULT_COHORT_ID) {
		Err(format!(
			"there is no release cohort `{cohort}` in this repository"
		))
	} else if existing_config
		.as_deref()
		.is_some_and(already_uses_release_cuts)
	{
		return Err(ReleaseCutSetupError::AlreadyEnabled(full_name.to_owned()));
	} else {
		enable_release_cuts_in_monochange_toml(
			existing_config.as_deref(),
			owner,
			repo,
			&default_branch,
		)
	};
	let updated_config = patched.map_err(ReleaseCutSetupError::InvalidConfig)?;
	// Without cohorts, `default` is the whole repository.
	let cohort = cohort.filter(|_| cohort_config.is_some());
	let setup = SetupPullRequest::new(cohort);
	let config_file = ("monochange.toml", updated_config.as_str());
	let workflow_yaml = render_release_cut_workflow_yaml(&default_branch);
	let mut files = vec![config_file];

	// The workflow releases the whole repository, so a cohort can't use it.
	if cohort.is_none() {
		files.push((SETUP_WORKFLOW_PATH, workflow_yaml.as_str()));
	}

	let workflow_committed = match commit_setup_branch(
		&state.http,
		api_url,
		&token,
		full_name,
		&base_sha,
		&setup,
		&files,
	)
	.await
	{
		Ok(()) => cohort.is_none(),
		Err(GitHubAppError::Status(
			_,
			reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::UNPROCESSABLE_ENTITY,
			_,
		)) if cohort.is_none() => {
			commit_setup_branch(
				&state.http,
				api_url,
				&token,
				full_name,
				&base_sha,
				&setup,
				&[config_file],
			)
			.await?;
			false
		}
		Err(error) => return Err(ReleaseCutSetupError::GitHub(error)),
	};

	let notes = render_setting_notes(&updated_config, cohort.unwrap_or(DEFAULT_COHORT_ID));
	let pr_body = cohort.map_or_else(
		|| render_setup_pr_body(&default_branch, workflow_committed, &workflow_yaml, &notes),
		|cohort| render_cohort_setup_pr_body(&default_branch, cohort, &notes),
	);
	let (number, url, created) = upsert_setup_pull_request(
		&state.http,
		api_url,
		&token,
		full_name,
		&setup,
		&default_branch,
		&pr_body,
	)
	.await?;

	Ok(ReleaseCutSetupResult {
		repository: full_name.to_owned(),
		pull_request_number: number,
		pull_request_url: url,
		branch: setup.branch,
		created,
		workflow_committed,
		cohort: cohort.map(str::to_owned),
	})
}

/// Checklist items about settings that the setup found and kept in `config`,
/// and how to merge the sync pull request automatically.
fn render_setting_notes(config: &str, cohort: &str) -> String {
	let document = config.parse::<DocumentMut>().unwrap_or_default();
	let source = document.get("source");
	let source_commit = setting(document.as_item(), &["cohort", cohort])
		.and_then(|cohort| setting(cohort, SOURCE_COMMIT))
		.or_else(|| setting(source?, SOURCE_COMMIT));
	let auto_merge = source
		.and_then(|source| setting(source, &["pull_requests", "sync", "auto_merge"]))
		.is_none_or(|auto_merge| auto_merge.as_bool() == Some(true));
	let mut notes = String::new();

	if source_commit.and_then(Item::as_str) == Some(LATEST_GREEN) {
		notes.push_str("\n- [ ] Change `source_commit = \"latest_green\"` to `\"head\"`. The release job is itself a pending check on the pushed commit, so `latest_green` skips the newest changeset, and can fail on every push.");
	}

	if auto_merge {
		notes.push_str("\n- [ ] Turn on **Allow auto-merge** in the repository settings, or set `auto_merge = false` in `[source.pull_requests.sync]`. Otherwise the publish job fails after the release is published.");
	} else {
		notes.push_str("\n\nTo merge sync PRs automatically, turn on **Allow auto-merge** in the repository settings and set `auto_merge = true` in `[source.pull_requests.sync]`.");
	}

	notes
}

fn render_cohort_setup_pr_body(default_branch: &str, cohort: &str, notes: &str) -> String {
	// `*` stops at a slash in a workflow filter, but not in `monochange.toml`.
	let (change, cut_branches, workflow_filter, old_branch) = if cohort == DEFAULT_COHORT_ID {
		(
			"Set `strategy = \"cut\"` in `[source.pull_requests]`, which configures the `default` cohort. Named cohorts without a strategy of their own now set `strategy = \"rolling\"`, so they release as before.".to_owned(),
			"release/*".to_owned(),
			"release/*".to_owned(),
			String::new(),
		)
	} else {
		(
			format!(
				"Set `strategy = \"cut\"` in `[cohort.{cohort}.pull_requests]`. Every other cohort keeps its strategy."
			),
			format!("release/{cohort}/*"),
			format!("release/{cohort}/**"),
			format!(
				"\n- [ ] Merge or close the open rolling release PR of `{cohort}`, and delete its branch (`monochange/release/{cohort}` unless you set `branch_prefix`). Git can't store that branch next to the ones for the cuts."
			),
		)
	};

	format!(
		r#"## Why this pull request was opened

High merge velocity was detected on `{default_branch}`, and someone with access to this repository on monochange.dev chose the `{cohort}` release cohort for **frozen release cuts** (`strategy = "cut"`). Its release PR then stays on a frozen commit while `{default_branch}` keeps moving.

## What changed

- {change}
- Unless your configuration already set them: `source_commit = "head"`, so that a cut contains the newest changesets, and `auto_merge = false` for the sync PR.
- Left `[source.releases]` and the workflows as they are.

## Before you merge

- [ ] Run `monochange cohorts list` with the version your workflows use, and check that `{cohort}` uses `cut`. If it can't parse `[cohort]`, update monochange first: versions 0.27.0 and earlier don't support cohorts.
- [ ] Allow the cohort's cut branches (`{cut_branches}` unless you set `branch_template`) in `[source.releases].branches`, and keep the branches that are already there. Without this, the release can't be tagged.{old_branch}
- [ ] Update your release workflow. [The example for release cohorts]({COHORT_WORKFLOW_URL}) already handles frozen cuts. In a different workflow:
  - Run it on pushes to `{workflow_filter}`, and skip the push that creates a cut branch and the one that deletes it.
  - Cut with `--cohort {cohort}`. After a cut is merged, tag, publish, and sync it.
  - With `monochange/actions`, pass `cohort: {cohort}` to `release-pr` and `post-merge-release`, and install a monochange version with release cohorts first.
  - Give the jobs that cut and publish `{cohort}` the concurrency group `release-{cohort}` with `queue: max`. Otherwise a new cut can overwrite a merged one before it is tagged.{notes}

Read the full guide at https://monochange.dev{GUIDE_URL}.
"#
	)
}

fn render_setup_pr_body(
	default_branch: &str,
	workflow_committed: bool,
	workflow_yaml: &str,
	notes: &str,
) -> String {
	let workflow_note = if workflow_committed {
		format!(
			"- Added `{SETUP_WORKFLOW_PATH}` to cut frozen release PRs, refresh them via `/refresh`, tag and release merged cuts, and sync them back to `{default_branch}`."
		)
	} else {
		format!(
			"- The monochange GitHub App does not yet have `workflows: write` permission on this repository, so `{SETUP_WORKFLOW_PATH}` was not committed automatically. Add the workflow below to this branch before merging:\n\n```yaml\n{workflow_yaml}```"
		)
	};

	format!(
		r#"## Why this pull request was opened

High merge velocity was detected on `{default_branch}` (more than 1 merged PR every 10 minutes sustained over at least an hour). Under the default rolling release PR workflow, merges arriving faster than CI finishes repeatedly overwrite the release PR head and restart checks.

This PR switches the repository to monochange's **sticky frozen release cut** strategy (`strategy = "cut"`):

1. When pending changesets exist on `{default_branch}`, monochange cuts a frozen branch `release/<cut_id>` from the newest commit and opens a Cut PR (`monochange/release/<cut_id>` -> `release/<cut_id>`).
2. While the Cut PR is open, new pushes to `{default_branch}` never overwrite the branch or restart CI; monochange only updates a live status banner on the PR.
3. Comment `/refresh` on the Cut PR whenever you want to pull newer commits into the cut.
4. Merging the Cut PR tags the release and creates the GitHub release without pausing `{default_branch}`, opens a non-blocking sync PR back to `{default_branch}`, and opens the next cut.

## What changed

- Updated `monochange.toml` with `[source.releases]`, `[source.pull_requests].strategy = "cut"`, `[source.pull_requests.cut]`, and `[source.pull_requests.sync]`.
- Unless your configuration already set them: `source_commit = "head"`, so that a cut contains the newest changesets, and `auto_merge = false` for the sync PR.
{workflow_note}

## Before you merge

- [ ] Remove the workflow that opens your rolling release PR, if there is one.
- [ ] Allow GitHub Actions to create pull requests in the repository's Actions settings, or save a GitHub App or personal access token as the `MONOCHANGE_GITHUB_TOKEN` secret. With the secret, the checks of a Cut PR start without a maintainer's approval.
- [ ] To publish to package registries too, set `publish-packages: true` on the `post-merge-release` step and set up the credentials. By default, the workflow only creates the tags and the GitHub release.
- [ ] Run `monochange step validate` to verify the updated configuration.{notes}

Read the full guide at https://monochange.dev{GUIDE_URL}.
"#
	)
}

async fn fetch_default_branch(
	http: &reqwest::Client,
	api_url: &str,
	token: &str,
	full_name: &str,
) -> Result<String, GitHubAppError> {
	let response = http
		.get(format!(
			"{}/repos/{full_name}",
			api_url.trim_end_matches('/')
		))
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.send()
		.await?;
	if !response.status().is_success() {
		let status = response.status();
		let body = response.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status("read repository", status, body));
	}
	let meta: RepoMeta = response.json().await?;
	Ok(meta.default_branch)
}

async fn fetch_branch_sha(
	http: &reqwest::Client,
	api_url: &str,
	token: &str,
	full_name: &str,
	branch: &str,
) -> Result<Option<String>, GitHubAppError> {
	let response = http
		.get(format!(
			"{}/repos/{full_name}/git/ref/heads/{branch}",
			api_url.trim_end_matches('/')
		))
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.send()
		.await?;
	if response.status() == reqwest::StatusCode::NOT_FOUND {
		return Ok(None);
	}
	if !response.status().is_success() {
		let status = response.status();
		let body = response.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status("read git ref", status, body));
	}
	let reference: RefObj = response.json().await?;
	Ok(Some(reference.object.sha))
}

async fn read_repository_file(
	http: &reqwest::Client,
	api_url: &str,
	token: &str,
	full_name: &str,
	path: &str,
	git_ref: &str,
) -> Result<Option<String>, GitHubAppError> {
	let response = http
		.get(format!(
			"{}/repos/{full_name}/contents/{path}",
			api_url.trim_end_matches('/')
		))
		.query(&[("ref", git_ref)])
		.bearer_auth(token)
		.header("Accept", "application/vnd.github.raw+json")
		.header("User-Agent", "monochange")
		.send()
		.await?;
	if response.status() == reqwest::StatusCode::NOT_FOUND {
		return Ok(None);
	}
	if !response.status().is_success() {
		let status = response.status();
		let body = response.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status("read repository file", status, body));
	}
	Ok(Some(response.text().await?))
}

async fn recent_merged_prs_from_github(
	http: &reqwest::Client,
	api_url: &str,
	token: &str,
	full_name: &str,
	default_branch: &str,
	since_unix: i64,
) -> Result<Vec<(i64, i64)>, GitHubAppError> {
	let response = http
		.get(format!(
			"{}/repos/{full_name}/pulls",
			api_url.trim_end_matches('/')
		))
		.query(&[
			("state", "closed"),
			("base", default_branch),
			("sort", "updated"),
			("direction", "desc"),
			("per_page", "100"),
		])
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.send()
		.await?;
	if !response.status().is_success() {
		let status = response.status();
		let body = response.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status(
			"list recent pull requests",
			status,
			body,
		));
	}
	let pulls: Vec<PullSummary> = response.json().await?;
	let mut merged = Vec::new();
	for pull in pulls {
		let head_ref = pull.head.as_ref().map_or("", |head| head.ref_name.as_str());
		if head_ref.starts_with("monochange/") {
			continue;
		}
		let Some(merged_at) = pull.merged_at.as_deref() else {
			continue;
		};
		let Ok(parsed) = DateTime::parse_from_rfc3339(merged_at) else {
			continue;
		};
		let ts = parsed.timestamp();
		if ts >= since_unix {
			merged.push((i64::try_from(pull.number).unwrap_or(i64::MAX), ts));
		}
	}
	Ok(merged)
}

async fn commit_setup_branch(
	http: &reqwest::Client,
	api_url: &str,
	token: &str,
	full_name: &str,
	base_sha: &str,
	setup: &SetupPullRequest,
	files: &[(&str, &str)],
) -> Result<(), GitHubAppError> {
	let base_commit_resp = http
		.get(format!(
			"{api_url}/repos/{full_name}/git/commits/{base_sha}"
		))
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.send()
		.await?;
	if !base_commit_resp.status().is_success() {
		let status = base_commit_resp.status();
		let body = base_commit_resp.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status("read base commit", status, body));
	}
	let base_commit: CommitObj = base_commit_resp.json().await?;

	let tree_entries: Vec<serde_json::Value> = files
		.iter()
		.map(|(path, content)| {
			serde_json::json!({
				"path": path,
				"mode": "100644",
				"type": "blob",
				"content": content,
			})
		})
		.collect();
	let tree_resp = http
		.post(format!("{api_url}/repos/{full_name}/git/trees"))
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.json(&serde_json::json!({
			"base_tree": base_commit.tree.sha,
			"tree": tree_entries,
		}))
		.send()
		.await?;
	if !tree_resp.status().is_success() {
		let status = tree_resp.status();
		let body = tree_resp.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status("create setup tree", status, body));
	}
	let tree: CreatedSha = tree_resp.json().await?;

	let commit_resp = http
		.post(format!("{api_url}/repos/{full_name}/git/commits"))
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.json(&serde_json::json!({
			"message": setup.title,
			"tree": tree.sha,
			"parents": [base_sha],
		}))
		.send()
		.await?;
	if !commit_resp.status().is_success() {
		let status = commit_resp.status();
		let body = commit_resp.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status("create setup commit", status, body));
	}
	let commit: CreatedSha = commit_resp.json().await?;

	let branch = &setup.branch;
	let existing_branch = fetch_branch_sha(http, api_url, token, full_name, branch).await?;
	let ref_resp = if existing_branch.is_some() {
		http.patch(format!(
			"{api_url}/repos/{full_name}/git/refs/heads/{branch}"
		))
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.json(&serde_json::json!({
			"sha": commit.sha,
			"force": true,
		}))
		.send()
		.await?
	} else {
		http.post(format!("{api_url}/repos/{full_name}/git/refs"))
			.bearer_auth(token)
			.header("Accept", "application/vnd.github+json")
			.header("User-Agent", "monochange")
			.json(&serde_json::json!({
				"ref": format!("refs/heads/{branch}"),
				"sha": commit.sha,
			}))
			.send()
			.await?
	};
	if !ref_resp.status().is_success() {
		let status = ref_resp.status();
		let body = ref_resp.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status("update setup branch", status, body));
	}
	Ok(())
}

async fn upsert_setup_pull_request(
	http: &reqwest::Client,
	api_url: &str,
	token: &str,
	full_name: &str,
	setup: &SetupPullRequest,
	default_branch: &str,
	body: &str,
) -> Result<(u64, String, bool), GitHubAppError> {
	let owner = full_name.split('/').next().unwrap_or(full_name);
	let head_selector = format!("{owner}:{}", setup.branch);
	let list_resp = http
		.get(format!("{api_url}/repos/{full_name}/pulls"))
		.query(&[
			("state", "open"),
			("head", head_selector.as_str()),
			("base", default_branch),
		])
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.send()
		.await?;
	if list_resp.status().is_success() {
		let existing: Vec<PullSummary> = list_resp.json().await?;
		if let Some(pull) = existing.into_iter().next() {
			let update_resp = http
				.patch(format!("{api_url}/repos/{full_name}/pulls/{}", pull.number))
				.bearer_auth(token)
				.header("Accept", "application/vnd.github+json")
				.header("User-Agent", "monochange")
				.json(&serde_json::json!({
					"title": setup.title,
					"body": body,
				}))
				.send()
				.await?;
			if !update_resp.status().is_success() {
				let status = update_resp.status();
				let body = update_resp.text().await.unwrap_or_default();
				return Err(GitHubAppError::Status(
					"update setup pull request",
					status,
					body,
				));
			}
			let updated: PullSummary = update_resp.json().await?;
			return Ok((updated.number, updated.html_url, false));
		}
	}

	let create_resp = http
		.post(format!("{api_url}/repos/{full_name}/pulls"))
		.bearer_auth(token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange")
		.json(&serde_json::json!({
			"title": setup.title,
			"head": setup.branch,
			"base": default_branch,
			"body": body,
		}))
		.send()
		.await?;
	if !create_resp.status().is_success() {
		let status = create_resp.status();
		let body = create_resp.text().await.unwrap_or_default();
		return Err(GitHubAppError::Status(
			"create setup pull request",
			status,
			body,
		));
	}
	let created: PullSummary = create_resp.json().await?;
	Ok((created.number, created.html_url, true))
}

#[cfg(test)]
#[path = "__tests__/release_cut_setup_tests.rs"]
mod tests;
