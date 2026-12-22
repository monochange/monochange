---
"@monochange/skill": patch
monochange: minor
monochange_config: minor
monochange_schema: patch
---

# Add `[cohort.*]` configuration parsing, validation, and `monochange cohorts list`

Adds opt-in `[cohort.<id>]` configuration parsing, structural validation, schema generation, formatter support, and read-only inspection via `monochange cohorts list`:

- **Configuration and validation (`monochange_config`):** Adds `LoadedWorkspaceConfiguration`, `ResolvedCohort`, `DEFAULT_NAMED_COHORT_CUT_BRANCH_TEMPLATE`, `load_workspace_configuration_with_cohorts`, `load_declared_cohorts`, `cohort_interim_guard_errors`, and `validate_cohort_interim_guards` while keeping `monochange_core::WorkspaceConfiguration` source-compatible. Rejects reserved ids (`default`, `release`, `all`), invalid cohort ids, empty or unknown `members`, unknown keys (including repository-wide `[source.pull_requests]` keys `enabled`, `base`, `branch_prefix`, and `sync` placed inside `[cohort.<id>.pull_requests]`), and violations of invariants 1–4, 6, and 7 (disjoint ownership, atomic groups, shared Cargo `[workspace.package].version` and `versioned_files`, one writer per changelog path and single-cohort append outputs, at most one `latest = true`, and `{{ cohort }}` in cut branch templates when multiple cohorts use `strategy = "cut"`).
- **Formatter and JSON schema (`monochange_config`, `monochange_schema`):** Replaces the obsolete `deployments` section in `ROOT_SECTION_ORDER` with `cohort`, sorts `[cohort.*]` tables and `members` lists, and regenerates `monochange.schema.json` to document `[cohort.<id>]` and `[cohort.<id>.pull_requests]`.
- **CLI inspection and interim guards (`monochange`, `@monochange/skill`):** Adds `monochange cohorts list [--format text|json|json-min]` printing each cohort's `id`, `members`, `pending_changesets`, `release_branch`, `strategy`, `cross_cohort_bumps`, and `latest`, and includes opt-in `config.cohorts` in `monochange config --format json` only when `[cohort.*]` is declared. Adds interim guards in `monochange step validate` and release planning so declared `[cohort.*]` tables and cohort-aware `strategy = "cut"` fail loudly until cohort-scoped planning and cut releases land, while keeping `monochange cohorts list` usable and preserving existing behavior for workspaces without `[cohort.*]`. A workspace that already defines a `[cli.cohorts]` workflow keeps running it as `monochange cohorts` until it declares its first `[cohort.<id>]`; after that, run the workflow with `monochange run cohorts`. Updates the bundled `configuration` and `commands` skill guides with cohort setup instructions.

```toml
[cohort.platform]
members = ["server"]

[cohort.platform.pull_requests]
strategy = "cut"

[cohort.platform.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"

[cohort.clients]
members = ["client-libs"]
cross_cohort_bumps = "error"
```
