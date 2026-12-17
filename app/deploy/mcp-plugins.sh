#!/usr/bin/env bash
# Build the portable distribution from the same inventory served by the
# release binary. The export runs before loading secrets or opening SQLite.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root/app"

if [ "$#" -eq 0 ]; then
	cli="$("$root/scripts/leptoskit-cli.sh")"
	cargo build --locked --release -p monochange_app --features ssr --bin monochange_app
	server="$PWD/target/release/monochange_app"
	output="$root/.monochange/local/monochange-mcp.zip"
else
	cli="${1:?leptoskit executable}"
	server="${2:?compiled server}"
	output="${3:?absolute output archive path}"
fi
mkdir -p "$(dirname "$output")" .leptoskit
scratch="$(mktemp -d .leptoskit/ai.XXXXXXXX)"
trap 'rm -rf "$scratch"' EXIT
manifest="$PWD/$scratch/manifest.json"
LEPTOSKIT_MCP_SPEC_OUT="$manifest" "$server"
endpoint=https://monochange.dev/mcp
args=(--from "$manifest" --out "$scratch/providers" --url "$endpoint" --no-marketplace)
"$cli" mcp plugin generate "${args[@]}"
"$cli" mcp plugin generate "${args[@]}" --check
# Use an empty project for local install examples. Never merge or
# distribute settings from the builder's home or the source checkout.
cp leptoskit.toml "$scratch/"
(
	cd "$scratch"
	for provider in muse chatgpt gemini; do
		"$cli" mcp install "$provider" --url "$endpoint" --from "$manifest" --local
	done
	for settings in .muse/settings.json .agents/mcp.json .gemini/settings.json; do
		jq -e --arg url "$endpoint" '(.mcpServers.monochange | .url // .httpUrl) == $url' "$settings" >/dev/null
	done
	mv .muse .agents .gemini providers/monochange/
)
cp deploy/MCP.md "$scratch/README.md"
(cd "$scratch" && zip -Xqr monochange-mcp.zip README.md providers)
mv "$scratch/monochange-mcp.zip" "$output"
