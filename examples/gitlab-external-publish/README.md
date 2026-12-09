# GitLab with external publishing

A repo-shaped example for GitLab-hosted Cargo workspaces where `monochange` owns discovery, linting, release planning, merge requests, and post-merge tagging while an external script (`mode = "external"`) handles custom or private registry publication.

## What this example includes

- `monochange.toml` with GitLab `[source]`, Cargo discovery, `mode = "external"` publishing, and `[lints]`
- a Cargo workspace with a library crate (`core`) and CLI crate (`cli`) grouped under `[group.sdk]`
- `.gitlab-ci.yml` covering validation, dry-run preview, merge-request refresh, and post-merge tagging + publish
- `scripts/publish-crates.sh` illustrating a custom external publish step invoked after `monochange step tag-release`

## Recommended validation flow

```bash
monochange format --check
monochange step validate
monochange check
monochange next --format json
monochange preview --diff
```
