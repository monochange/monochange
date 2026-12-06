# `monochange_schema`

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<br />

<!-- {=crateReadmeBadgeRow:"monochange_schema"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange**schema-orange?logo=rust)](https://crates.io/crates/monochange_schema) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange**schema-1f425f?logo=docs.rs)](https://docs.rs/monochange_schema/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange_schema)](https://codecov.io/gh/monochange/monochange?flag=monochange_schema) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<br />

`monochange_schema` owns durable JSON wire contracts for monochange artifacts that are embedded in git history or written to disk for later monochange commands.

Reach for this crate when you need to render, validate, or migrate public artifact versions without depending on the higher-level release planner.

## Why use it?

- keep durable wire schemas separate from internal Rust structs
- parse schema versions in the public `major.minor` format written as `schema_version`
- validate commit-embedded release records before the CLI deserializes them into domain types
- migrate older durable release-record shapes through explicit Rust migration edges

## Version policy

The crate package version and durable artifact schema version are intentionally independent.

- The crate starts at `0.0.0` on development branches so release planning can explicitly publish the first crate release.
- Durable release records already use public schema version `0.1` because `0.1` is the first supported wire contract.
- Patch releases of this crate do not change a durable `schema_version` value.
- Future breaking durable schema changes add a new `major.minor` value plus Rust migration edges.

## Public schema assets

Current moving aliases are published with the documentation site:

- <https://monochange.github.io/monochange/schemas/release-record.schema.json>
- <https://monochange.github.io/monochange/schemas/monochange.schema.json>
- <https://monochange.github.io/monochange/schemas/overrides.schema.json>

Stable versioned copies are also generated for durable/editor integrations that need a non-moving URL, starting with `release-record.v0.1.schema.json`, `monochange.v0.1.schema.json`, and `overrides.v0.12.schema.json`.

Run the repository scripts when changing schema templates or public constants:

```bash
schema:update
schema:check
```

`schema:update` regenerates committed schema assets from the templates and Rust wire constants. `schema:check` compares the generated output against the committed files and is part of `lint:all`.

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
- `release_record` durable wire validation, rendering, and migration helpers
- committed JSON Schema assets under `schemas/`
