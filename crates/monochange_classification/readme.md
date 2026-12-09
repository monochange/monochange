# `monochange_classification`

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<br />

<!-- {=crateReadmeBadgeRow:"monochange_classification"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange__classification-orange?logo=rust)](https://crates.io/crates/monochange_classification) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__classification-1f425f?logo=docs.rs)](https://docs.rs/monochange_classification/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange_classification)](https://codecov.io/gh/monochange/monochange?flag=monochange_classification) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<br />

<!-- {=monochangeClassificationCrateDocs} -->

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
