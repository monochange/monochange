#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd -- "$script_dir/.." && pwd)"

if [[ -n "${MONOCHANGE_BIN:-}" ]]; then
	mc_cmd=("$MONOCHANGE_BIN")
else
	mc_cmd=(cargo run -p monochange --bin monochange --manifest-path "$repo_root/Cargo.toml" --)
fi

examples=(
	frozen-release-cuts
	github-cargo-quickstart
	github-npm-quickstart
	gitlab-external-publish
	internal-only-workspace
	mixed-workspace
	public-packages-placeholder-publish
	release-cohorts
	release-pr-workflow
)

for example in "${examples[@]}"; do
	example_dir="$script_dir/$example"
	echo "== validating $example =="
	(
		cd "$example_dir"
		trap 'rm -rf .monochange/local; rmdir .monochange 2>/dev/null || true' EXIT
		"${mc_cmd[@]}" format --check
		"${mc_cmd[@]}" step validate
		"${mc_cmd[@]}" check
		"${mc_cmd[@]}" next --format json >/dev/null
		preview_args=(--diff)
		# A workspace with release cohorts cannot be previewed without selecting them.
		if grep -q '^\[cohort\.' monochange.toml; then
			preview_args+=(--cohort all)
		fi
		"${mc_cmd[@]}" preview "${preview_args[@]}" >/dev/null
	)
done

echo "All ${#examples[@]} repo-shaped examples passed format/validate/check/next/preview."
