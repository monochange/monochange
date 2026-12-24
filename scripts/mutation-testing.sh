#!/usr/bin/env bash
# Run mutation testing across all workspace crates with per-crate timeouts.
# Heavy crates (monochange_core, monochange_config) get longer timeouts.
#
# Usage:
#   ./scripts/mutation-testing.sh [crate-name]
#   ./scripts/mutation-testing.sh --all
#   ./scripts/mutation-testing.sh --cohorts

set -euo pipefail

REPORT_DIR="${MUTANTS_REPORT_DIR:-mutants-report}"
mkdir -p "$REPORT_DIR"

CRATES=(
	monochange_semver
	monochange_core
	monochange_graph
	monochange_config
	monochange_analysis
	monochange_cargo
	monochange_hosting
	monochange_lint
	monochange_test_helpers
	monochange_npm
	monochange_dart
	monochange_deno
	monochange_ecmascript
	monochange_gitea
	monochange_github
	monochange_gitlab
	monochange_linting
	monochange
)

# Files that plan, name, and sync release cohorts. `--cohorts` mutates only these,
# because a run over all of `monochange` reaches its timeout before most of them.
COHORT_FILES=(
	crates/monochange_core/src/cohort.rs
	crates/monochange_config/src/cohort.rs
	crates/monochange_hosting/src/cohort.rs
	crates/monochange_github/src/cohort.rs
	crates/monochange/src/cohort*.rs
	crates/monochange/src/release_cut.rs
)

# Crates with many mutants need more time.
get_timeout() {
	local crate="$1"
	case "$crate" in
	monochange_core) echo "1800" ;;    # 30 minutes
	monochange_config) echo "1800" ;;  # 30 minutes
	monochange) echo "1200" ;;         # 20 minutes
	monochange_analysis) echo "900" ;; # 15 minutes
	*) echo "600" ;;                   # 10 minutes
	esac
}

# Usage: run_mutants <crate> [timeout-seconds] [cargo-mutants options...]
run_mutants() {
	local crate="$1"
	local timeout_seconds="${2:-$(get_timeout "$crate")}"
	local options=("${@:3}")

	echo "=== Running mutants for $crate (timeout: ${timeout_seconds}s) ==="

	if timeout "$timeout_seconds" cargo mutants -p "$crate" --no-shuffle --output "$REPORT_DIR/$crate" "${options[@]}" </dev/null 2>&1 | tee -a "$REPORT_DIR/$crate.out"; then
		echo "ok       $crate"
	else
		local exit_code=$?

		if [ "$exit_code" -eq 124 ]; then
			echo "TIMEOUT  $crate (exceeded ${timeout_seconds}s)"
		else
			echo "FAIL     $crate (exit $exit_code)"
		fi
	fi
	echo ""
}

if [ "${1:-}" = "--all" ] || [ -z "${1:-}" ]; then
	for crate in "${CRATES[@]}"; do
		run_mutants "$crate"
	done
elif [ "$1" = "--cohorts" ]; then
	for crate in monochange_core monochange_config monochange_hosting monochange_github monochange; do
		files=()

		for file in "${COHORT_FILES[@]}"; do
			case "$file" in
			"crates/$crate/"*) files+=(--file "$file") ;;
			esac
		done

		run_mutants "$crate" "${MUTANTS_COHORT_TIMEOUT:-21600}" "${files[@]}"
	done
else
	run_mutants "$1"
fi

# Generate a summary report.
echo "=== Mutation Testing Summary ===" | tee "$REPORT_DIR/summary.txt"

for crate in "${CRATES[@]}"; do
	out="$REPORT_DIR/$crate.out"
	if [ -f "$out" ]; then
		caught=$(grep -c "^ok.*caught" "$out" 2>/dev/null || true)
		missed=$(grep -c "^MISSED" "$out" 2>/dev/null || true)
		timeouts=$(grep -c "^TIMEOUT" "$out" 2>/dev/null || true)
		echo "$crate: $missed missed, $caught caught, $timeouts timeouts" | tee -a "$REPORT_DIR/summary.txt"
	else
		echo "$crate: no report" | tee -a "$REPORT_DIR/summary.txt"
	fi
done
