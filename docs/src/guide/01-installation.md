# Installation

If you want the fastest path to a first successful run, install the prebuilt CLI from npm.

## Fastest path: npm

```bash
npm install -g @monochange/cli
monochange --help
```

Then continue with [Start here](./00-start-here.md) or [Your first release plan](./02-setup.md).

## Optional: GitHub App

You can also use the monochange GitHub App for hosted release commits and pull requests under the bot identity. See [GitHub App installation](./github-app.md) for availability, repository permissions, and workflow configuration. GitHub App installation is separate from installing the CLI or signing in to the website. monochange is free.

## Alternative: Nix / devenv

If you use [devenv](https://devenv.sh/) or the Nix package manager, monochange is available via the [ifiokjr/nixpkgs](https://github.com/ifiokjr/nixpkgs) flake:

```nix
# flake.nix
inputs = {
  ifiokjr-nixpkgs.url = "github:ifiokjr/nixpkgs";
};
```

Then add monochange to your devenv packages:

```nix
# devenv.nix
let
  extra = inputs.ifiokjr-nixpkgs.packages.${pkgs.stdenv.system};
in
{
  packages = [ extra.monochange ];
}
```

Or run directly without adding to your flake:

```bash
nix run github:ifiokjr/nixpkgs#monochange
```

## Alternative: Cargo

If you prefer to install from Rust tooling instead:

```bash
cargo install monochange
monochange --help
```

## Optional: assistant skill package

You do not need assistant tooling to use monochange.

When you want reusable agent guidance for Pi or other assistants, install the bundled skill into the current project with:

```bash
monochange help skill
monochange skill
monochange skill read configuration
monochange skill install --dir ./.claude/skills/monochange
```

The skill ships inside the binary, so it needs no network access or npm install. `monochange skill read` serves any bundled topic as raw Markdown, and `monochange skill install --dir` writes the whole tree into an agent runtime's skills directory.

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

Assistant-specific setup is covered in [Subagents and MCP](./09-assistant-setup.md).

## Repository development

If you are working on the monochange repository itself, use the reproducible development shell:

<!-- {=repoDevEnvironmentSetupCode} -->

```bash
# Enter the pinned Nix/devenv shell (Rust, Node, pnpm, mdt, mdbook, dprint)
devenv shell

# Install workspace dependencies and verify the repository
install:all
monochange step validate
monochange check
monochange preview --diff
```

<!-- {/repoDevEnvironmentSetupCode} -->

Useful repository-development commands:

<!-- {=repoCommonDevelopmentCommands} -->

```bash
monochange --help
docs:check      # verify mdt shared-doc synchronization
docs:update     # synchronize shared docs via mdt update
schema:check    # verify committed JSON schemas are current
schema:update   # regenerate schema assets from source
monochange step validate
monochange check
lint:all
test:all
coverage:all
coverage:patch
build:all
build:book
```

<!-- {/repoCommonDevelopmentCommands} -->
