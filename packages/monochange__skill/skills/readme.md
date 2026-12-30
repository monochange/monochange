# monochange skill modules

Open these focused guides whenever [SKILL.md](../SKILL.md) needs deeper coverage. From the CLI, read any module offline with `monochange skill read <topic>`.

## Task routing

| If the task involves...                                                                                                | Topic                               | File                                                                                 |
| ---------------------------------------------------------------------------------------------------------------------- | ----------------------------------- | ------------------------------------------------------------------------------------ |
| Choosing a `monochange` command, built-in steps, `versions`, or composing `[cli.*]` workflows                          | `commands`                          | [commands.md](./commands.md)                                                         |
| Authoring or editing `monochange.toml`, `.monochange/overrides.toml`, groups, streams, or `versioned_files`            | `configuration`                     | [configuration.md](./configuration.md)                                               |
| Independent release tracks with separate release PRs per app, service, or SDK (cohorts)                                | `configuration`                     | [Release cohorts](./configuration.md#release-cohorts), `release-workflows` for CI    |
| Ecosystem behavior across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, GitHub Actions | `ecosystems`                        | [ecosystems.md](./ecosystems.md)                                                     |
| Creating, editing, validating, or diagnosing `.changeset/*.md` files and audience streams                              | `changesets`                        | [changesets.md](./changesets.md)                                                     |
| Release-note style by artifact type and high-signal wording examples                                                   | `artifact-types`, `changeset-guide` | [artifact-types.md](./artifact-types.md), [changeset-guide.md](./changeset-guide.md) |
| Deciding `major`, `minor`, `patch`, or `none` from API and CLI surface evidence                                        | `change-classification`             | [change-classification.md](./change-classification.md)                               |
| Manifest and changeset lint presets, `monochange check`, `--fix`, and scoped rules                                     | `linting`                           | [linting.md](./linting.md)                                                           |
| Rolling release PRs, frozen release cuts (`strategy = "cut"`), GitHub App, `monochange/actions`, or tag repair         | `release-workflows`                 | [release-workflows.md](./release-workflows.md)                                       |
| Every merge to `main` deploys to staging, and a person graduates a commit to production                                | `release-workflows`                 | [Graduate a commit](./release-workflows.md#staging-and-production-graduate-a-commit) |
| Publish readiness, placeholder bootstrap, rate-limit batching, retries, and registry publishing                        | `multi-package-publishing`          | [multi-package-publishing.md](./multi-package-publishing.md)                         |
| OIDC trusted publishing for npm, crates.io, pub.dev, and PyPI                                                          | `trusted-publishing`                | [trusted-publishing.md](./trusted-publishing.md)                                     |
| Conditional CI gatekeeper (`monochange ci`), rigor/default matrix, feature-aware roots, verification                   | `ci-gatekeeper`                     | [ci-gatekeeper.md](./ci-gatekeeper.md)                                               |
| Stdio MCP server (`monochange mcp`), all 12 tools, best practices, and `monochange subagents`                          | `mcp`                               | [mcp.md](./mcp.md)                                                                   |
| Product feedback SDKs (Web, React Native, Flutter), hosted iframe, and `@monochange/feedback-worker`                   | `feedback`                          | [feedback.md](./feedback.md)                                                         |
| Setting up `monochange` in a repository for the first time                                                             | `adoption`                          | [adoption.md](./adoption.md)                                                         |
| Broad end-to-end operating guide                                                                                       | `reference`                         | [reference.md](./reference.md)                                                       |
| Copyable, agent-grade scenario configurations                                                                          | `example-readme`                    | [../examples/readme.md](../examples/readme.md)                                       |
