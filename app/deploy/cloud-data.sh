#!/bin/sh
# Restic encrypts and authenticates every snapshot off the application volume.
# Restore only to a new file. Never replace a live database or its WAL.
set -eu
umask 077
mode="${1:?backup or restore or watch}"
db="${2:?absolute database path}"
: "${RESTIC_REPOSITORY:?set a dedicated backup repository}"
: "${RESTIC_PASSWORD:?set the backup encryption password}"
export RESTIC_CACHE_DIR="${RESTIC_CACHE_DIR:-/tmp/restic-cache}"
check_database() {
	test -s "$1" &&
		test "$(sqlite3 -readonly "$1" 'PRAGMA integrity_check; PRAGMA foreign_key_check;')" = ok &&
		sqlite3 -readonly "$1" 'SELECT id, github_id, session_epoch FROM users LIMIT 0; SELECT id FROM projects LIMIT 0;'
}

case "$mode" in
backup)
	test -s "$db"
	tmp="$(mktemp -d)"
	trap 'rm -rf "$tmp"' EXIT
	sqlite3 -readonly "$db" '.timeout 10000' ".backup '$tmp/app.db'"
	check_database "$tmp/app.db"
	restic backup --host monochange --tag cloud --stdin --stdin-filename app.db <"$tmp/app.db"
	sha256sum "$tmp/app.db" | cut -d ' ' -f 1
	;;
restore)
	snapshot="${3:?exact snapshot id required}"
	digest="${4:?snapshot file sha256 required}"
	case "$snapshot" in *[!0-9a-f]* | '') exit 2 ;; esac
	test "${#snapshot}" -ge 8
	test ! -e "$db" && test ! -e "$db-wal" && test ! -e "$db-shm" || exit 1
	tmp="$(mktemp -d "$(dirname "$db")/.restore.XXXXXXXX")"
	trap 'rm -rf "$tmp"' EXIT
	restic dump "$snapshot" /app.db >"$tmp/app.db"

	test "$(sha256sum "$tmp/app.db" | cut -d ' ' -f 1)" = "$digest"
	check_database "$tmp/app.db"
	ln "$tmp/app.db" "$db"
	;;
watch)
	# Retry transient store failures. Leave retention and deletion with a
	# separate operator identity so the app can use append-only storage.
	while true; do
		sleep 3600

		until "$0" backup "$db"; do
			echo 'Cloud database backup failed, retrying in five minutes' >&2
			sleep 300
		done
	done
	;;
*) exit 2 ;;
esac
