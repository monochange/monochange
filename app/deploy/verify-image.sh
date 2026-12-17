#!/usr/bin/env bash
# Exercise the built image without accessing any production credentials.
# MONOSECRET_PROVIDER=env routes every production secret, including the
# bootstrap token the entrypoint exports, to test values in the environment.
set -euo pipefail
image="${1:?image required}"
version="${2:-}"
notes_version="${3:-}"
scripts_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
repo_root="${VERIFY_IMAGE_ROOT:-$scripts_root}"
token="$(mktemp)"
modules="$(mktemp -d)"
name="monochange-release-smoke"
port="${VERIFY_IMAGE_PORT:-3000}"
base="http://127.0.0.1:${port}"
cleanup() {
	docker logs "$name" 2>/dev/null || true
	docker rm -f "$name" >/dev/null 2>&1 || true
	rm -f "$token"
	rm -rf "$modules"
}
trap cleanup EXIT
printf '%s' ci-service-account-test-token >"$token"
chmod 600 "$token"
docker run -d --user 0:0 --name "$name" -p "127.0.0.1:${port}:3000" \
	--mount "type=bind,source=$token,target=/run/secrets/onepassword_service_account_token,readonly" \
	-e MONOSECRET_PROFILE=production -e MONOSECRET_PROVIDER=env \
	-e OP_SERVICE_ACCOUNT_TOKEN_FILE=/run/secrets/onepassword_service_account_token \
	-e DATABASE_URL=sqlite:///data/monochange_app.sqlite3 \
	-e JWT_SECRET=ci-docker-test-signing-key-not-a-secret \
	-e TOKEN_ENCRYPTION_KEY=ci-docker-test-token-encryption-key \
	-e GITHUB_CLIENT_ID=ci-docker-client -e GITHUB_CLIENT_SECRET=ci-docker-client-secret "$image"
health="$(curl --fail --silent --show-error --retry 20 --retry-all-errors --retry-delay 1 \
	--retry-max-time 60 --max-time 5 "${base}/health")"
if [ -n "$version" ]; then
	jq -e --arg version "$version" '.status == "ok" and .http == "up" and .version == $version' <<<"$health"
else
	jq -e '.status == "ok" and .http == "up"' <<<"$health"
fi
docker exec "$name" sh -c 'test "$(awk "/^Uid:/{print \$2}" /proc/1/status)" = 1000'
docker exec "$name" sh -c 'test "$(awk "/^NoNewPrivs:/{print \$2}" /proc/1/status)" = 1'

curl --fail --silent --show-error "$base/monochange-mcp.zip" -o "$modules/plugins.zip"
unzip -tq "$modules/plugins.zip"
curl --fail --silent --show-error "$base/.well-known/oauth-protected-resource/mcp" |
	jq -e '.resource == "https://monochange.dev/mcp"'
test "$(curl -sS -o /dev/null -w '%{http_code}' -H 'Content-Type: application/json' \
	-d '{"jsonrpc":"2.0","method":"tools/list","id":1}' "$base/mcp")" = 401

# Both frontend namespaces ship in one deployment tree (pkg/site for the
# website entry, pkg/projects for the product entry), the shell-referenced
# public assets, and the deployed WOFF2 fonts.
for path in /healthz /readyz / /changelog /book /book/guide/02-setup \
	/book-assets/branding/logo-280.png /icons/github.svg /icons/rust.svg \
	/favicon.ico /favicon.svg /site.webmanifest /branding/mark.svg /branding/social.png \
	/fonts/bricolage-800.woff2 /fonts/hanken-400.woff2 /fonts/hanken-700.woff2 \
	/pkg/site/monochange_app.js /pkg/site/monochange_app_bg.wasm \
	/pkg/site/monochange_app.css /pkg/site/__wasm_split_manifest.json \
	/pkg/projects/monochange_projects_web.js /pkg/projects/monochange_projects_web_bg.wasm \
	/pkg/projects/__wasm_split_manifest.json; do
	curl --fail --silent --show-error "${base}${path}" -o /dev/null
done

# Every split chunk each deployed manifest references must be served: read
# each namespace's manifest out of the running container and request its
# chunks over HTTP, so the check exercises the exact files the image carries.
for namespace in site projects; do
	chunks="$(docker exec "$name" sh -c "cat /app/site/pkg/$namespace/__wasm_split_manifest.json" |
		jq -r '[.[] | .[]] | unique | .[]')"
	test -n "$chunks"
	while IFS= read -r chunk; do
		curl --fail --silent --show-error "${base}/pkg/${namespace}/${chunk}.wasm" -o /dev/null
	done <<<"$chunks"
done

# Serving the main modules is not enough: when the generated glue still grows
# the module's `__wbindgen_externrefs` table by 4, a build step that maps that
# export to the fixed-size function table leaves every page returning 200 but
# unable to hydrate. Check the exact modules the image ships, but only when the
# glue references that export; the current wasm-bindgen output inlines or omits
# it and needs no guard.
for entry in \
	"site monochange_app monochange_app" \
	"projects monochange_projects_web monochange_projects_web"; do
	read -r namespace glue wasm <<<"$entry"
	glue_path="/app/site/pkg/${namespace}/${glue}.js"
	if docker exec "$name" sh -c "grep -q '__wbindgen_externrefs' '${glue_path}'"; then
		docker cp "$name:/app/site/pkg/${namespace}/${wasm}_bg.wasm" "$modules/${namespace}.wasm"
		node "$scripts_root/scripts/check-wasm-externref-table.ts" "$modules/${namespace}.wasm"
	else
		echo "skip ${namespace} wasm externref check: the generated glue does not reference __wbindgen_externrefs"
	fi
done

# The publisher precompressed every compressible asset; the file handler must
# offer the twins to compression-capable clients instead of raw bytes, and it
# must serve both deployed encodings.
for encoding in gzip br; do
	curl --fail --silent --show-error -D - -o /dev/null \
		-H "Accept-Encoding: $encoding" "${base}/pkg/site/monochange_app_bg.wasm" |
		grep -iE "^content-encoding: $encoding"
	curl --fail --silent --show-error -D - -o /dev/null \
		-H "Accept-Encoding: $encoding" "${base}/pkg/site/monochange_app.css" |
		grep -iE "^content-encoding: $encoding"
done

if [ -n "$version" ] && [ -z "$notes_version" ]; then
	notes_version="$(node "$scripts_root/scripts/resolve-app-release-notes.ts" --root "$repo_root" --app-version "$version")"
fi

if [ -n "$notes_version" ]; then
	release_json="$(curl --fail --silent --show-error "${base}/releases/$notes_version.json")"
	jq -e --arg version "$notes_version" '.title == $version and all(.sections[].entries[]; .stream == "website")' <<<"$release_json"
	# Never pipe into `grep -q` under `pipefail`: grep exits on the first match,
	# the writer fails with EPIPE on the rest of a stream larger than the pipe
	# buffer, and the pipeline reports that as a false failure. Buffer the page
	# and match it from a here-string, which needs no pipe at all.
	changelog="$(curl --fail --silent --show-error "${base}/changelog")"
	grep -Fq "v$notes_version" <<<"$changelog"
	grep -Fq "href=\"/releases/$notes_version.json\"" <<<"$changelog"
fi
