import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, test } from "vitest";

import { checkAssetBudgets, listSiteFiles } from "../../benchmark-website.ts";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "../../..");

/** Writes a pkg tree; every name maps to a byte length of compressible input. */
function writeSite(tag: string, files: Record<string, number>): string {
	const root = mkdtempSync(join(tmpdir(), `benchmark-website-${tag}-`));

	for (const [name, size] of Object.entries(files)) {
		const path = join(root, "pkg", name);
		mkdirSync(dirname(path), { recursive: true });
		writeFileSync(path, Buffer.alloc(size, 0x61));
	}

	return root;
}

const budgets = (assets: Record<string, number>) => ({ assets });

describe("benchmark-website asset accounting", () => {
	const roots: string[] = [];

	afterEach(() => {
		for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
	});

	function site(tag: string, files: Record<string, number>): string {
		const root = writeSite(tag, files);
		roots.push(root);

		return root;
	}

	test("counts nested files once, whatever encodings they ship in", () => {
		const root = site("twins", {
			"site/monochange_app.css": 1_000,
			"site/monochange_app.css.br": 500,
			"site/monochange_app.css.gz": 400,
			"loader.js": 600,
			"loader.js.br": 300,
		});
		const files = listSiteFiles(root);
		const violations: string[] = [];
		const totals = checkAssetBudgets(
			budgets({ pkgTotalBytes: 1_600, pkgCssBytes: 1_000, pkgJsBytes: 600 }),
			files,
			violations,
		);

		assert.deepEqual(
			files.map((file) => file.name),
			["site/monochange_app.css", "loader.js"],
		);
		assert.deepEqual(totals, { totalBytes: 1_600, jsBytes: 600, cssBytes: 1_000 });
		assert.deepEqual(violations, []);
	});

	test("fails when any raw total exceeds its budget", () => {
		const root = site("over-budget", {
			"site/monochange_app.css": 2_000,
			"site/client.js": 2_000,
			"site/client_bg.wasm": 500,
		});
		const violations: string[] = [];
		checkAssetBudgets(
			budgets({ pkgTotalBytes: 4_000, pkgCssBytes: 1_500, pkgJsBytes: 1_000 }),
			listSiteFiles(root),
			violations,
		);

		assert.deepEqual(violations, [
			"pkgTotalBytes 4500 exceeds budget 4000",
			"pkgJsBytes 2000 exceeds budget 1000",
			"pkgCssBytes 2000 exceeds budget 1500",
		]);
	});

	test("missing pkg directory fails loudly", () => {
		const root = mkdtempSync(join(tmpdir(), "benchmark-website-missing-"));
		roots.push(root);
		const result = spawnSync(
			process.execPath,
			[join(repoRoot, "scripts/benchmark-website.ts"), "run", "--site-root", root],
			{ encoding: "utf8" },
		);

		assert.notEqual(result.status, 0);
		assert.match(result.stderr, /missing .*pkg; build the website first/);
	});
});
