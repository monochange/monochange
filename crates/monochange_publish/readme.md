# `monochange_publish`

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<br />

<!-- {=crateReadmeBadgeRow:"monochange_publish"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange__publish-orange?logo=rust)](https://crates.io/crates/monochange_publish) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__publish-1f425f?logo=docs.rs)](https://docs.rs/monochange_publish/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange_publish)](https://codecov.io/gh/monochange/monochange?flag=monochange_publish) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<br />

<!-- {=monochangePublishCrateDocs} -->

`monochange_publish` handles multi-registry package publishing, placeholder bootstrapping, trusted-publishing (OIDC) verification, and rate-limit batch planning.

Reach for this crate when you need registry-aware publish commands, OIDC context checks, duplicate-version probing, or dependency-ordered publish batching across supported ecosystems.

## Why use it?

- unify built-in release and placeholder publishing across `crates.io`, `npm` (direct and staged flows), `pub.dev`, `PyPI`, Go module proxy tags, `CocoaPods` trunk, and Maven Central
- verify GitHub Actions / CI OIDC trust contexts and forbid long-lived npm tokens when trusted publishing is required
- plan rate-limit-aware publish batches ordered by workspace dependency edges

## Best for

- running registry preflight readiness checks before mutating any registry
- bootstrapping first-time package names with `0.0.0` placeholder publishes
- building CI release orchestration with resumable publish reports

## Public entry points

- `select_release_publication_targets(...)` resolves which release targets and packages will publish
- `PublishRequest`, `PackagePublishReport`, `PackagePublishOutcome`, and `PackagePublishSummary` model publish execution and results
- `oidc` provides OIDC token detection and registry trust verification helpers
- `reject_npm_token_environment(...)` and `enforce_release_attestation_prerequisites(...)` enforce publish safety policies
- `manual_setup_url(request)` renders the registry trusted-publishing enrollment URL

<!-- {/monochangePublishCrateDocs} -->
