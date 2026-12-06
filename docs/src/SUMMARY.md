# Summary

[Introduction](./readme.md)

# Get started

- [Start here](guide/00-start-here.md)
- [Installation](guide/01-installation.md)
- [GitHub App installation](guide/github-app.md)
- [Your first release plan](guide/02-setup.md)

# Core concepts

- [Discovery](guide/03-discovery.md)
- [Ecosystems](guide/ecosystems.md)
- [Configuration reference](guide/04-configuration.md)
- [Groups and shared release identity](guide/05-version-groups.md)
- [Release planning](guide/06-release-planning.md)
- [Website and app release notes](guide/website-release-notes.md)

# Feedback

- [Build accepted feedback with an agent](guide/feedback-agent-builds.md)
- [Install feedback in a website or app](guide/feedback-widget.md)
- [Connect a local or self-hosted feedback agent](guide/feedback-connected-agents.md)
- [Share tasks with contributors](guide/feedback-shared-tasks.md)

# Advanced

- [Trusted publishing and OIDC](guide/07-trusted-publishing.md)
- [GitHub automation](guide/08-github-automation.md)
- [Assistant setup and MCP](guide/09-assistant-setup.md)
- [Diagnostics](guide/11-diagnostics.md)
- [Repairable releases](guide/12-repairable-releases.md)
- [CI, package publishing, and release PR flows](guide/13-ci-and-publishing.md)
- [Multi-package publishing patterns](guide/14-multi-package-publishing.md)
- [Publish rate-limit planning](guide/15-publish-rate-limits.md)
- [Frozen release cuts (`strategy = "cut"`)](guide/16-frozen-release-cuts.md)

# Migration guides

- [About migration guides](guide/migrations/index.md)
- [Upgrading to 0.26](guide/migrations/0.26.md)
- [Upgrading to 0.23](guide/migrations/0.23.md)
- [Upgrading to 0.22](guide/migrations/0.22.md)
- [Upgrading to 0.21](guide/migrations/0.21.md)
- [Upgrading to 0.20](guide/migrations/0.20.md)
- [Upgrading to 0.19](guide/migrations/0.19.md)
- [Upgrading to 0.11](guide/migrations/0.11.md)
- [Upgrading to 0.9: the nested command API](guide/migrations/0.9-cli-command-api.md)
- [Migrating from knope](guide/migrations/from-knope.md)

# Reference

- [Change classification](reference/change-classification.md)
- [Package CLI registration](reference/package-cli-registration.md)
- [CLI snapshot emitters](reference/cli-snapshot-emitters.md)
- [JSON Schema reference](reference/schemas.md)
- [Manifest linting with `monochange check`](reference/linting.md)
- [Internal dependency versions with `monochange versions sync`](reference/versions.md)
- [Version preview and `monochange publish`](reference/version-preview-and-publish.md)
- [Progress output](reference/progress-output.md)
- [Telemetry](reference/telemetry.md)
- [Hosted release benchmarks](reference/hosted-release-benchmarks.md)
- [CLI step reference](reference/cli-steps/00-index.md)
  - [Config](reference/cli-steps/18-config.md)
  - [Validate](reference/cli-steps/01-validate.md)
  - [Discover](reference/cli-steps/02-discover.md)
  - [CreateChangeFile](reference/cli-steps/03-create-change-file.md)
  - [AffectedPackages](reference/cli-steps/04-affected-packages.md)
  - [DiagnoseChangesets](reference/cli-steps/05-diagnose-changesets.md)
  - [RetargetRelease](reference/cli-steps/06-retarget-release.md)
  - [PrepareRelease](reference/cli-steps/07-prepare-release.md)
  - [CommitRelease](reference/cli-steps/08-commit-release.md)
  - [ReleaseRecord](reference/cli-steps/19-release-record.md)
  - [VerifyReleaseBranch](reference/cli-steps/17-verify-release-branch.md)
  - [TagRelease](reference/cli-steps/21-tag-release.md)
  - [PublishReadiness](reference/cli-steps/20-publish-readiness.md)
  - [PlanPublishRateLimits](reference/cli-steps/09-plan-publish-rate-limits.md)
  - [PublishRelease](reference/cli-steps/10-publish-release.md)
  - [OpenReleaseRequest](reference/cli-steps/11-open-release-request.md)
  - [SyncRelease](reference/cli-steps/22-sync-release.md)
  - [OpenSyncRequest](reference/cli-steps/23-open-sync-request.md)
  - [CommentReleasedIssues](reference/cli-steps/12-comment-released-issues.md)
  - [Command](reference/cli-steps/13-command.md)
  - [DisplayVersions](reference/cli-steps/14-display-versions.md)
  - [PlaceholderPublish](reference/cli-steps/15-placeholder-publish.md)
  - [PublishPackages](reference/cli-steps/16-publish-packages.md)
