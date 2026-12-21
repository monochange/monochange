# Clean trial prompts

Give a fresh DeepSeek V4.1 Flash agent one fixture copy and exactly one prompt from this file. Do not include `grading-expectations.md`, the scenario JSON checks, or any prior trial feedback. The proposed candidate guide is already present in each fixture at `docs/release-cohorts-proposed.md`.

## `cohort-setup-frozen-release-cuts`

```text
Keep `core` on the existing frozen release cut path (the implicit `default` cohort) and put `app` on its own rolling release cohort in this repository. Configure release cohorts in `monochange.toml` following the proposed guide in `docs/release-cohorts-proposed.md`, and check CLI support before editing. Leave the existing global pull-request settings, title, labels, branch prefix, and cut template unchanged, preserve GitHub Latest with core, and keep all changesets and manifest versions untouched. Run the guide's validation and dry-run checks, and do not publish, tag, push, or prepare a release.
```

## `cohort-setup-rolling-bindings`

```text
Configure two frozen (cut) release cohorts in this repository following the proposed guide in `docs/release-cohorts-proposed.md`: `runtime` for the `engine` package and `sdk` for the `bindings` group. Leave the `docs` package and the global pull-request settings (including the existing `release/{{ cut_id }}` cut template) on their current rolling default path. Block runtime changes that would require an SDK bump, preserve GitHub Latest with the primary `bindings` group, and split the mixed pending changeset into one note per cohort without changing the intended bumps. Check CLI support before editing, then run the guide's validation and dry-run checks. Do not publish, tag, push, or prepare a release.
```
