import { spawn } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import {
	assertModelAllowed,
	buildAllowlistedEnv,
	currentGitSha,
	DEFAULT_CLI_KILL_TIMEOUT_MS,
	readApiKeyFromEnv,
	redactSecret,
	resolveMonochangeCli,
	sanitizeLocalPaths,
	validateApiKeyEnvName,
	verifyCliPreconditions,
	verifyOutputPathsWritable,
	type TempWorkspace,
} from "./cli.ts";
import {
	recordingEntryKey,
	startMockDecisionProxy,
	startRecordingProxy,
	startReplayProxy,
	type PlantedMockOverride,
} from "./decision-v2-proxy.ts";
import {
	loadV2Scenarios,
	V2_FIXTURE_DIR,
	V2_JOB_IDS,
	V2_SCENARIO_DIR,
	verifySplitFreeze,
	type V2ScenarioDefinition,
	type V2SplitName,
} from "./decision-v2-scenarios.ts";
import {
	scoreV2CliRun,
	selectCandidateVectorFromCurves,
	summarizeV2Eval,
} from "./decision-v2-score.ts";
import {
	bpsToThreshold,
	isMonotonicThresholds,
	V2_DEFAULT_API_KEY_ENV,
	V2_DEFAULT_MAX_COST_USD,
	V2_DEFAULT_MAX_REQUESTS,
	V2_DEFAULT_MODELS,
	V2_PROVISIONAL_THRESHOLDS,
	V2_SWEEP_GRID_BPS,
	type V2EvalSummary,
	type V2FrozenCandidateVector,
	type V2RecordingEntry,
	type V2RecordingFile,
	type V2ScoredRunRecord,
	type V2SweepCurvePoint,
	type V2SweepResult,
	type V2Thresholds,
} from "./decision-v2-types.ts";
import { RIGOR_LEVELS, type CiDecideReport, type RigorLevel } from "./types.ts";

export interface V2FixtureWorkspaceOptions {
	rigor: RigorLevel;
	model: string;
	apiKeyEnvName?: string;
	thresholds?: V2Thresholds;
	fixtureDir?: string;
}

export function formatThresholdsToml(thresholds: V2Thresholds): string {
	return [
		"[ci.model.thresholds]",
		`lenient = ${thresholds.lenient.toFixed(2)}`,
		`balanced = ${thresholds.balanced.toFixed(2)}`,
		`strict = ${thresholds.strict.toFixed(2)}`,
		`pedantic = ${thresholds.pedantic.toFixed(2)}`,
	].join("\n");
}

export function writeV2WorkspaceConfig(
	dir: string,
	options: Omit<V2FixtureWorkspaceOptions, "fixtureDir">,
): void {
	const configPath = join(dir, "monochange.toml");
	const original = readFileSync(join(V2_FIXTURE_DIR, "monochange.toml"), "utf8");
	let updated = original.replace(/^rigor = ".*"$/m, `rigor = "${options.rigor}"`);
	updated = updated.replace(/^provider = ".*"$/m, 'provider = "opencode-go-decision"');
	updated = updated.replace(/^name = ".*"$/m, `name = "${options.model}"`);

	const apiKeyEnv = options.apiKeyEnvName ?? V2_DEFAULT_API_KEY_ENV;
	validateApiKeyEnvName(apiKeyEnv);

	const modelBlockLines = [
		"[ci.model]",
		'provider = "opencode-go-decision"',
		`name = "${options.model}"`,
		`api_key_env = "${apiKeyEnv}"`,
	];

	if (options.thresholds) {
		modelBlockLines.push("", formatThresholdsToml(options.thresholds));
	}

	updated = updated.replace(
		/\[ci\.model\]\nprovider = ".*"\nname = ".*"/,
		modelBlockLines.join("\n"),
	);

	writeFileSync(configPath, updated, "utf8");
	rmSync(join(dir, ".monochange"), { recursive: true, force: true });
}

export function createV2FixtureWorkspace(options: V2FixtureWorkspaceOptions): TempWorkspace {
	const dir = mkdtempSync(join(tmpdir(), "monochange-ci-decision-v2-"));
	cpSync(options.fixtureDir ?? V2_FIXTURE_DIR, dir, { recursive: true });
	writeV2WorkspaceConfig(dir, options);

	return {
		dir,
		cleanup: () => {
			rmSync(dir, { recursive: true, force: true });
		},
	};
}

export interface RunV2CliOptions {
	cliPath: string;
	workdir: string;
	model: string;
	apiUrl: string;
	changedFiles: readonly string[];
	apiKeyEnvName: string;
	apiKeyValue: string;
	secretToRedact?: string;
	timeoutMs?: number;
}

export interface RunV2CliResult {
	exitCode: number;
	durationMs: number;
	report: CiDecideReport | null;
	error: string | null;
}

export async function runV2CliDecide(options: RunV2CliOptions): Promise<RunV2CliResult> {
	const args: string[] = [
		"ci",
		"decide",
		"--format",
		"json",
		"--provider",
		"opencode-go-decision",
		"--model",
		options.model,
		"--api-url",
		options.apiUrl,
		"--event",
		"pull_request",
		"--branch",
		"feat/ci-decision-v2",
	];

	for (const file of options.changedFiles) {
		args.push("--changed-files", file);
	}

	const env = buildAllowlistedEnv({
		[options.apiKeyEnvName]: options.apiKeyValue,
	});
	const startedAt = performance.now();

	return await new Promise<RunV2CliResult>((resolvePromise) => {
		const child = spawn(options.cliPath, args, {
			cwd: options.workdir,
			env,
			stdio: ["ignore", "pipe", "pipe"],
		});

		const stdoutChunks: Buffer[] = [];
		const stderrChunks: Buffer[] = [];
		let timedOut = false;

		const timer = setTimeout(() => {
			timedOut = true;
			child.kill("SIGKILL");
		}, options.timeoutMs ?? DEFAULT_CLI_KILL_TIMEOUT_MS);

		child.stdout.on("data", (chunk: Buffer) => {
			stdoutChunks.push(chunk);
		});
		child.stderr.on("data", (chunk: Buffer) => {
			stderrChunks.push(chunk);
		});

		child.on("close", (code) => {
			clearTimeout(timer);
			const durationMs = Math.round(performance.now() - startedAt);
			const rawStdout = Buffer.concat(stdoutChunks).toString("utf8");
			const rawStderr = Buffer.concat(stderrChunks).toString("utf8");
			const stdout = redactSecret(rawStdout, options.secretToRedact);
			const stderr = sanitizeLocalPaths(
				redactSecret(
					timedOut ? `${rawStderr}\nprocess timed out` : rawStderr,
					options.secretToRedact,
				),
			);
			const exitCode = code ?? (timedOut ? 124 : 1);

			if (exitCode !== 0) {
				resolvePromise({
					exitCode,
					durationMs,
					report: null,
					error: `CLI exited with code ${String(exitCode)}: ${stderr.trim()}`,
				});
				return;
			}

			try {
				const report = JSON.parse(stdout) as CiDecideReport;
				resolvePromise({
					exitCode,
					durationMs,
					report,
					error: null,
				});
			} catch (error) {
				resolvePromise({
					exitCode,
					durationMs,
					report: null,
					error: `Failed to parse CLI JSON output: ${error instanceof Error ? error.message : String(error)}`,
				});
			}
		});

		child.on("error", (error) => {
			clearTimeout(timer);
			const durationMs = Math.round(performance.now() - startedAt);
			resolvePromise({
				exitCode: 1,
				durationMs,
				report: null,
				error: sanitizeLocalPaths(redactSecret(error.message, options.secretToRedact)),
			});
		});
	});
}

export interface RecordOrMockOptions {
	mode: "record" | "mock";
	split: V2SplitName;
	models?: readonly string[];
	rigors?: readonly RigorLevel[];
	scenarioDir?: string;
	fixtureDir?: string;
	cliPath?: string;
	recordingOutputPath?: string;
	maxRequests?: number;
	maxCostUsd?: number;
	apiKeyEnvName?: string;
	upstreamUrl?: string;
	upstreamTimeoutMs?: number;
	cliTimeoutMs?: number;
	concurrency?: number;
	dedupe?: boolean;
	plantedOverrides?: readonly PlantedMockOverride[];
	mockForceStatus?: number;
}

export interface RecordOrMockResult {
	recording: V2RecordingFile;
	runs: V2ScoredRunRecord[];
	summary: V2EvalSummary;
	exitCode: number;
}

export async function executeV2RecordOrMock(
	options: RecordOrMockOptions,
): Promise<RecordOrMockResult> {
	const models = [...(options.models ?? V2_DEFAULT_MODELS)];
	const rigors = [...(options.rigors ?? RIGOR_LEVELS)];
	const apiKeyEnvName = validateApiKeyEnvName(options.apiKeyEnvName ?? V2_DEFAULT_API_KEY_ENV);

	for (const model of models) {
		assertModelAllowed(model);
	}

	const scenarioDir = options.scenarioDir ?? V2_SCENARIO_DIR;
	const { manifest, scenarios } = loadV2Scenarios({
		directory: scenarioDir,
		split: options.split,
		verifyFreeze: true,
	});

	if (options.recordingOutputPath) {
		verifyOutputPathsWritable([options.recordingOutputPath]);
	}

	const cliPath = options.cliPath ?? resolveMonochangeCli();
	const preconditions = verifyCliPreconditions(cliPath);
	const gitSha = currentGitSha();

	let apiKeyValue = "mock-decision-key";
	let secretToRedact: string | undefined;

	if (options.mode === "record") {
		const envKey = readApiKeyFromEnv(apiKeyEnvName);
		if (!envKey) {
			throw new Error(
				`Missing API key in environment variable "${apiKeyEnvName}". Run with monosecret --include ${apiKeyEnvName}.`,
			);
		}
		apiKeyValue = envKey;
		secretToRedact = envKey;
	}

	const plannedGroups: Array<{
		model: string;
		scenario: V2ScenarioDefinition;
		rigors: RigorLevel[];
	}> = [];
	for (const model of models) {
		for (const scenario of scenarios) {
			plannedGroups.push({ model, scenario, rigors });
		}
	}

	const canParallelMock =
		options.mode === "mock" &&
		options.mockForceStatus === undefined &&
		options.maxRequests === undefined;

	const workerCount = canParallelMock
		? Math.max(1, Math.min(options.concurrency ?? 4, plannedGroups.length))
		: 1;

	const runsByGroup = new Map<number, V2ScoredRunRecord[]>();
	const entriesByWorker: V2RecordingEntry[][] = [];
	let upstreamRequestCount = 0;
	let totalEffectiveCostUsd = 0;
	let stopReason: string | null = null;
	let nextGroupIndex = 0;

	const workers = Array.from({ length: workerCount }, async () => {
		const proxy =
			options.mode === "record"
				? await startRecordingProxy({
						upstreamUrl: options.upstreamUrl,
						maxRequests: options.maxRequests ?? V2_DEFAULT_MAX_REQUESTS,
						maxCostUsd: options.maxCostUsd ?? V2_DEFAULT_MAX_COST_USD,
						upstreamTimeoutMs: options.upstreamTimeoutMs,
						dedupe: options.dedupe ?? true,
						secretToRedact,
					})
				: await startMockDecisionProxy({
						plantedOverrides: options.plantedOverrides,
						forceStatus: options.mockForceStatus,
						maxRequests: options.maxRequests ?? V2_DEFAULT_MAX_REQUESTS,
						dedupe: options.dedupe ?? true,
					});

		const workspace = createV2FixtureWorkspace({
			rigor: rigors[0] ?? "balanced",
			model: models[0] ?? "gpt-6-luna-decision",
			apiKeyEnvName,
			thresholds: V2_PROVISIONAL_THRESHOLDS,
			fixtureDir: options.fixtureDir,
		});

		const runRigorsInGroup = async (
			group: { model: string; scenario: V2ScenarioDefinition; rigors: RigorLevel[] },
			rigorIdx: number,
			groupRuns: V2ScoredRunRecord[],
		): Promise<void> => {
			const rigor = group.rigors[rigorIdx];
			if (!rigor || proxy.getStopReason() !== null) {
				return;
			}

			writeV2WorkspaceConfig(workspace.dir, {
				rigor,
				model: group.model,
				apiKeyEnvName,
				thresholds: V2_PROVISIONAL_THRESHOLDS,
			});

			try {
				proxy.setActiveContext({
					scenarioId: group.scenario.id,
					rigor,
					model: group.model,
					scenario: group.scenario,
				});

				const cliResult = await runV2CliDecide({
					cliPath,
					workdir: workspace.dir,
					model: group.model,
					apiUrl: proxy.url,
					changedFiles: group.scenario.changedFiles,
					apiKeyEnvName,
					apiKeyValue,
					secretToRedact,
					timeoutMs: options.cliTimeoutMs,
				});

				const entries = proxy.getEntries();
				const latestEntry = entries.findLast(
					(entry) =>
						entry.scenarioId === group.scenario.id &&
						entry.rigor === rigor &&
						entry.model === group.model,
				);

				groupRuns.push(
					scoreV2CliRun({
						scenario: group.scenario,
						model: group.model,
						rigor,
						cliExitCode: cliResult.exitCode,
						cliDurationMs: cliResult.durationMs,
						report: cliResult.report,
						error: cliResult.error,
						recordingEntry: latestEntry,
					}),
				);
			} finally {
				proxy.setActiveContext(null);
			}

			await runRigorsInGroup(group, rigorIdx + 1, groupRuns);
		};

		const drainGroup = async (): Promise<void> => {
			if (proxy.getStopReason() !== null) {
				return;
			}
			const groupIndex = nextGroupIndex;
			nextGroupIndex += 1;
			const group = plannedGroups[groupIndex];
			if (!group) {
				return;
			}
			const groupRuns: V2ScoredRunRecord[] = [];
			await runRigorsInGroup(group, 0, groupRuns);
			runsByGroup.set(groupIndex, groupRuns);
			await drainGroup();
		};

		try {
			await drainGroup();
		} finally {
			workspace.cleanup();
			entriesByWorker.push(proxy.getEntries());
			upstreamRequestCount += proxy.getUpstreamRequestCount();
			totalEffectiveCostUsd += proxy.getTotalEffectiveCostUsd();
			if (stopReason === null && proxy.getStopReason() !== null) {
				stopReason = proxy.getStopReason();
			}
			await proxy.close();
		}
	});

	await Promise.all(workers);

	const runs: V2ScoredRunRecord[] = [];
	for (let i = 0; i < plannedGroups.length; i += 1) {
		const groupRuns = runsByGroup.get(i);
		if (groupRuns) {
			runs.push(...groupRuns);
		}
	}

	const allEntries = entriesByWorker.flat().toSorted((a, b) => {
		const modelCmp = a.model.localeCompare(b.model);
		if (modelCmp !== 0) {
			return modelCmp;
		}
		const scenCmp = a.scenarioId.localeCompare(b.scenarioId);
		if (scenCmp !== 0) {
			return scenCmp;
		}
		return RIGOR_LEVELS.indexOf(a.rigor) - RIGOR_LEVELS.indexOf(b.rigor);
	});

	const recording: V2RecordingFile = {
		version: 2,
		mode: options.mode,
		split: options.split,
		splitSeed: manifest.seed,
		manifestSha256: manifest.manifestSha256,
		models,
		rigors,
		recordedAt: new Date().toISOString(),
		cliVersion: preconditions.version,
		cliSha256: preconditions.sha256,
		gitSha,
		partial: stopReason !== null,
		partialReason: stopReason,
		upstreamRequestCount,
		totalEffectiveCostUsd: Number(totalEffectiveCostUsd.toFixed(8)),
		entries: allEntries,
	};

	if (options.recordingOutputPath) {
		const serialized = `${JSON.stringify(recording, null, "\t")}\n`;
		assertRecordingSafe(serialized, secretToRedact);
		writeFileSync(options.recordingOutputPath, serialized, "utf8");
	}

	const summary = summarizeV2Eval({
		split: options.split,
		scenarioCount: scenarios.length,
		models,
		thresholds: V2_PROVISIONAL_THRESHOLDS,
		runs,
		recordingEntries: recording.entries,
		requireDefaultModelsForHardBar: false,
	});

	const exitCode = recording.partial ? 2 : 0;

	return { recording, runs, summary, exitCode };
}

export function assertRecordingSafe(serialized: string, secretToRedact?: string): void {
	if (secretToRedact && serialized.includes(secretToRedact)) {
		throw new Error("Refused to write recording: detected API key secret in output.");
	}
	if (/Authorization\s*[:"]/i.test(serialized) || /Bearer\s+\S+/i.test(serialized)) {
		throw new Error("Refused to write recording: detected Authorization/Bearer header in output.");
	}
}

export function loadRecordingFile(filePath: string): V2RecordingFile {
	const raw = JSON.parse(readFileSync(filePath, "utf8")) as V2RecordingFile;
	if (raw.version !== 2 || !Array.isArray(raw.entries)) {
		throw new Error(`Invalid v2 recording file: ${filePath}`);
	}
	if (raw.split !== "tune" && raw.split !== "holdout") {
		throw new Error(`Recording ${filePath} has invalid split "${String(raw.split)}"`);
	}
	return raw;
}

export function loadCandidateVectorFile(filePath: string): V2FrozenCandidateVector {
	const raw = JSON.parse(readFileSync(filePath, "utf8")) as V2FrozenCandidateVector;
	if (raw.version !== 2 || raw.split !== "tune" || !raw.thresholds) {
		throw new Error(`Invalid v2 candidate vector file: ${filePath}`);
	}
	if (!isMonotonicThresholds(raw.thresholds)) {
		throw new Error(
			`Candidate vector ${filePath} is non-monotonic: ${JSON.stringify(raw.thresholds)}`,
		);
	}
	return raw;
}

export interface ReplayOptions {
	recording: V2RecordingFile;
	thresholds: V2Thresholds;
	expectedSplit?: V2SplitName;
	scenarioDir?: string;
	fixtureDir?: string;
	cliPath?: string;
	concurrency?: number;
	cliTimeoutMs?: number;
	requireDefaultModelsForHardBar?: boolean;
}

export interface ReplayResult {
	runs: V2ScoredRunRecord[];
	summary: V2EvalSummary;
}

export async function executeV2Replay(options: ReplayOptions): Promise<ReplayResult> {
	if (!isMonotonicThresholds(options.thresholds)) {
		throw new Error(
			`Refused non-monotonic thresholds: expected pedantic <= strict <= balanced <= lenient, got ${JSON.stringify(options.thresholds)}`,
		);
	}

	const scenarioDir = options.scenarioDir ?? V2_SCENARIO_DIR;
	const manifest = verifySplitFreeze(scenarioDir);

	if (options.expectedSplit && options.recording.split !== options.expectedSplit) {
		throw new Error(
			`Split mismatch: expected "${options.expectedSplit}" recording, got "${options.recording.split}".`,
		);
	}

	if (options.recording.manifestSha256 !== manifest.manifestSha256) {
		throw new Error(
			`Recording manifestSha256 (${options.recording.manifestSha256}) does not match frozen split.json (${manifest.manifestSha256}).`,
		);
	}

	if (options.recording.partial) {
		throw new Error(
			`Refused to evaluate partial recording (${options.recording.partialReason ?? "incomplete"}).`,
		);
	}

	const { scenarios } = loadV2Scenarios({
		directory: scenarioDir,
		split: options.recording.split,
		verifyFreeze: false,
	});
	const entriesByKey = new Map<string, V2RecordingEntry>();
	for (const entry of options.recording.entries) {
		entriesByKey.set(recordingEntryKey(entry.scenarioId, entry.rigor, entry.model), entry);
	}

	const cliPath = options.cliPath ?? resolveMonochangeCli();
	verifyCliPreconditions(cliPath);

	interface ReplayTask {
		model: string;
		scenario: V2ScenarioDefinition;
		rigor: RigorLevel;
		entry: V2RecordingEntry;
	}

	const tasks: ReplayTask[] = [];
	for (const model of options.recording.models) {
		for (const scenario of scenarios) {
			for (const rigor of options.recording.rigors) {
				const key = recordingEntryKey(scenario.id, rigor, model);
				const entry = entriesByKey.get(key);
				if (!entry) {
					throw new Error(`Recording is missing entry for (${model}, ${scenario.id}, ${rigor}).`);
				}
				tasks.push({ model, scenario, rigor, entry });
			}
		}
	}

	const concurrency = Math.max(1, Math.min(options.concurrency ?? 4, tasks.length));
	const resultMap = new Map<number, V2ScoredRunRecord>();
	let nextIndex = 0;

	const workers = Array.from({ length: concurrency }, async () => {
		const proxy = await startReplayProxy(entriesByKey);
		const workspace = createV2FixtureWorkspace({
			rigor: "balanced",
			model: options.recording.models[0] ?? "gpt-6-luna-decision",
			apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
			thresholds: options.thresholds,
			fixtureDir: options.fixtureDir,
		});
		const drainNext = async (): Promise<void> => {
			const currentIndex = nextIndex;
			nextIndex += 1;
			const task = tasks[currentIndex];
			if (!task) {
				return;
			}

			writeV2WorkspaceConfig(workspace.dir, {
				rigor: task.rigor,
				model: task.model,
				apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
				thresholds: options.thresholds,
			});

			try {
				proxy.setActiveKey(recordingEntryKey(task.scenario.id, task.rigor, task.model));
				const cliResult = await runV2CliDecide({
					cliPath,
					workdir: workspace.dir,
					model: task.model,
					apiUrl: proxy.url,
					changedFiles: task.scenario.changedFiles,
					apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
					apiKeyValue: "mock-decision-key",
					timeoutMs: options.cliTimeoutMs,
				});

				resultMap.set(
					currentIndex,
					scoreV2CliRun({
						scenario: task.scenario,
						model: task.model,
						rigor: task.rigor,
						cliExitCode: cliResult.exitCode,
						cliDurationMs: cliResult.durationMs,
						report: cliResult.report,
						error: cliResult.error,
						recordingEntry: task.entry,
					}),
				);
			} finally {
				proxy.setActiveKey(null);
			}

			await drainNext();
		};

		try {
			await drainNext();
		} finally {
			workspace.cleanup();
			await proxy.close();
		}
	});

	await Promise.all(workers);

	const results: V2ScoredRunRecord[] = tasks.map((_task, idx) => {
		const scored = resultMap.get(idx);
		if (!scored) {
			throw new Error(`Replay worker missing scored result at index ${String(idx)}`);
		}
		return scored;
	});

	const summary = summarizeV2Eval({
		split: options.recording.split,
		scenarioCount: scenarios.length,
		models: options.recording.models,
		thresholds: options.thresholds,
		runs: results,
		recordingEntries: options.recording.entries,
		requireDefaultModelsForHardBar: options.requireDefaultModelsForHardBar,
	});

	return { runs: results, summary };
}

function verdictSignatureForThreshold(entry: V2RecordingEntry, threshold: number): string {
	return V2_JOB_IDS.filter((job) => job !== "lint")
		.map((job) => {
			const answer = entry.answers[job];
			if (
				!answer ||
				answer.type !== "noul" ||
				typeof answer.noul !== "number" ||
				!Number.isFinite(answer.noul) ||
				answer.noul < 0 ||
				answer.noul > 1
			) {
				return "?";
			}
			const normalized = answer.noul + 0;
			return normalized >= threshold ? "1" : "0";
		})
		.join("");
}

export interface SweepOptions {
	recording: V2RecordingFile;
	vectorOutputPath?: string;
	scenarioDir?: string;
	fixtureDir?: string;
	cliPath?: string;
	concurrency?: number;
	cliTimeoutMs?: number;
}

export async function executeV2Sweep(options: SweepOptions): Promise<V2SweepResult> {
	if (options.recording.split !== "tune") {
		throw new Error(
			`Refused to tune on "${options.recording.split}" recording: threshold sweep is strictly restricted to the "tune" split.`,
		);
	}

	const scenarioDir = options.scenarioDir ?? V2_SCENARIO_DIR;
	const manifest = verifySplitFreeze(scenarioDir);

	if (options.recording.manifestSha256 !== manifest.manifestSha256) {
		throw new Error(
			`Tune recording manifestSha256 (${options.recording.manifestSha256}) does not match frozen split.json (${manifest.manifestSha256}).`,
		);
	}

	if (options.recording.partial) {
		throw new Error(
			`Refused to sweep partial tune recording (${options.recording.partialReason ?? "incomplete"}).`,
		);
	}

	if (options.vectorOutputPath) {
		verifyOutputPathsWritable([options.vectorOutputPath]);
	}

	const { scenarios } = loadV2Scenarios({
		directory: scenarioDir,
		split: "tune",
		verifyFreeze: false,
	});

	const entriesByKey = new Map<string, V2RecordingEntry>();
	for (const entry of options.recording.entries) {
		entriesByKey.set(recordingEntryKey(entry.scenarioId, entry.rigor, entry.model), entry);
	}

	const cliPath = options.cliPath ?? resolveMonochangeCli();
	verifyCliPreconditions(cliPath);

	// Build equivalence classes of thresholds in 0.05..0.95 per (model, scenario, rigor)
	// so every curve point's gate decisions come directly from the real built CLI binary.
	interface SignatureTask {
		model: string;
		scenario: V2ScenarioDefinition;
		rigor: RigorLevel;
		entry: V2RecordingEntry;
		signature: string;
		representativeThreshold: number;
		coveredBps: number[];
	}

	const sigTasks: SignatureTask[] = [];
	for (const model of options.recording.models) {
		for (const scenario of scenarios) {
			for (const rigor of RIGOR_LEVELS) {
				const key = recordingEntryKey(scenario.id, rigor, model);
				const entry = entriesByKey.get(key);
				if (!entry) {
					throw new Error(`Tune recording missing entry for (${model}, ${scenario.id}, ${rigor}).`);
				}

				const groups = new Map<string, { rep: number; bpsList: number[] }>();
				for (const bps of V2_SWEEP_GRID_BPS) {
					const threshold = bpsToThreshold(bps);
					const sig = verdictSignatureForThreshold(entry, threshold);
					const existing = groups.get(sig);
					if (existing) {
						existing.bpsList.push(bps);
					} else {
						groups.set(sig, { rep: threshold, bpsList: [bps] });
					}
				}

				for (const [signature, group] of groups) {
					sigTasks.push({
						model,
						scenario,
						rigor,
						entry,
						signature,
						representativeThreshold: group.rep,
						coveredBps: group.bpsList,
					});
				}
			}
		}
	}

	const concurrency = Math.max(1, Math.min(options.concurrency ?? 4, sigTasks.length));
	const scoredByTaskMap = new Map<number, V2ScoredRunRecord>();
	let nextIndex = 0;

	const workers = Array.from({ length: concurrency }, async () => {
		const proxy = await startReplayProxy(entriesByKey);
		const workspace = createV2FixtureWorkspace({
			rigor: "balanced",
			model: options.recording.models[0] ?? "gpt-6-luna-decision",
			apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
			thresholds: V2_PROVISIONAL_THRESHOLDS,
			fixtureDir: options.fixtureDir,
		});
		const drainNext = async (): Promise<void> => {
			const idx = nextIndex;
			nextIndex += 1;
			const task = sigTasks[idx];
			if (!task) {
				return;
			}

			const t = task.representativeThreshold;
			const uniformThresholds: V2Thresholds = {
				lenient: t,
				balanced: t,
				strict: t,
				pedantic: t,
			};

			writeV2WorkspaceConfig(workspace.dir, {
				rigor: task.rigor,
				model: task.model,
				apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
				thresholds: uniformThresholds,
			});

			try {
				proxy.setActiveKey(recordingEntryKey(task.scenario.id, task.rigor, task.model));
				const cliResult = await runV2CliDecide({
					cliPath,
					workdir: workspace.dir,
					model: task.model,
					apiUrl: proxy.url,
					changedFiles: task.scenario.changedFiles,
					apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
					apiKeyValue: "mock-decision-key",
					timeoutMs: options.cliTimeoutMs,
				});

				scoredByTaskMap.set(
					idx,
					scoreV2CliRun({
						scenario: task.scenario,
						model: task.model,
						rigor: task.rigor,
						cliExitCode: cliResult.exitCode,
						cliDurationMs: cliResult.durationMs,
						report: cliResult.report,
						error: cliResult.error,
						recordingEntry: task.entry,
					}),
				);
			} finally {
				proxy.setActiveKey(null);
			}

			await drainNext();
		};

		try {
			await drainNext();
		} finally {
			workspace.cleanup();
			await proxy.close();
		}
	});

	await Promise.all(workers);

	const scoredByTask: V2ScoredRunRecord[] = sigTasks.map((_task, idx) => {
		const scored = scoredByTaskMap.get(idx);
		if (!scored) {
			throw new Error(`Sweep worker missing scored result at index ${String(idx)}`);
		}
		return scored;
	});

	// Assemble per-rigor curves from the real CLI outputs
	const curves: Record<RigorLevel, V2SweepCurvePoint[]> = {
		lenient: [],
		balanced: [],
		strict: [],
		pedantic: [],
	};

	for (const rigor of RIGOR_LEVELS) {
		const pointMap = new Map<number, V2SweepCurvePoint>();
		for (const bps of V2_SWEEP_GRID_BPS) {
			const perModelGateFn: Record<string, number> = {};
			const perModelGateFp: Record<string, number> = {};
			for (const model of options.recording.models) {
				perModelGateFn[model] = 0;
				perModelGateFp[model] = 0;
			}
			pointMap.set(bps, {
				threshold: bpsToThreshold(bps),
				gateMustRun: 0,
				gateMustSkip: 0,
				gateFn: 0,
				gateFp: 0,
				modelMustRun: 0,
				modelMustSkip: 0,
				modelFn: 0,
				modelFp: 0,
				perModelGateFn,
				perModelGateFp,
			});
		}

		for (let i = 0; i < sigTasks.length; i += 1) {
			const task = sigTasks[i];
			const scored = scoredByTask[i];
			if (!task || !scored || task.rigor !== rigor) {
				continue;
			}

			for (const bps of task.coveredBps) {
				const point = pointMap.get(bps);
				if (!point) {
					continue;
				}
				for (const job of V2_JOB_IDS) {
					const outcome = scored.jobs[job];
					if (outcome.expected === "must-run") {
						point.gateMustRun += 1;
						if (!outcome.always) {
							point.modelMustRun += 1;
						}
					} else if (outcome.expected === "must-skip") {
						point.gateMustSkip += 1;
						if (!outcome.always) {
							point.modelMustSkip += 1;
						}
					}

					if (outcome.gateStatus === "false-negative") {
						point.gateFn += 1;
						point.perModelGateFn[task.model] = (point.perModelGateFn[task.model] ?? 0) + 1;
					} else if (outcome.gateStatus === "false-positive") {
						point.gateFp += 1;
						point.perModelGateFp[task.model] = (point.perModelGateFp[task.model] ?? 0) + 1;
					}

					if (outcome.modelStatus === "false-negative") {
						point.modelFn += 1;
					} else if (outcome.modelStatus === "false-positive") {
						point.modelFp += 1;
					}
				}
			}
		}

		curves[rigor] = V2_SWEEP_GRID_BPS.map((bps) => {
			const point = pointMap.get(bps);
			if (!point) {
				throw new Error(`Missing curve point for ${rigor}@${String(bps)}`);
			}
			return point;
		});
	}

	const candidateVector = selectCandidateVectorFromCurves({
		splitSeed: manifest.seed,
		manifestSha256: manifest.manifestSha256,
		models: options.recording.models,
		curves,
	});

	// Full uncached end-to-end replay verification of the selected 4-element vector
	// through the real built CLI binary on the tune split.
	const verifiedReplay = await executeV2Replay({
		recording: options.recording,
		thresholds: candidateVector.thresholds,
		expectedSplit: "tune",
		scenarioDir,
		fixtureDir: options.fixtureDir,
		cliPath,
		concurrency: options.concurrency,
		cliTimeoutMs: options.cliTimeoutMs,
		requireDefaultModelsForHardBar: false,
	});

	candidateVector.zeroFnOnTuneHardRigors = verifiedReplay.summary.hardBarPassed;

	if (options.vectorOutputPath) {
		writeFileSync(
			options.vectorOutputPath,
			`${JSON.stringify(candidateVector, null, "\t")}\n`,
			"utf8",
		);
	}

	return {
		candidateVector,
		curves,
		verifiedTuneSummary: verifiedReplay.summary,
		cliInvocationsForSweep: sigTasks.length + verifiedReplay.runs.length,
	};
}

export interface HoldoutEvalOptions {
	recording: V2RecordingFile;
	candidateVector: V2FrozenCandidateVector;
	scenarioDir?: string;
	fixtureDir?: string;
	cliPath?: string;
	concurrency?: number;
	cliTimeoutMs?: number;
	requireDefaultModelsForHardBar?: boolean;
}

export interface HoldoutEvalResult {
	runs: V2ScoredRunRecord[];
	summary: V2EvalSummary;
	exitCode: number;
}

export async function executeV2HoldoutEvaluation(
	options: HoldoutEvalOptions,
): Promise<HoldoutEvalResult> {
	if (options.recording.split !== "holdout") {
		throw new Error(
			`Refused: holdout evaluation requires a "holdout" recording, got "${options.recording.split}".`,
		);
	}
	if (options.candidateVector.split !== "tune") {
		throw new Error(
			`Refused: candidate threshold vector must be derived from "tune" split, got "${String(options.candidateVector.split)}".`,
		);
	}

	const scenarioDir = options.scenarioDir ?? V2_SCENARIO_DIR;
	const manifest = verifySplitFreeze(scenarioDir);

	if (options.candidateVector.manifestSha256 !== manifest.manifestSha256) {
		throw new Error(
			`Candidate vector manifestSha256 (${options.candidateVector.manifestSha256}) does not match frozen split.json (${manifest.manifestSha256}).`,
		);
	}

	const replay = await executeV2Replay({
		recording: options.recording,
		thresholds: options.candidateVector.thresholds,
		expectedSplit: "holdout",
		scenarioDir,
		fixtureDir: options.fixtureDir,
		cliPath: options.cliPath,
		concurrency: options.concurrency,
		cliTimeoutMs: options.cliTimeoutMs,
		requireDefaultModelsForHardBar: options.requireDefaultModelsForHardBar ?? true,
	});

	return {
		runs: replay.runs,
		summary: replay.summary,
		exitCode: replay.summary.hardBarPassed ? 0 : 1,
	};
}
