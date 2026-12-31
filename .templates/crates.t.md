<!-- {@crateReadmeBadgeRow:"crate_name"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-{{ crate_name|replace("_", "__") }}-orange?logo=rust)](https://crates.io/crates/{{ crate_name }}) [![Docs.rs](https://img.shields.io/badge/docs.rs-{{ crate_name|replace("_", "__") }}-1f425f?logo=docs.rs)](https://docs.rs/{{ crate_name }}/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag={{ crate_name }})](https://codecov.io/gh/monochange/monochange?flag={{ crate_name }}) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<!-- {@monochangeCrateDocs} -->

`monochange` is the top-level CLI and orchestration library for the workspace.

Reach for this crate when you want one API and CLI surface that discovers packages across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, `CocoaPods`, Gradle, and GitHub Actions, plans synchronized releases, checks manifests, evaluates conditional CI gates, and exposes MCP tools and an offline agent skill from one `monochange.toml` config.

## Why use it?

- coordinate one release-planning, linting, and publishing model across multiple ecosystems
- expose discovery, change classification, changeset authoring, release preparation, and CI gating as both commands and library calls
- connect configuration loading, package discovery, graph propagation, semantic analysis, and hosting providers in one place

## Best for

- running the `monochange` CLI locally and in CI release workflows
- embedding the end-to-end planner instead of wiring lower-level crates together yourself
- shipping an offline-accessible agent skill (`monochange skill`) and stdio MCP server (`monochange mcp`) alongside the CLI

## Key commands

```bash
monochange init
monochange step validate
monochange discover --format json
monochange create --package monochange --bump patch --reason "describe the change"
monochange preview --diff
monochange skill
monochange mcp
```

## Responsibilities

- aggregate all supported ecosystem and source-provider adapters
- load `monochange.toml`, `.monochange/overrides.toml`, and `.changeset/*.md`
- expose short built-ins (`create`, `discover`, `preview`, `prepare`, `next`, `publish`, `affected`, `diagnose`), binary commands (`init`, `format`, `check`, `lint`, `versions`, `change`, `changeset`, `api`, `analyze`, `notes`, `ci`, `gh`, `snapshot`, `doctor`, `skill`, `subagents`, `mcp`, `completions`), and immutable `monochange step <name>` commands
- execute config-defined `[cli.*]` workflows as `monochange run <name>`
- render discovery, release plans, release records, and diagnostics in text, Markdown, or JSON (with `--jq` filtering)
- preview or execute hosted releases, release requests, frozen release cuts, and multi-registry package publishes
- expose JSON-first MCP tools and the bundled offline agent skill for AI-assisted workflows

<!-- {/monochangeCrateDocs} -->

<!-- {@monochangeCoreCrateDocs} -->

`monochange_core` is the shared vocabulary for the `monochange` workspace.

Reach for this crate when you are building ecosystem adapters, release planners, or custom automation and need one set of types for packages, dependency edges, version groups, change signals, and release plans.

## Why use it?

- avoid redefining package and release domain models in each crate
- share one error and result surface across discovery, planning, and command layers
- pass normalized workspace data between adapters and planners without extra translation

## Best for

- implementing new ecosystem adapters against the shared `EcosystemAdapter` contract
- moving normalized package or release data between crates without custom conversion code
- depending on the workspace domain model without pulling in discovery or planning behavior

## What it provides

- normalized package and dependency records
- version-group definitions, version schemes, declared release values, and planned group outcomes
- change signals, semantic diffs, and compatibility assessments
- `PackagePathMatcher` for applying configured package roots, additional paths, and ignored paths consistently
- changelog formats, streams, named outputs, structured release-note types, release-manifest types, source-automation config types, and changeset-policy evaluation types
- shared lint contracts, CLI step definitions, and error/result types

## Example

```rust
use monochange_core::render_release_notes;
use monochange_core::ChangelogFormat;
use monochange_core::ChangelogStyle;
use monochange_core::ReleaseNotesDocument;
use monochange_core::ReleaseNotesSection;

let notes = ReleaseNotesDocument {
    title: "1.2.3".to_string(),
    summary: vec!["Grouped release for `sdk`.".to_string()],
    sections: vec![ReleaseNotesSection {
        title: "Features".to_string(),
        entries: vec!["- add keep-a-changelog output".to_string()],
        collapsed: false,
    }],
};

let rendered = render_release_notes(
    ChangelogFormat::KeepAChangelog,
    &notes,
    &ChangelogStyle::default(),
);

assert!(rendered.contains("## 1.2.3"));
assert!(rendered.contains("### Features"));
assert!(rendered.contains("- add keep-a-changelog output"));
```

Use `ReleaseNotesDocument<ReleaseNotesEntry>` with `render_structured_release_notes` to render Markdown, plain text, or JSON directly from structured release-note entries.

<!-- {/monochangeCoreCrateDocs} -->

<!-- {@monochangeAnalysisCrateDocs} -->

`monochange_analysis` orchestrates ecosystem-specific semantic analyzers over a git change frame.

Reach for this crate when you want to turn a git diff frame into package-scoped semantic analyses and suggested changesets without moving ecosystem logic into one place.

## Why use it?

- select the change frame to inspect with git-aware detection
- discover packages at both comparison endpoints and load before/after package snapshots
- dispatch to the right ecosystem analyzer and return structured semantic diffs for CLI, MCP, and CI automation

## Best for

- suggesting changeset boundaries from pull-request or branch diffs
- feeding assistant workflows with structured semantic analyses
- sharing one analysis pipeline across every supported ecosystem

## Public entry points

- `ChangeFrame::detect(root)` selects the git frame to analyze
- `analyze_changes(root, frame, config)` returns package analyses and suggested changesets
- `AnalysisSession::new(root, config)` caches package discovery by immutable Git tree while it analyzes several comparison frames

Core contracts and semantic diff types live in `monochange_core`; ecosystem crates implement the analyzers.

<!-- {/monochangeAnalysisCrateDocs} -->

<!-- {@monochangeCargoCrateDocs} -->

`monochange_cargo` discovers Cargo packages and surfaces Rust-specific release evidence.

Reach for this crate when you want to scan Cargo workspaces into normalized `monochange_core` records and optionally feed Rust semver evidence into release planning.

## Why use it?

- discover Cargo workspaces and standalone crates with one adapter
- normalize crate manifests and dependency edges for the shared planner
- attach Rust semver evidence through `RustSemverProvider`

## Best for

- building Cargo-aware discovery flows without the full CLI
- feeding Rust semver evidence into release planning
- converting Cargo workspace structure into shared `monochange_core` records

## Public entry points

- `discover_cargo_packages(root)` discovers Cargo workspaces and standalone crates
- `CargoAdapter` exposes the shared adapter interface
- `RustSemverProvider` parses explicit Rust semver evidence from change input

## Scope

- Cargo workspace glob expansion
- crate manifest parsing
- normalized dependency extraction
- Rust semver provider integration for release planning

<!-- {/monochangeCargoCrateDocs} -->

<!-- {@monochangeConfigCrateDocs} -->
{% raw %}
`monochange_config` parses and validates the inputs that drive planning and release commands.

Reach for this crate when you need to load `monochange.toml`, resolve package references, or turn `.changeset/*.md` files into validated change signals for the planner.

## Why use it?

- centralize config parsing and validation rules in one place
- resolve package references against discovered workspace packages
- keep CLI command definitions, version groups, and change files aligned with the planner's expectations

## Best for

- validating configuration before handing it to planning code
- parsing and resolving change files in custom automation
- keeping package-reference rules consistent across tools

## Public entry points

- `load_workspace_configuration(root)` loads and validates `monochange.toml`
- `load_change_signals(root, changes_dir, packages)` parses markdown change files into change signals
- `resolve_package_reference(reference, workspace_root, packages)` maps package names, ids, and paths to discovered packages
- `apply_version_groups(packages, configuration)` attaches configured version groups to discovered packages

## Responsibilities

- load `monochange.toml`
- validate version groups and CLI commands
- resolve package references against discovered packages
- parse change-input files, evidence, release-note `type` / `details` fields, changelog paths, changelog format overrides, source-provider config, affected-package policy config, and command release/manifest/policy steps

## Example

```rust
use monochange_config::load_workspace_configuration;
use monochange_core::ChangelogFormat;

let root = std::env::temp_dir().join("monochange-config-changelog-format-docs");
let _ = std::fs::remove_dir_all(&root);
std::fs::create_dir_all(root.join("crates/core")).unwrap();
std::fs::write(
    root.join("crates/core/Cargo.toml"),
    "[package]\nname = \"core\"\nversion = \"1.0.0\"\n",
)
.unwrap();
std::fs::write(
    root.join("monochange.toml"),
    r#"
[defaults]
package_type = "cargo"

[defaults.changelog]
path = "{{ path }}/CHANGELOG.md"
format = "keep_a_changelog"

[package.core]
path = "crates/core"
"#,
)
.unwrap();

let configuration = load_workspace_configuration(&root).unwrap();
let package = configuration.package_by_id("core").unwrap();

assert_eq!(configuration.defaults.changelog_format, ChangelogFormat::KeepAChangelog);
assert_eq!(package.changelog.as_ref().unwrap().format, ChangelogFormat::KeepAChangelog);
assert_eq!(package.changelog.as_ref().unwrap().path, std::path::PathBuf::from("crates/core/CHANGELOG.md"));

let _ = std::fs::remove_dir_all(&root);
```
{% endraw %}
<!-- {/monochangeConfigCrateDocs} -->

<!-- {@monochangeGraphCrateDocs} -->

`monochange_graph` turns normalized workspace data into release decisions.

Reach for this crate when you already have discovered packages, dependency edges, configuration, and change signals and need to calculate propagated bumps, synchronized version groups, and final release-plan output.

## Why use it?

- calculate release impact across direct and transitive dependents
- keep version groups synchronized during planning
- produce one deterministic release plan from normalized input data

## Best for

- embedding release-planning logic in custom automation or other tools
- computing the exact set of packages that need to move after a change
- separating planning logic from ecosystem-specific discovery code

## Public entry points

- `NormalizedGraph` builds adjacency and reverse-dependency views over package data
- `build_release_plan(workspace_root, packages, dependency_edges, version_groups, change_signals, compatibility_evidence, default_parent_bump, bump_propagations, strict_version_conflicts)` computes the release plan, honoring per-package and per-group `bump_propagation` declarations (most-specific-first: package beats group beats defaults)

## Responsibilities

- build reverse dependency views
- propagate release impact across direct and transitive dependents
- synchronize version groups
- calculate planned group versions

<!-- {/monochangeGraphCrateDocs} -->

<!-- {@monochangeGithubCrateDocs} -->

`monochange_github` turns `monochange` release manifests into GitHub automation requests.

Reach for this crate when you want to preview or publish GitHub releases and release pull requests using the same structured release data that powers changelog files and release manifests.

## Why use it?

- derive GitHub release payloads and release-PR bodies from `monochange`'s structured release manifest
- keep GitHub automation aligned with changelog rendering and release targets
- reuse one publishing path for dry-run previews and real repository updates

## Best for

- building GitHub release automation on top of prepared monochange release state
- previewing would-be GitHub releases and release PRs in CI before publishing
- converting grouped or package release targets into repository automation payloads

## Public entry points

- `build_release_requests(config, manifest)` converts a release manifest into GitHub release requests
- `publish_release_requests(requests)` publishes requests through the GitHub API via `octocrab`
- `build_release_pull_request_request(config, manifest)` converts a release manifest into a GitHub release-PR request
- `publish_release_pull_request(root, request, tracked_paths)` creates or updates a release PR through `git` and the GitHub API

## Example

```rust
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseSettings;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::ReleaseManifest;
use monochange_core::ReleaseManifestPlan;
use monochange_core::ReleaseManifestTarget;
use monochange_core::ReleaseOwnerKind;
use monochange_core::VersionFormat;
use monochange_github::build_release_requests;

let manifest = ReleaseManifest {
    command: "release".to_string(),
    dry_run: true,
    version: Some("1.2.0".to_string()),
    group_version: Some("1.2.0".to_string()),
    release_targets: vec![ReleaseManifestTarget {
        id: "sdk".to_string(),
        kind: ReleaseOwnerKind::Group,
        version: "1.2.0".to_string(),
        tag: true,
        release: true,
        version_format: VersionFormat::Primary,
        tag_name: "v1.2.0".to_string(),
        members: vec!["core".to_string(), "app".to_string()],
        rendered_title: "1.2.0 (2026-04-06)".to_string(),
        rendered_changelog_title: "[1.2.0](https://example.com) (2026-04-06)".to_string(),
        floating_tags: Vec::new(),
    }],
    released_packages: vec!["workflow-core".to_string(), "workflow-app".to_string()],
    package_publications: Vec::new(),
    changed_files: Vec::new(),
    changesets: Vec::new(),
    changelogs: Vec::new(),
    deleted_changesets: Vec::new(),
    values: std::collections::BTreeMap::new(),
    labels: std::collections::BTreeMap::new(),
    label_inputs: monochange_core::versioning::LabelInputs::default(),
    plan: ReleaseManifestPlan {
        workspace_root: std::path::PathBuf::from("."),
        decisions: Vec::new(),
        groups: Vec::new(),
        warnings: Vec::new(),
        unresolved_items: Vec::new(),
        compatibility_evidence: Vec::new(),
    },
};
let github = SourceConfiguration {
    provider: SourceProvider::GitHub,
    owner: "monochange".to_string(),
    repo: "monochange".to_string(),
    host: None,
    api_url: None,
    releases: ProviderReleaseSettings::default(),
    pull_requests: ProviderMergeRequestSettings::default(),
};

let requests = build_release_requests(&github, &manifest);

assert_eq!(requests.len(), 1);
assert_eq!(requests[0].tag_name, "v1.2.0");
assert_eq!(requests[0].repository, "monochange/monochange");
```

<!-- {/monochangeGithubCrateDocs} -->

<!-- {@monochangeGiteaCrateDocs} -->

`monochange_gitea` turns `monochange` release manifests into Gitea automation requests.

Reach for this crate when you want to preview or publish Gitea releases and release pull requests using the same structured release data that powers changelog files and release manifests.

## Why use it?

- derive Gitea release payloads and release-PR bodies from `monochange`'s structured release manifest
- keep Gitea automation aligned with changelog rendering and release targets
- reuse one publishing path for dry-run previews and real repository updates

## Best for

- building Gitea release automation on top of prepared monochange release state
- previewing would-be Gitea releases and release PRs in CI before publishing
- self-hosted Gitea instances that need the same release workflow as GitHub or GitLab

## Public entry points

- `build_release_requests(source, manifest)` builds release payloads from prepared release state
- `build_release_pull_request_request(source, manifest)` builds a pull-request payload for the release
- `validate_source_configuration(source)` validates Gitea-specific source config
- `source_capabilities()` returns provider feature flags

<!-- {/monochangeGiteaCrateDocs} -->

<!-- {@monochangeGitlabCrateDocs} -->

`monochange_gitlab` turns `monochange` release manifests into GitLab automation requests.

Reach for this crate when you want to preview or publish GitLab releases and merge requests using the same structured release data that powers changelog files and release manifests.

## Why use it?

- derive GitLab release payloads and merge-request bodies from `monochange`'s structured release manifest
- keep GitLab automation aligned with changelog rendering and release targets
- reuse one publishing path for dry-run previews and real repository updates

## Best for

- building GitLab release automation on top of prepared monochange release state
- previewing would-be GitLab releases and merge requests in CI before publishing
- self-hosted GitLab instances that need the same release workflow as GitHub

## Public entry points

- `build_release_requests(source, manifest)` builds release payloads from prepared release state
- `build_release_pull_request_request(source, manifest)` builds a merge-request payload for the release
- `validate_source_configuration(source)` validates GitLab-specific source config
- `source_capabilities()` returns provider feature flags

<!-- {/monochangeGitlabCrateDocs} -->

<!-- {@monochangeHostingCrateDocs} -->

`monochange_hosting` packages the shared git and HTTP plumbing used by hosted source providers.

Reach for this crate when you are implementing GitHub, Gitea, Forgejo, or GitLab release adapters and want one place for release-body rendering, change-request branch naming, JSON requests, and git branch orchestration.

## Why use it?

- keep provider adapters focused on provider-specific payloads instead of repeated plumbing
- share one markdown rendering path for release bodies and release pull requests
- reuse one set of HTTP helpers with consistent retry and error handling

## Best for

- implementing or testing hosted source adapters
- generating release pull request bodies from prepared manifests
- staging, committing, and pushing release branches through shared wrappers

## Public entry points

- `release_body(source, manifest, target)` resolves the outward release body for a target
- `release_pull_request_body(manifest)` renders the provider change-request body
- `release_pull_request_branch(prefix, command)` normalizes the change-request branch name
- `get_json`, `post_json`, `patch_json`, and `put_json` wrap provider API requests
- `git_checkout_branch`, `git_stage_paths`, `git_commit_paths`, and `git_push_branch` wrap shared git operations
- `retry::warn_retry(notice)` announces a rate-limit or failure retry, with its wait, as a visible CLI warning

<!-- {/monochangeHostingCrateDocs} -->

<!-- {@monochangeNpmCrateDocs} -->

`monochange_npm` discovers npm-family packages and normalizes them for shared planning.

Reach for this crate when you want one adapter for npm, pnpm, Yarn, and Bun workspaces that emits `monochange_core` package and dependency records.

## Why use it?

- discover several JavaScript package-manager layouts with one crate, including Yarn Classic and Berry workspaces
- normalize workspace metadata into the same graph used by the rest of `monochange`
- capture dependency edges from `package.json` and `pnpm-workspace.yaml`

## Best for

- scanning JavaScript or TypeScript monorepos into normalized package records
- supporting npm, pnpm, Yarn, and Bun with one discovery surface
- feeding JS workspace topology into shared planning code

## Public entry points

- `discover_npm_packages(root)` discovers npm, pnpm, Yarn, and Bun workspaces plus standalone packages
- `NpmAdapter` exposes the shared adapter interface

## Scope

- `package.json` workspaces
- `pnpm-workspace.yaml`
- direct lockfile rewrites for `package-lock.json`, `pnpm-lock.yaml` (single- and two-document pnpm 12 layouts), `yarn.lock` (Classic and Berry), `bun.lock`, and `bun.lockb`
- normalized dependency extraction

<!-- {/monochangeNpmCrateDocs} -->

<!-- {@monochangeDenoCrateDocs} -->

> **Deprecated:** `monochange_deno`, Deno packages, and JSR publishing are deprecated. Prefer external CI workflows for Deno packages.

`monochange_deno` discovers Deno packages and workspace members for the shared planner.

Reach for this crate when you need to scan `deno.json` or `deno.jsonc` files, expand Deno workspaces, and normalize Deno dependencies into `monochange_core` records.

## Why use it?

- discover Deno workspaces and standalone packages with one adapter
- normalize manifest and dependency data for cross-ecosystem release planning
- include Deno-specific import and dependency extraction in the shared graph

## Best for

- scanning Deno repos without adopting the full workspace CLI
- turning `deno.json` metadata into shared package and dependency records
- mixing Deno packages into a broader cross-ecosystem monorepo plan

## Public entry points

- `discover_deno_packages(root)` discovers Deno workspaces and standalone packages
- `DenoAdapter` exposes the shared adapter interface

## Scope

- `deno.json` and `deno.jsonc`
- workspace glob expansion
- normalized dependency and import extraction

<!-- {/monochangeDenoCrateDocs} -->

<!-- {@monochangeDartCrateDocs} -->

`monochange_dart` discovers Dart and Flutter packages for the shared planner.

Reach for this crate when you need to scan `pubspec.yaml` files, expand Dart or Flutter workspaces, and normalize package metadata into `monochange_core` records.

## Why use it?

- cover both pure Dart and Flutter package layouts with one adapter
- normalize pubspec metadata and dependency edges for shared release planning
- detect Flutter packages without maintaining a separate discovery path

## Best for

- scanning Dart or Flutter monorepos into normalized workspace records
- reusing the same planning pipeline for mobile and non-mobile packages
- discovering Flutter packages without a dedicated Flutter-only adapter layer

## Public entry points

- `discover_dart_packages(root)` discovers Dart and Flutter workspaces plus standalone packages
- `DartAdapter` exposes the shared adapter interface

## Scope

- `pubspec.yaml` workspace expansion
- Dart package parsing
- Flutter package detection
- normalized dependency extraction

<!-- {/monochangeDartCrateDocs} -->

<!-- {@monochangePythonCrateDocs} -->

`monochange_python` discovers Python packages from uv workspaces, Poetry projects, and standalone `pyproject.toml` files for the shared planner.

Reach for this crate when you need to scan uv workspaces, Poetry projects, and standalone `pyproject.toml` packages, then normalize package metadata and dependency edges into `monochange_core` records.

## Why use it?

- cover uv workspaces, Poetry projects, and standalone PEP 621 packages with one adapter
- normalize Python names and dependency edges for shared release planning
- infer package-manager lockfile refresh commands without directly mutating fragile lockfiles

## Best for

- scanning Python monorepos into normalized workspace records
- adding Python package versions and dependency edges to a mixed-language release plan
- refreshing `uv.lock` or `poetry.lock` through native package-manager commands after manifest updates

## Public entry points

- `discover_python_packages(root)` discovers uv workspace members plus standalone Python packages
- `PythonAdapter` exposes the shared adapter interface

## Scope

- uv workspace member expansion
- `pyproject.toml` parsing for PEP 621 `[project]` and Poetry `[tool.poetry]` metadata
- PEP 503-style dependency name normalization
- PEP 440 version parsing into the shared semantic-version model when possible
- dependency extraction from PEP 621 runtime and optional dependencies
- dependency extraction from Poetry runtime dependencies and dependency groups
- version and internal dependency rewrites for `pyproject.toml`
- lockfile command inference for `uv.lock` and `poetry.lock`

<!-- {/monochangePythonCrateDocs} -->

<!-- {@monochangeGoCrateDocs} -->

`monochange_go` discovers Go modules from `go.mod` files for the shared planner.

Reach for this crate when you need to scan standalone `go.mod` files, parse module metadata and `require` dependencies, infer `go mod tidy`, and preserve Go's tag-based versioning model in mixed-language release plans.

## Why use it?

- discover root and multi-module Go repositories through `go.mod` manifests
- normalize Go module paths and `require` edges for shared release planning
- update internal dependency requirements without treating `go.sum` as a lockfile
- model Go releases as VCS tags, including path-prefixed tags for submodules

## Best for

- scanning Go modules into normalized workspace records
- adding Go dependency edges to a mixed-language release plan
- refreshing `go.mod` and `go.sum` through `go mod tidy` after manifest rewrites
- publishing Go modules by creating tags such as `v1.2.3` or `api/v1.2.3`

## Public entry points

- `discover_go_modules(root)` discovers `go.mod` modules under a repository root
- `parse_go_module(path, root)` parses one module manifest into package metadata
- `update_go_mod_text(contents, dependencies)` rewrites matching `require` directives
- `discover_lockfiles(package)` reports Go checksum artifacts for command-based refreshes

## Scope

- `go.mod` module directive parsing
- direct and grouped `require` dependency extraction
- Go semantic import version handling through module paths
- command inference for `go mod tidy`
- metadata used by publishing for Go proxy lookup and path-prefixed VCS tags

<!-- {/monochangeGoCrateDocs} -->

<!-- {@monochangeSwiftCrateDocs} -->

`monochange_swift` discovers Swift Package Manager packages from `Package.swift` manifests for the shared planner.

Reach for this crate when you need to scan Swift packages, resolve their versions from repository tags, and keep them releasing in lockstep with the rest of a mixed-language monorepo.

## Why use it?

- discover Swift packages through `Package.swift` manifests
- model source-control Swift Package Manager releases as repository tags
- plan lockstep releases across Swift, Rust, npm, and the other supported ecosystems

## Best for

- scanning Swift packages into normalized workspace records
- versioning Apple platform bindings together with the core libraries they wrap
- releasing Swift packages through tag-based group releases and provider release notes

## Public entry points

- `discover_swift_packages(root)` discovers Swift packages under a repository root
- `parse_package_swift(path, root)` parses one `Package.swift` manifest into package metadata
- `parse_package_name(contents)` extracts the package name from manifest text

## Scope

- `Package.swift` name parsing
- tag-based version resolution with no manifest version field
- no registry publish target: Swift packages are consumed from repository tags

<!-- {/monochangeSwiftCrateDocs} -->

<!-- {@monochangeCocoaPodsCrateDocs} -->

`monochange_cocoapods` discovers `CocoaPods` pods from `.podspec` manifests for the shared planner and publishes them to the `CocoaPods` trunk.

Reach for this crate when you need to scan podspecs, keep pod versions in lockstep with the rest of a monorepo, and run `pod trunk push` as part of a planned release.

## Why use it?

- discover pods through Ruby and JSON podspecs
- read pod names and versions from `s.name` and `s.version` declarations
- publish releases to the `CocoaPods` trunk with `pod trunk push`
- validate a push ahead of time with `pod spec lint` during dry runs

## Best for

- scanning Apple platform pods into normalized workspace records
- versioning pods together with the Swift packages and native libraries they ship
- publishing pods whose source is available at the released tag

## Public entry points

- `discover_pods(root)` discovers podspecs under a repository root
- `parse_podspec(path, root)` parses one podspec into package metadata
- `update_podspec_version(contents, version)` rewrites the `s.version` declaration

## Scope

- `.podspec` and `.podspec.json` name and version parsing
- trunk publishing through `pod trunk push <podspec> --allow-warnings`
- trunk API metadata for duplicate-version detection
- no placeholder publishing: trunk validation requires real, downloadable pod sources
- no trusted publishing: the trunk authenticates through per-machine session tokens

<!-- {/monochangeCocoaPodsCrateDocs} -->

<!-- {@monochangeGradleCrateDocs} -->

`monochange_gradle` discovers Gradle projects from `gradle.properties` manifests for the shared planner and publishes their libraries to Maven Central.

Reach for this crate when you need to scan Kotlin and Java libraries, keep `VERSION_NAME` in lockstep with the rest of a monorepo, and run `./gradlew publishAndReleaseToMavenCentral` as part of a planned release.

## Why use it?

- discover publishable Gradle projects through the `VERSION_NAME` convention
- read Maven coordinates from `GROUP`/`POM_GROUP_ID` and `POM_ARTIFACT_ID` properties
- publish releases to Maven Central through the Sonatype Central Portal
- detect already-published versions from Maven Central metadata
- inspect the publishing task graph without executing tasks during dry runs

## Best for

- scanning Android and JVM libraries into normalized workspace records
- versioning Kotlin bindings together with the native libraries they wrap
- releasing to Maven Central with the `com.vanniktech.maven.publish` task set

## Public entry points

- `discover_gradle_projects(root)` discovers Gradle projects under a repository root
- `parse_gradle_properties(path, root)` parses one `gradle.properties` manifest into package metadata
- `parse_properties(contents)` parses Java properties text into an ordered map
- `maven_central_metadata_path(group_id, artifact_id)` renders the repository path for a coordinate

## Scope

- `gradle.properties` `VERSION_NAME` parsing with properties-file quoting rules
- Maven coordinate resolution from Android publishing conventions
- `rootProject.name` fallback names from `settings.gradle` and `settings.gradle.kts`
- no trusted publishing: Maven Central authenticates through portal user tokens and GPG keys

<!-- {/monochangeGradleCrateDocs} -->

<!-- {@monochangeSemverCrateDocs} -->

`monochange_semver` merges requested bumps with compatibility evidence.

Reach for this crate when you need deterministic severity calculations for direct changes, propagated dependent changes, or ecosystem-specific compatibility providers.

## Why use it?

- combine manual change requests with provider-generated compatibility assessments
- share one bump-merging strategy across the workspace
- implement custom `CompatibilityProvider` integrations for ecosystem-specific evidence

## Best for

- computing release severities outside the full planner
- plugging ecosystem-specific compatibility logic into shared planning
- reusing the workspace's bump-merging rules in custom tools

## Responsibilities

- collect compatibility assessments from providers
- merge bump severities deterministically
- calculate direct and propagated bump severities
- provide a shared abstraction for ecosystem-specific compatibility providers

## Example

```rust
use monochange_core::BumpSeverity;
use monochange_semver::direct_release_severity;
use monochange_semver::merge_severities;

let merged = merge_severities(BumpSeverity::Patch, BumpSeverity::Minor);
let direct = direct_release_severity(Some(BumpSeverity::Minor), None);

assert_eq!(merged, BumpSeverity::Minor);
assert_eq!(direct, BumpSeverity::Minor);
```

<!-- {/monochangeSemverCrateDocs} -->

<!-- {@monochangeTestHelpersCrateDocs} -->

`monochange_test_helpers` packages the shared fixture, snapshot, git, and RMCP helpers used across the workspace test suite.

Reach for this crate when you are writing integration or fixture-heavy tests that need scenario workspaces, command snapshots, or temporary git repositories.

## Why use it?

- keep tests focused on behavior instead of tempdir and setup boilerplate
- share consistent fixture loading across crates
- reuse snapshot and git helpers in integration suites

## Best for

- copying fixture workspaces into temp directories
- writing git-backed integration tests
- configuring `insta` snapshots and RMCP content assertions

## Public entry points

- `copy_directory` and `copy_directory_skip_git` clone fixture trees into temp workspaces
- `git`, `git_output`, and `git_output_trimmed` run test git commands
- `snapshot_settings()` configures shared snapshot behavior
- `fixture_path!`, `setup_fixture!`, and `setup_scenario_workspace!` locate and materialize test fixtures

<!-- {/monochangeTestHelpersCrateDocs} -->

<!-- {@monochangeTelemetryCrateDocs} -->

`monochange_telemetry` provides local-only telemetry primitives for the `monochange` CLI.

Reach for this crate when you need the reusable event sink, event payloads, and privacy-preserving error classification that power opt-in local JSONL telemetry. The crate intentionally keeps transport simple: it appends OpenTelemetry-style JSON Lines records to a local file and does not send telemetry over the network.

## Why use it?

- keep telemetry capture separate from CLI orchestration and package discovery
- share one local JSONL event schema across command and step instrumentation
- classify errors into low-cardinality categories without exposing raw error text
- make telemetry writes best-effort so observability cannot change command outcomes

## Best for

- embedding monochange's local telemetry sink in the CLI runtime
- smoke-testing event schemas without provisioning a backend
- building future telemetry commands, exporters, or redaction tests on top of a small public API

## Public entry points

- `TelemetrySink::from_env()` resolves `MC_TELEMETRY` and `MC_TELEMETRY_FILE` into either a disabled sink or a local JSONL sink
- `TelemetrySink::capture_command(...)` writes `command_run` events
- `TelemetrySink::capture_step(...)` writes `command_step` events
- `CommandTelemetry`, `StepTelemetry`, and `TelemetryOutcome` describe the stable event payloads

## Privacy boundaries

The crate only accepts low-cardinality command metadata, booleans, counts, durations, enum outcomes, and sanitized `error_kind` values. It does not collect package names, paths, repository URLs, branch names, refs, commit hashes, shell command strings, environment values, changeset text, release notes, issue or pull request IDs, or raw errors.

## Example

```rust
use monochange_telemetry::CommandTelemetry;
use monochange_telemetry::TelemetryOutcome;
use monochange_telemetry::TelemetrySink;
use std::time::Duration;

let sink = TelemetrySink::Disabled;
sink.capture_command(CommandTelemetry {
    command_name: "validate",
    dry_run: false,
    show_diff: false,
    progress_format: "auto",
    step_count: 1,
    duration: Duration::from_millis(42),
    outcome: TelemetryOutcome::Success,
    error: None,
});
```

<!-- {/monochangeTelemetryCrateDocs} -->

<!-- {@monochangeForgejoCrateDocs} -->

`monochange_forgejo` turns `monochange` release manifests into Forgejo automation requests.

Reach for this crate when you want to preview or publish Forgejo releases and release pull requests using the same structured release data that powers changelog files and release manifests.

## Why use it?

- derive Forgejo release payloads and release-PR bodies from `monochange`'s structured release manifest
- keep Forgejo automation aligned with changelog rendering and release targets
- reuse one publishing path for dry-run previews and real repository updates

## Best for

- building Forgejo release automation on top of prepared monochange release state
- previewing would-be Forgejo releases and release PRs in CI before publishing
- self-hosted Forgejo instances that need the same release workflow as GitHub or GitLab

## Public entry points

- `build_release_requests(source, manifest)` builds release payloads from prepared release state
- `build_release_pull_request_request(source, manifest)` builds a pull-request payload for the release
- `validate_source_configuration(source)` validates Forgejo-specific source config
- `source_capabilities()` returns provider feature flags

<!-- {/monochangeForgejoCrateDocs} -->

<!-- {@monochangeLintCrateDocs} -->

`monochange_lint` is the ecosystem-agnostic manifest lint engine for monochange.

Reach for this crate when you want to validate workspace manifests against registered lint suites, rules, and presets without coupling the engine to specific ecosystems.

## Why use it?

- run one lint engine across every registered ecosystem suite
- keep the engine unaware of which ecosystems exist; ecosystem crates contribute suites, rules, presets, and parsed lint targets
- resolve rule and preset configuration through one registry

## Best for

- enforcing manifest quality checks across multi-ecosystem monorepos
- building custom lint suites that plug into the shared lint pipeline
- applying the shared lint pipeline from CLI, CI, and automation surfaces

## Public entry points

- `Linter` drives lint execution over registered suites
- `lint_workspace(workspace_root, configuration, reporter)` lints all suite targets in the workspace
- `LintSelection` narrows suites and rules; `LintRegistry` resolves rules and presets

<!-- {/monochangeLintCrateDocs} -->

<!-- {@monochangeLintingCrateDocs} -->

`monochange_linting` provides authoring helpers and macros for `monochange` lint suites.

Reach for this crate when you are implementing lint rules for an ecosystem adapter and want to reduce declaration boilerplate for metadata, diagnostics, and fixture loading.

## Why use it?

- keep lint rule declarations small with `declare_lint_rule!`
- share `LintRule` construction patterns across ecosystem crates
- focus rule implementations on behavior instead of repeated metadata plumbing

## Best for

- declaring lint rules in ecosystem adapters with minimal boilerplate
- writing lint rule tests with shared snapshot and fixture helpers
- extending the lint pipeline with custom rules that follow the same contract

## Guidance

- Use `declare_lint_rule!` for straightforward rules whose custom behavior mostly lives in `run(...)`.
- The Cargo suite uses the macro for real rules, so the helper reflects actual ecosystem code instead of scaffolding-only examples.
- If a rule eventually needs extra construction state or a custom constructor, an explicit `struct` plus `LintRule::new(...)` is still fine.

<!-- {/monochangeLintingCrateDocs} -->

<!-- {@monochangeChangelogCrateDocs} -->

`monochange_changelog` renders changelogs, release notes, and named audience-stream outputs from structured release data.

Reach for this crate when you need to turn resolved changesets, git provenance, and release targets into Markdown (`monochange` or `keep_a_changelog`), plain text, or JSON release-note artifacts.

## Why use it?

- keep changelog template evaluation, section ordering, and threshold collapsing in one reusable crate
- route changesets cleanly across audience streams (`default` and custom streams) and named `[changelog.outputs.*]` artifacts
- update existing cumulative changelog files newest-first while preserving file headers and introductions

## Best for

- rendering package and group changelogs during release planning and preparation
- exporting standalone current-release notes in Markdown, JSON, or plain text
- applying `[changelog.style]` and `[group.<id>.changelog].include` rules deterministically

## Public entry points

- `build_changelog_updates(...)` computes all planned changelog and named-output updates for a release
- `insert_changelog_section(current, version, section, initial_header)` inserts a new release entry above earlier versions
- `changelog_contains_version(current, version)` checks whether a changelog already records a version
- `render_jinja_template(...)` and `render_message_template(...)` evaluate minijinja entry and fallback templates

<!-- {/monochangeChangelogCrateDocs} -->

<!-- {@monochangeClassificationCrateDocs} -->

`monochange_classification` owns the compatibility-finding types and report contract produced by `monochange change classify`.

Reach for this crate when you need to deserialize, inspect, validate, or produce release-aware change classification reports and CLI surface findings.

## Why use it?

- separate the published classification report contract from analyzer execution
- represent both pull-request findings and release-interval floors with explicit confidence, coverage, and evidence references
- version the classification schema independently through `SCHEMA_VERSION` and committed JSON Schema assets under `schemas/`

## Best for

- consuming `monochange change classify --format json` output in CI, GitHub Actions, or AI agents
- implementing new compatibility analyzers or CLI surface diff checks
- validating classification artifacts against `classification.schema.json`

## Public entry points

- `SCHEMA_VERSION` exposes the current classification schema version text
- `ChangeClassificationReport` models the top-level report contract
- `cli_surface` maps `monochange_snapshot` command-surface diffs into classification findings
- `schema::classification_report` generates the JSON Schema when the `schema` feature is enabled

<!-- {/monochangeClassificationCrateDocs} -->

<!-- {@monochangeEcmascriptCrateDocs} -->

`monochange_ecmascript` provides shared JavaScript and TypeScript semantic-analysis helpers for `monochange` ecosystem adapters.

Reach for this crate when you need fast, zero-dependency extraction and diffing of ECMAScript and TypeScript module exports without coupling to a specific package manager.

## Why use it?

- scan JS, JSX, TS, and TSX modules to extract exported functions, classes, types, interfaces, and values
- share one module-export snapshot and diff pipeline across npm-family and Deno adapters
- keep ecosystem-specific manifest and lockfile logic in the adapter crates

## Best for

- building JavaScript/TypeScript semantic diff analysis in ecosystem adapters
- comparing public exports between two git snapshots of a package

## Public entry points

- `EcmascriptExportConfig` configures entry-point and export extraction rules
- `snapshot_exported_symbols(...)` extracts exported symbols from package source files
- `api_snapshot(...)` builds a normalized `ApiSnapshot` for an ECMAScript package
- `diff_public_symbols(...)` compares before/after snapshots into `SemanticChange` records

<!-- {/monochangeEcmascriptCrateDocs} -->

<!-- {@monochangePublishCrateDocs} -->

`monochange_publish` handles multi-registry package publishing, placeholder bootstrapping, trusted-publishing (OIDC) verification, and rate-limit batch planning.

Reach for this crate when you need registry-aware publish commands, OIDC context checks, duplicate-version probing, or dependency-ordered publish batching across supported ecosystems.

## Why use it?

- unify built-in release and placeholder publishing across `crates.io`, `npm` (direct and staged flows), `pub.dev`, `PyPI`, Go module proxy tags, `CocoaPods` trunk, and Maven Central
- verify GitHub Actions / CI OIDC trust contexts and forbid long-lived npm tokens when trusted publishing is required
- plan rate-limit-aware publish batches ordered by workspace dependency edges

## Best for

- running registry preflight readiness checks before mutating any registry
- bootstrapping first-time package names with `0.0.0` placeholder publishes
- building CI release orchestration with resumable publish reports

## Public entry points

- `select_release_publication_targets(...)` resolves which release targets and packages will publish
- `PublishRequest`, `PackagePublishReport`, `PackagePublishOutcome`, and `PackagePublishSummary` model publish execution and results
- `oidc` provides OIDC token detection and registry trust verification helpers
- `reject_npm_token_environment(...)` and `enforce_release_attestation_prerequisites(...)` enforce publish safety policies
- `manual_setup_url(request)` renders the registry trusted-publishing enrollment URL

<!-- {/monochangePublishCrateDocs} -->

<!-- {@monochangeSchemaCrateDocs} -->

`monochange_schema` owns durable JSON wire contracts for `monochange` artifacts that are embedded in git history or written to disk for configuration and automation.

Reach for this crate when you need to render, validate, or normalize public artifact versions (`monochange.toml`, `.monochange/overrides.toml`, and release records) without depending on the release planner.

## Why use it?

- keep durable wire schemas separate from internal Rust structs
- parse and format schema versions in the public `major.minor` format written as `schema_version`
- validate commit-embedded and file-backed release records before deserializing into domain types

## Version policy

The crate package version and durable artifact schema version are intentionally independent:

- `CURRENT_SCHEMA_VERSION_TEXT` declares the active `major.minor` wire contract version.
- Patch releases of this crate do not change a durable `schema_version` value.
- Breaking wire contract changes advance `major.minor` and ship committed JSON Schema assets under `schemas/`.

## Public schema assets

Moving aliases are published with the documentation site:

- <https://monochange.github.io/monochange/schemas/release-record.schema.json>
- <https://monochange.github.io/monochange/schemas/monochange.schema.json>
- <https://monochange.github.io/monochange/schemas/overrides.schema.json>

## Example

```rust
use monochange_schema::CURRENT_SCHEMA_VERSION_TEXT;
use monochange_schema::release_record;
use serde_json::json;

let durable = release_record::render_current_value(json!({
    "schema_version": 1,
    "kind": release_record::KIND,
    "created_at": "2026-04-06T12:00:00Z",
    "command": "release-pr",
    "release_targets": [],
    "released_packages": [],
    "changed_files": []
}))?;

assert_eq!(durable["schema_version"], CURRENT_SCHEMA_VERSION_TEXT);
assert!(durable.get("v").is_none());
# Ok::<(), monochange_schema::SchemaError>(())
```

## Scope

- `SchemaVersion` parsing and rendering
- `release_record` durable wire validation and normalization helpers
- committed JSON Schema assets under `schemas/`

<!-- {/monochangeSchemaCrateDocs} -->

<!-- {@monochangeSnapshotCrateDocs} -->

`monochange_snapshot` owns normalized, framework-neutral snapshots for command and API surfaces that `monochange` can render, compare, and classify.

Reach for this crate when you need a deterministic, agent-readable description of a CLI surface for semantic diffing without tying downstream tooling to one command framework.

## Why use it?

- keep snapshot wire contracts separate from CLI implementation details
- render deterministic JSON for assistant workflows, committed baselines, and semantic diffing
- extract `clap` command trees directly while supporting foreign emitters in TypeScript, Python, Go, Dart, and other languages
- classify command, option, positional, and value-contract changes as semver-impacting differences
- cap release impact for intentionally unstable command trees with `max_bump`

## Version policy

Snapshot files carry a public `schema_version` in `major.minor` format derived from the `monochange_snapshot` crate version by dropping the patch component. Patch releases do not change `SNAPSHOT_SCHEMA_VERSION`.

## Example

```rust
use clap::Command;
use monochange_snapshot::ClapCommandSurfaceExtractor;
use monochange_snapshot::CommandSurfaceExtractor;
use monochange_snapshot::SnapshotKind;

let command = Command::new("tool")
    .about("Example tool")
    .subcommand(Command::new("run").about("Run the tool"));
let extractor = ClapCommandSurfaceExtractor::new(&command);
let snapshot = extractor.extract();

assert_eq!(snapshot.kind, SnapshotKind::CliSurface);
assert_eq!(snapshot.provenance.extractor, "clap");
```

## Public entry points

- `CommandSnapshot` is the normalized CLI snapshot wire shape.
- `CommandNode::max_bump` caps the release impact for changes at or below a command path.
- `CommandSurfaceExtractor` is the framework-neutral extraction trait.
- `ClapCommandSurfaceExtractor` and `snapshot_from_clap` extract snapshots from `clap` command trees.
- `diff_command_snapshots` classifies snapshot-to-snapshot CLI surface changes.
- `schema::command_snapshot` renders the JSON Schema for snapshot documents when the `schema` feature is enabled.

## JSON Schema

Enable the `schema` feature to emit the JSON Schema wire contract locally:

```rust
# #[cfg(feature = "schema")]
# {
use monochange_snapshot::schema::command_snapshot;

let schema = command_snapshot().to_value();
assert!(schema.pointer("/$defs/CommandNode").is_some());
assert!(schema.pointer("/properties/standard_entrypoints").is_some());
# }
```

The committed asset is published at <https://monochange.github.io/monochange/schemas/command-snapshot.schema.json>. See the [CLI snapshot emitters](https://monochange.dev/book/reference/cli-snapshot-emitters) guide for per-language emitter examples.

<!-- {/monochangeSnapshotCrateDocs} -->

<!-- {@monochangeFeedbackClientCrateDocs} -->

`monochange_feedback_client` sends product feedback from any Rust program to a `monochange` project, and reads back what became of it.

Reach for this crate when a game, a desktop app, or a wasm page draws its own feedback form and needs the same protocol the web, React Native, and Flutter SDKs speak. It has no user interface.

## Why use it?

- bring your own HTTP library: the program implements one small `Transport` trait, so nothing pulls in a second HTTP stack or an async runtime
- build the same code for the desktop and for `wasm32-unknown-unknown`
- keep tokens out of logs: `Secret` prints as `[redacted]`, and errors never quote a session
- retry without duplicates: a submission's `Idempotency-Key` comes from the draft it submits, so it stays the same after a lost connection or a restart

## Best for

- reporting a bug from inside a paused game, tied to the level or screen
- showing a player the status and discussion of a report they sent earlier
- voting for an existing request instead of filing it again

## Public entry points

- `FeedbackClient` suggests similar requests, runs the private draft conversation, submits it, and reads, replies to, and votes for items
- `Transport` is what the program supplies: `send` for HTTP, `session` for a token from its own backend, and `unix_time` for the clock
- `Context` says where the user was, and `Context::set_app` attaches up to 4 KB of the program's own data, such as a level, a tick, and a seed
- `FeedbackError` separates a refusal by the service from a request that did not complete

## Example

A program keeps one client per signed-in user. The backend credential stays on the program's server, which answers `session` with a ten-minute token.

```rust
use monochange_feedback_client::Context;
use monochange_feedback_client::FeedbackClient;
use monochange_feedback_client::FeedbackError;
use monochange_feedback_client::FeedbackKind;
use monochange_feedback_client::Transport;

async fn report<T: Transport>(
	client: &mut FeedbackClient<T>,
	message: &str,
) -> Result<String, FeedbackError> {
	let context = Context::new("/levels/3");
	let draft = client
		.start_conversation(FeedbackKind::BugReport, message, Some(&context))
		.await?;

	// Show `draft.similar` first: the player may prefer to vote.
	let receipt = client.submit(&draft.conversation).await?;

	Ok(receipt.id)
}
```

<!-- {/monochangeFeedbackClientCrateDocs} -->
