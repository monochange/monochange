# `monochange_changelog`

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<br />

<!-- {=crateReadmeBadgeRow:"monochange_changelog"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange__changelog-orange?logo=rust)](https://crates.io/crates/monochange_changelog) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__changelog-1f425f?logo=docs.rs)](https://docs.rs/monochange_changelog/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange_changelog)](https://codecov.io/gh/monochange/monochange?flag=monochange_changelog) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<br />

<!-- {=monochangeChangelogCrateDocs} -->

`monochange_changelog` renders changelogs, release notes, and named audience-stream outputs from structured release data.

Reach for this crate when you need to turn resolved changesets, git provenance, and release targets into Markdown (`monochange` or `keep_a_changelog`), plain text, or JSON release-note artifacts.

## Why use it?

- keep changelog template evaluation, section ordering, and threshold collapsing in one reusable crate
- route changesets cleanly across audience streams (`default` and custom streams) and named `[changelog.outputs.*]` artifacts
- update existing cumulative changelog files newest-first while preserving file headers and introductions

## Best for

- rendering package and group changelogs during release planning and preparation
- exporting standalone current-release notes in Markdown, JSON, or plain text
- applying `[changelog.style]` and `[group.<id>.changelog].include` rules deterministically

## Public entry points

- `build_changelog_updates(...)` computes all planned changelog and named-output updates for a release
- `insert_changelog_section(current, version, section, initial_header)` inserts a new release entry above earlier versions
- `changelog_contains_version(current, version)` checks whether a changelog already records a version
- `render_jinja_template(...)` and `render_message_template(...)` evaluate minijinja entry and fallback templates

<!-- {/monochangeChangelogCrateDocs} -->
