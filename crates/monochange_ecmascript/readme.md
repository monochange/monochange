# `monochange_ecmascript`

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<br />

<!-- {=crateReadmeBadgeRow:"monochange_ecmascript"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange__ecmascript-orange?logo=rust)](https://crates.io/crates/monochange_ecmascript) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__ecmascript-1f425f?logo=docs.rs)](https://docs.rs/monochange_ecmascript/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange_ecmascript)](https://codecov.io/gh/monochange/monochange?flag=monochange_ecmascript) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<br />

<!-- {=monochangeEcmascriptCrateDocs} -->

`monochange_ecmascript` provides shared JavaScript and TypeScript semantic-analysis helpers for `monochange` ecosystem adapters.

Reach for this crate when you need fast `oxc_parser`-based extraction and diffing of ECMAScript and TypeScript module exports without coupling to a specific package manager.

## Why use it?

- parse JS, JSX, TS, and TSX modules with `oxc_parser` to extract exported functions, classes, types, interfaces, and values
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
