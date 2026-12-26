#!/usr/bin/env bash
# Exercise the actual fast pre-push hook against disposable repositories with
# only local bare remotes. Fake secret markers are created only in those
# temporary repositories, never in this checkout.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
hook_script="$repo_root/scripts/lint-pre-push.sh"
generated_hook="$repo_root/.devenv/profile/bin/lint:pre-push"

if [ -z "${PRE_PUSH_HOOK_ENTRY:-}" ] && [ -x "$generated_hook" ]; then
	hook_entry="$generated_hook"
else
	hook_entry="${PRE_PUSH_HOOK_ENTRY:-$hook_script}"
fi

[ -x "$hook_entry" ] || {
	echo "error: pre-push hook entry is not executable: $hook_entry" >&2
	exit 1
}

if [ -d "$repo_root/.devenv/profile/bin" ]; then
	export PATH="$repo_root/.devenv/profile/bin:$PATH"
fi

for tool in git dprint gitleaks shfmt; do
	if ! command -v "$tool" >/dev/null 2>&1; then
		echo "error: required test tool is missing from PATH: $tool" >&2
		exit 1
	fi
done

tmp="$(mktemp -d "${TMPDIR:-/tmp}/monochange-pre-push.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT

# Isolate disposable repositories from the user's global/system Git config.
export GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_GLOBAL="$tmp/gitconfig"
: >"$GIT_CONFIG_GLOBAL"
export GIT_TERMINAL_PROMPT=0

failed=0
push_out=""
push_rc=0
push_ms=0

now_ms() {
	date +%s%3N
}

pass() {
	echo "PASS: $1"
}

fail() {
	echo "FAIL: $1" >&2
	failed=1
}

fail_now() {
	echo "FAIL: $1" >&2
	exit 1
}

write_file() {
	local dir="$1"
	local path="$2"
	local content="$3"
	mkdir -p "$(dirname "$dir/$path")"
	printf '%s' "$content" >"$dir/$path"
}

commit_file() {
	local dir="$1"
	local path="$2"
	local content="$3"
	local message="$4"
	write_file "$dir" "$path" "$content"
	git -C "$dir" add -- "$path"
	git -C "$dir" commit -q -m "$message"
	git -C "$dir" rev-parse HEAD
}

new_bare() {
	local name="$1"
	git init -q --bare --initial-branch=main "$tmp/$name.git"
	printf '%s' "$tmp/$name.git"
}

install_hook() {
	local dir="$1"
	mkdir -p "$dir/.git/hooks"
	printf '#!/usr/bin/env bash\nexec %q "$@"\n' "$hook_entry" >"$dir/.git/hooks/pre-push"
	chmod +x "$dir/.git/hooks/pre-push"
}

new_repo() {
	local dir="$1"
	git init -q -b main "$dir"
	git -C "$dir" config user.name "Test User"
	git -C "$dir" config user.email "test@example.invalid"
	cp "$repo_root/dprint.json" "$dir/dprint.json"
	install_hook "$dir"
}

fake_slack_token() {
	local prefix="xoxb-"
	local suffix="123456789012-123456789012-abcdefghijklmnopqrstuvwx"
	printf '%s%s' "$prefix" "$suffix"
}

push_and_capture() {
	local dir="$1"
	shift
	local started finished
	started="$(now_ms)"
	push_out=""
	push_rc=0
	set +e
	push_out="$(git -C "$dir" push "$@" 2>&1)"
	push_rc=$?
	set -e
	finished="$(now_ms)"
	push_ms=$((finished - started))
	printf 'TIME: %sms  git push %s\n' "$push_ms" "$*"
}

expect_push_ok() {
	local label="$1"
	if [ "$push_rc" -ne 0 ]; then
		printf '%s\n' "$push_out" >&2
		fail "$label: expected push to succeed (rc=$push_rc)"
		return
	fi
	pass "$label"
}

expect_push_rejected() {
	local label="$1"
	if [ "$push_rc" -eq 0 ]; then
		printf '%s\n' "$push_out" >&2
		fail "$label: expected push to be rejected"
		return
	fi
	pass "$label"
}

expect_output() {
	local label="$1"
	local needle="$2"
	case "$push_out" in
	*"$needle"*) ;;
	*)
		printf '%s\n' "$push_out" >&2
		fail "$label: hook output is missing: $needle"
		;;
	esac
}

remote_ref() {
	local bare="$1"
	local ref="$2"
	git --git-dir="$bare" rev-parse --verify --quiet "$ref" 2>/dev/null || true
}

expect_remote_ref() {
	local label="$1"
	local bare="$2"
	local ref="$3"
	local expected="$4"
	local actual
	actual="$(remote_ref "$bare" "$ref")"
	if [ "$actual" != "$expected" ]; then
		fail "$label: $ref is '$actual', expected '$expected'"
		return
	fi
	pass "$label"
}

expect_remote_missing() {
	local label="$1"
	local bare="$2"
	local ref="$3"
	if git --git-dir="$bare" show-ref --verify --quiet "$ref"; then
		fail "$label: $ref unexpectedly exists on the remote"
		return
	fi
	pass "$label"
}

run_hook_expect_failure() {
	local label="$1"
	local input="$2"
	local expected="$3"
	local started finished elapsed output rc
	started="$(now_ms)"
	set +e
	output="$(
		cd "$work" && printf '%b' "$input" | "$hook_entry" origin "$origin" 2>&1
	)"
	rc=$?
	set -e
	finished="$(now_ms)"
	elapsed=$((finished - started))
	printf 'TIME: %sms  direct hook %s\n' "$elapsed" "$label"

	if [ "$rc" -eq 0 ]; then
		printf '%s\n' "$output" >&2
		fail "$label: expected hook to fail closed"
		return
	fi
	case "$output" in
	*"$expected"*) pass "$label" ;;
	*)
		printf '%s\n' "$output" >&2
		fail "$label: hook error is missing: $expected"
		;;
	esac
}

echo "Using hook entry: $hook_entry"

work="$tmp/work"
new_repo "$work"
origin="$(new_bare origin)"
other="$(new_bare other)"
git -C "$work" remote add origin "$origin"
git -C "$work" remote add other "$other"

token="$(fake_slack_token)"
zero_sha="0000000000000000000000000000000000000000"

main_sha="$(
	commit_file "$work" "clean.sh" $'#!/usr/bin/env bash\nset -euo pipefail\n\necho clean\n' "chore: initial clean commit"
)"

# Initial clean push to the local bare destination.
push_and_capture "$work" origin main
expect_push_ok "clean initial push"
expect_remote_ref "initial main reaches origin" "$origin" "refs/heads/main" "$main_sha"

# A clean new branch only needs to scan its outgoing commit and uses the
# destination's tracking refs as the base.
git -C "$work" switch -q -c feature
feature_sha="$(
	commit_file "$work" "feature.sh" \
		$'#!/usr/bin/env bash\nset -euo pipefail\n\necho feature\n' "feat: clean branch commit"
)"
push_and_capture "$work" origin feature
expect_push_ok "clean new branch push"
expect_output "new branch range uses destination tracking ref" "refs/remotes/origin/main"
expect_output "clean new branch scans outgoing commits" "Scanning outgoing commits for secrets:"
expect_output "clean new branch checks formatting" "Checking formatting for"
expect_remote_ref "feature reaches origin" "$origin" "refs/heads/feature" "$feature_sha"

# Poison another remote with a fake secret marker, then push a new branch
# containing that commit to origin. The old --not --remotes logic skipped the
# commit because other/main contained it; the hook must reject it for origin.
git -C "$work" switch -q -c other-seed main
secret_sha="$(
	commit_file "$work" "secret-on-other.txt" "$(printf '%s\n' "$token")" "chore: other remote contains marker"
)"
git --git-dir="$other" fetch -q "$work" "refs/heads/other-seed:refs/heads/main"
git -C "$work" fetch -q other
git --git-dir="$other" show-ref --verify --quiet refs/heads/main || fail_now "failed to seed other remote"
other_sha="$(remote_ref "$other" "refs/heads/main")"
[ "$other_sha" = "$secret_sha" ] || fail_now "other remote did not receive the marker commit"
other_tracking="$(git -C "$work" rev-parse --verify --quiet refs/remotes/other/main)"
[ "$other_tracking" = "$secret_sha" ] || fail_now "other tracking ref was not updated"
git -C "$work" branch poison-new "$secret_sha"
git -C "$work" switch -q main

push_and_capture "$work" origin poison-new
expect_push_rejected "new branch with secret on another remote"
expect_output "rejection comes from gitleaks" "slack-bot-token"
expect_remote_missing "rejected new branch stays off origin" "$origin" "refs/heads/poison-new"

# Non-HEAD and multi-ref pushes: HEAD stays on main while side refs point at
# both clean and poisoned commits.
git -C "$work" branch multi-clean "$main_sha"
git -C "$work" branch multi-secret "$secret_sha"
push_and_capture "$work" origin multi-secret
expect_push_rejected "non-HEAD secret branch push"
expect_remote_missing "rejected non-HEAD branch stays off origin" "$origin" "refs/heads/multi-secret"

push_and_capture "$work" origin multi-clean multi-secret
expect_push_rejected "multi-ref push containing a secret"
expect_remote_missing "rejected multi-ref clean branch stays off origin" "$origin" "refs/heads/multi-clean"
expect_remote_missing "rejected multi-ref secret branch stays off origin" "$origin" "refs/heads/multi-secret"

git -C "$work" branch multi-clean-2 "$feature_sha"
push_and_capture "$work" origin multi-clean multi-clean-2
expect_push_ok "clean multi-ref push"
expect_remote_ref "multi-clean reaches origin" "$origin" "refs/heads/multi-clean" "$main_sha"
expect_remote_ref "multi-clean-2 reaches origin" "$origin" "refs/heads/multi-clean-2" "$feature_sha"

# Detached HEAD pushes derive the range from the pushed ref update, not from
# a checked-out branch name.
git -C "$work" switch -q --detach main
detached_clean_sha="$(
	commit_file "$work" "detached-clean.sh" \
		$'#!/usr/bin/env bash\nset -euo pipefail\n\necho detached\n' "chore: clean detached commit"
)"
push_and_capture "$work" origin "HEAD:refs/heads/detached-clean"
expect_push_ok "clean detached HEAD push"
expect_remote_ref "detached-clean reaches origin" "$origin" "refs/heads/detached-clean" "$detached_clean_sha"

git -C "$work" switch -q --detach main
commit_file "$work" "detached-secret.txt" "$(printf '%s\n' "$token")" "chore: secret detached commit" >/dev/null
push_and_capture "$work" origin "HEAD:refs/heads/detached-secret"
expect_push_rejected "detached HEAD secret push"
expect_remote_missing "rejected detached branch stays off origin" "$origin" "refs/heads/detached-secret"

# Formatting failures reject the push through the hook as well.
git -C "$work" switch -q -c format-bad main
format_sha="$(
	commit_file "$work" "bad-format.sh" $'#!/usr/bin/env bash\nif true; then\necho bad\nfi\n' "chore: unformatted file"
)"
push_and_capture "$work" origin format-bad
expect_push_rejected "unformatted branch push"
expect_output "formatting rejection runs dprint" "Checking formatting for"
expect_remote_missing "rejected unformatted branch stays off origin" "$origin" "refs/heads/format-bad"

# Formatting is checked against the pushed commit even when it is not checked
# out in the working tree.
git -C "$work" switch -q main
git -C "$work" switch -q -c format-non-head main
commit_file "$work" "bad-non-head.sh" $'#!/usr/bin/env bash\nif true; then\necho bad\nfi\n' \
	"chore: unformatted non-HEAD branch" >/dev/null
git -C "$work" switch -q main
push_and_capture "$work" origin format-non-head
expect_push_rejected "non-HEAD unformatted branch push"
expect_output "non-HEAD formatting rejection runs dprint" "Checking formatting for"
expect_remote_missing "rejected non-HEAD unformatted branch stays off origin" "$origin" "refs/heads/format-non-head"

# Pushing directly to a bare URL does not identify a configured destination
# remote, so the hook falls back to the full pushed history conservatively.
git -C "$work" switch -q main
git -C "$work" branch -f direct-poison "$secret_sha"
push_and_capture "$work" "$origin" "direct-poison:refs/heads/direct-poison"
expect_push_rejected "direct URL push falls back conservatively"
expect_output "direct URL fallback scans full history" "Scanning outgoing commits for secrets: $secret_sha"
expect_remote_missing "rejected direct URL branch stays off origin" "$origin" "refs/heads/direct-poison"

# prek consumes stdin, so the installed shim captures it and hands the full
# update list to the hook through MONOCHANGE_PRE_PUSH_INPUT.
captured_input="$tmp/captured-input"
printf 'refs/heads/captured-clean %s refs/heads/captured-clean %s\n' \
	"$main_sha" "$zero_sha" >"$captured_input"
printf 'refs/heads/captured-secret %s refs/heads/captured-secret %s\n' \
	"$secret_sha" "$zero_sha" >>"$captured_input"
started="$(now_ms)"
set +e
captured_output="$(
	cd "$work" && env MONOCHANGE_PRE_PUSH_INPUT="$captured_input" \
		"$hook_entry" origin "$origin" </dev/null 2>&1
)"
captured_rc=$?
set -e
finished="$(now_ms)"
printf 'TIME: %sms  captured multi-ref input\n' "$((finished - started))"

if [ "$captured_rc" -eq 0 ]; then
	printf '%s\n' "$captured_output" >&2
	fail "captured multi-ref input: expected rejection"
elif [[ "$captured_output" != *"slack-bot-token"* ]]; then
	printf '%s\n' "$captured_output" >&2
	fail "captured multi-ref input: rejection did not come from gitleaks"
else
	pass "captured multi-ref input scans every ref"
fi

# Malformed or unreadable ref updates must fail closed instead of skipping.
run_hook_expect_failure "malformed ref update fails closed" "not-a-ref-update\n" "malformed ref update"
run_hook_expect_failure "invalid local object fails closed" \
	"refs/heads/x notasha refs/heads/x $zero_sha\n" "invalid local object name"
run_hook_expect_failure "missing local commit fails closed" \
	"refs/heads/x 1111111111111111111111111111111111111111 refs/heads/x $zero_sha\n" \
	"is not a commit in this repository"

# The devenv prek shim patch captures raw stdin before prek consumes it and is
# idempotent across repeated shell entries.
shim_repo="$tmp/shim-repo"
new_repo "$shim_repo"
cat >"$shim_repo/.git/hooks/pre-push" <<'SHIM'
#!/bin/sh
# File generated by prek: https://github.com/j178/prek
HERE="$(cd "$(dirname "$0")" && pwd)"
PREK="${PREK:-/bin/false}"
exec "$PREK" hook-impl --hook-dir "$HERE" --script-version 4 --hook-type=pre-push --config="test" -- "$@"
SHIM
chmod +x "$shim_repo/.git/hooks/pre-push"
(cd "$shim_repo" && "$hook_script" --install-prek-shim)
grep -q '^# monochange: pre-push input capture$' "$shim_repo/.git/hooks/pre-push" ||
	fail_now "prek shim patch did not mark the hook"
(cd "$shim_repo" && "$hook_script" --install-prek-shim)
marker_count="$(grep -c '^# monochange: pre-push input capture$' "$shim_repo/.git/hooks/pre-push")"
[ "$marker_count" -eq 1 ] || fail_now "prek shim patch is not idempotent"
fake_prek="$tmp/fake-prek"
cat >"$fake_prek" <<'FAKE'
#!/usr/bin/env bash
[ -n "${MONOCHANGE_PRE_PUSH_INPUT:-}" ] || {
	echo "missing captured input" >&2
	exit 1
}
[ -r "$MONOCHANGE_PRE_PUSH_INPUT" ] || {
	echo "unreadable captured input" >&2
	exit 1
}
cat "$MONOCHANGE_PRE_PUSH_INPUT"
FAKE
chmod +x "$fake_prek"
captured_lines="$(
	printf 'refs/heads/a %s refs/heads/a %s\nrefs/heads/b %s refs/heads/b %s\n' \
		"$main_sha" "$zero_sha" "$secret_sha" "$zero_sha"
)"
hook_capture="$(printf '%s\n' "$captured_lines" | PREK="$fake_prek" "$shim_repo/.git/hooks/pre-push" origin "$origin")"
[ "$hook_capture" = "$captured_lines" ] || fail_now "prek shim patch did not preserve full pre-push input"
pass "prek shim patch captures every pushed ref idempotently"

if [ "$failed" -ne 0 ]; then
	echo "pre-push hook tests failed" >&2
	exit 1
fi

echo "All pre-push hook tests passed."
