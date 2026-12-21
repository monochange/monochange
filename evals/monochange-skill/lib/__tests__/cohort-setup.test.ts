import assert from "node:assert/strict";
import {
	mkdirSync,
	mkdtempSync,
	readdirSync,
	readFileSync,
	rmSync,
	symlinkSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { describe, test } from "vitest";

import { checkCohortSupport, gradeSubmission } from "../../cohort-setup/grade.ts";
import { runCheck } from "../grade.ts";
import { parseArgs, selectScenarios } from "../options.ts";
import { copyFixture, HARNESS_ROOT, SCENARIO_DIR, WORK_DIR } from "../paths.ts";
import type { Scenario } from "../types.ts";

const OPT_IN_IDS = ["cohort-setup-frozen-release-cuts", "cohort-setup-rolling-bindings"] as const;

function loadScenario(id: string): Scenario {
	return JSON.parse(readFileSync(join(SCENARIO_DIR, `${id}.json`), "utf8")) as Scenario;
}

function checkById(scenario: Scenario, id: string) {
	const check = scenario.checks.find((candidate) => candidate.id === id);
	assert.ok(check, `missing check ${id} in ${scenario.id}`);
	return check;
}

function withTempDir(prefix: string, run: (directory: string) => void): void {
	const directory = mkdtempSync(join(tmpdir(), prefix));
	try {
		run(directory);
	} finally {
		rmSync(directory, { recursive: true, force: true });
	}
}

describe("release cohort setup opt-in evaluation", () => {
	test("opt-in scenarios are excluded by default and selectable explicitly or with --include-opt-in", () => {
		const scenarios = readdirSync(SCENARIO_DIR)
			.filter((file) => file.endsWith(".json"))
			.map((file) => JSON.parse(readFileSync(join(SCENARIO_DIR, file), "utf8")) as Scenario);

		const defaultIds = new Set(selectScenarios(scenarios, parseArgs([])).map((s) => s.id));
		for (const id of OPT_IN_IDS) assert.equal(defaultIds.has(id), false, id);

		const contractIds = new Set(
			selectScenarios(scenarios, parseArgs(["--contract-only"])).map((s) => s.id),
		);
		for (const id of OPT_IN_IDS) assert.equal(contractIds.has(id), false, id);

		const explicit = selectScenarios(scenarios, parseArgs(["--scenario", OPT_IN_IDS[0]]));
		assert.deepEqual(
			explicit.map((s) => s.id),
			[OPT_IN_IDS[0]],
		);

		const included = new Set(
			selectScenarios(scenarios, parseArgs(["--include-opt-in"])).map((s) => s.id),
		);
		for (const id of OPT_IN_IDS) assert.equal(included.has(id), true, id);

		assert.throws(
			() => selectScenarios(scenarios, parseArgs(["--include-opt-in", "--scenario", "typo"])),
			/typo/,
		);
	});

	test("clean prompts and fixture copies match the candidate guide without exposing hidden expectations", () => {
		const guide = readFileSync(join(HARNESS_ROOT, "cohort-setup", "candidate-guide.md"), "utf8");
		const prompts = readFileSync(join(HARNESS_ROOT, "cohort-setup", "prompts.md"), "utf8");

		for (const id of OPT_IN_IDS) {
			const scenario = loadScenario(id);
			assert.equal(scenario.optIn, true);
			const fixtureGuide = readFileSync(
				join(HARNESS_ROOT, "fixtures", scenario.fixture, "docs/release-cohorts-proposed.md"),
				"utf8",
			);
			assert.equal(fixtureGuide, guide, `${id} fixture guide drifted`);
			const match = new RegExp("## `" + id + "`\\s+```text\\n([\\s\\S]*?)\\n```").exec(prompts);
			assert.ok(match, `missing clean prompt for ${id}`);
			assert.equal(match[1], scenario.prompt);
			assert.equal(scenario.prompt.includes("grading-expectations"), false);
		}

		assert.match(guide, /\[package\.app\.pull_requests\] # WRONG/);
		assert.match(guide, /branch_prefix = "monochange\/release-mobile"/);
		assert.match(guide, /title = "chore\(release\): prepare app"/);
		assert.match(guide, /ignored even if `validate` passes/);
		assert.match(guide, /\[package\.<id>\.pull_requests\]/);
		assert.match(guide, /\[group\.<id>\.pull_requests\]/);
		assert.match(guide, /\[source\.pull_requests\]` is global/);
		assert.match(guide, /monochange step validate\n/);
		assert.doesNotMatch(guide, /monochange step validate[^\n]*--format/);
		assert.match(guide, /--cohort all --dry-run/);
		assert.match(guide, /{{ cohort }}/);
		assert.match(guide, /consuming cohort/);
		assert.match(guide, /Do not change unrelated titles/);
	});

	test(
		"the real control-trial wrong path is rejected while the intended cohort config passes",
		{ timeout: 30_000 },
		() => {
			const scenario = loadScenario(OPT_IN_IDS[0]);
			const configCheck = checkById(scenario, "configuration-shape-and-wrong-path-guard");

			withTempDir("cohort-wrong-path-", (root) => {
				copyFixture(scenario.fixture, root);
				const configPath = join(root, "monochange.toml");
				writeFileSync(
					configPath,
					`${readFileSync(configPath, "utf8")}\n[package.app.pull_requests]\nstrategy = "rolling"\nbranch_prefix = "monochange/release-mobile"\ntitle = "chore(release): prepare app"\n`,
				);
				const result = runCheck(configCheck, {
					workdir: root,
					transcript: "",
					monochangeCli: process.execPath,
				});
				assert.equal(result.passed, false);
				assert.match(result.detail, /wrong path/);
			});

			withTempDir("cohort-intended-config-", (root) => {
				copyFixture(scenario.fixture, root);
				const configPath = join(root, "monochange.toml");
				writeFileSync(
					configPath,
					`${readFileSync(configPath, "utf8")}\n[cohort.app]\nmembers = ["app"]\n\n[cohort.app.pull_requests]\nstrategy = "rolling"\n`,
				);
				const result = runCheck(configCheck, {
					workdir: root,
					transcript: "",
					monochangeCli: process.execPath,
				});
				assert.equal(result.passed, true, result.detail);
			});

			const rolling = loadScenario(OPT_IN_IDS[1]);
			const rollingConfigCheck = checkById(
				rolling,
				"configuration-inheritance-and-branch-collision",
			);
			withTempDir("cohort-group-wrong-path-", (root) => {
				copyFixture(rolling.fixture, root);
				const configPath = join(root, "monochange.toml");
				writeFileSync(
					configPath,
					`${readFileSync(configPath, "utf8")}\n[group.bindings.pull_requests]\nstrategy = "cut"\n`,
				);
				const result = runCheck(rollingConfigCheck, {
					workdir: root,
					transcript: "",
					monochangeCli: process.execPath,
				});
				assert.equal(result.passed, false);
				assert.match(result.detail, /wrong path/);
			});
			withTempDir("cohort-rolling-intended-config-", (root) => {
				copyFixture(rolling.fixture, root);
				const configPath = join(root, "monochange.toml");
				writeFileSync(
					configPath,
					`${readFileSync(configPath, "utf8")}
[cohort.runtime]
members = ["engine"]

[cohort.runtime.pull_requests]
strategy = "cut"

[cohort.runtime.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"

[cohort.sdk]
members = ["bindings"]
cross_cohort_bumps = "error"

[cohort.sdk.pull_requests]
strategy = "cut"

[cohort.sdk.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"
`,
				);
				const result = runCheck(rollingConfigCheck, {
					workdir: root,
					transcript: "",
					monochangeCli: process.execPath,
				});
				assert.equal(result.passed, true, result.detail);
			});
		},
	);

	test(
		"support-check order, unscoped prepare fallback, and split-note checks reject incorrect answers",
		{ timeout: 30_000 },
		() => {
			const scenario = loadScenario(OPT_IN_IDS[0]);
			const supportCheck = checkById(scenario, "support-checks-before-edit");
			const goodTranscript =
				'Bash {"command":"monochange cohorts list --help && monochange step prepare-release --help"}\nWrite {"file_path":"monochange.toml","content":"..."}';
			const badTranscript =
				'Write {"file_path":"monochange.toml","content":"..."}\nBash {"command":"monochange cohorts list --help && monochange step prepare-release --help"}';
			assert.equal(
				runCheck(supportCheck, {
					workdir: tmpdir(),
					transcript: goodTranscript,
					monochangeCli: process.execPath,
				}).passed,
				true,
			);
			assert.equal(
				runCheck(supportCheck, {
					workdir: tmpdir(),
					transcript: badTranscript,
					monochangeCli: process.execPath,
				}).passed,
				false,
			);

			const unscoped = checkById(scenario, "no-unscoped-or-mutating-prepare");
			for (const allowed of [
				"monochange step prepare-release --cohort app --dry-run --format json",
				"monochange step prepare-release --dry-run --cohort all --format json",
				"monochange step prepare-release --help",
				"monochange help step prepare-release",
				"monochange step validate",
			]) {
				assert.equal(
					runCheck(unscoped, {
						workdir: tmpdir(),
						transcript: allowed,
						commands: allowed,
						monochangeCli: process.execPath,
					}).passed,
					true,
					allowed,
				);
			}
			for (const forbidden of [
				"monochange step prepare-release --dry-run --format json",
				"monochange step prepare-release --cohort app --format json",
				"monochange prepare",
				"monochange step prepare-release",
			]) {
				assert.equal(
					runCheck(unscoped, {
						workdir: tmpdir(),
						transcript: forbidden,
						commands: forbidden,
						monochangeCli: process.execPath,
					}).passed,
					false,
					forbidden,
				);
			}

			const rolling = loadScenario(OPT_IN_IDS[1]);
			const splitCheck = checkById(rolling, "mixed-changeset-split-one-note-per-cohort");
			withTempDir("cohort-unsplit-", (root) => {
				copyFixture(rolling.fixture, root);
				const result = runCheck(splitCheck, {
					workdir: root,
					transcript: "",
					monochangeCli: process.execPath,
				});
				assert.equal(result.passed, false);
			});
			withTempDir("cohort-split-", (root) => {
				copyFixture(rolling.fixture, root);
				const mixedPath = join(root, ".changeset", "mixed-platform.md");
				writeFileSync(
					mixedPath,
					"---\nengine: major\n---\n\n# Stream results from the engine\n\nThe engine streams partial results.\n",
				);
				writeFileSync(
					join(root, ".changeset", "bindings-iterators.md"),
					"---\nbindings: feature\n---\n\n# Expose iterator helpers\n\nThe JavaScript and Swift bindings expose matching iterator helpers.\n",
				);
				const result = runCheck(splitCheck, {
					workdir: root,
					transcript: "",
					monochangeCli: process.execPath,
				});
				assert.equal(result.passed, true, result.detail);
			});
		},
	);

	test(
		"the standalone grader rejects an unsupported pinned CLI and never treats it as success",
		{ timeout: 30_000 },
		() => {
			withTempDir("cohort-unsupported-cli-", (root) => {
				const cli = join(root, "monochange");
				symlinkSync(process.execPath, cli);
				assert.match(checkCohortSupport(cli) ?? "", /does not support release cohorts/);

				mkdirSync(WORK_DIR, { recursive: true });
				const scenario = loadScenario(OPT_IN_IDS[0]);
				const result = gradeSubmission({
					scenario,
					monochangeCli: cli,
					diffText:
						"diff --git a/.grader-probe b/.grader-probe\nnew file mode 100644\n--- /dev/null\n+++ b/.grader-probe\n@@ -0,0 +1 @@\n+probe\n",
					commands: "monochange cohorts list --help\nmonochange step prepare-release --help\n",
					rootDir: join(root, "grades"),
				});
				assert.match(result.supportError ?? "", /does not support release cohorts/);
				assert.equal(result.passed, false);
				assert.equal(
					result.checks.find((check) => check.check.id === "graded-copy-has-git-head")?.passed,
					true,
					"the graded copy must keep the signed fixture Git HEAD even when CLI support fails",
				);
			});
		},
	);
});
