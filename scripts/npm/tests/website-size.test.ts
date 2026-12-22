import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { afterEach, describe, test } from "vitest";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const scriptPath = join(repoRoot, "scripts/website-size.ts");

type FileEntry = { bytes: number; gzipBytes: number };

/** Incompressible filler (xorshift stream), so gzip grows with content
 * instead of a repeating pattern collapsing each file to a constant. */
function filler(size: number): Buffer {
	let state = 0x9e3779b9;
	const raw = Buffer.allocUnsafe(size);
	for (let index = 0; index < size; index += 1) {
		state ^= state << 13;
		state >>>= 0;
		state ^= state >>> 17;
		state ^= state << 5;
		state >>>= 0;
		raw[index] = state & 0xff;
	}
	return raw;
}

function gzipOf(size: number): number {
	return gzipSync(filler(size)).byteLength;
}

/** Builds a measurement object the way `measure` would, for fixture baselines. */
function baselineFromFiles(files: Record<string, number>): {
	files: Record<string, FileEntry>;
	totalBytes: number;
	totalGzipBytes: number;
} {
	const measured: Record<string, FileEntry> = {};
	let totalBytes = 0;
	let totalGzipBytes = 0;

	for (const [name, size] of Object.entries(files)) {
		const gzipBytes = gzipOf(size);
		measured[name] = { bytes: size, gzipBytes };
		totalBytes += size;
		totalGzipBytes += gzipBytes;
	}

	return { files: measured, totalBytes, totalGzipBytes };
}

const sizes = { "site/monochange_app.css": 8_000, "site/theme.css": 4_000 };

/** Writes a pkg tree where every file is `size` bytes of compressible input. */
function writeSite(tag: string, files: Record<string, number>): { root: string; baseline: string } {
	const root = mkdtempSync(join(tmpdir(), `website-size-${tag}-`));
	for (const [name, size] of Object.entries(files)) {
		const path = join(root, "pkg", name);
		mkdirSync(dirname(path), { recursive: true });
		writeFileSync(path, filler(size));
	}
	const baseline = join(root, "baseline.json");

	return { root, baseline };
}

function runCheck(siteRoot: string, baselineFile: string) {
	return spawnSync(
		process.execPath,
		[scriptPath, "check", "--site-root", siteRoot, "--file", baselineFile],
		{ encoding: "utf8" },
	);
}

describe("website-size check", () => {
	const roots: string[] = [];

	afterEach(() => {
		for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
	});

	test("guards deployed fonts even when the pkg total is otherwise unchanged", () => {
		const site = writeSite("fonts", { "site/monochange_app.css": 10000 });
		roots.push(site.root);
		mkdirSync(join(site.root, "fonts"));
		writeFileSync(join(site.root, "fonts", "face.woff2"), filler(1000));
		const initial = spawnSync(
			process.execPath,
			[scriptPath, "update", "--site-root", site.root, "--file", site.baseline],
			{ encoding: "utf8" },
		);
		assert.equal(initial.status, 0, initial.stderr);
		writeFileSync(join(site.root, "fonts", "face.woff2"), filler(1100));
		const result = runCheck(site.root, site.baseline);
		assert.notEqual(result.status, 0);
		assert.match(result.stdout, /fonts\/face\.woff2.*gzip grew/);
	});

	function check(tag: string, current: Record<string, number>, before = sizes) {
		const { root, baseline } = writeSite(tag, current);
		roots.push(root);
		writeFileSync(baseline, `${JSON.stringify(baselineFromFiles(before), null, "\t")}\n`);

		return runCheck(root, baseline);
	}

	test("passes an unchanged site and ignores its precompressed twins", () => {
		const result = check("unchanged", { ...sizes, "site/monochange_app.css.br": 90_000 });

		assert.equal(result.status, 0, result.stdout);
	});

	test("fails when a file outgrows its allowance", () => {
		const result = check("file-grows", {
			"site/monochange_app.css": 6_000,
			"site/theme.css": 5_000,
		});

		assert.notEqual(result.status, 0);
		assert.match(result.stdout, /- site\/theme\.css gzip grew/);
		assert.doesNotMatch(result.stdout, /total gzip transfer grew/);
	});

	test("fails when a new file takes the total past its tolerance", () => {
		const result = check("total-grows", { ...sizes, "site/client.js": 2_000 });

		assert.notEqual(result.status, 0);
		assert.match(result.stdout, /total gzip transfer grew/);
	});

	test("fails when a baseline file is gone", () => {
		const result = check("file-vanishes", { "site/monochange_app.css": 8_000 });

		assert.notEqual(result.status, 0);
		assert.match(result.stdout, /site\/theme\.css: missing from the built site/);
	});
});
