# `monochange_snapshot`

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<br />

<!-- {=crateReadmeBadgeRow:"monochange_snapshot"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange__snapshot-orange?logo=rust)](https://crates.io/crates/monochange_snapshot) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__snapshot-1f425f?logo=docs.rs)](https://docs.rs/monochange_snapshot/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange_snapshot)](https://codecov.io/gh/monochange/monochange?flag=monochange_snapshot) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<br />

<!-- {=monochangeSnapshotCrateDocs} -->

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
