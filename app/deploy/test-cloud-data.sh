#!/usr/bin/env bash
# Exercise a real encrypted backup and restore with the release-upgrade fixtures.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
data="$root/app/deploy/cloud-data.sh"
fixture="$root/fixtures/tests/app-sqlite-release-upgrade"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
export RESTIC_REPOSITORY="$scratch/repository" RESTIC_PASSWORD="disposable-test-repository"
export RESTIC_CACHE_DIR="$scratch/cache"
restic init --quiet
source_db="$scratch/source.db"
restored="$scratch/recovered.db"
for file in legacy-schema seed candidate-schema post-upgrade-writes; do
	sqlite3 -bail "$source_db" <"$fixture/$file.sql"
done
digest="$("$data" backup "$source_db" | tail -1)"
snapshot="$(restic snapshots --json | jq -er '.[0].id')"
if "$data" restore "$restored" "$snapshot" bad; then exit 1; fi
test ! -e "$restored"
if RESTIC_PASSWORD=invalid "$data" restore "$restored" "$snapshot" "$digest" 2>/dev/null; then exit 1; fi
test ! -e "$restored"
touch "$restored-wal"

if "$data" restore "$restored" "$snapshot" "$digest"; then exit 1; fi

rm "$restored-wal"
sqlite3 "$scratch/unrelated.db" 'CREATE TABLE unrelated(x);'

if "$data" backup "$scratch/unrelated.db" 2>/dev/null; then exit 1; fi
"$data" restore "$restored" "$snapshot" "$digest"

if "$data" restore "$restored" "$snapshot" "$digest"; then exit 1; fi
test "$(sqlite3 "$source_db" '.sha3sum --schema')" = "$(sqlite3 "$restored" '.sha3sum --schema')"
test "$(sqlite3 "$restored" 'SELECT count(*) FROM users')" = 4
test "$(sqlite3 "$restored" 'SELECT count(*) FROM client_sessions')" = 1
restic check --read-data
