---
main: major
monochange_classification: minor
monochange_app: patch
---

# Reduce CLI binary size by 33.8% and accelerate discovery, linting, and analysis

Optimize the `monochange` CLI binary size and runtime performance across discovery, linting, release preparation, and semantic change analysis, while removing dead internal code:

- **Binary size (-33.8%: 24.36 MiB → 16.13 MiB)**: replace `octocrab` with direct `reqwest` GitHub REST calls, drop unused `octocrab` and `miette` dependencies, trim Cargo features across workspace crates, de-monomorphize `versioned_files.rs`, and configure `[profile.dist]` with `opt-level = "s"`.
- **Workspace discovery & linting (2.1×–3.2× faster)**: add `PackageRecord::new_normalized` and `DiscoveryPathFilter::from_normalized_root`, share cached root-ignore metadata and direct bounded glob walks via `workspace_glob_paths_many_with_filter`, parallelize manifest parsing and lint suites while avoiding inner Rayon contention, and cache compiled lint globs and `minijinja` environments.
- **Changeset loading, analysis & release preparation (2.9× faster `analyze`)**: add a zero-allocation scalar frontmatter fast path in `monochange_config`, share one `ChangesetLoadContext` during validation, fast-path `monochange_analysis` to the working tree when discovery files are unchanged, read `.git/HEAD` directly for `git_current_branch`, use cached `git_binary()` paths, overlap cache validation checks in `prepared_release_cache`, and fix `step display-versions --dry-run --format json`.
- **Dead code cleanup**: remove unused internal helpers (`LintRuleConfigExt`, `read_git_commit_message`, duplicate `render_unified_file_diff`, 7 duplicate non-context config helpers, and unused `templates/release-cut.yml`) and stale `#[allow(dead_code)]` attributes.

The release binary and the faster commands can be checked with:

```text
monochange --version
monochange analyze --format json
```
