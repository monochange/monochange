// Standalone grader for opt-in release cohort setup submissions.
//
// Fresh DeepSeek V4.1 Flash trials must not run through the Claude-only agent
// runner in `../run.ts`. Instead, each trial produces a first file diff and a
// documented event log; this script applies the diff to a fresh copy of the
// static fixture and grades it with the same checks and pinned CLI resolution
// as the main harness. It never falls back to a `monochange` found on PATH.

import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import process from "node:process";
import { pathToFileURL } from "node:url";

import { allPassed, gradeAll } from "../lib/grade.ts";
import {
	copyFixture,
	copyForGrading,
	ensureParent,
	exec,
	FIXTURE_DIR,
	HARNESS_ROOT,
	quoteShellArgument,
	resolveMonochangeCli,
	SCENARIO_DIR,
	WORK_DIR,
} from "../lib/paths.ts";
import { initializeRepository } from "../lib/setup.ts";
import type { CheckResult, GradeEvent, Scenario } from "../lib/types.ts";
import { parseEventLog } from "./checks.ts";

interface GradeOptions {
	scenario: string;
	diff: string;
	events?: string;
	keep: boolean;
}

export interface GradeSubmissionOptions {
	scenario: Scenario;
	monochangeCli: string;
	diffPath?: string;
	diffText?: string;
	events?: readonly GradeEvent[];
	keep?: boolean;
	rootDir?: string;
	/// Test seam; production grading always signs the baseline with the user's Git setup.
	setupRepository?: (workdir: string, setupCommands: string[]) => void;
}

export interface GradeSubmissionResult {
	scenario: string;
	monochangeCli: string;
	supportError?: string;
	diffError?: string;
	checks: CheckResult[];
	passed: boolean;
	workdir?: string;
}

/// Resolve submission paths against the invocation directory before grading
/// moves into a temporary workspace.
export function parseGradeArgs(argv: string[], cwd = process.cwd()): GradeOptions {
	let scenario: string | undefined;
	let diff: string | undefined;
	let events: string | undefined;
	let keep = false;

	for (let index = 0; index < argv.length; index += 1) {
		const flag = argv[index];

		if (flag === "--keep") {
			keep = true;
			continue;
		}

		if (flag !== "--scenario" && flag !== "--diff" && flag !== "--events") {
			throw new Error(`Unknown option: ${flag}`);
		}

		const value = argv[++index];

		if (!value || value.startsWith("--")) {
			throw new Error(`Missing value for ${flag}`);
		}

		if (flag === "--scenario") scenario = value;
		else if (flag === "--diff") diff = resolve(cwd, value);
		else events = resolve(cwd, value);
	}

	if (!scenario) throw new Error("Missing required --scenario <id>");
	if (!diff) throw new Error("Missing required --diff <first-attempt.diff>");

	return { scenario, diff, events, keep };
}

export function loadOptInScenario(id: string): Scenario {
	const path = join(SCENARIO_DIR, `${id}.json`);

	if (!existsSync(path)) {
		throw new Error(`Unknown scenario: ${id}`);
	}

	const scenario = JSON.parse(readFileSync(path, "utf8")) as Scenario;

	if (scenario.optIn !== true) {
		throw new Error(`Scenario is not opt-in: ${id}`);
	}

	return scenario;
}

/// Fail closed unless the pinned CLI exposes both cohort support probes from
/// the proposed guide.
export function checkCohortSupport(monochangeCli: string): string | undefined {
	const listHelp = exec(`${quoteShellArgument(monochangeCli)} cohorts list --help`, {
		cwd: HARNESS_ROOT,
		timeoutSeconds: 60,
	});

	if (listHelp.exit !== 0) {
		const detail = `${listHelp.stderr}\n${listHelp.stdout}`.trim().split("\n")[0] ?? "";

		return `CLI does not support release cohorts: \`cohorts list --help\` exited ${listHelp.exit}${detail ? ` (${detail})` : ""}`;
	}

	const prepareHelp = exec(`${quoteShellArgument(monochangeCli)} step prepare-release --help`, {
		cwd: HARNESS_ROOT,
		timeoutSeconds: 60,
	});

	if (prepareHelp.exit !== 0) {
		const detail = `${prepareHelp.stderr}\n${prepareHelp.stdout}`.trim().split("\n")[0] ?? "";

		return `CLI does not support release cohorts: \`step prepare-release --help\` exited ${prepareHelp.exit}${detail ? ` (${detail})` : ""}`;
	}

	const help = `${prepareHelp.stdout}\n${prepareHelp.stderr}`;

	if (!help.includes("--cohort")) {
		return "CLI does not support release cohorts: `step prepare-release --help` does not document --cohort";
	}

	return undefined;
}

export function applySubmissionDiff(workdir: string, diffPath: string): void {
	const applied = exec(`git apply --whitespace=nowarn ${quoteShellArgument(diffPath)}`, {
		cwd: workdir,
		timeoutSeconds: 60,
	});

	if (applied.exit !== 0) {
		throw new Error(`git apply failed (${applied.exit}): ${applied.stderr.trim()}`);
	}
}

function prepareWorkdir(
	scenario: Scenario,
	workdir: string,
	setupRepository: (workdir: string, setupCommands: string[]) => void,
): void {
	copyFixture(scenario.fixture, workdir);

	for (const [path, contents] of Object.entries(scenario.setupFiles ?? {})) {
		const target = join(workdir, path);
		ensureParent(target);
		writeFileSync(target, contents);
	}

	setupRepository(workdir, [...(scenario.setupCommands ?? [])]);

	for (const command of scenario.setupCommands ?? []) {
		const result = exec(command, { cwd: workdir, timeoutSeconds: 300 });

		if (result.exit !== 0) {
			throw new Error(`setup command failed (${result.exit}): ${command}\n${result.stderr}`);
		}
	}
}

export function gradeSubmission(options: GradeSubmissionOptions): GradeSubmissionResult {
	const base = options.rootDir ?? join(WORK_DIR, "cohort-setup");

	mkdirSync(base, { recursive: true });
	const runRoot = mkdtempSync(join(base, "grade-"));
	const workdir = join(runRoot, "work");
	const gradeDir = join(runRoot, "grade");
	const resolvedDiffPath = options.diffPath ? resolve(options.diffPath) : undefined;
	let supportError: string | undefined;
	let diffError: string | undefined;

	try {
		// Run the support probe first so an unsupported binary is reported
		// explicitly even if the submission also fails validation.
		supportError = checkCohortSupport(options.monochangeCli);
		prepareWorkdir(options.scenario, workdir, options.setupRepository ?? initializeRepository);

		let diffPath = resolvedDiffPath;

		if (options.diffText !== undefined) {
			diffPath = join(runRoot, "submission.diff");
			writeFileSync(diffPath, options.diffText);
		}

		if (!diffPath || !existsSync(diffPath)) {
			diffError = `diff file not found: ${diffPath ?? "(missing)"}`;
		} else {
			try {
				applySubmissionDiff(workdir, diffPath);
			} catch (error) {
				diffError = error instanceof Error ? error.message : String(error);
			}
		}

		if (diffError) {
			return {
				scenario: options.scenario.id,
				monochangeCli: options.monochangeCli,
				supportError,
				diffError,
				checks: [],
				passed: false,
				workdir: options.keep ? workdir : undefined,
			};
		}

		// Preserve the saved submission while mutating checks run against a
		// separate copy. The copy includes the fixture's committed Git HEAD.
		copyForGrading(workdir, gradeDir);

		const checks = gradeAll(options.scenario.checks, {
			workdir: gradeDir,
			transcript: "",
			events: options.events,
			baselineDir: join(FIXTURE_DIR, options.scenario.fixture),
			monochangeCli: options.monochangeCli,
		});

		return {
			scenario: options.scenario.id,
			monochangeCli: options.monochangeCli,
			supportError,
			diffError,
			checks,
			passed: !supportError && allPassed(checks),
			workdir: options.keep ? workdir : undefined,
		};
	} finally {
		if (!options.keep) rmSync(runRoot, { recursive: true, force: true });
	}
}

function main(): void {
	const options = parseGradeArgs(process.argv.slice(2));
	const monochangeCli = resolveMonochangeCli();
	const scenario = loadOptInScenario(options.scenario);
	const events = options.events ? parseEventLog(readFileSync(options.events, "utf8")) : undefined;
	const result = gradeSubmission({
		scenario,
		monochangeCli,
		diffPath: options.diff,
		events,
		keep: options.keep,
	});

	console.log(`monochange CLI: ${monochangeCli}`);
	console.log(`Scenario: ${scenario.id}`);

	if (result.supportError) {
		console.log(`  [FAIL] cli-supports-release-cohorts: ${result.supportError}`);
	} else {
		console.log(
			"  [PASS] cli-supports-release-cohorts: --cohort documented and cohorts list available",
		);
	}

	if (result.diffError) {
		console.log(`  [FAIL] submission-diff-applies: ${result.diffError}`);
	}

	for (const check of result.checks) {
		console.log(
			`  [${check.passed ? "PASS" : "FAIL"}] ${check.check.id}: ${check.detail.split("\n")[0]}`,
		);

		if (!check.passed) {
			console.log(`         why: ${check.check.why}`);
			const extra = check.detail.split("\n").slice(1).join("\n");

			if (extra.trim()) {
				console.log(
					extra
						.split("\n")
						.map((line) => `         ${line}`)
						.join("\n"),
				);
			}
		}
	}

	if (result.workdir) console.log(`Workdir kept: ${result.workdir}`);
	console.log(`  => ${result.passed ? "PASS" : "FAIL"}`);
	process.exitCode = result.passed ? 0 : 1;
}

try {
	if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
		main();
	}
} catch (error) {
	console.error(error);
	process.exitCode = 1;
}
