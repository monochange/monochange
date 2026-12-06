---
monochange_forgejo: minor
monochange_gitea: minor
monochange_github: minor
monochange_publish: minor
---

# Mark SemVer prereleases per target on hosted releases and publish npm dist-tags

Mixed releases that ship both stable versions (such as `1.0.1`) and prerelease versions (such as `2.0.0-rc.1`) in the same manifest now set prerelease metadata per release target instead of relying only on a single repository-wide setting:

- **GitHub, Gitea, and Forgejo (`build_release_requests`)**: sets `prerelease = true` whenever either `[source.releases].prerelease = true` or `target.version` is a SemVer prerelease, leaving stable targets in the same manifest marked as stable releases.
- **npm and pnpm publishing (`build_npm_release_publish_command`)**: passes `--tag <dist-tag>` for SemVer prerelease versions using the leading non-numeric prerelease identifier (e.g. `2.0.0-rc.1` → `--tag rc`, `0.1.0-alpha.0` → `--tag alpha`, numeric-only `1.0.0-0` → `--tag next`), preventing prereleases from accidentally replacing npm's `latest` dist-tag.
