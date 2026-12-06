<!-- {@crateReadmeBadgeRow:"crate_name"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-{{ crate_name|replace("_", "**") }}-orange?logo=rust)](https://crates.io/crates/{{ crate_name }}) [![Docs.rs](https://img.shields.io/badge/docs.rs-{{ crate_name|replace("_", "**") }}-1f425f?logo=docs.rs)](https://docs.rs/{{ crate_name }}/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag={{ crate_name }})](https://codecov.io/gh/monochange/monochange?flag={{ crate_name }}) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<!-- {@monochangeCrateDocs} -->

`monochange` is the top-level entry point for the workspace.

Reach for this crate when you want one API and CLI surface that discovers packages across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, and Go workspaces, exposes top-level commands from `monochange.toml`, and runs configured CLI commands from those definitions.

## Why use it?

- coordinate one config-defined CLI across several package ecosystems
- expose discovery, change creation, and release preparation as both commands and library calls
- connect configuration loading, package discovery, graph propagation, and semver evidence in one place

## Best for

- shipping the `monochange` CLI in CI or local release tooling
- embedding the full end-to-end planner instead of wiring the lower-level crates together yourself
- generating starter config with `monochange init` and then evolving the CLI command surface over time

## Key commands

```bash
monochange init
monochange skill install --dir ~/.claude/skills/monochange
monochange discover --format json
monochange run change --package monochange --bump patch --reason "describe the change"
monochange preview --format json
monochange mcp
```

## Responsibilities

- aggregate all supported ecosystem adapters
- load `monochange.toml`
- load config-defined `[cli.*]` workflow commands from `monochange.toml`
- expose binary commands such as `init`, `check`, `analyze`, `mcp`, `help`, and `version`
- generate immutable `monochange step *` commands from the built-in step schemas
- resolve change input files
- render discovery and release command output in text or JSON
- execute configured workflow commands plus built-in MCP commands
- preview or publish provider releases from prepared release data
- evaluate pull-request changeset policy from CI-supplied changed paths and labels
- expose JSON-first MCP tools for assistant workflows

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
- version-group definitions and planned group outcomes
- change signals and compatibility assessments
- `PackagePathMatcher` for applying configured package roots, additional paths, and ignored paths consistently
- changelog formats, changelog targets, structured release-note types, release-manifest types, source-automation config types, and changeset-policy evaluation types
- shared error and result types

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

`ReleaseNotesDocument` defaults to legacy string entries for source compatibility. New integrations can use `ReleaseNotesDocument<ReleaseNotesEntry>` with `render_structured_release_notes` to render Markdown, plain text, or JSON from structured data. Use `to_legacy_markdown` when migrating a caller that still accepts string entries.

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
- `build_release_plan(workspace_root, packages, dependency_edges, defaults, version_groups, change_signals, compatibility_evidence, default_parent_bump, bump_propagations, strict_version_conflicts)` computes the release plan, honoring per-package and per-group `bump_propagation` declarations (most-specific-first: package beats group beats defaults)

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

- `build_release_requests(manifest, source)` builds release payloads from prepared release state
- `build_change_request(manifest, source)` builds a pull-request payload for the release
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

- `build_release_requests(manifest, source)` builds release payloads from prepared release state
- `build_change_request(manifest, source)` builds a merge-request payload for the release
- `validate_source_configuration(source)` validates GitLab-specific source config
- `source_capabilities()` returns provider feature flags

<!-- {/monochangeGitlabCrateDocs} -->

<!-- {@monochangeHostingCrateDocs} -->

`monochange_hosting` packages the shared git and HTTP plumbing used by hosted source providers.

Reach for this crate when you are implementing GitHub, Gitea, Forgejo, or GitLab release adapters and want one place for release-body rendering, change-request branch naming, JSON requests, and git branch orchestration.

## Why use it?

- keep provider adapters focused on provider-specific payloads instead of repeated plumbing
- share one markdown rendering path for release bodies and release pull requests
- reuse one set of blocking HTTP helpers with consistent error messages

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

> **Deprecated:** `monochange_deno`, Deno packages, and JSR publishing are deprecated and will be removed in monochange 1.0.0. The crate keeps working until then.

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

- `build_release_requests(manifest, source)` builds release payloads from prepared release state
- `build_change_request(manifest, source)` builds a pull-request payload for the release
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
