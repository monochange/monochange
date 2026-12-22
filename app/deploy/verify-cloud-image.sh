#!/usr/bin/env bash
# Run the built image the way leptoskit Cloud runs it: unprivileged, on a
# read-only root with 128 MiB of /tmp, one volume at /data, the memory of the
# environment's size, and settings from the environment alone. No Cloud account or production credential is involved.
set -euo pipefail
image="${1:?image required}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
rest_server="restic/rest-server:0.14.0@sha256:d2aff06f47eb38637dff580c3e6bce4af98f386c396a25d32eb6727ec96214a5"
name="monochange-cloud-smoke"
port="${VERIFY_IMAGE_PORT:-3000}"
base="http://127.0.0.1:${port}"
scratch="$(mktemp -d)"

cleanup() {
	docker logs "$name" 2>/dev/null || true
	docker rm -f "$name" "$name-backups" >/dev/null 2>&1 || true
	docker volume rm -f "$name-staging" "$name-production" >/dev/null 2>&1 || true
	docker network rm "$name" >/dev/null 2>&1 || true
	rm -rf "$scratch"
}
trap cleanup EXIT

fail() {
	printf 'error: %s\n' "$*" >&2

	exit 1
}

# What the Cloud runtime gives every process, and the secrets this one needs.
pod=(
	--read-only --tmpfs /tmp:rw,mode=1777,size=128m
	--cap-drop ALL --security-opt no-new-privileges
	--network "$name"
	-e PORT=3000 -e DATABASE_URL=sqlite:///data/app.db
	-e JWT_SECRET=ci-cloud-test-signing-key-not-a-secret
	-e TOKEN_ENCRYPTION_KEY=ci-cloud-test-token-encryption-key
	-e GITHUB_CLIENT_ID=ci-cloud-client -e GITHUB_CLIENT_SECRET=ci-cloud-client-secret
)
backups=(
	-v "$scratch/tls/public.crt:/tls/public.crt:ro"
	-e SSL_CERT_FILE=/tls/public.crt
	-e "RESTIC_REPOSITORY=rest:https://$name-backups:8000/monochange"
	-e RESTIC_PASSWORD=disposable-test-repository -e RESTIC_CACHE_DIR=/tmp/restic-cache
)

# A new Cloud volume belongs to root and is writable by the pod's group alone.
new_volume() {
	docker volume create "$1" >/dev/null
	docker run --rm --user 0:0 --entrypoint sh -v "$1:/data" "$image" \
		-c 'chown 0:1000 /data && chmod 2775 /data'
}

# start <environment> <volume> [docker options...]
start() {
	local environment="$1" volume="$2" memory=128m

	shift 2
	test "$environment" != production || memory=1g
	docker rm -f "$name" >/dev/null 2>&1 || true
	docker run -d --name "$name" --memory "$memory" -p "127.0.0.1:${port}:3000" "${pod[@]}" \
		-e "LEPTOSKIT_ENVIRONMENT=$environment" \
		-e "LEPTOSKIT_PUBLIC_ORIGIN=https://$environment.example.test" \
		-v "$volume:/data" "$@" "$image" >/dev/null

	# Cloud asks every second for five minutes, and restarts what exits.
	for _ in $(seq 120); do
		if curl --fail --silent --max-time 5 "$base/healthz" -o /dev/null; then
			curl --fail --silent --show-error "$base/readyz" -o /dev/null

			return
		fi

		test "$(docker inspect --format '{{.State.Running}}' "$name")" = true ||
			fail "the $environment environment didn't start"
		sleep 1
	done

	fail "the $environment environment didn't answer /healthz"
}

# refuses <message> <environment> <volume> [docker options...]
refuses() {
	local message="$1" environment="$2" volume="$3" output

	shift 3

	if output="$(timeout 60 docker run --rm "${pod[@]}" -e "LEPTOSKIT_ENVIRONMENT=$environment" \
		-v "$volume:/data" "$@" "$image" 2>&1)"; then
		fail "the image started without: $message"
	fi

	grep -Fq "$message" <<<"$output" || fail "expected '$message', got: $output"
}

query() {
	docker run --rm -i --network none --entrypoint sqlite3 -v "$1:/data" "$image" -bail /data/app.db "${@:2}"
}

# signs_in_at <host>: GitHub sends people back to this host after signing in.
signs_in_at() {
	local page

	page="$(curl --fail --silent --show-error "$base/login")"
	grep -Fq "redirect_uri=https%3A%2F%2F$1%2Fauth%2Fcallback" <<<"$page" ||
		fail "sign-in doesn't return to $1"
}

docker network create "$name" >/dev/null

# Cloud reads these files out of the image to serve them from its edge, and
# refuses links.
docker run --rm --network none --entrypoint sh "$image" -c '
	test "$(id -u)" = 1000 &&
	test -f /app/dist/pkg/site/monochange_app.css &&
	test -z "$(find /app/dist/pkg ! -type f ! -type d)"
' || fail "the image doesn't hold the site's /pkg files at /app/dist/pkg"

# A test environment starts with an empty database, keeps it, and signs people
# in at its own address.
new_volume "$name-staging"
start staging "$name-staging"
signs_in_at staging.example.test
docker stop --time 30 "$name" >/dev/null
test "$(docker inspect --format '{{.State.ExitCode}}' "$name")" = 0 || fail "the server didn't stop cleanly"
docker rm -f "$name" >/dev/null
query "$name-staging" 'CREATE TABLE kept(x)'
start staging "$name-staging"
docker rm -f "$name" >/dev/null
query "$name-staging" 'SELECT * FROM kept'

# Production never starts without its data and an off-volume backup.
new_volume "$name-production"
refuses 'Cloud requires an off-volume backup repository' production "$name-production"

mkdir -m 755 "$scratch/tls"
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj "/CN=$name-backups" \
	-addext "subjectAltName=DNS:$name-backups" \
	-keyout "$scratch/tls/private.key" -out "$scratch/tls/public.crt" 2>/dev/null
chmod 644 "$scratch/tls/private.key"
docker run -d --name "$name-backups" --network "$name" -v "$scratch/tls:/tls:ro" \
	-e DISABLE_AUTHENTICATION=1 \
	-e 'OPTIONS=--tls --tls-cert /tls/public.crt --tls-key /tls/private.key' "$rest_server" >/dev/null
refuses 'initial import required' production "$name-production" "${backups[@]}"

# Import a database with people and projects in it from its last snapshot, as
# the cutover from the old host does.
query "$name-staging" <"$root/fixtures/tests/app-sqlite-release-upgrade/seed.sql"
query "$name-staging" "UPDATE users SET github_access_token = 'fixture', github_refresh_token = NULL"
users="$(query "$name-staging" 'SELECT count(*) FROM users')"
docker run --rm "${pod[@]}" "${backups[@]}" --entrypoint restic "$image" init --quiet
digest="$(docker run --rm "${pod[@]}" "${backups[@]}" -v "$name-staging:/data" \
	--entrypoint cloud-data "$image" backup /data/app.db | tail -n 1)"
snapshot="$(docker run --rm "${pod[@]}" "${backups[@]}" --entrypoint restic "$image" snapshots --json |
	jq -er '.[0].id')"
start production "$name-production" "${backups[@]}" \
	-e "MONOCHANGE_RESTORE_ID=$snapshot" -e "MONOCHANGE_RESTORE_SHA256=$digest"
signs_in_at monochange.dev

# Later releases find the volume and need no import, and each start is backed up.
start production "$name-production" "${backups[@]}"
docker rm -f "$name" >/dev/null
test "$(query "$name-production" 'SELECT count(*) FROM users')" = "$users" || fail "the import lost users"
test "$(docker run --rm "${pod[@]}" "${backups[@]}" --entrypoint restic "$image" snapshots --json |
	jq length)" = 3 || fail "every start must take a backup"
echo "The image runs the way leptoskit Cloud runs it."
