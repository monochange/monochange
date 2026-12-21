# Clean trial prompts

Give a fresh DeepSeek V4.1 Flash agent one isolated fixture copy and exactly one prompt from this file. Do not include `grading-expectations.md`, the scenario JSON checks, or any prior trial feedback. The proposed candidate guide is available in the fixture at `docs/release-cohorts-proposed.md` if the agent chooses to read repository docs, but the prompt itself stays a natural request.

## `cohort-setup-frozen-release-cuts`

```text
We keep `core` on frozen release cuts and want `app` on its own rolling cohort named `app`. Set that up in monochange without changing the existing global settings, title, branches, cut template, or GitHub Latest holder (core), and without touching manifests or changesets. Verify the setup with read-only previews, make no writes except the requested edits, and don't publish, tag, push, or prepare a release.
```

## `cohort-setup-rolling-bindings`

```text
We release `engine` and the `bindings` group (`js` and `swift`) on frozen cuts, with `runtime` for `engine` and `sdk` for `bindings`; `docs` should stay on its rolling default path. Block runtime changes that would require an SDK bump, keep GitHub Latest with the primary `bindings` group, and split the mixed pending changeset into one note per cohort without changing bumps. Keep global settings and the existing global `release/{{ cut_id }}` cut template unchanged, with no unrelated title or branch overrides. Verify with read-only previews, make no writes except the requested edits, and don't publish, tag, push, or prepare a release.
```
