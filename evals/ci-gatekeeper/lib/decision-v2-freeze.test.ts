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
	it("verifies all 40 scenario hashes, fixture file hashes, paired groups, and manifestSha256 against split.json", () => {
		const manifest = verifySplitFreeze(V2_SCENARIO_DIR, V2_SPLIT_PATH, V2_FIXTURE_DIR);
		expect(manifest.counts.total).toBe(40);
		expect(manifest.counts.tune).toBe(20);
		expect(manifest.counts.holdout).toBe(20);
		expect(manifest.counts.fixtureFiles).toBeGreaterThan(60);
		expect(manifest.seed.length).toBeGreaterThan(0);
		expect(manifest.manifestSha256).toMatch(/^[0-9a-f]{64}$/);
		expect(manifest.pairedGroups).toHaveLength(3);

		for (const group of manifest.pairedGroups) {
			const halves = new Set(group.map((id) => manifest.scenarios[id]?.split));
			expect(halves.size).toBe(1);
		}

		for (const stratum of V2_STRATA) {
			const summary = manifest.strata[stratum];
			expect(summary.tune + summary.holdout).toBe(5);
			expect(summary.tune).toBeGreaterThanOrEqual(2);
			expect(summary.tune).toBeLessThanOrEqual(3);
			expect(summary.holdout).toBeGreaterThanOrEqual(2);
			expect(summary.holdout).toBeLessThanOrEqual(3);
		}
	});

	it("loads 40 distinct scenarios across 8 strata with benchmark coverage, separate Rule 1 would_run labels, and no v1 path overlap", () => {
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

		// Stratum 4 must include tests, a real benchmark, and examples
		const stratum4 = scenarios.filter((scenario) => scenario.stratum === "tests-benches-examples");
		expect(stratum4).toHaveLength(5);
		expect(stratum4.some((scenario) => scenario.category === "benchmarks-only")).toBe(true);
		expect(stratum4.some((scenario) => scenario.category === "examples-only")).toBe(true);
		expect(stratum4.some((scenario) => scenario.category === "tests-only")).toBe(true);

		const rule1Scenarios = scenarios.filter(
			(scenario) => scenario.stratum === "deterministic-rule-1",
		);
		expect(rule1Scenarios).toHaveLength(5);
		for (const scenario of rule1Scenarios) {
			expect(scenario.deterministicRunEverything).toBe(true);
			expect(scenario.expectedRule1Triggers?.length).toBeGreaterThanOrEqual(1);
			expect(scenario.wouldRunExpectations).toBeDefined();
		}
	});

	it("fails freeze verification if a single byte in any scenario file changes", () => {
		const copyDir = mkdtempSync(join(tmpdir(), "monochange-v2-freeze-scenario-"));

		try {
			cpSync(V2_SCENARIO_DIR, copyDir, { recursive: true });
			const targetFile = join(copyDir, "v2-01-docs-svg-diagram-asset.json");
			const original = readFileSync(targetFile, "utf8");
			writeFileSync(targetFile, `${original} `, "utf8");

			expect(() => verifySplitFreeze(copyDir, join(copyDir, "split.json"), V2_FIXTURE_DIR)).toThrow(
				/scenario hash mismatch/i,
			);

			writeFileSync(targetFile, original, "utf8");
			expect(() =>
				verifySplitFreeze(copyDir, join(copyDir, "split.json"), V2_FIXTURE_DIR),
			).not.toThrow();
		} finally {
			rmSync(copyDir, { recursive: true, force: true });
		}
	});

	it("fails freeze verification if a single byte in any fixture workspace file changes", () => {
		const copyFixture = mkdtempSync(join(tmpdir(), "monochange-v2-freeze-fixture-"));

		try {
			cpSync(V2_FIXTURE_DIR, copyFixture, { recursive: true });
			const targetFile = join(copyFixture, "monochange.toml");
			const original = readFileSync(targetFile, "utf8");
			writeFileSync(targetFile, `${original}\n`, "utf8");

			expect(() => verifySplitFreeze(V2_SCENARIO_DIR, V2_SPLIT_PATH, copyFixture)).toThrow(
				/fixture hash mismatch/i,
			);

			writeFileSync(targetFile, original, "utf8");
			expect(() => verifySplitFreeze(V2_SCENARIO_DIR, V2_SPLIT_PATH, copyFixture)).not.toThrow();
		} finally {
			rmSync(copyFixture, { recursive: true, force: true });
		}
	});

	it("provides the v2 fixture workspace covering all required job kinds and scenario baselines", () => {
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
		expect(existsSync(join(V2_FIXTURE_DIR, "packages", "web", "tests", "app_tests.ts"))).toBe(true);
		expect(existsSync(join(V2_FIXTURE_DIR, "rust-toolchain.toml"))).toBe(true);
		expect(existsSync(join(V2_FIXTURE_DIR, "crates", "telemetry", "benches", "flush.rs"))).toBe(
			true,
		);
	});
});
