# @monochange/skill

Agent skill bundle for operating `monochange` across polyglot monorepos — covering release planning, manifest linting, semantic change classification, conditional CI gating, trusted publishing, MCP integration, and product feedback components.

The same skill is embedded directly inside the `monochange` CLI binary (`monochange skill`, `monochange skill read <topic>`, and `monochange skill install --dir <path>`), so agents can read every topic offline with zero external dependencies.

## Skill layout

<!-- {=assistantSkillBundleContents} -->

The bundled skill (`monochange skill`, `monochange skill read <topic>`, or `monochange skill install --dir <path>`) is organized in layers so assistants load only what they need:

- `SKILL.md`: concise entrypoint and topic router for agents
- `skills/reference.md`: end-to-end operational reference with examples
- `skills/readme.md`: index of focused topic guides
- `skills/adoption.md`: repository setup-depth questions and configuration patterns
- `skills/artifact-types.md`: matching changelog writing style to libraries, CLIs, apps, and services
- `skills/change-classification.md`: release-aware API and CLI surface classification and severity decisions
- `skills/changesets.md`: changeset authoring, multi-stream routing, and lifecycle rules
- `skills/changeset-guide.md`: practical authoring craft for high-signal release notes
- `skills/ci-gatekeeper.md`: conditional CI gating (`monochange ci`), rigor/default matrices, and verification loops
- `skills/commands.md`: complete built-in CLI command and step catalog
- `skills/configuration.md`: `monochange.toml` and `.monochange/overrides.toml` configuration reference
- `skills/ecosystems.md`: Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions behavior
- `skills/feedback.md`: product feedback SDKs (Web, React Native, Flutter), hosted iframe, and `@monochange/feedback-worker`
- `skills/linting.md`: `[lints]` presets, `monochange check`, autofixes, and scoped overrides
- `skills/mcp.md`: stdio MCP server (`monochange mcp`), all 12 tools, safety boundaries, and best practices
- `skills/multi-package-publishing.md`: monorepo tag, workflow, rate-limit, and package-boundary publishing patterns
- `skills/release-workflows.md`: rolling release PRs, frozen release cuts (`strategy = "cut"`), prereleases, GitHub App, and repairable releases
- `skills/trusted-publishing.md`: OIDC trusted publishing setup for npm, crates.io, pub.dev, and PyPI
- `examples/readme.md`: agent-grade scenario walkthroughs (quickstart, mixed workspace, release PR, publishing, MCP & CI)

<!-- {/assistantSkillBundleContents} -->

## Command model

`monochange` organizes commands into four clear layers:

1. **Binary commands** built directly into the CLI (`init`, `format`, `check`, `lint`, `versions`, `change classify`, `changeset validate`, `api diff`, `notes`, `ci`, `gh`, `snapshot`, `doctor`, `skill`, `subagents`, `mcp`).
2. **Step commands** generated from every built-in `CliStepDefinition` (`monochange step <name>`, such as `monochange step validate`, `monochange step tag-release`, `monochange step open-sync-request`).
3. **Top-level step aliases** (`create`, `discover`, `config`, `next`, `preview`, `prepare`, `affected`, `diagnose`, `publish packages|readiness|placeholder`) running the exact same step implementations.
4. **Repository workflows** declared under `[cli.<name>]` in `monochange.toml` and invoked as `monochange run <name>`.

Always check `monochange.toml` and `monochange help` before assuming a `[cli.<name>]` workflow exists. Built-in short commands and `monochange step <name>` work in every repository.
