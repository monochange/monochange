---
monochange_config: minor
monochange_app: patch
---

# Load .monochange/overrides.toml and per-target prerelease configuration

Adds support for optional branch-level configuration overlays in `.monochange/overrides.toml` as well as inline `prerelease` overrides on `[package.<id>]` and `[group.<id>]` in `monochange.toml`, and exposes `monochange_config::workspace_overrides_schema()` so editors and CI can validate `.monochange/overrides.toml` against the published schema.

Teams can enable prerelease mode for individual packages or groups on a branch without editing `monochange.toml`:

```toml
#:schema https://monochange.github.io/monochange/schemas/overrides.schema.json

[prerelease]
start_number = 1

[package.experimental.prerelease]
channel = "rc"
```

Unknown package or group ids, invalid SemVer prerelease channels, empty branch patterns, and `base = "fixed"` without `base_version` are rejected during configuration loading and validation.
