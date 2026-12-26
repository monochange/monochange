#!/usr/bin/env bash
# Exercise the actual installed Git pre-push hook against disposable repos with
# only local bare remotes. Fixtures use the normal signed commit identity and
# never modify the real project/shared hooks.
set -euo pipefail

export GIT_ALLOW_PROTOCOL=file
export GIT_TERMINAL_PROMPT=0

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
hooks_dir="$(git -C "$repo_root" rev-parse --path-format=absolute --git-path hooks)"
hook_source="$hooks_dir/pre-push"

if [ ! -x "$hook_source" ]; then
	echo "error: missing installed pre-push hook at $hook_source; run devenv shell first" >&2
	exit 1
fi
if [ ! -r "$repo_root/.pre-commit-config.yaml" ]; then
	echo "error: missing .pre-commit-config.yaml; run devenv shell first" >&2
	exit 1
fi
prek_bin="$(sed -n 's/^PREK="\([^"]*\)"$/\1/p' "$hook_source" | head -n 1)"
if [ ! -x "$prek_bin" ]; then
	prek_bin="$(command -v prek || true)"
fi
if [ ! -x "$prek_bin" ]; then
	echo "error: cannot locate the prek executable used by the installed hook" >&2
	exit 1
fi

if [ -d "$repo_root/.devenv/profile/bin" ]; then
	export PATH="$repo_root/.devenv/profile/bin:$PATH"
fi

for tool in git dprint gitleaks shfmt sha256sum; do
	if ! command -v "$tool" >/dev/null 2>&1; then
		echo "error: required test tool is missing from PATH: $tool" >&2
		exit 1
	fi
done

real_hook_hash="$(sha256sum "$hook_source")"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/monochange-pre-push.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT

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
	mkdir -p -- "$(dirname -- "$dir/$path")"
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
	local commit_body
	commit_body="$(git -C "$dir" cat-file -p HEAD)"
	if ! grep -q '^gpgsig ' <<<"$commit_body"; then
		fail_now "fixture commit is not signed; expected the normal signed commit configuration"
	fi
	git -C "$dir" rev-parse HEAD
}

new_bare() {
	local name="$1"
	git init -q --bare --initial-branch=main "$tmp/$name.git"
	printf '%s' "$tmp/$name.git"
}

new_repo() {
	local dir="$1"
	local first_hook_hash second_hook_hash
	git init -q -b main "$dir"
	cp "$repo_root/dprint.json" "$dir/dprint.json"
	cp -L "$repo_root/.pre-commit-config.yaml" "$dir/.pre-commit-config.yaml"
	(cd "$dir" && "$prek_bin" install -c "$dir/.pre-commit-config.yaml" -t pre-push >/dev/null)
	(cd "$dir" && "$repo_root/scripts/lint-pre-push.sh" --install-hook)
	grep -Fq 'export MONOCHANGE_PRE_PUSH_REMOTE_URL="${2:-}"' "$dir/.git/hooks/pre-push" ||
		fail_now "disposable repo hook is missing the latest push URL wrapper"
	first_hook_hash="$(sha256sum "$dir/.git/hooks/pre-push")"
	(cd "$dir" && "$repo_root/scripts/lint-pre-push.sh" --install-hook)
	second_hook_hash="$(sha256sum "$dir/.git/hooks/pre-push")"
	[ "$first_hook_hash" = "$second_hook_hash" ] ||
		fail_now "repeated hook upgrade changed the installed wrapper"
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
	if git --git-dir="$bare" show-ref --exists "$ref" 2>/dev/null; then
		fail "$label: $ref unexpectedly exists on the remote"
		return
	fi
	pass "$label"
}

echo "Using installed hook template: $hook_source"
echo "Using prek: $prek_bin"

token="$(fake_slack_token)"
clean_script=$'#!/usr/bin/env bash\nset -euo pipefail\n\necho clean\n'
bad_script=$'#!/usr/bin/env bash\nif true; then\necho bad\nfi\n'

# Clean push to a new empty bare remote, with a new branch and no destination ref.
clean="$tmp/clean"
new_repo "$clean"
clean_origin="$(new_bare clean-origin)"
git -C "$clean" remote add origin "$clean_origin"
clean_main_sha="$(
	commit_file "$clean" "clean.sh" "$clean_script" "chore: clean base"
)"
push_and_capture "$clean" origin main
expect_push_ok "clean push to empty bare remote"
expect_output "clean push runs secret scan" "Scanning outgoing commits for secrets:"
expect_output "clean push runs formatting check" "Checking formatting for 1 changed file(s)."
expect_remote_ref "clean main reaches origin" "$clean_origin" "refs/heads/main" "$clean_main_sha"

# Split fetch/push URLs: the marker commit is fetched into refs/remotes/origin/fetched
# from the fetch URL while the actual push URL is empty. The installed prek shim
# skips its configured hook in this shape; the direct fallback must still reject.
split="$tmp/split"
new_repo "$split"
split_fetch="$(new_bare split-fetch)"
split_push="$(new_bare split-push)"
git -C "$split" remote add origin "$split_fetch"
git -C "$split" remote set-url --push origin "$split_push"
split_base_sha="$(
	commit_file "$split" "base.sh" "$clean_script" "chore: split base"
)"
git -C "$split" switch -q -c marker
split_marker_sha="$(
	commit_file "$split" "secret.txt" "$(printf '%s\n' "$token")" "chore: split marker"
)"
git --git-dir="$split_fetch" fetch -q "$split" "refs/heads/marker:refs/heads/fetched"
git -C "$split" fetch -q origin
[ "$(git -C "$split" rev-parse refs/remotes/origin/fetched)" = "$split_marker_sha" ] ||
	fail_now "split fixture did not create refs/remotes/origin/fetched"
[ "$(git -C "$split" remote get-url origin)" != "$(git -C "$split" remote get-url --push origin)" ] ||
	fail_now "split fixture does not have separate fetch and push URLs"

push_and_capture "$split" --dry-run origin HEAD:refs/heads/review
expect_push_rejected "split URL dry-run push with fetched marker"
expect_output "split URL rejection scans full history" "Scanning outgoing commits for secrets: $split_marker_sha"
expect_output "split URL rejection comes from gitleaks" "slack-bot-token"

push_and_capture "$split" origin HEAD:refs/heads/review
expect_push_rejected "split URL push with fetched marker"
expect_remote_missing "rejected split URL push leaves destination ref absent" "$split_push" "refs/heads/review"

# Clean success in the same split-URL/no-destination-ref shape.
git -C "$split" switch -q main
push_and_capture "$split" origin main
expect_push_ok "clean split URL push with no destination ref"
expect_remote_ref "clean split URL branch reaches push remote" "$split_push" "refs/heads/main" "$split_base_sha"

run_two_push_url_case() {
	local label="$1"
	local tracking="$2"
	local dir="$tmp/two-push-$label"
	local bare_a bare_b marker_sha
	new_repo "$dir"
	bare_a="$(new_bare "two-push-a-$label")"
	bare_b="$(new_bare "two-push-b-$label")"
	commit_file "$dir" "base.sh" "$clean_script" "chore: two-push base" >/dev/null
	marker_sha="$(commit_file "$dir" "marker.txt" "$(printf '%s\n' "$token")" "chore: two-push marker")"
	git --git-dir="$bare_a" fetch -q "$dir" "HEAD:refs/heads/main"
	git --git-dir="$bare_a" fetch -q "$dir" "HEAD:refs/heads/fetched"
	git --git-dir="$bare_a" symbolic-ref HEAD refs/heads/main
	git -C "$dir" remote add origin "$bare_a"
	git -C "$dir" remote set-url --push origin "$bare_a"
	git -C "$dir" remote set-url --add --push origin "$bare_b"
	if [ "$tracking" -eq 1 ]; then
		git -C "$dir" fetch -q origin
		[ "$(git -C "$dir" rev-parse refs/remotes/origin/fetched)" = "$marker_sha" ] ||
			fail_now "two-push tracking fixture is missing refs/remotes/origin/fetched"
	else
		[ -z "$(git -C "$dir" for-each-ref --format='%(refname)' refs/remotes/origin)" ] ||
			fail_now "two-push no-tracking fixture unexpectedly has tracking refs"
	fi
	push_and_capture "$dir" origin HEAD:refs/heads/review
	expect_push_rejected "two push URLs ($label) reject marker on second destination"
	expect_output "two push URLs ($label) gitleaks reason" "slack-bot-token"
	expect_output "two push URLs ($label) scans marker for second URL" \
		"Scanning outgoing commits for secrets: $marker_sha"
	expect_remote_missing "two push URLs ($label) leaves second destination without review ref" \
		"$bare_b" "refs/heads/review"
}

run_two_push_url_case "tracking" 1
run_two_push_url_case "no-tracking" 0

# Non-HEAD destination ref without HEAD still contributes its advertised commit
# as a baseline; only the new commit is scanned and formatted.
no_head="$tmp/no-head"
new_repo "$no_head"
no_head_origin="$(new_bare no-head-origin)"
git -C "$no_head" remote add origin "$no_head_origin"
first_sha="$(
	commit_file "$no_head" "first.sh" "$clean_script" "chore: first commit"
)"
git -C "$no_head" branch other "$first_sha"
git --git-dir="$no_head_origin" fetch -q "$no_head" "refs/heads/other:refs/heads/other"
git --git-dir="$no_head_origin" symbolic-ref HEAD refs/heads/main
[ -z "$(git ls-remote "$no_head_origin" | awk -F '\t' '$2 == "HEAD" { print $1 }')" ] ||
	fail_now "no-HEAD fixture unexpectedly advertises HEAD"
git -C "$no_head" switch -q -c feature
new_sha="$(
	commit_file "$no_head" "second.sh" "$clean_script" "chore: second commit"
)"
push_and_capture "$no_head" origin HEAD:refs/heads/feature
expect_push_ok "no-HEAD non-HEAD baseline push"
expect_output "no-HEAD baseline excludes non-HEAD commit" \
	"Scanning outgoing commits for secrets: $new_sha (excluding 1 verified advertised commit(s))"
expect_output "no-HEAD baseline scans only the new commit" "1 commits scanned."
expect_output "no-HEAD baseline formats only the new file" "Checking formatting for 1 changed file(s)."
expect_remote_ref "feature reaches no-HEAD origin" "$no_head_origin" "refs/heads/feature" "$new_sha"

# Non-ASCII paths are emitted NUL-delimited and checked from committed blobs.
unicode="$tmp/unicode"
new_repo "$unicode"
unicode_origin="$(new_bare unicode-origin)"
git -C "$unicode" remote add origin "$unicode_origin"
commit_file "$unicode" "café.sh" "$bad_script" "chore: unformatted unicode file" >/dev/null
push_and_capture "$unicode" origin HEAD:refs/heads/unicode
expect_push_rejected "unformatted unicode filename push"
expect_output "unicode formatting rejection runs dprint" "Checking formatting for 1 changed file(s)."
expect_output "unicode formatting rejection reports the file" "café.sh"
expect_remote_missing "rejected unicode branch stays off origin" "$unicode_origin" "refs/heads/unicode"

# Detached, non-HEAD, multi-ref, and deletion handling.
refs="$tmp/refs"
new_repo "$refs"
refs_origin="$(new_bare refs-origin)"
git -C "$refs" remote add origin "$refs_origin"
refs_main_sha="$(
	commit_file "$refs" "clean.sh" "$clean_script" "chore: refs base"
)"
push_and_capture "$refs" origin main
expect_push_ok "refs fixture base push"

git -C "$refs" switch -q -c side
commit_file "$refs" "secret-side.txt" "$(printf '%s\n' "$token")" "chore: non-HEAD secret" >/dev/null
git -C "$refs" switch -q main
push_and_capture "$refs" origin side
expect_push_rejected "non-HEAD secret branch push"
expect_remote_missing "rejected non-HEAD branch stays off origin" "$refs_origin" "refs/heads/side"

git -C "$refs" switch -q -c multi-clean main
commit_file "$refs" "multi-clean.sh" "$clean_script" "chore: clean multi branch" >/dev/null
git -C "$refs" branch multi-secret side
git -C "$refs" switch -q main
push_and_capture "$refs" origin multi-clean multi-secret
expect_push_rejected "multi-ref push containing a secret"
expect_remote_missing "rejected multi-ref clean branch stays off origin" "$refs_origin" "refs/heads/multi-clean"
expect_remote_missing "rejected multi-ref secret branch stays off origin" "$refs_origin" "refs/heads/multi-secret"

git -C "$refs" switch -q --detach main
detached_clean_sha="$(
	commit_file "$refs" "detached-clean.sh" "$clean_script" "chore: clean detached commit"
)"
push_and_capture "$refs" origin "HEAD:refs/heads/detached-clean"
expect_push_ok "clean detached HEAD push"
expect_remote_ref "detached-clean reaches origin" "$refs_origin" "refs/heads/detached-clean" "$detached_clean_sha"

git -C "$refs" switch -q --detach main
commit_file "$refs" "detached-secret.txt" "$(printf '%s\n' "$token")" "chore: secret detached commit" >/dev/null
push_and_capture "$refs" origin "HEAD:refs/heads/detached-secret"
expect_push_rejected "detached HEAD secret push"
expect_remote_missing "rejected detached branch stays off origin" "$refs_origin" "refs/heads/detached-secret"

push_and_capture "$refs" origin --delete detached-clean
expect_push_ok "branch deletion push"
expect_output "deletion push reports nothing to check" "No outgoing commits to check."
expect_remote_missing "deleted branch is removed from origin" "$refs_origin" "refs/heads/detached-clean"

# Malformed ref input fails closed through the actual installed hook.
set +e
malformed_out="$(
	cd "$clean" && printf '%s\n' 'not-a-ref-update' | "$clean/.git/hooks/pre-push" \
		origin "$clean_origin" 2>&1
)"
malformed_rc=$?
set -e
if [ "$malformed_rc" -eq 0 ] || [[ "$malformed_out" != *"malformed ref update"* ]]; then
	printf '%s\n' "$malformed_out" >&2
	fail "malformed input fails closed"
else
	pass "malformed input fails closed"
fi

if [ "$(sha256sum "$hook_source")" != "$real_hook_hash" ]; then
	fail_now "tests changed the real project/shared pre-push hook"
fi

if [ "$failed" -ne 0 ]; then
	echo "pre-push hook tests failed" >&2
	exit 1
fi

echo "All pre-push hook tests passed."
