---
monochange_core: major
monochange_schema: major
---

# Add per-package prerelease types and versioned overrides schema

> **Breaking change:** Rust callers constructing complete struct literals for `monochange_core::PrereleaseConfiguration`, `monochange_core::PackageDefinition`, or `monochange_core::GroupDefinition` must initialize the new `start_number` and `prerelease` fields (or use `..Default::default()`). Existing `monochange.toml` files need no changes. See `docs/src/guide/migrations/0.26.md`.

Adds `PrereleaseOverride`, `PrereleaseConfiguration.start_number`, `PackageDefinition.prerelease`, `GroupDefinition.prerelease`, lane-sharing and effective-resolution helpers on `WorkspaceConfiguration`, and `is_prerelease_version` / `prerelease_dist_tag` helpers.

Advances the `monochange_schema` contract from `0.11` to `0.12` with a no-op release-record migration edge (`0.11` to `0.12`), keeping published `v0.11` schema assets frozen while adding the versioned `.monochange/overrides.toml` schema (`overrides.schema.json` and `overrides.v0.12.schema.json`).

```rust
use monochange_core::PrereleaseConfiguration;
use monochange_core::PrereleaseOverride;

let config = PrereleaseConfiguration {
	enabled: true,
	channel: "rc".to_string(),
	start_number: 1,
	..PrereleaseConfiguration::default()
};

let override_cfg = PrereleaseOverride {
	channel: Some("rc".to_string()),
	start_number: Some(1),
	..PrereleaseOverride::default()
};
```
