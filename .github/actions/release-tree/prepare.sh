#!/usr/bin/env bash
# Prepare a release in the current checkout and commit it locally.
#
# This runs the same `monochange run release` as the `release-pr` job in
# ci.yml, without `--commit` and `--create-pr`: nothing leaves the runner.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

# Run a copy of the CLI: the release bumps the workspace version, and a later
# step may rebuild `target/debug/monochange` while the release still runs.
cargo build --locked --quiet --package monochange --bin monochange
bin_dir="$(mktemp -d)"
cp target/debug/monochange "$bin_dir/"
export PATH="$bin_dir:$PATH"

# Right after a release no changeset is pending. Rehearse one anyway, or the
# release would change nothing.
if ! find .changeset -type f -name '*.md' -print -quit 2>/dev/null | grep -q .; then
	mkdir -p .changeset
	cp .github/actions/release-tree/changeset.md .changeset/release-rehearsal.md
fi

monochange run release

git add --all
git -c user.name=release-rehearsal -c user.email=release-rehearsal@localhost \
	commit --quiet --message "chore(release): rehearse release"
git --no-pager show --stat --format='Release tree: %h %s' HEAD
