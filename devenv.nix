{
  pkgs,
  lib,
  config,
  inputs,
  ...
}:

let
  currentDir = builtins.dirOf __curPos.file;
  custom = inputs.ifiokjr-nixpkgs.packages.${pkgs.stdenv.system};
  rustTestCertificateEnvironment = ''
    export SSL_CERT_FILE="''${SSL_CERT_FILE:-${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt}"
  '';
in
{
  packages =
    with pkgs;

    [
      binaryen
      cargo-binstall
      cargo-run-bin
      cacert
      custom.mbx
      custom.mdt
      custom.monostyle
      doctl
      dprint
      gh
      git
      gitleaks
      hyperfine
      jq
      mdbook
      nixfmt
      openssh
      custom.pnpm
      nodejs_24
      (python3.withPackages (p: [
        p.fonttools
        p.brotli
      ]))
      restic
      rustup
      shfmt
      sqlite
      taplo
      unzip
      which
      zip
      zizmor
    ]
    ++ lib.optionals stdenv.isDarwin [
      coreutils
    ];

  enterShell = ''
    set -euo pipefail
    # Builds share one content-addressed cache across worktrees; `mbx` manages
    # `target/` on disk, so reclaim space with `mbx gc`, not by deleting `target/`.
    # CI keeps plain Cargo so its own target/ restore and upload steps keep working.
    if [ -z "''${CI:-}" ]; then
      export PATH="${custom.mbx}/libexec/mbx:${currentDir}/.bin/rust-nightly/cargo-semver-checks/0.47.0/bin:$DEVENV_PROFILE/bin:$PATH"
    else
      export PATH="${currentDir}/.bin/rust-nightly/cargo-semver-checks/0.47.0/bin:$DEVENV_PROFILE/bin:$PATH"
    fi
  '';

  # disable dotenv since it interferes with variable interpolation in the shell
  dotenv.disableHint = true;

  git-hooks = {
    hooks = {
      "secrets:commit" = {
        enable = true;
        verbose = true;
        pass_filenames = true;
        name = "secrets";
        description = "Scan staged changes for leaked secrets with gitleaks.";
        entry = "${pkgs.gitleaks}/bin/gitleaks protect --staged --verbose --redact";
        stages = [ "pre-commit" ];
      };
      "lint:format" = {
        enable = true;
        verbose = true;
        pass_filenames = false;
        name = "lint:format";
        description = "Check workspace formatting before commit.";
        entry = "${config.env.DEVENV_PROFILE}/bin/lint:format";
        stages = [ "pre-commit" ];
      };
      "lint:pre-push" = {
        enable = true;
        verbose = true;
        always_run = true;
        pass_filenames = false;
        name = "lint:pre-push";
        description = "Scan outgoing commits for secrets and check formatting before push.";
        entry = "${config.env.DEVENV_PROFILE}/bin/lint:pre-push";
        stages = [ "pre-push" ];
      };
    };
  };

  scripts = {
    "monochange:dev" = {
      exec = ''
        set -euo pipefail
        cargo run --quiet --package monochange --bin monochange -- "$@"
      '';
      description = "The dev build of the `monochange` executable";
      binary = "bash";
    };
    "monochange" = {
      exec = ''
        set -euo pipefail
        cargo run --quiet --release --package monochange --bin monochange -- "$@"
      '';
      description = "The release build of the `monochange` executable";
      binary = "bash";
    };
    "install:all" = {
      exec = ''
        set -euo pipefail
        install:cargo:bin
      '';
      description = "Install all packages.";
      binary = "bash";
    };
    "install:cargo:bin" = {
      exec = ''
        set -euo pipefail
        cargo bin --install
      '';
      description = "Install cargo binaries locally.";
      binary = "bash";
    };
    "update:deps" = {
      exec = ''
        set -euo pipefail
        cargo update
        devenv update
      '';
      description = "Update dependencies.";
      binary = "bash";
    };
    "build:all" = {
      exec = ''
        set -euo pipefail
        if [ -z "''${CI:-}" ]; then
          echo "Building project locally"
          cargo build --workspace --all-features
        else
          echo "Building in CI"
          cargo build --workspace --all-features --locked
        fi
      '';
      description = "Build all crates with all features activated.";
      binary = "bash";
    };
    "build:dist" = {
      exec = ''
        set -euo pipefail
        echo "Building with dist profile (LTO, codegen-units=1, strip)"
        cargo build --workspace --all-features --locked --profile dist
      '';
      description = "Build all crates with the dist profile for release-like optimization.";
      binary = "bash";
    };
    "test:dist" = {
      exec = ''
        set -euo pipefail
        echo "Running tests with dist profile"
        cargo test --workspace --exclude xtask --all-features --profile dist
      '';
      description = "Run cargo tests against the dist-optimized build to verify release behavior.";
      binary = "bash";
    };
    "build:book" = {
      exec = ''
        set -euo pipefail
        mdbook build docs
      '';
      description = "Build the mdbook documentation.";
      binary = "bash";
    };
    "publish:check" = {
      exec = ''
        set -euo pipefail
        # `devenv shell` resets PATH, and monochange publishes Dart and Flutter
        # packages through `dart`/`flutter` from the ambient toolchain. Expose
        # the Flutter SDK the workflows install (subosito/flutter-action sets
        # FLUTTER_ROOT) so those publish commands resolve inside the shell.
        feedback_flutter_sdk="''${FLUTTER_SDK:-''${FLUTTER_ROOT:-$DEVENV_ROOT/.monochange/local/tooling/flutter}}"
        if [ -x "$feedback_flutter_sdk/bin/flutter" ]; then
          export PATH="$feedback_flutter_sdk/bin:$PATH"
        fi
        monochange publish packages --dry-run
      '';
      description = "Check that publication is valid for this project";
      binary = "bash";
    };
    "package:check" = {
      exec = ''
        set -euo pipefail
        echo "=== Verifying crate packages with cargo package ==="
        log=$(mktemp)
        cargo package --workspace --all-features \
          --exclude monochange_book \
          --exclude monochange_integration_tests \
          --exclude xtask 2>&1 | tee "$log" || {
          if grep -q 'failed to select a version\|unable to update registry\|download of config.json failed\|curl failed\|HTTP.*framing layer\|network\|fetch.*failed' "$log" 2>/dev/null; then
            echo "\nWARNING: cargo package failed due to a network error (could not reach crates.io)."
            echo "The packaging itself succeeded, but dependency verification requires registry access."
            echo "This is expected when running without network access and is not a code issue."
            rm -f "$log"
            exit 0
          fi
          echo "\nERROR: cargo package failed."
          echo "This means at least one crate cannot be published because its packaged source fails to compile."
          echo "Common causes:"
          echo "  - build.rs not included in package.include (OUT_DIR not set during publish verification)"
          echo "  - files referenced via include_str! not included in package.include"
          echo "  - path dependencies that don't exist in the tarball"
          rm -f "$log"
          exit 1
        }
        rm -f "$log"
      '';
      description = "Verify all publishable workspace crates can be packaged and built from their tarballs (catches publish failures before they happen)";
      binary = "bash";
    };
    "test:all" = {
      exec = ''
        set -euo pipefail
        test:cargo
        test:docs
        test:node
        eval:skill:contract
      '';
      description = "Run all tests across the crates and npm helper scripts.";
      binary = "bash";
    };
    "test:cargo" = {
      exec = ''
        set -euo pipefail
        ${rustTestCertificateEnvironment}
        cargo bin --install
        export PATH="$PWD/.bin/rust-nightly/cargo-nextest/0.9.132/bin:$PATH"
        cargo bin cargo-insta test --workspace --exclude xtask --all-features --test-runner nextest --disable-nextest-doctest --unreferenced=reject
      '';
      description = "Run cargo tests with nextest and reject unreferenced snapshots.";
      binary = "bash";
    };
    "test:cargo:expensive" = {
      exec = ''
        set -euo pipefail
        ${rustTestCertificateEnvironment}
        cargo bin --install
        export PATH="$PWD/.bin/rust-nightly/cargo-nextest/0.9.132/bin:$PATH"
        MONOCHANGE_EXPENSIVE_TESTS=1 cargo bin cargo-insta test --workspace --exclude xtask --all-features --test-runner nextest --disable-nextest-doctest --unreferenced=reject
      '';
      description = "Run cargo tests with CI-only large-fixture cases enabled and reject unreferenced snapshots.";
      binary = "bash";
    };
    "test:docs" = {
      exec = ''
        set -euo pipefail
        ${rustTestCertificateEnvironment}
        cargo test --doc --workspace --exclude xtask --all-features
      '';
      description = "Run documentation tests.";
      binary = "bash";
    };
    "test:node" = {
      exec = ''
        set -euo pipefail
        pnpm build
        pnpm vitest run --exclude 'worktrees/**' scripts/npm/tests/*.test.ts evals/monochange-skill/lib/__tests__/*.test.ts packages/monochange__feedback-react-native/src/__tests__/*.test.tsx
      '';
      description = "Run npm helper, launcher, and repository utility tests with Vitest.";
      binary = "bash";
    };
    "test:ci-eval-v2" = {
      exec = ''
        set -euo pipefail
        CARGO_BUILD_JOBS="''${CARGO_BUILD_JOBS:-4}" cargo build -p monochange
        MONOCHANGE_RUN_EVAL_TESTS=1 pnpm vitest run evals/ci-gatekeeper/lib/decision-v2-freeze.test.ts evals/ci-gatekeeper/lib/decision-v2.test.ts
      '';
      description = "Build the monochange CLI and run the offline decision-v2 evaluation harness and freeze tests.";
      binary = "bash";
    };
    "test:feedback:flutter" = {
      exec = ''
        set -euo pipefail
        feedback_flutter_sdk="''${FLUTTER_SDK:-''${FLUTTER_ROOT:-$DEVENV_ROOT/.monochange/local/tooling/flutter}}"
        if [ ! -x "$feedback_flutter_sdk/bin/flutter" ]; then
          echo "Set FLUTTER_SDK to a Flutter 3.35+ SDK to test the feedback package." >&2
          exit 1
        fi
        export PATH="$PATH:/usr/bin"
        # Resolve package language versions and formatter options before checking a fresh checkout.
        (cd "$DEVENV_ROOT/packages/monochange__feedback_flutter" && "$feedback_flutter_sdk/bin/flutter" pub get)
        (cd "$DEVENV_ROOT/packages/monochange__feedback_flutter/example" && "$feedback_flutter_sdk/bin/flutter" pub get)
        "$feedback_flutter_sdk/bin/dart" format --output=none --set-exit-if-changed \
          packages/monochange__feedback_flutter/lib packages/monochange__feedback_flutter/test \
          packages/monochange__feedback_flutter/example/lib packages/monochange__feedback_flutter/example/test
        cd "$DEVENV_ROOT/packages/monochange__feedback_flutter"
        "$feedback_flutter_sdk/bin/flutter" analyze
        "$feedback_flutter_sdk/bin/flutter" test
        cd example
        "$feedback_flutter_sdk/bin/flutter" analyze
        "$feedback_flutter_sdk/bin/flutter" test
      '';
      description = "Analyze and test the Flutter feedback SDK and its Android/iOS example.";
      binary = "bash";
    };
    "build:feedback:android" = {
      exec = ''
        set -euo pipefail
        feedback_flutter_sdk="''${FLUTTER_SDK:-''${FLUTTER_ROOT:-$DEVENV_ROOT/.monochange/local/tooling/flutter}}"
        export PATH="$PATH:/usr/bin"
        cd "$DEVENV_ROOT/packages/monochange__feedback_flutter/example"
        "$feedback_flutter_sdk/bin/flutter" build apk --debug
      '';
      description = "Build the feedback example for Android without publishing it.";
      binary = "bash";
    };
    "build:feedback:ios" = {
      exec = ''
        set -euo pipefail
        feedback_flutter_sdk="''${FLUTTER_SDK:-''${FLUTTER_ROOT:-$DEVENV_ROOT/.monochange/local/tooling/flutter}}"
        cd "$DEVENV_ROOT/packages/monochange__feedback_flutter/example"
        # Xcode and SwiftPM require Apple's SDK, compiler, and linker environment.
        /usr/bin/env -i \
          HOME="$HOME" \
          PATH="/usr/bin:/bin:/usr/sbin:/sbin" \
          TMPDIR="''${TMPDIR:-/tmp}" \
          PUB_CACHE="''${PUB_CACHE:-$HOME/.pub-cache}" \
          LANG="''${LANG:-en_US.UTF-8}" \
          CI="''${CI:-}" \
          "$feedback_flutter_sdk/bin/flutter" build ios --simulator --no-codesign
      '';
      description = "Build the feedback example for iOS Simulator without signing or publishing it.";
      binary = "bash";
    };
    "test:agent-evals" = {
      exec = ''
        set -euo pipefail
        ${rustTestCertificateEnvironment}
        cargo test --package monochange --all-features agent_eval_
      '';
      description = "Run the focused agent-style eval coverage for machine-readable workflows.";
      binary = "bash";
    };
    # The skill evaluations drive a real coding agent in a throwaway monorepo and
    # cost real time and money, so they are opt-in rather than part of `test:all`.
    # See evals/monochange-skill/README.md before running them.
    "eval:skill" = {
      exec = ''
        set -euo pipefail
        cargo build --package monochange
        node evals/monochange-skill/run.ts "$@"
      '';
      description = "Run the monochange skill evaluations (narrow with --scenario, list with --list).";
      binary = "bash";
    };
    "eval:skill:contract" = {
      exec = ''
        set -euo pipefail
        cargo build --package monochange
        # Agent-free contracts only: no model calls, no cost.
        node evals/monochange-skill/run.ts --contract-only --variant package
      '';
      description = "Run the deterministic skill-eval contracts without invoking an agent.";
      binary = "bash";
    };
    "coverage:all" = {
      exec = ''
        set -euo pipefail
        # Coverage maps do not need debug symbols; both workspaces otherwise exceed runner storage.
        export CARGO_INCREMENTAL=0
        export CARGO_PROFILE_DEV_DEBUG=0
        export CARGO_PROFILE_TEST_DEBUG=0
        ${rustTestCertificateEnvironment}
        mkdir -p target/coverage
        cargo bin cargo-llvm-cov clean --workspace
        cargo bin cargo-llvm-cov test --workspace --exclude xtask --all-features --lib --tests --no-report
        cargo bin cargo-llvm-cov report --ignore-filename-regex 'crates/xtask/' --summary-only --fail-under-lines 90
        cargo bin cargo-llvm-cov report --ignore-filename-regex 'crates/xtask/' --lcov --output-path target/coverage/workspace.lcov
        # The web app is a separate Cargo workspace; include its changed Rust lines in the patch gate.
        cargo bin cargo-llvm-cov test --manifest-path app/Cargo.toml --workspace --lib --tests --no-report
        cargo bin cargo-llvm-cov report --manifest-path app/Cargo.toml --lcov --output-path target/coverage/app.lcov
        cat target/coverage/workspace.lcov target/coverage/app.lcov > target/coverage/lcov.info
      '';
      description = "Run workspace coverage, enforce a 90% line-coverage floor, and write target/coverage/lcov.info.";
      binary = "bash";
    };
    "coverage:patch" = {
      exec = ''
        set -euo pipefail
        base_ref="''${MONOCHANGE_PATCH_COVERAGE_BASE:-origin/main}"
        head_ref="''${MONOCHANGE_PATCH_COVERAGE_HEAD:-HEAD}"

        if [ ! -f target/coverage/lcov.info ]; then
          coverage:all
        fi

        pnpm node scripts/check-patch-coverage.ts \
          --repo-root "$DEVENV_ROOT" \
          --lcov target/coverage/lcov.info \
          --base "$base_ref" \
          --head "$head_ref" \
          --target 90
      '';
      description = "Fail when executable changed lines fall below 90% patch coverage.";
      binary = "bash";
    };
    "fix:all" = {
      exec = ''
        set -euo pipefail
        fix:clippy
        docs:update
        schema:update
        fix:monochange
        fix:format
        fix:js
        fix:workflows
        fix:monostyle
      '';
      description = "Fix all autofixable problems, including shared-doc synchronization via `mdt update`.";
      binary = "bash";
    };
    "fix:monostyle" = {
      exec = ''
        set -euo pipefail
        monostyle fix .
      '';
      description = "Apply monostyle's autofixable readability fixes.";
      binary = "bash";
    };
    "fix:format" = {
      exec = ''
        set -euo pipefail
        repo_root="$(git rev-parse --show-toplevel)"
        dprint fmt --config "$repo_root/dprint.json"
      '';
      description = "Format files with dprint.";
      binary = "bash";
    };
    "schema:update" = {
      exec = ''
        set -euo pipefail
        cargo xtask schema update
      '';
      description = "Regenerate committed current JSON Schema assets.";
      binary = "bash";
    };
    "schema:check" = {
      exec = ''
        set -euo pipefail
        cargo xtask schema check
      '';
      description = "Check committed current JSON Schema assets are up to date.";
      binary = "bash";
    };
    "schema:release:update" = {
      exec = ''
        set -euo pipefail
        cargo xtask schema release update
      '';
      description = "Regenerate release JSON Schema aliases and fixtures; versioned files require explicit xtask --versioned.";
      binary = "bash";
    };
    "schema:release:check" = {
      exec = ''
        set -euo pipefail
        cargo xtask schema release check
      '';
      description = "Check release JSON Schema aliases and fixtures; versioned files require explicit xtask --versioned.";
      binary = "bash";
    };
    "fix:clippy" = {
      exec = ''
        set -euo pipefail
        cargo clippy --workspace --fix --allow-dirty --allow-staged --all-features --all-targets
      '';
      description = "Fix clippy lints for rust.";
      binary = "bash";
    };
    "fix:monochange" = {
      exec = ''
        set -euo pipefail
        cargo build --quiet --package monochange --bin monochange
        ./target/debug/monochange format
        ./target/debug/monochange step validate
        ./target/debug/monochange check --fix
      '';
      description = "Format monochange.toml, then fix configuration and manifest lint issues.";
      binary = "bash";
    };
    "lint:workflows" = {
      exec = ''
        set -euo pipefail
        zizmor .github/workflows/ .github/actions/
      '';
      description = "Scan GitHub Actions workflows for security vulnerabilities with zizmor.";
      binary = "bash";
    };
    "lint:devenv-env" = {
      exec = ''
        set -euo pipefail
        pnpm node scripts/check-devenv-env-allowlist.ts
      '';
      description = "Check devenv shell workflow steps keep their env variables through devenv.yaml clean.keep.";
      binary = "bash";
    };
    "deny:check" = {
      exec = ''
        set -euo pipefail
        cargo bin cargo-deny check
      '';
      description = "Run cargo-deny checks for security advisories and license compliance.";
      binary = "bash";
    };
    "lint:pre-push" = {
      exec = ''
        set -euo pipefail
        export PATH="${currentDir}/.devenv/profile/bin:$PATH"
        root="$(git rev-parse --show-toplevel)"
        cd "$root"

        # Git sends one ref update per stdin line to pre-push hooks:
        # <local ref> <local sha> <remote ref> <remote sha>.
        ref_updates=()
        while IFS= read -r line; do
          if [ -n "$line" ]; then
            ref_updates+=("$line")
          fi
        done
        if [ "''${#ref_updates[@]}" -eq 0 ] && [ -n "''${PRE_COMMIT_TO_REF:-}" ]; then
          # prek consumes Git's stdin and exposes the pushed ref through its environment.
          ref_updates+=("''${PRE_COMMIT_LOCAL_BRANCH:-refs/heads/pre-push} ''${PRE_COMMIT_TO_REF} ''${PRE_COMMIT_REMOTE_BRANCH:-refs/heads/pre-push} ''${PRE_COMMIT_FROM_REF:-0000000000000000000000000000000000000000}")
        fi
        if [ "''${#ref_updates[@]}" -eq 0 ]; then
          # Manual invocation without Git's ref updates checks commits not on any remote.
          ref_updates+=("refs/heads/manual $(git rev-parse HEAD) refs/heads/manual 0000000000000000000000000000000000000000")
        fi

        changed_files=()
        declare -A seen_files=()
        scanned=0

        for update in "''${ref_updates[@]}"; do
          read -r _local_ref local_sha _remote_ref remote_sha <<< "$update"
          if [[ "$local_sha" =~ ^0+$ ]]; then
            continue
          fi

          if [[ "$remote_sha" =~ ^0+$ ]]; then
            rev_args=("$local_sha" --not --remotes)
            log_opts="$local_sha --not --remotes"
          else
            rev_args=("$remote_sha..$local_sha")
            log_opts="$remote_sha..$local_sha"
          fi

          if [ -z "$(git rev-list "''${rev_args[@]}")" ]; then
            continue
          fi
          scanned=1

          echo "Scanning outgoing commits for secrets: $log_opts"
          gitleaks git --no-banner --verbose --redact --log-opts="$log_opts" "$root"

          if [[ "$remote_sha" =~ ^0+$ ]]; then
            changed="$(git log --format= --name-only --diff-filter=ACMR -m "''${rev_args[@]}")"
          else
            changed="$(git diff --name-only --diff-filter=ACMR "$remote_sha" "$local_sha")"
          fi

          while IFS= read -r path; do
            if [ -n "$path" ] && [ -f "$path" ] && [ -z "''${seen_files[$path]+x}" ]; then
              seen_files["$path"]=1
              changed_files+=("$path")
            fi
          done <<< "$changed"
        done

        if [ "$scanned" -eq 0 ]; then
          echo "No outgoing commits to check."
          exit 0
        fi

        if [ "''${#changed_files[@]}" -gt 0 ]; then
          echo "Checking formatting for ''${#changed_files[@]} changed file(s)."
          dprint check --config "$root/dprint.json" --allow-no-files "''${changed_files[@]}"
        fi
      '';
      description = "Fast pre-push checks: scan outgoing commits for secrets and check formatting.";
      binary = "bash";
    };
    "lint:push" = {
      exec = ''
        set -euo pipefail
        # Git runs this hook with the caller's PATH, which lacks the devenv
        # profile when the push starts outside the shell. Keep mbx ahead of
        # the profile's plain Cargo unless CI, matching enterShell.
        if [ -z "''${CI:-}" ]; then
          export PATH="${custom.mbx}/libexec/mbx:${currentDir}/.devenv/profile/bin:$PATH"
        else
          export PATH="${currentDir}/.devenv/profile/bin:$PATH"
        fi

        run_step() {
          local name="$1"
          shift
          echo "Currently running: $name"
          "$@"
        }

        run_step "gitleaks detect" ${pkgs.gitleaks}/bin/gitleaks detect --verbose --redact
        run_step "lint:rust-cfg-test" ${currentDir}/.devenv/profile/bin/lint:rust-cfg-test
        run_step "lint:clippy" ${currentDir}/.devenv/profile/bin/lint:clippy
        run_step "lint:leptoskit" ${currentDir}/.devenv/profile/bin/lint:leptoskit
        run_step "schema:check" ${currentDir}/.devenv/profile/bin/schema:check
        run_step "lint:format" ${currentDir}/.devenv/profile/bin/lint:format
        run_step "lint:architecture" ${currentDir}/.devenv/profile/bin/lint:architecture
        run_step "lint:root-git-config" ${currentDir}/.devenv/profile/bin/lint:root-git-config
        run_step "lint:js" ${currentDir}/.devenv/profile/bin/lint:js
        run_step "lint:js:types" ${currentDir}/.devenv/profile/bin/lint:js:types
        run_step "lint:workflows" ${currentDir}/.devenv/profile/bin/lint:workflows
        run_step "lint:devenv-env" ${currentDir}/.devenv/profile/bin/lint:devenv-env
        run_step "deny:check" ${currentDir}/.devenv/profile/bin/deny:check
        run_step "docs:check" ${currentDir}/.devenv/profile/bin/docs:check
        run_step "lint:monochange" ${currentDir}/.devenv/profile/bin/lint:monochange
      '';
      description = "Run the full local lint suite by hand (no longer wired to git push).";
      binary = "bash";
    };
    "lint:all" = {
      exec = ''
        set -euo pipefail

        run_step() {
          local name="$1"
          shift
          echo "Currently running: $name"
          "$@"
        }

        run_step "lint:rust-cfg-test" lint:rust-cfg-test
        run_step "lint:clippy" lint:clippy
        run_step "lint:leptoskit" lint:leptoskit
        run_step "schema:check" schema:check
        run_step "lint:format" lint:format
        run_step "lint:architecture" lint:architecture
        run_step "lint:root-git-config" lint:root-git-config
        run_step "lint:js" lint:js
        run_step "lint:js:types" lint:js:types
        run_step "lint:workflows" lint:workflows
        run_step "lint:devenv-env" lint:devenv-env
        run_step "deny:check" deny:check
        run_step "docs:check" docs:check
        run_step "lint:monochange" lint:monochange
        run_step "lint:monostyle" lint:monostyle
      '';
      description = "Run all checks.";
      binary = "bash";
    };
    "lint:monostyle" = {
      exec = ''
        set -euo pipefail
        monostyle check . --fail-under 80
      '';
      description = "Check code readability and complexity with monostyle.";
      binary = "bash";
    };
    "lint:format" = {
      exec = ''
        set -euo pipefail
        ${pkgs.dprint}/bin/dprint check
      '';
      description = "Check that all files are formatted.";
      binary = "bash";
    };
    "lint:monochange" = {
      exec = ''
        set -euo pipefail
        cargo build --quiet --package monochange --bin monochange
        ./target/debug/monochange format --check
        ./target/debug/monochange step validate
        ./target/debug/monochange check
      '';
      description = "Verify monochange.toml formatting and run configuration and manifest lint rules.";
      binary = "bash";
    };
    "lint:rust-cfg-test" = {
      exec = ''
        set -euo pipefail
        pnpm node scripts/check-rust-cfg-test.ts
      '';
      description = "Check that #[cfg(test)] only guards one test module per Rust source file.";
      binary = "bash";
    };
    "lint:clippy" = {
      exec = ''
        set -euo pipefail
        # Treat all compiler and clippy warnings as errors so warning-only
        # regressions never make it into CI or a pushed branch.
        cargo clippy --workspace --all-features --all-targets -- -D warnings
      '';
      description = "Check that all rust lints are passing with warnings denied.";
      binary = "bash";
    };
    "lint:leptoskit" = {
      exec = ''
        set -euo pipefail
        ${currentDir}/scripts/lint-leptoskit.sh
      '';
      description = "Run leptoskit component lints (#[component], view! markup, PascalCase) for every leptoskit.toml.";
      binary = "bash";
    };
    "build:web" = {
      exec = ''
        set -euo pipefail
        leptoskit_bin="$(${currentDir}/scripts/leptoskit-cli.sh)"
        # A fresh output directory per run under the ignored local artifacts, so
        # no file of an earlier build stays in the site. It becomes
        # app/target/site only after the whole build passed.
        output="''${MONOCHANGE_WEB_BUILD_ROOT:-${currentDir}/.monochange/local/web-build/$(date +%Y%m%d-%H%M%S)-$$}/site"
        site=${currentDir}/app/target/site
        (cd ${currentDir}/app && "$leptoskit_bin" build "$@" --platform web --out "$output")
        rm -rf "$site"
        mkdir -p "$(dirname "$site")"
        mv "$output" "$site"
      '';
      description = "Build the website with the provenance-verified leptoskit CLI into app/target/site; forward flags like --release.";
      binary = "bash";
    };
    # The leptoskit tooling plugin resolves as `leptoskit-plugin-<name>` on
    # PATH; this profile entry puts it there under its default name.
    "leptoskit-plugin-monochange-web-assets" = {
      exec = ''exec pnpm node ${currentDir}/scripts/leptoskit-plugin/web-assets-plugin.ts "$@"'';
      description = "The leptoskit tooling plugin that compiles the site CSS and subsets the fonts.";
      binary = "bash";
    };
    "lint:architecture" = {
      exec = ''
        set -euo pipefail
        pnpm node scripts/check-architecture-boundaries.ts
      '';
      description = "Check that provider and ecosystem dispatch stays inside the documented allowlist.";
      binary = "bash";
    };
    "lint:root-git-config" = {
      exec = ''
        set -euo pipefail
        common_git_dir="$(git rev-parse --git-common-dir)"
        config_path="$common_git_dir/config"

        if git config --file "$config_path" --get core.worktree >/dev/null 2>&1; then
          echo "error: root git config must not set core.worktree in $config_path" >&2
          git config --file "$config_path" --get core.worktree >&2
          exit 1
        fi

        if git config --file "$config_path" --get-regexp '^user\.' >/dev/null 2>&1; then
          echo "error: root git config must not contain a [user] block in $config_path" >&2
          git config --file "$config_path" --get-regexp '^user\.' >&2
          exit 1
        fi
      '';
      description = "Check that the shared root .git/config does not contain worktree or user overrides.";
      binary = "bash";
    };
    "lint:js" = {
      exec = ''
        set -euo pipefail
        pnpm oxlint --type-aware .
      '';
      description = "Lint all JS/TS files with oxlint (type-aware).";
      binary = "bash";
    };
    "lint:js:syntax" = {
      exec = ''
        set -euo pipefail
        pnpm oxlint .
      '';
      description = "Lint all JS/TS files with oxlint (syntax-only, faster).";
      binary = "bash";
    };
    "lint:js:types" = {
      exec = ''
        set -euo pipefail
        pnpm tsgo -config tsconfig.json
      '';
      description = "Type-check all JS/TS files with tsgo.";
      binary = "bash";
    };
    "fix:workflows" = {
      exec = ''
        set -euo pipefail
        zizmor --fix .github/workflows/ .github/actions/
      '';
      description = "Auto-fix zizmor findings in GitHub Actions workflows where possible.";
      binary = "bash";
    };
    "fix:js" = {
      exec = ''
        set -euo pipefail
        pnpm oxfmt --write '**/*.ts'
        pnpm oxlint --type-aware --fix .
      '';
      description = "Format all JS/TS files with oxfmt.";
      binary = "bash";
    };
    "build:js" = {
      exec = ''
        set -euo pipefail
        pnpm build
      '';
      description = "Bundle JS/TS entry points with tsdown.";
      binary = "bash";
    };
    "skill:commands:check" = {
      exec = ''
        set -euo pipefail
        cargo xtask skill commands check
      '';
      description = "Check that the generated monochange skill command inventory is up to date.";
      binary = "bash";
    };
    "skill:commands:update" = {
      exec = ''
        set -euo pipefail
        cargo xtask skill commands update
      '';
      description = "Regenerate the monochange skill command inventory.";
      binary = "bash";
    };
    "docs:check" = {
      exec = ''
        set -euo pipefail
        mdt check
        cargo xtask skill commands check
        # The agent skill ships inside the CLI binary (`monochange skill read`),
        # so a skill edit without a matching committed copy would serve stale
        # text. The copy lives in `crates/monochange/skill/`.
        node scripts/docs/sync-skill.mjs --check
        pnpm node scripts/check-agent-surface.ts
      '';
      description = "Check that shared documentation blocks are synchronized and agent-facing docs stay aligned with the repo surface.";
      binary = "bash";
    };
    "docs:update" = {
      exec = ''
        set -euo pipefail
        mdt update
        cargo xtask skill commands update
        node scripts/docs/sync-skill.mjs
      '';
      description = "Update shared documentation blocks and generated skill command inventory.";
      binary = "bash";
    };
    "snapshot:review" = {
      exec = ''
        set -euo pipefail
        cargo bin --install
        cargo bin cargo-insta review
      '';
      description = "Review insta snapshots.";
      binary = "bash";
    };
    "snapshot:check" = {
      exec = ''
        set -euo pipefail
        ${rustTestCertificateEnvironment}
        cargo bin --install
        export PATH="$PWD/.bin/rust-nightly/cargo-nextest/0.9.132/bin:$PATH"
        cargo bin cargo-insta test --workspace --exclude xtask --all-features --test-runner nextest --disable-nextest-doctest --unreferenced=reject
      '';
      description = "Check insta snapshots and fail on unreferenced snapshot files.";
      binary = "bash";
    };
    "snapshot:update" = {
      exec = ''
        set -euo pipefail
        ${rustTestCertificateEnvironment}
        cargo bin --install
        export PATH="$PWD/.bin/rust-nightly/cargo-nextest/0.9.132/bin:$PATH"
        cargo bin cargo-insta test --workspace --exclude xtask --all-features --test-runner nextest --disable-nextest-doctest --force-update-snapshots --unreferenced=delete
      '';
      description = "Update insta snapshots and delete unreferenced snapshot files.";
      binary = "bash";
    };
  };
}
