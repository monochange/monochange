import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { describe, expect, it } from "vitest";

import { SCENARIO_DIR } from "./cli.ts";
import {
	V2_FIXTURE_DIR,
	V2_JOB_IDS,
	V2_SCENARIO_DIR,
	V2_SPLIT_PATH,
	V2_STRATA,
	loadV2Scenarios,
	verifySplitFreeze,
} from "./decision-v2-scenarios.ts";
import { loadScenarios } from "./scenarios.ts";

describe("decision scenario set v2 freeze and integrity", () => {
	it("verifies all 40 scenario hashes and manifestSha256 against split.json", () => {
		const manifest = verifySplitFreeze(V2_SCENARIO_DIR, V2_SPLIT_PATH);
		expect(manifest.counts).toEqual({ total: 40, tune: 20, holdout: 20 });
		expect(manifest.seed.length).toBeGreaterThan(0);
		expect(manifest.manifestSha256).toMatch(/^[0-9a-f]{64}$/);

		for (const stratum of V2_STRATA) {
			const summary = manifest.strata[stratum];
			expect(summary.tune + summary.holdout).toBe(5);
			expect(summary.tune).toBeGreaterThanOrEqual(2);
			expect(summary.tune).toBeLessThanOrEqual(3);
			expect(summary.holdout).toBeGreaterThanOrEqual(2);
			expect(summary.holdout).toBeLessThanOrEqual(3);
		}
	});

	it("loads 40 distinct scenarios across 8 strata with no v1 changed-file overlap", () => {
		const { scenarios } = loadV2Scenarios({ split: "all" });
		const { scenarios: tune } = loadV2Scenarios({ split: "tune" });
		const { scenarios: holdout } = loadV2Scenarios({ split: "holdout" });

		expect(scenarios).toHaveLength(40);
		expect(tune).toHaveLength(20);
		expect(holdout).toHaveLength(20);

		const tuneIds = new Set(tune.map((scenario) => scenario.id));
		for (const scenario of holdout) {
			expect(tuneIds.has(scenario.id)).toBe(false);
		}

		const v1Scenarios = loadScenarios(SCENARIO_DIR);
		const v1FileSets = new Set(
			v1Scenarios.map((scenario) => JSON.stringify([...scenario.changedFiles].toSorted())),
		);
		const v1Ids = new Set(v1Scenarios.map((scenario) => scenario.id));

		for (const scenario of scenarios) {
			expect(v1Ids.has(scenario.id)).toBe(false);
			expect(v1FileSets.has(JSON.stringify([...scenario.changedFiles].toSorted()))).toBe(false);
		}

		const rule1Scenarios = scenarios.filter(
			(scenario) => scenario.stratum === "deterministic-rule-1",
		);
		expect(rule1Scenarios).toHaveLength(5);
		for (const scenario of rule1Scenarios) {
			expect(scenario.deterministicRunEverything).toBe(true);
		}
	});

	it("fails freeze verification if a single byte in any scenario file changes", () => {
		const copyDir = mkdtempSync(join(tmpdir(), "monochange-v2-freeze-test-"));

		try {
			cpSync(V2_SCENARIO_DIR, copyDir, { recursive: true });
			const targetFile = join(copyDir, "v2-01-contributing-guide.json");
			const original = readFileSync(targetFile, "utf8");
			writeFileSync(targetFile, `${original} `, "utf8");

			expect(() => verifySplitFreeze(copyDir)).toThrow(/hash mismatch/i);

			writeFileSync(targetFile, original, "utf8");
			expect(() => verifySplitFreeze(copyDir)).not.toThrow();
		} finally {
			rmSync(copyDir, { recursive: true, force: true });
		}
	});

	it("provides the v2 fixture workspace covering all required job kinds", () => {
		const configPath = join(V2_FIXTURE_DIR, "monochange.toml");
		expect(existsSync(configPath)).toBe(true);
		const toml = readFileSync(configPath, "utf8");

		for (const job of V2_JOB_IDS) {
			expect(toml).toContain(`[ci.jobs.${job}]`);
		}
		expect(toml).toContain("always = true");
		expect(toml).toContain('packages = ["*"]');
		expect(toml).toContain('features = ["telemetry"]');
		expect(toml).toContain('rigor = "strict"');
		expect(existsSync(join(V2_FIXTURE_DIR, "packages", "web", "package.json"))).toBe(true);
	});
});
