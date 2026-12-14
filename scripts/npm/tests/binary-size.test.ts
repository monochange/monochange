import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
	evaluateBinarySizeBudget,
	formatBytes,
	formatDelta,
	renderComparisonMarkdown,
} from "../../binary-size.ts";

describe("binary-size script", () => {
	it("evaluates size budgets and formats deltas accurately", () => {
		const baseline = {
			target: "x86_64-unknown-linux-gnu",
			profile: "dist",
			baselineBytes: 10 * 1024 * 1024,
			maxBytes: 11 * 1024 * 1024,
		};

		expect(evaluateBinarySizeBudget(9 * 1024 * 1024, baseline)).toMatchObject({
			withinBudget: true,
			deltaBytes: -1024 * 1024,
		});
		expect(evaluateBinarySizeBudget(12 * 1024 * 1024, baseline)).toMatchObject({
			withinBudget: false,
			deltaBytes: 2 * 1024 * 1024,
		});
		expect(formatBytes(10 * 1024 * 1024)).toBe("10.00 MiB");
		expect(formatDelta(9 * 1024 * 1024, 10 * 1024 * 1024)).toBe("-1.00 MiB (-10.0%)");
		expect(renderComparisonMarkdown(10 * 1024 * 1024, 8 * 1024 * 1024)).toContain(
			"reduces the binary size",
		);
	});

	it("supports update, check pass, check fail, and compare CLI modes", () => {
		const dir = mkdtempSync(join(tmpdir(), "monochange-bin-size-test-"));
		try {
			const smallBin = join(dir, "small-bin");
			const largeBin = join(dir, "large-bin");
			const baselinePath = join(dir, "baseline.json");
			const reportPath = join(dir, "report.md");

			writeFileSync(smallBin, Buffer.alloc(100_000));
			writeFileSync(largeBin, Buffer.alloc(120_000));

			const updated = spawnSync(
				"node",
				[
					"scripts/binary-size.ts",
					"update",
					"--bin",
					smallBin,
					"--baseline",
					baselinePath,
					"--headroom-pct",
					"5",
				],
				{ encoding: "utf8" },
			);
			expect(updated.status, updated.stderr).toBe(0);
			const saved = JSON.parse(readFileSync(baselinePath, "utf8"));
			expect(saved.baselineBytes).toBe(100_000);
			expect(saved.maxBytes).toBe(105_000);

			const passCheck = spawnSync(
				"node",
				["scripts/binary-size.ts", "check", "--bin", smallBin, "--baseline", baselinePath],
				{ encoding: "utf8" },
			);
			expect(passCheck.status, passCheck.stderr).toBe(0);

			const failCheck = spawnSync(
				"node",
				["scripts/binary-size.ts", "check", "--bin", largeBin, "--baseline", baselinePath],
				{ encoding: "utf8" },
			);
			expect(failCheck.status).toBe(1);
			expect(failCheck.stderr).toContain("exceeds budget");

			const compare = spawnSync(
				"node",
				[
					"scripts/binary-size.ts",
					"compare",
					"--main-bin",
					largeBin,
					"--pr-bin",
					smallBin,
					"--output",
					reportPath,
				],
				{ encoding: "utf8" },
			);
			expect(compare.status, compare.stderr).toBe(0);
			expect(readFileSync(reportPath, "utf8")).toContain("Binary Size: main vs PR");
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});
});
