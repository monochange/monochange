# Agent MCP loop and conditional CI gatekeeper

This example shows how an AI agent safely classifies changes, authors audience-specific changesets, validates them, and pairs a repository with `monochange ci` conditional CI gating.

## 1. Agent workflow (CLI or MCP)

```bash
# Inspect workspace ids, streams, and current lints
monochange discover --format json
monochange step validate

# Classify changes against both the base branch and latest release
monochange change classify --detection-level semantic --format json --dependency-propagation public

# Author explicit release intent (one file per audience stream)
monochange create --package acme_core --bump minor --type feat --reason "Add streaming decoder support"

# Validate changeset targets, lints, and semantic evidence
monochange check
monochange changeset validate --api --format markdown

# Preview versions, changelogs, and diffs without writing files
monochange next --format json
monochange preview --diff
```

When using `monochange mcp`, run the equivalent sequence: `monochange_discover` → `monochange_classify_changes` (`detection_level: "semantic"`, `dependency_propagation: "public"`) → `monochange_change` → `monochange_validate_changeset` → `monochange_validate` → `monochange_release_preview`. If the repo configures `[package.<id>].cli` snapshots, run `monochange change classify` over the CLI so CLI surface diffs are included (MCP sets `skip_cli_snapshots = true`).

## 2. Conditional CI gatekeeper (`monochange.toml` + GitHub Actions)

```toml
[ci]
default = "run"
rigor = "balanced"
model = "off"

[ci.run_everything]
events = ["schedule", "workflow_dispatch"]
branches = ["release/*", "monochange/release/*", "refs/tags/v*"]
paths = ["Cargo.lock", "pnpm-lock.yaml", ".github/workflows/**"]
after_skips_on_main = 5

[ci.ignore]
paths = ["**/*.md", "docs/**"]

[ci.jobs.lint]
always = true

[ci.jobs.test-rust]
packages = ["acme_core", { name = "acme_facade", default_features = false, features = ["runtime"] }]

[ci.jobs.e2e-mobile]
default = "skip"
rigor = "strict"
packages = ["mobile_app"]
paths = ["mobile/**"]
```

```yaml
jobs:
  gate:
    runs-on: ubuntu-latest
    outputs:
      decisions: ${{ steps.gate.outputs.decisions }}
      run-all: ${{ steps.gate.outputs.run-all }}
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
      - uses: monochange/actions@v0
        id: gate
        with:
          name: ci
          on-error: run-all

  test-rust:
    needs: gate
    if: >-
      !cancelled()
      && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-rust'])
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v5
      - run: cargo test -p acme_core

  e2e-mobile:
    needs: gate
    if: >-
      !cancelled()
      && needs.gate.result == 'success'
      && fromJSON(needs.gate.outputs.decisions)['e2e-mobile']
    runs-on: macos-latest
    steps:
      - uses: actions/checkout@v5
      - run: ./scripts/run-mobile-e2e.sh
```

Validate both config and workflow expressions before merging:

```bash
monochange ci check --workflow .github/workflows/ci.yml
```
