import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, test } from "vitest";

import {
	benchmarkCommands,
	computeMean,
	computeMedian,
	evaluateBudgets,
	renderMarkdownReport,
} from "../../benchmark-repo-cli.ts";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const scriptPath = join(repoRoot, "scripts/benchmark-repo-cli.ts");
const tempDirs: string[] = [];

afterEach(() => {
	while (tempDirs.length > 0) {
		const dir = tempDirs.pop();
		if (dir) rmSync(dir, { recursive: true, force: true });
	}
});

describe("benchmark-repo-cli", () => {
	test("computes median and mean accurately for odd and even samples", () => {
		assert.equal(computeMedian([30, 10, 20]), 20);
		assert.equal(computeMedian([40, 10, 30, 20]), 25);
		assert.equal(computeMedian([]), 0);
		assert.equal(computeMean([10, 20, 30]), 20);
		assert.equal(computeMean([]), 0);
	});

	test("evaluates budgets and renders markdown comparison tables", () => {
		const measurements = [
			{
				id: "step-discover",
				label: "monochange step discover --format json",
				runsMs: [40, 42, 44],
				minMs: 40,
				medianMs: 42,
				meanMs: 42,
			},
			{
				id: "check",
				label: "monochange check",
				runsMs: [120, 130, 140],
				minMs: 120,
				medianMs: 130,
				meanMs: 130,
			},
		];
		const baseline = [
			{
				id: "step-discover",
				label: "monochange step discover --format json",
				runsMs: [190],
				minMs: 190,
				medianMs: 190,
				meanMs: 190,
			},
			{
				id: "check",
				label: "monochange check",
				runsMs: [150],
				minMs: 150,
				medianMs: 150,
				meanMs: 150,
			},
		];
		const budgets = {
			commands: {
				"step-discover": { maxMedianMs: 80 },
				check: { maxMedianMs: 100 },
			},
		};

		const failures = evaluateBudgets(measurements, budgets);
		assert.equal(failures.length, 1);
		assert.equal(failures[0]?.id, "check");

		const table = renderMarkdownReport(measurements, baseline, budgets, failures);
		assert.match(table, /4\.52x/);
		assert.match(table, /within budget/);
		assert.match(table, /over budget/);
	});

	test("runs end-to-end check mode and enforces budget pass and fail exit codes", () => {
		const root = mkdtempSync(join(tmpdir(), "monochange-repo-cli-bench-"));
		tempDirs.push(root);

		const stubBin = join(root, "monochange-stub.sh");
		writeFileSync(stubBin, "#!/bin/sh\nexit 0\n", "utf8");
		chmodSync(stubBin, 0o755);

		const passBudgets = join(root, "pass-budgets.json");
		writeFileSync(
			passBudgets,
			JSON.stringify({ commands: { version: { maxMedianMs: 5000 } } }),
			"utf8",
		);
		const jsonOut = join(root, "report.json");
		const passRun = spawnSync(
			process.execPath,
			[
				scriptPath,
				"check",
				"--bin",
				stubBin,
				"--cwd",
				root,
				"--only",
				"version",
				"--runs",
				"2",
				"--warmup",
				"1",
				"--budgets",
				passBudgets,
				"--json",
				jsonOut,
			],
			{ encoding: "utf8" },
		);
		assert.equal(passRun.status, 0, passRun.stderr);
		const parsed = JSON.parse(readFileSync(jsonOut, "utf8")) as {
			current: { id: string }[];
			failures: unknown[];
		};
		assert.equal(parsed.current.length, 1);
		assert.equal(parsed.current[0]?.id, "version");
		assert.equal(parsed.failures.length, 0);

		const failBudgets = join(root, "fail-budgets.json");
		writeFileSync(
			failBudgets,
			JSON.stringify({ commands: { version: { maxMedianMs: 0.0001 } } }),
			"utf8",
		);
		const failRun = spawnSync(
			process.execPath,
			[
				scriptPath,
				"check",
				"--bin",
				stubBin,
				"--cwd",
				root,
				"--only",
				"version",
				"--runs",
				"1",
				"--warmup",
				"1",
				"--budgets",
				failBudgets,
			],
			{ encoding: "utf8" },
		);
		assert.equal(failRun.status, 1);
		assert.match(failRun.stderr, /CLI budget exceeded for version/);

		const direct = benchmarkCommands(
			stubBin,
			[{ id: "version", label: "monochange --version", args: ["--version"] }],
			{ cwd: root, runs: 2, warmup: 1 },
		);
		assert.equal(direct.length, 1);
		assert.equal(direct[0]?.runsMs.length, 2);
	});
});
