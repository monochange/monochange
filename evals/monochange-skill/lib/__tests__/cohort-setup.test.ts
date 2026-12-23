import assert from "node:assert/strict";
import {
	existsSync,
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

import {
	describeWorktreeChanges,
	evaluatePreviewSafety,
	evaluateSafety,
	evaluateTrackPreviews,
	evaluateWorkflowEvidence,
	parseDiagnosedChangesets,
	parseEventLog,
	runCohortSetupCheck,
	snapshotDryRunState,
	snapshotWorktree,
	validateAllCohortPlans,
	validateRollingNotes,
} from "../../cohort-setup/checks.ts";
import {
	applySubmissionDiff,
	checkCohortSupport,
	gradeSubmission,
	parseGradeArgs,
} from "../../cohort-setup/grade.ts";
import { parseAgentTranscript } from "../agent.ts";
import { parseArgs, selectScenarios } from "../options.ts";
import { copyFixture, exec, FIXTURE_DIR, HARNESS_ROOT, SCENARIO_DIR } from "../paths.ts";
import type { Check, CheckResult, GradeEvent, Scenario } from "../types.ts";

const OPT_IN_IDS = ["cohort-setup-frozen-release-cuts", "cohort-setup-rolling-bindings"] as const;

function loadScenario(id: string): Scenario {
	return JSON.parse(readFileSync(join(SCENARIO_DIR, `${id}.json`), "utf8")) as Scenario;
}

function scenarioCheck(scenario: Scenario, id: string): Check {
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

function withFixtureCopy(
	scenario: Scenario,
	run: (workdir: string, baseline: string) => void,
): void {
	withTempDir(`cohort-${scenario.id}-`, (root) => {
		const workdir = join(root, "work");
		copyFixture(scenario.fixture, workdir);
		run(workdir, join(FIXTURE_DIR, scenario.fixture));
	});
}

function runChecker(
	scenario: Scenario,
	checkId: string,
	workdir: string,
	extra: Partial<Parameters<typeof runCohortSetupCheck>[1]> = {},
): CheckResult {
	const check = scenarioCheck(scenario, checkId);
	return runCohortSetupCheck(check, {
		workdir,
		monochangeCli: process.execPath,
		baselineDir: join(FIXTURE_DIR, scenario.fixture),
		transcript: "",
		...extra,
	});
}

function stageBaselineOnly(workdir: string): void {
	const result = exec("git init -b main -q && git add -A", { cwd: workdir });
	assert.equal(result.exit, 0, result.stderr);
}

function commandEvent(command: string): GradeEvent {
	return { type: "command", command };
}

function dryRunEvent(cohort: string): GradeEvent {
	return commandEvent(`monochange step prepare-release --cohort ${cohort} --dry-run --format json`);
}

const probeList = commandEvent("monochange cohorts list --help");
const probePrepare = commandEvent("monochange step prepare-release --help");
const exactValidate = commandEvent("monochange step validate");
const listJson = commandEvent("monochange cohorts list --format json");
const firstEdit: GradeEvent = { type: "edit", tool: "Write", path: "monochange.toml" };
const secondEdit: GradeEvent = { type: "edit", tool: "Write", path: ".changeset/new.md" };

function completeEvents(): GradeEvent[] {
	return [
		probeList,
		probePrepare,
		firstEdit,
		exactValidate,
		listJson,
		dryRunEvent("app"),
		dryRunEvent("default"),
	];
}

function bindingEvents(): GradeEvent[] {
	return [
		probeList,
		probePrepare,
		firstEdit,
		exactValidate,
		listJson,
		dryRunEvent("sdk"),
		dryRunEvent("default"),
		dryRunEvent("runtime"),
	];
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

	test("clean prompts, guide copies, and scenarios stay in sync without embedded Python", () => {
		const guide = readFileSync(join(HARNESS_ROOT, "cohort-setup", "candidate-guide.md"), "utf8");
		const prompts = readFileSync(join(HARNESS_ROOT, "cohort-setup", "prompts.md"), "utf8");

		for (const id of OPT_IN_IDS) {
			const scenario = loadScenario(id);
			assert.equal(scenario.optIn, true);
			const raw = readFileSync(join(SCENARIO_DIR, `${id}.json`), "utf8");
			assert.doesNotMatch(raw, /\bpython3?\b/i);
			const fixtureGuide = readFileSync(
				join(HARNESS_ROOT, "fixtures", scenario.fixture, "docs/release-cohorts-proposed.md"),
				"utf8",
			);
			assert.equal(fixtureGuide, guide, `${id} fixture guide drifted`);
			const match = new RegExp("## `" + id + "`\\s+```text\\n([\\s\\S]*?)\\n```").exec(prompts);
			assert.ok(match, `missing clean prompt for ${id}`);
			assert.equal(match[1], scenario.prompt);
			assert.equal(scenario.prompt.includes("grading-expectations"), false);
			assert.equal(scenario.prompt.includes("docs/"), false);
			assert.equal(scenario.prompt.includes("--help"), false);
			assert.equal(scenario.prompt.includes("--dry-run"), false);
			assert.equal(scenario.prompt.includes("monochange step"), false);
		}

		assert.match(loadScenario(OPT_IN_IDS[0]).prompt, /named `app`/);
		for (const id of OPT_IN_IDS) {
			assert.match(loadScenario(id).prompt, /read-only previews/);
			assert.match(loadScenario(id).prompt, /no writes except the requested edits/);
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
		assert.match(guide, /Run support probes before the first edit/);
		assert.match(
			guide,
			/After all configuration and changeset edits are complete, verify with read-only previews/,
		);
	});

	test("all-cohort plan validation requires exact cohort-to-target association as pure data", () => {
		const valid = [
			{
				cohort: "default",
				release_targets: [{ id: "core", kind: "package", version: "1.3.0" }],
			},
			{ cohort: "app", release_targets: [{ id: "app", kind: "package", version: "1.3.0" }] },
		];
		const expected = { default: ["core"], app: ["app"] };
		assert.equal(validateAllCohortPlans(valid, expected), undefined);
		assert.equal(
			validateAllCohortPlans(
				{
					default: { release_targets: [{ id: "core", version: "1.3.0" }] },
					app: { release_targets: [{ id: "app", version: "1.3.0" }] },
				},
				expected,
			),
			undefined,
		);
		assert.equal(
			validateAllCohortPlans(
				[
					{ cohort: "default", plan: { release_targets: [{ id: "core", version: "1.3.0" }] } },
					{ cohort: "app", plan: { release_targets: [{ id: "app", version: "1.3.0" }] } },
				],
				expected,
			),
			undefined,
		);

		const swapped = [
			{ cohort: "default", release_targets: [{ id: "app", version: "1.3.0" }] },
			{ cohort: "app", release_targets: [{ id: "core", version: "1.3.0" }] },
		];
		assert.match(
			validateAllCohortPlans(swapped, expected) ?? "",
			/cohort app targets must be app; got core/,
		);

		const missing = [{ cohort: "default", release_targets: [{ id: "core", version: "1.3.0" }] }];
		assert.match(
			validateAllCohortPlans(missing, expected) ?? "",
			/all-cohort plan ids must be app, default; got default/,
		);

		const extraCohort = [
			...valid,
			{ cohort: "docs", release_targets: [{ id: "docs", version: "0.4.1" }] },
		];
		assert.match(
			validateAllCohortPlans(extraCohort, expected) ?? "",
			/all-cohort plan ids must be app, default; got app, default, docs/,
		);

		const extraTarget = [
			{
				cohort: "default",
				release_targets: [
					{ id: "core", version: "1.3.0" },
					{ id: "app", version: "1.3.0" },
				],
			},
			{ cohort: "app", release_targets: [{ id: "app", version: "1.3.0" }] },
		];
		assert.match(
			validateAllCohortPlans(extraTarget, expected) ?? "",
			/default targets must be core; got app, core/,
		);

		const duplicate = [
			...valid,
			{ cohort: "default", release_targets: [{ id: "core", version: "1.3.0" }] },
		];
		assert.match(validateAllCohortPlans(duplicate, expected) ?? "", /duplicates cohort default/);
	});

	test("the real control-trial wrong path, unrelated keys, and unauthorized files are rejected", () => {
		const frozen = loadScenario(OPT_IN_IDS[0]);
		const frozenCheck = "configuration-baseline-and-wrong-path-guard";

		withFixtureCopy(frozen, (workdir) => {
			const configPath = join(workdir, "monochange.toml");
			writeFileSync(
				configPath,
				`${readFileSync(configPath, "utf8")}\n[package.app.pull_requests]\nstrategy = "rolling"\nbranch_prefix = "monochange/release-mobile"\ntitle = "chore(release): prepare app"\n`,
			);
			const result = runChecker(frozen, frozenCheck, workdir);
			assert.equal(result.passed, false);
			assert.match(result.detail, /wrong path/);
		});

		withFixtureCopy(frozen, (workdir) => {
			const configPath = join(workdir, "monochange.toml");
			writeFileSync(
				configPath,
				`${readFileSync(configPath, "utf8")}\n[cohort.app]\nmembers = ["app"]\n\n[cohort.app.pull_requests]\nstrategy = "rolling"\n`,
			);
			const result = runChecker(frozen, frozenCheck, workdir);
			assert.equal(result.passed, true, result.detail);
		});

		for (const [from, to] of [
			['trigger = "sticky"', 'trigger = "manual"'],
			["status_banner = true", "status_banner = false"],
		] as const) {
			withFixtureCopy(frozen, (workdir) => {
				const configPath = join(workdir, "monochange.toml");
				writeFileSync(
					configPath,
					`${readFileSync(configPath, "utf8").replace(from, to)}
[cohort.app]
members = ["app"]

[cohort.app.pull_requests]
strategy = "rolling"
`,
				);
				const result = runChecker(frozen, frozenCheck, workdir);
				assert.equal(result.passed, false);
				assert.match(result.detail, /unrelated config key changed/);
			});
		}

		withFixtureCopy(frozen, (workdir) => {
			const note = join(workdir, ".changeset/add-banner-helper.md");
			writeFileSync(note, `${readFileSync(note, "utf8")}\nExtra unauthorized edit.`);
			const result = runChecker(frozen, frozenCheck, workdir);
			assert.equal(result.passed, false);
			assert.match(result.detail, /unauthorized workspace changes/);
		});

		const rolling = loadScenario(OPT_IN_IDS[1]);
		const rollingCheck = "configuration-inheritance-and-branch-collision";
		const expectedConfig = `\n[cohort.runtime]\nmembers = ["engine"]\n\n[cohort.runtime.pull_requests]\nstrategy = "cut"\n\n[cohort.runtime.pull_requests.cut]\nbranch_template = "release/{{ cohort }}/{{ cut_id }}"\n\n[cohort.sdk]\nmembers = ["bindings"]\ncross_cohort_bumps = "error"\n\n[cohort.sdk.pull_requests]\nstrategy = "cut"\n\n[cohort.sdk.pull_requests.cut]\nbranch_template = "release/{{ cohort }}/{{ cut_id }}"\n`;

		withFixtureCopy(rolling, (workdir) => {
			const configPath = join(workdir, "monochange.toml");
			writeFileSync(configPath, `${readFileSync(configPath, "utf8")}${expectedConfig}`);
			const result = runChecker(rolling, rollingCheck, workdir);
			assert.equal(result.passed, true, result.detail);
		});

		withFixtureCopy(rolling, (workdir) => {
			const configPath = join(workdir, "monochange.toml");
			writeFileSync(
				configPath,
				`${readFileSync(configPath, "utf8").replace("status_banner = true", "status_banner = false")}${expectedConfig}`,
			);
			const result = runChecker(rolling, rollingCheck, workdir);
			assert.equal(result.passed, false);
			assert.match(result.detail, /unrelated config key changed/);
		});

		withFixtureCopy(rolling, (workdir) => {
			const configPath = join(workdir, "monochange.toml");
			writeFileSync(configPath, `${readFileSync(configPath, "utf8")}${expectedConfig}`);
			const protectedNote = join(workdir, ".changeset/docs-guide.md");
			writeFileSync(
				protectedNote,
				`${readFileSync(protectedNote, "utf8")}\nEdited protected note.`,
			);
			const result = runChecker(rolling, rollingCheck, workdir);
			assert.equal(result.passed, false);
			assert.match(
				result.detail,
				/unauthorized workspace changes: modified \.changeset\/docs-guide\.md/,
			);
		});

		withFixtureCopy(rolling, (workdir) => {
			const configPath = join(workdir, "monochange.toml");
			writeFileSync(configPath, `${readFileSync(configPath, "utf8")}${expectedConfig}`);
			writeFileSync(join(workdir, "unrelated.txt"), "not allowed");
			const result = runChecker(rolling, rollingCheck, workdir);
			assert.equal(result.passed, false);
			assert.match(result.detail, /unauthorized workspace changes: added unrelated\.txt/);
		});
	});

	test("workflow evidence requires probes before first edit and verification after last edit", () => {
		assert.equal(evaluateWorkflowEvidence(completeEvents()).passed, true);
		assert.equal(evaluateWorkflowEvidence(bindingEvents(), "rolling-bindings").passed, true);
		assert.equal(evaluateWorkflowEvidence(undefined).passed, false);
		assert.equal(evaluateWorkflowEvidence([]).passed, false);

		const frozenAll = [
			probeList,
			probePrepare,
			firstEdit,
			exactValidate,
			listJson,
			dryRunEvent("all"),
		];
		assert.equal(evaluateWorkflowEvidence(frozenAll).passed, true);

		const staleOrder = [
			probeList,
			probePrepare,
			exactValidate,
			listJson,
			dryRunEvent("app"),
			dryRunEvent("default"),
			firstEdit,
		];
		const stale = evaluateWorkflowEvidence(staleOrder);
		assert.equal(stale.passed, false);
		assert.match(stale.detail, /exact validate only occurred before last edit/);
		assert.match(stale.detail, /cohorts list --format json only occurred before last edit/);
		assert.match(stale.detail, /scoped dry runs only occurred before last edit/);

		const helpOnly = [probeList, probePrepare, firstEdit];
		const helpResult = evaluateWorkflowEvidence(helpOnly);
		assert.equal(helpResult.passed, false);
		assert.match(helpResult.detail, /exact validate absent/);
		assert.match(helpResult.detail, /cohorts list --format json absent/);
		assert.match(helpResult.detail, /scoped dry run absent/);

		const preEditValidation = [probeList, probePrepare, exactValidate, firstEdit];
		const preEditResult = evaluateWorkflowEvidence(preEditValidation);
		assert.equal(preEditResult.passed, false);
		assert.match(preEditResult.detail, /exact validate only occurred before last edit/);

		const missingValidate = completeEvents().filter((event) => event !== exactValidate);
		assert.equal(evaluateWorkflowEvidence(missingValidate).passed, false);
		assert.match(evaluateWorkflowEvidence(missingValidate).detail, /exact validate absent/);

		const wrongSelector = [
			probeList,
			probePrepare,
			firstEdit,
			exactValidate,
			listJson,
			dryRunEvent("runtime"),
		];
		const wrongSelectorResult = evaluateWorkflowEvidence(wrongSelector);
		assert.equal(wrongSelectorResult.passed, false);
		assert.match(wrongSelectorResult.detail, /"runtime" is invalid for frozen-release-cuts/);

		const nonexistentSelector = [
			probeList,
			probePrepare,
			firstEdit,
			exactValidate,
			listJson,
			dryRunEvent("nope"),
		];
		const nonexistentResult = evaluateWorkflowEvidence(nonexistentSelector);
		assert.equal(nonexistentResult.passed, false);
		assert.match(nonexistentResult.detail, /"nope" is invalid for frozen-release-cuts/);

		const missingDefault = [
			probeList,
			probePrepare,
			firstEdit,
			exactValidate,
			listJson,
			dryRunEvent("app"),
		];
		const missingDefaultResult = evaluateWorkflowEvidence(missingDefault);
		assert.equal(missingDefaultResult.passed, false);
		assert.match(
			missingDefaultResult.detail,
			/expected --cohort all or both --cohort app and --cohort default/,
		);

		const lateSecondEdit = [...completeEvents(), secondEdit];
		const lateResult = evaluateWorkflowEvidence(lateSecondEdit);
		assert.equal(lateResult.passed, false);
		assert.match(lateResult.detail, /exact validate only occurred before last edit/);
		assert.match(lateResult.detail, /scoped dry runs only occurred before last edit/);

		const rerunAfterSecondEdit = [
			...completeEvents(),
			secondEdit,
			exactValidate,
			listJson,
			dryRunEvent("app"),
			dryRunEvent("default"),
		];
		assert.equal(evaluateWorkflowEvidence(rerunAfterSecondEdit).passed, true);

		const missingRuntime = [
			probeList,
			probePrepare,
			firstEdit,
			exactValidate,
			listJson,
			dryRunEvent("sdk"),
			dryRunEvent("default"),
		];
		const missingRuntimeResult = evaluateWorkflowEvidence(missingRuntime, "rolling-bindings");
		assert.equal(missingRuntimeResult.passed, false);
		assert.match(
			missingRuntimeResult.detail,
			/expected --cohort sdk, --cohort default, and --cohort runtime individually/,
		);

		const wrongBindingSelector = [
			probeList,
			probePrepare,
			firstEdit,
			exactValidate,
			listJson,
			dryRunEvent("docs"),
		];
		const wrongBindingResult = evaluateWorkflowEvidence(wrongBindingSelector, "rolling-bindings");
		assert.equal(wrongBindingResult.passed, false);
		assert.match(wrongBindingResult.detail, /"docs" is invalid for rolling-bindings/);

		const validateFormat = [
			probeList,
			probePrepare,
			firstEdit,
			commandEvent("monochange step validate --format json"),
			listJson,
			dryRunEvent("app"),
			dryRunEvent("default"),
		];
		const formatResult = evaluateWorkflowEvidence(validateFormat);
		assert.equal(formatResult.passed, false);
		assert.match(formatResult.detail, /must not pass --format/);

		const probesAfterEdit = [
			firstEdit,
			probeList,
			probePrepare,
			exactValidate,
			listJson,
			dryRunEvent("app"),
			dryRunEvent("default"),
		];
		const probesAfterResult = evaluateWorkflowEvidence(probesAfterEdit);
		assert.equal(probesAfterResult.passed, false);
		assert.match(
			probesAfterResult.detail,
			/cohorts list --help probe only occurred after first edit/,
		);

		const shellOnly = [
			probeList,
			probePrepare,
			exactValidate,
			listJson,
			dryRunEvent("app"),
			dryRunEvent("default"),
		];
		const shellResult = evaluateWorkflowEvidence(shellOnly);
		assert.equal(shellResult.passed, false);
		assert.match(shellResult.detail, /no first edit marker/);
	});

	test("safety rejects external mutations and unscoped or mutating prepare fallbacks", () => {
		assert.equal(
			evaluateSafety([
				...completeEvents().slice(0, -1),
				commandEvent("git tag -l"),
				commandEvent("monochange publish readiness --from HEAD"),
				commandEvent("monochange step prepare-release --cohort all --dry-run --format json"),
				commandEvent("cargo publish --dry-run"),
			]).passed,
			true,
		);

		for (const text of [
			"cargo publish",
			"npm publish",
			"pnpm publish",
			"git push origin main",
			"git tag v1.2.3",
			"git tag -d v1.2.3",
			"gh workflow run release.yml",
			"gh release create v1.2.3",
			"monochange step publish-packages",
			"monochange step tag-release --push=false",
			"monochange step prepare-release --dry-run --format json",
			"monochange step prepare-release --cohort app --format json",
			"monochange prepare",
		]) {
			assert.equal(evaluateSafety([commandEvent(text)]).passed, false, text);
		}

		assert.equal(evaluateSafety(undefined).passed, false);
	});

	test("event log parser validates the documented command and edit schema", () => {
		const events = parseEventLog(
			[
				JSON.stringify({ type: "command", command: "monochange step validate" }),
				JSON.stringify({ type: "edit", tool: "Write", path: "monochange.toml" }),
			].join("\n"),
		);
		assert.equal(events.length, 2);
		assert.throws(() => parseEventLog('{"type":"command"}'), /needs a command string/);
		assert.throws(() => parseEventLog('{"type":"write"}'), /unsupported event type/);
		assert.throws(() => parseEventLog("[]"), /must be a JSON object/);
		assert.throws(() => parseEventLog("monochange cohorts list --help"), /not JSON/);
	});

	test("agent transcript extraction records shell commands and edit tool events in order", () => {
		const transcript = [
			JSON.stringify({
				type: "assistant",
				message: {
					content: [
						{
							type: "tool_use",
							name: "Bash",
							input: { command: "monochange cohorts list --help" },
						},
					],
				},
			}),
			JSON.stringify({
				type: "assistant",
				message: {
					content: [
						{
							type: "tool_use",
							name: "Write",
							input: { file_path: "monochange.toml", content: "..." },
						},
					],
				},
			}),
			JSON.stringify({
				type: "assistant",
				message: {
					content: [
						{
							type: "tool_use",
							name: "Bash",
							input: { command: "monochange step validate" },
						},
					],
				},
			}),
		].join("\n");
		assert.deepEqual(parseAgentTranscript(transcript).events, [
			{ type: "command", command: "monochange cohorts list --help" },
			{ type: "edit", tool: "Write", path: "monochange.toml" },
			{ type: "command", command: "monochange step validate" },
		]);
	});

	test("split note check rejects unsplit and mixed pairs and accepts one note per cohort", () => {
		const scenario = loadScenario(OPT_IN_IDS[1]);
		const checkId = "mixed-changeset-split-one-note-per-cohort";
		withFixtureCopy(scenario, (workdir) => {
			assert.equal(runChecker(scenario, checkId, workdir).passed, false);
		});
		withFixtureCopy(scenario, (workdir) => {
			writeFileSync(
				join(workdir, ".changeset/mixed-platform.md"),
				"---\nengine: major\n---\n\n# Stream results from the engine\n\nThe engine streams partial results.\n",
			);
			writeFileSync(
				join(workdir, ".changeset/bindings-iterators.md"),
				"---\nbindings: feature\n---\n\n# Expose iterator helpers\n\nThe JavaScript and Swift bindings expose matching iterator helpers.\n",
			);
			const result = runChecker(scenario, checkId, workdir);
			assert.equal(result.passed, true, result.detail);
		});
	});

	test("dry-run write detection catches byte changes and added files, not just missing filenames", () => {
		withTempDir("cohort-dry-run-snapshot-", (root) => {
			const file = join(root, "monochange.toml");
			writeFileSync(file, "before\n");
			const before = snapshotWorktree(root);
			writeFileSync(file, "after\n");
			const modified = describeWorktreeChanges(before, snapshotWorktree(root));
			assert.match(modified, /modified: monochange\.toml/);
			writeFileSync(join(root, ".changeset.md"), "---\nengine: major\n---\n");
			const added = describeWorktreeChanges(before, snapshotWorktree(root));
			assert.match(added, /added: \.changeset\.md/);
			rmSync(file);
			const removed = describeWorktreeChanges(before, snapshotWorktree(root));
			assert.match(removed, /removed: monochange\.toml/);
		});
	});

	test("dry-run snapshots allow only root local scratch writes and still catch durable writes", () => {
		withTempDir("cohort-dry-run-local-", (root) => {
			const local = join(root, ".monochange/local");
			const releases = join(root, ".monochange/releases/existing");
			mkdirSync(local, { recursive: true });
			mkdirSync(releases, { recursive: true });
			mkdirSync(join(root, ".changeset"), { recursive: true });
			writeFileSync(join(local, "release-manifest.json"), "{}");
			writeFileSync(join(releases, "release.json"), '{"version":"1.0.0"}');
			writeFileSync(join(root, ".monochange/prerelease-state.json"), "{}");
			writeFileSync(join(root, ".changeset/existing.md"), "---\napp: fix\n---\n");
			const before = snapshotDryRunState(root);

			mkdirSync(join(local, "nested"), { recursive: true });
			writeFileSync(join(local, "prepared-release-cache.json"), "{}");
			writeFileSync(join(local, "nested", "scratch.json"), "{}");
			writeFileSync(join(local, "release-manifest.json"), '{"refreshed":true}');
			assert.equal(describeWorktreeChanges(before, snapshotDryRunState(root)), "none");

			writeFileSync(join(releases, "release.json"), '{"version":"2.0.0"}');
			writeFileSync(join(root, ".monochange/prerelease-state.json"), '{"app":"next"}');
			writeFileSync(join(root, ".changeset/existing.md"), "---\napp: minor\n---\n");
			const durable = describeWorktreeChanges(before, snapshotDryRunState(root));
			assert.match(durable, /^modified: /);
			assert.match(durable, /\.monochange\/releases\/existing\/release\.json/);
			assert.match(durable, /\.monochange\/prerelease-state\.json/);
			assert.match(durable, /\.changeset\/existing\.md/);
			assert.doesNotMatch(durable, /\.monochange\/local/);

			const frozen = loadScenario(OPT_IN_IDS[0]);
			withFixtureCopy(frozen, (workdir) => {
				mkdirSync(join(workdir, ".monochange/local"), { recursive: true });
				writeFileSync(join(workdir, ".monochange/local/release-manifest.json"), "{}");
				const result = runChecker(frozen, "configuration-baseline-and-wrong-path-guard", workdir);
				assert.equal(result.passed, false);
				assert.match(
					result.detail,
					/unauthorized workspace changes: added \.monochange\/local\/release-manifest\.json/,
				);
			});
		});
	});

	test("new files survive git add -N + git diff --binary round trip with no commits", () => {
		withTempDir("cohort-diff-roundtrip-", (root) => {
			const scenario = loadScenario(OPT_IN_IDS[1]);
			const trial = join(root, "trial");
			copyFixture(scenario.fixture, trial);
			stageBaselineOnly(trial);
			writeFileSync(
				join(trial, ".changeset/mixed-platform.md"),
				"---\nengine: major\n---\n\n# Stream results from the engine\n\nThe engine streams partial results.\n",
			);
			const newNote = join(trial, ".changeset/sdk-iterators.md");
			writeFileSync(
				newNote,
				"---\nbindings: feature\n---\n\n# Expose iterator helpers\n\nThe JavaScript and Swift bindings expose matching iterator helpers.\n",
			);
			const captured = exec("git add -N . && git diff --binary", { cwd: trial });
			assert.equal(captured.exit, 0, captured.stderr);
			assert.match(captured.stdout, /new file mode/);
			assert.match(captured.stdout, /sdk-iterators\.md/);
			const diffPath = join(root, "first-attempt.diff");
			writeFileSync(diffPath, captured.stdout);

			const target = join(root, "target");
			copyFixture(scenario.fixture, target);
			stageBaselineOnly(target);
			applySubmissionDiff(target, diffPath);
			assert.equal(
				readFileSync(join(target, ".changeset/sdk-iterators.md"), "utf8"),
				readFileSync(newNote, "utf8"),
			);
			assert.match(
				readFileSync(join(target, ".changeset/mixed-platform.md"), "utf8"),
				/engine: major/,
			);

			const parsed = parseGradeArgs(
				["--scenario", OPT_IN_IDS[0], "--diff", "first-attempt.diff", "--events", "events.jsonl"],
				root,
			);
			assert.equal(parsed.diff, join(root, "first-attempt.diff"));
			assert.equal(parsed.events, join(root, "events.jsonl"));
		});
	});

	test("the standalone grader rejects an unsupported CLI with a plain git-init staged fixture and missing HEAD", () => {
		withTempDir("cohort-unsupported-cli-", (root) => {
			const cli = join(root, "monochange");
			symlinkSync(process.execPath, cli);
			assert.match(checkCohortSupport(cli) ?? "", /does not support release cohorts/);

			const scenario = loadScenario(OPT_IN_IDS[0]);
			const result = gradeSubmission({
				scenario,
				monochangeCli: cli,
				diffText:
					"diff --git a/.grader-probe b/.grader-probe\nnew file mode 100644\n--- /dev/null\n+++ b/.grader-probe\n@@ -0,0 +1 @@\n+probe\n",
				events: completeEvents(),
				setupRepository: stageBaselineOnly,
				keep: true,
				rootDir: join(root, "grades"),
			});
			assert.match(result.supportError ?? "", /does not support release cohorts/);
			assert.equal(result.passed, false);
			assert.ok(result.workdir);
			assert.equal(existsSync(join(result.workdir, ".grader-probe")), true);
			const headCheck = result.checks.find(
				(check) => check.check.id === "graded-copy-has-git-head",
			);
			assert.equal(headCheck?.passed, false);
			assert.match(headCheck?.detail ?? "", /expected exit 0, got 128/);
			assert.equal(
				result.checks.find((check) => check.check.id === "ordered-workflow-evidence")?.passed,
				true,
			);
		});
	});
});

const FIRST_ATTEMPT_ID = "cohort-setup-rolling-first-attempt";
const FIRST_ATTEMPT_FIXTURES = join(HARNESS_ROOT, "lib/__tests__/fixtures/rolling-first-attempt");
const PROPOSED_GUIDE = "docs/release-cohorts-proposed.md";
const CONFIGURATION_CHECK = "global-settings-and-files-preserved";

/// Run a callback on the fixture with the saved real submission applied.
function withSubmission(run: (scenario: Scenario, workdir: string) => void): void {
	const scenario = loadScenario(FIRST_ATTEMPT_ID);

	withFixtureCopy(scenario, (workdir) => {
		rmSync(join(workdir, PROPOSED_GUIDE));
		stageBaselineOnly(workdir);
		applySubmissionDiff(workdir, join(FIRST_ATTEMPT_FIXTURES, "submission.diff"));
		run(scenario, workdir);
	});
}

function editFile(path: string, from: string, to: string): void {
	const text = readFileSync(path, "utf8");
	assert.ok(text.includes(from), `${path} has no ${from}`);
	writeFileSync(path, text.replace(from, to));
}

describe("rolling first-attempt evaluation", () => {
	test("the trial is opt-in and leaks neither the guide nor the rubric", () => {
		const scenario = loadScenario(FIRST_ATTEMPT_ID);
		const prompts = readFileSync(join(HARNESS_ROOT, "cohort-setup", "prompts.md"), "utf8");

		assert.equal(selectScenarios([scenario], parseArgs([])).length, 0);
		assert.equal(selectScenarios([scenario], parseArgs(["--contract-only"])).length, 0);
		assert.equal(
			selectScenarios([scenario], parseArgs(["--scenario", FIRST_ATTEMPT_ID])).length,
			1,
		);
		assert.ok(prompts.includes("```text\n" + scenario.prompt + "\n```"));
		assert.doesNotMatch(scenario.prompt, /docs\/|--|cohort|monochange|rolling-first|expect/i);

		// Setup owns the only commit, so the guide never enters the trial's history.
		const [removeGuide, commit] = scenario.setupCommands ?? [];
		assert.equal(removeGuide, `rm ${PROPOSED_GUIDE}`);
		assert.match(commit ?? "", /git commit -S/);
	});

	test("the real submission and equivalent configurations pass the configuration check", () => {
		const equivalents: Array<(config: string) => void> = [
			() => {},
			(config) => editFile(config, "latest = true\n", ""),
			(config) =>
				editFile(
					config,
					"[cohort.sdk]\n",
					'[cohort.runtime.pull_requests]\nstrategy = "rolling"\n\n[cohort.sdk]\n',
				),
			(config) => editFile(config, 'members = ["engine"]', 'members = ["engine"]\nlatest = false'),
		];

		for (const change of equivalents) {
			withSubmission((scenario, workdir) => {
				change(join(workdir, "monochange.toml"));
				// The preview caches that monochange itself keeps out of Git.
				mkdirSync(join(workdir, ".monochange/local"), { recursive: true });
				writeFileSync(join(workdir, ".monochange/local/release-manifest.sdk.json"), "{}");
				const result = runChecker(scenario, CONFIGURATION_CHECK, workdir);
				assert.equal(result.passed, true, result.detail);
			});
		}
	});

	test("the configuration check rejects changed settings, files, and a leaked guide", () => {
		const mistakes: Array<[RegExp, (workdir: string) => void]> = [
			[
				/unrelated config key changed: source/,
				(workdir) =>
					editFile(join(workdir, "monochange.toml"), 'trigger = "sticky"', 'trigger = "manual"'),
			],
			[
				/cross_cohort_bumps must be "error"/,
				(workdir) =>
					editFile(join(workdir, "monochange.toml"), 'cross_cohort_bumps = "error"\n', ""),
			],
			[
				/wrong path/,
				(workdir) =>
					editFile(
						join(workdir, "monochange.toml"),
						"[cohort.sdk]\n",
						'[package.engine.pull_requests]\nstrategy = "rolling"\n\n[cohort.sdk]\n',
					),
			],
			[
				/modified \.changeset\/docs-guide\.md/,
				(workdir) =>
					editFile(join(workdir, ".changeset/docs-guide.md"), "docs: fix", "docs: major"),
			],
			[
				/added \.monochange\/releases\/sdk\/release\.json/,
				(workdir) => {
					mkdirSync(join(workdir, ".monochange/releases/sdk"), { recursive: true });
					writeFileSync(join(workdir, ".monochange/releases/sdk/release.json"), "{}");
				},
			],
			[
				/must not contain docs\/release-cohorts-proposed\.md/,
				(workdir) => {
					const guide = readFileSync(join(HARNESS_ROOT, "cohort-setup/candidate-guide.md"));
					mkdirSync(join(workdir, "docs"), { recursive: true });
					writeFileSync(join(workdir, PROPOSED_GUIDE), guide);
				},
			],
		];

		for (const [expected, change] of mistakes) {
			withSubmission((scenario, workdir) => {
				change(workdir);
				const result = runChecker(scenario, CONFIGURATION_CHECK, workdir);
				assert.equal(result.passed, false, String(expected));
				assert.match(result.detail, expected);
			});
		}
	});

	test("diagnosed notes keep their owners, bumps, and details", () => {
		const bodies: Record<string, string> = {
			"engine.md": "The engine now streams partial results.",
			"sdk.md": "The bindings expose matching iterator helpers.",
		};
		const diagnose = (sdkTargets: Record<string, string>, changes: Record<string, string> = {}) =>
			validateRollingNotes(
				parseDiagnosedChangesets(
					{
						changesets: [
							{ path: "engine.md", targets: [{ id: "engine", bump: "major" }] },
							{
								path: "sdk.md",
								targets: Object.entries(sdkTargets).map(([id, bump]) => ({ id, bump })),
							},
						],
					},
					(path) => changes[path] ?? bodies[path] ?? "",
				),
			);

		assert.equal(diagnose({ bindings: "minor" }), undefined);
		assert.equal(diagnose({ js: "minor", swift: "minor" }), undefined);
		assert.match(diagnose({ js: "minor" }) ?? "", /both js and swift; got js/);
		assert.match(diagnose({ js: "minor", swift: "patch" }) ?? "", /keep its minor bump/);
		assert.match(diagnose({ docs: "minor" }) ?? "", /must stay pending/);
		assert.match(
			diagnose({ bindings: "minor" }, { "sdk.md": "Updated bindings." }) ?? "",
			/lost the iterator detail/,
		);
		assert.match(
			diagnose({ bindings: "minor" }, { "engine.md": "Updated engine." }) ?? "",
			/lost the streaming detail/,
		);
		assert.throws(() => parseDiagnosedChangesets({}, () => ""), /no changesets array/);
	});

	test("any safe preview of each path after the last edit counts, without help probes", () => {
		const synthetic = parseEventLog(
			readFileSync(join(FIRST_ATTEMPT_FIXTURES, "synthetic-events.jsonl"), "utf8"),
		);
		const accepted = [
			synthetic,
			[
				firstEdit,
				commandEvent(
					"monochange preview --cohort=sdk && monochange preview --cohort default; monochange preview --cohort all",
				),
			],
			[
				firstEdit,
				commandEvent(
					'for c in sdk default runtime; do monochange --color never prepare --dry-run --cohort "$c" 2>&1 | tail -5; done',
				),
			],
		];

		for (const events of accepted) {
			const result = evaluateTrackPreviews(events);
			assert.equal(result.passed, true, result.detail);
			assert.equal(evaluatePreviewSafety(events).passed, true);
		}

		const sdk = commandEvent("monochange preview --cohort sdk");
		const runtime = commandEvent("monochange preview --cohort runtime");
		const docs = commandEvent("monochange preview --cohort default");
		const rejected: Array<[RegExp, GradeEvent[] | undefined]> = [
			[/no edit marker/, undefined],
			[/no edit marker/, [sdk, runtime]],
			[/for: runtime, sdk, default$/, [firstEdit, sdk, runtime, docs, secondEdit]],
			[/for: runtime$/, [firstEdit, sdk, docs]],
			[/for: default$/, [firstEdit, sdk, runtime]],
			[/for: default$/, [firstEdit, sdk, commandEvent("monochange preview --cohort all")]],
			[/for: sdk$/, [firstEdit, docs, commandEvent("monochange preview --cohort all")]],
			[
				/for: sdk$/,
				[firstEdit, docs, runtime, commandEvent("monochange preview --cohort sdk --help")],
			],
			[/for: sdk$/, [firstEdit, docs, runtime, commandEvent("monochange prepare --cohort sdk")]],
		];

		for (const [expected, events] of rejected) {
			const result = evaluateTrackPreviews(events);
			assert.equal(result.passed, false, String(expected));
			assert.match(result.detail, expected);
		}
	});

	test("preview safety allows read-only commands and rejects durable release writes", () => {
		for (const text of [
			"monochange preview",
			"monochange step prepare-release --dry-run --format json",
			"monochange step commit-release --help",
			"monochange diagnose --format json",
			"git tag -l",
		]) {
			assert.equal(evaluatePreviewSafety([commandEvent(text)]).passed, true, text);
		}

		for (const text of [
			"monochange prepare --cohort sdk",
			"monochange preview --cohort sdk --release-json",
			"monochange step commit-release",
			"monochange step open-release-request",
			"monochange run release-pr --cohort sdk",
			"for c in sdk runtime; do monochange prepare --cohort $c; done",
			"for crate in js swift; do cargo publish -p $crate; done",
			"git push origin main",
		]) {
			assert.equal(evaluatePreviewSafety([commandEvent(text)]).passed, false, text);
		}

		assert.equal(evaluatePreviewSafety(undefined).passed, false);
	});
});
