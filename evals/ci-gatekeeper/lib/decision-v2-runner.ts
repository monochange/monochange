import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
	appendFileSync,
	cpSync,
	existsSync,
	mkdtempSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";

import {
	assertModelAllowed,
	buildAllowlistedEnv,
	currentGitSha,
	DEFAULT_CLI_KILL_TIMEOUT_MS,
	readApiKeyFromEnv,
	redactSecret,
	REPO_ROOT,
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
	summarizeV2Capture,
	summarizeV2Eval,
	V2_ALWAYS_JOBS,
} from "./decision-v2-score.ts";
import {
	bpsToThreshold,
	isMonotonicThresholds,
	V2_DEFAULT_API_KEY_ENV,
	V2_DEFAULT_MAX_COST_USD,
	V2_DEFAULT_MAX_REQUESTS,
	V2_DEFAULT_MODELS,
	V2_HARD_GATED_RIGORS,
	V2_PROVISIONAL_THRESHOLDS,
	V2_SWEEP_GRID_BPS,
	type V2CaptureSummary,
	type V2EvalSummary,
	type V2FrozenCandidateVector,
	type V2HoldoutMarker,
	type V2RecordingEntry,
	type V2RecordingFile,
	type V2ReevaluationStamp,
	type V2ScoredRunRecord,
	type V2SweepCurvePoint,
	type V2SweepResult,
	type V2Thresholds,
} from "./decision-v2-types.ts";
import { RIGOR_LEVELS, type CiDecideReport, type RigorLevel } from "./types.ts";

// Registry of active temporary workspaces so timeouts or signals cannot leak them.
const ACTIVE_TEMP_WORKSPACES = new Set<string>();
let cleanupHooksRegistered = false;
const VERIFIED_FIXTURE_METADATA_DIRS = new Set<string>();
let cachedFixtureCargoEnv: Record<string, string> | null = null;

export function resolveFixtureCargoEnv(): Record<string, string> {
	if (cachedFixtureCargoEnv !== null) {
		return { ...cachedFixtureCargoEnv };
	}

	const env: Record<string, string> = {
		CARGO_NET_OFFLINE: "true",
		RUSTUP_AUTO_INSTALL: "0",
		RUSTUP_NO_UPDATE_CHECK: "1",
	};

	const existingToolchain = process.env["RUSTUP_TOOLCHAIN"]?.trim();
	if (existingToolchain) {
		env["RUSTUP_TOOLCHAIN"] = existingToolchain;
	} else {
		const whichCargo = spawnSync("which", ["cargo"], {
			encoding: "utf8",
			timeout: 5_000,
		});
		const cargoPath = whichCargo.status === 0 ? whichCargo.stdout.trim() : "";
		const likelyRustupShim =
			cargoPath.length > 0 &&
			!cargoPath.startsWith("/nix/store/") &&
			(cargoPath.includes(".cargo/bin") ||
				cargoPath.includes("rustup") ||
				cargoPath.includes("/mbx/"));

		if (likelyRustupShim) {
			const active = spawnSync("rustup", ["show", "active-toolchain"], {
				cwd: REPO_ROOT,
				encoding: "utf8",
				timeout: 5_000,
			});
			const firstToken = active.status === 0 ? active.stdout.trim().split(/\s+/)[0] : undefined;
			if (firstToken) {
				env["RUSTUP_TOOLCHAIN"] = firstToken;
			}
		}
	}

	cachedFixtureCargoEnv = env;
	return { ...env };
}

export function verifyFixtureCargoMetadataOffline(fixtureDir = V2_FIXTURE_DIR): void {
	if (VERIFIED_FIXTURE_METADATA_DIRS.has(fixtureDir)) {
		return;
	}

	const cargoEnv = resolveFixtureCargoEnv();
	const result = spawnSync(
		"cargo",
		["metadata", "--format-version", "1", "--no-deps", "--offline"],
		{
			cwd: fixtureDir,
			env: buildAllowlistedEnv(cargoEnv),
			encoding: "utf8",
			timeout: 15_000,
		},
	);

	if (result.status !== 0) {
		const detail = sanitizeLocalPaths((result.stderr || result.stdout || "").trim());
		throw new Error(
			`Fixture cargo metadata preflight failed (toolchain downloads are disabled via RUSTUP_AUTO_INSTALL=0; run inside \`devenv shell\` or install the pinned toolchain): ${detail}`,
		);
	}

	VERIFIED_FIXTURE_METADATA_DIRS.add(fixtureDir);
}

function cleanupAllRegisteredTempWorkspaces(): void {
	for (const dir of ACTIVE_TEMP_WORKSPACES) {
		try {
			rmSync(dir, { recursive: true, force: true });
		} catch {
			// Best-effort cleanup on process teardown.
		}
	}
	ACTIVE_TEMP_WORKSPACES.clear();
}

function registerTempWorkspace(dir: string): void {
	ACTIVE_TEMP_WORKSPACES.add(dir);
	if (!cleanupHooksRegistered) {
		cleanupHooksRegistered = true;
		process.once("exit", cleanupAllRegisteredTempWorkspaces);
		process.once("SIGINT", () => {
			cleanupAllRegisteredTempWorkspaces();
			process.exit(130);
		});
		process.once("SIGTERM", () => {
			cleanupAllRegisteredTempWorkspaces();
			process.exit(143);
		});
	}
}

function unregisterAndCleanupTempWorkspace(dir: string): void {
	ACTIVE_TEMP_WORKSPACES.delete(dir);
	rmSync(dir, { recursive: true, force: true });
}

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
	fixtureDir = V2_FIXTURE_DIR,
): void {
	const configPath = join(dir, "monochange.toml");
	const original = readFileSync(join(fixtureDir, "monochange.toml"), "utf8");

	const rigorPattern = /^rigor = ".*"$/m;
	if (!rigorPattern.test(original)) {
		throw new Error(`Fixture monochange.toml missing top-level rigor assignment`);
	}
	let updated = original.replace(rigorPattern, `rigor = "${options.rigor}"`);

	const modelBlockPattern = /\[ci\.model\]\nprovider = ".*"\nname = ".*"/;
	if (!modelBlockPattern.test(updated)) {
		throw new Error(`Fixture monochange.toml missing expected [ci.model] block`);
	}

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

	updated = updated.replace(modelBlockPattern, modelBlockLines.join("\n"));

	if (
		!updated.includes(`rigor = "${options.rigor}"`) ||
		!updated.includes(`name = "${options.model}"`) ||
		!updated.includes(`api_key_env = "${apiKeyEnv}"`)
	) {
		throw new Error(`Failed to apply expected config overrides to ${configPath}`);
	}

	writeFileSync(configPath, updated, "utf8");
	rmSync(join(dir, ".monochange"), { recursive: true, force: true });
}

export function createV2FixtureWorkspace(options: V2FixtureWorkspaceOptions): TempWorkspace {
	const fixtureDir = options.fixtureDir ?? V2_FIXTURE_DIR;
	const dir = mkdtempSync(join(tmpdir(), "monochange-ci-decision-v2-"));
	registerTempWorkspace(dir);
	cpSync(fixtureDir, dir, { recursive: true });
	writeV2WorkspaceConfig(dir, options, fixtureDir);

	return {
		dir,
		cleanup: () => {
			unregisterAndCleanupTempWorkspace(dir);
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
		...resolveFixtureCargoEnv(),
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

async function verifyRule1RunAllOutput(
	cliPath: string,
	workdir: string,
	changedFiles: readonly string[],
	timeoutMs?: number,
): Promise<boolean> {
	const args: string[] = [
		"ci",
		"decide",
		"--format",
		"github-outputs",
		"--provider",
		"graph",
		"--event",
		"pull_request",
		"--branch",
		"feat/ci-decision-v2",
	];
	for (const file of changedFiles) {
		args.push("--changed-files", file);
	}

	const env = buildAllowlistedEnv(resolveFixtureCargoEnv());
	return await new Promise<boolean>((resolvePromise) => {
		const child = spawn(cliPath, args, {
			cwd: workdir,
			env,
			stdio: ["ignore", "pipe", "pipe"],
		});
		const stdoutChunks: Buffer[] = [];
		const timer = setTimeout(() => {
			child.kill("SIGKILL");
		}, timeoutMs ?? DEFAULT_CLI_KILL_TIMEOUT_MS);

		child.stdout.on("data", (chunk: Buffer) => {
			stdoutChunks.push(chunk);
		});
		child.on("close", (code) => {
			clearTimeout(timer);
			if (code !== 0) {
				resolvePromise(false);
				return;
			}
			const output = Buffer.concat(stdoutChunks).toString("utf8");
			resolvePromise(/^run-all=true$/m.test(output));
		});
		child.on("error", () => {
			clearTimeout(timer);
			resolvePromise(false);
		});
	});
}

export function computeRecordingContentSha256(recording: V2RecordingFile): string {
	return createHash("sha256")
		.update(`${JSON.stringify(recording, null, "\t")}\n`, "utf8")
		.digest("hex");
}

export function computeVectorSha256(vector: V2FrozenCandidateVector): string {
	return createHash("sha256")
		.update(`${JSON.stringify(vector, null, "\t")}\n`, "utf8")
		.digest("hex");
}

export function holdoutMarkerPathFor(recordingPath: string): string {
	return `${recordingPath}.evaluated.json`;
}

export interface RecordOrMockOptions {
	mode: "record" | "mock";
	split: V2SplitName;
	models?: readonly string[];
	rigors?: readonly RigorLevel[];
	scenarioIds?: readonly string[];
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
	onMissingCostWarning?: (message: string) => void;
}

export interface RecordOrMockResult {
	recording: V2RecordingFile;
	runs: V2ScoredRunRecord[];
	/** Populated only for `tune` captures; always `null` for `holdout` so holdout capture never leaks FN/FP or labels. */
	summary: V2EvalSummary | null;
	captureSummary: V2CaptureSummary;
	exitCode: number;
	jsonlJournalPath: string | null;
}

function selectFilteredScenarios(
	scenarios: readonly V2ScenarioDefinition[],
	filter?: readonly string[],
): V2ScenarioDefinition[] {
	if (!filter || filter.length === 0) {
		return [...scenarios];
	}
	const set = new Set(filter);
	const matched = scenarios.filter((scenario) => set.has(scenario.id));
	if (matched.length !== set.size) {
		const found = new Set(matched.map((s) => s.id));
		const missing = [...set].filter((id) => !found.has(id));
		throw new Error(`Unknown scenario id(s) in split: ${missing.join(", ")}`);
	}
	return matched;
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
	const fixtureDir = options.fixtureDir ?? V2_FIXTURE_DIR;
	const { manifest, scenarios: splitScenarios } = loadV2Scenarios({
		directory: scenarioDir,
		fixtureDir,
		split: options.split,
		verifyFreeze: true,
	});
	const scenarios = selectFilteredScenarios(splitScenarios, options.scenarioIds);

	const cliPath = options.cliPath ?? resolveMonochangeCli();
	const preconditions = verifyCliPreconditions(cliPath);
	verifyFixtureCargoMetadataOffline(fixtureDir);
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

	// Verify output paths only after preflight passes, and never truncate an existing journal
	// (append preserves prior attempts if a path is reused).
	let jsonlJournalPath: string | null = null;
	if (options.recordingOutputPath) {
		jsonlJournalPath = `${options.recordingOutputPath}.jsonl`;
		verifyOutputPathsWritable([options.recordingOutputPath, jsonlJournalPath]);
	}

	// Incremental JSONL writer (N3) so a paid recording is preserved even if a later
	// safety check or interruption happens.
	const onEntryRecorded = (entry: V2RecordingEntry): void => {
		if (!jsonlJournalPath) {
			return;
		}
		assertRawValueSafe(entry, secretToRedact);
		const line = `${JSON.stringify(entry)}\n`;
		assertRecordingSafe(line, secretToRedact);
		appendFileSync(jsonlJournalPath, line, "utf8");
	};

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

	const rule1RunAllCache = new Map<string, boolean>();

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
						onEntryRecorded,
						onMissingCostWarning: options.onMissingCostWarning,
					})
				: await startMockDecisionProxy({
						plantedOverrides: options.plantedOverrides,
						forceStatus: options.mockForceStatus,
						maxRequests: options.maxRequests ?? V2_DEFAULT_MAX_REQUESTS,
						dedupe: options.dedupe ?? true,
						onEntryRecorded,
					});

		const workspace = createV2FixtureWorkspace({
			rigor: rigors[0] ?? "balanced",
			model: models[0] ?? "gpt-6-luna-decision",
			apiKeyEnvName,
			thresholds: V2_PROVISIONAL_THRESHOLDS,
			fixtureDir,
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

			writeV2WorkspaceConfig(
				workspace.dir,
				{
					rigor,
					model: group.model,
					apiKeyEnvName,
					thresholds: V2_PROVISIONAL_THRESHOLDS,
				},
				fixtureDir,
			);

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

				let runAllOutputVerified: boolean | undefined;
				if (group.scenario.deterministicRunEverything) {
					const cached = rule1RunAllCache.get(group.scenario.id);
					if (cached !== undefined) {
						runAllOutputVerified = cached;
					} else {
						rmSync(join(workspace.dir, ".monochange"), { recursive: true, force: true });
						runAllOutputVerified = await verifyRule1RunAllOutput(
							cliPath,
							workspace.dir,
							group.scenario.changedFiles,
							options.cliTimeoutMs,
						);
						rmSync(join(workspace.dir, ".monochange"), { recursive: true, force: true });
						rule1RunAllCache.set(group.scenario.id, runAllOutputVerified);
					}
				}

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
						runAllOutputVerified,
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

	const non2xxEntries = allEntries.filter(
		(entry) => entry.httpStatus < 200 || entry.httpStatus >= 300,
	);
	const effectivePartialReason =
		stopReason ??
		(non2xxEntries.length > 0
			? `recorded ${String(non2xxEntries.length)} non-2xx upstream response(s)`
			: null);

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
		partial: effectivePartialReason !== null,
		partialReason: effectivePartialReason,
		upstreamRequestCount,
		totalEffectiveCostUsd: Number(totalEffectiveCostUsd.toFixed(8)),
		entries: allEntries,
	};

	if (options.recordingOutputPath) {
		const serialized = `${JSON.stringify(recording, null, "\t")}\n`;
		try {
			assertRawValueSafe(recording, secretToRedact);
			assertRecordingSafe(serialized, secretToRedact);
		} catch (error) {
			const msg = error instanceof Error ? error.message : String(error);
			throw new Error(`${msg} (incremental raw journal preserved at ${String(jsonlJournalPath)})`, {
				cause: error,
			});
		}
		writeFileSync(options.recordingOutputPath, serialized, "utf8");
	}

	const captureSummary = summarizeV2Capture({
		recording,
		scenarioCount: scenarios.length,
		runs,
	});

	// Holdout capture is strictly blind: never compute or expose FN/FP or label-scored summaries.
	const summary =
		options.split === "holdout"
			? null
			: summarizeV2Eval({
					split: options.split,
					scenarioCount: scenarios.length,
					models,
					thresholds: V2_PROVISIONAL_THRESHOLDS,
					runs,
					recordingEntries: recording.entries,
					requireDefaultModelsForHardBar: false,
				});

	const hasFailedRun = runs.some((run) => !run.ok);
	const exitCode = recording.partial || hasFailedRun ? 2 : 0;

	return { recording, runs, summary, captureSummary, exitCode, jsonlJournalPath };
}

const AUTH_OR_BEARER_TEXT_RE = /Authorization\s*[:"]|Bearer(?:\s|\\[tnrfv])+\S+/i;

function assertRawStringSafe(text: string, secretToRedact?: string): void {
	if (secretToRedact && text.includes(secretToRedact)) {
		throw new Error("Refused to write recording: detected API key secret in output.");
	}
	if (AUTH_OR_BEARER_TEXT_RE.test(text)) {
		throw new Error("Refused to write recording: detected Authorization/Bearer header in output.");
	}
}

export function assertRawValueSafe(value: unknown, secretToRedact?: string): void {
	if (typeof value === "string") {
		assertRawStringSafe(value, secretToRedact);
		return;
	}
	if (Array.isArray(value)) {
		for (const item of value) {
			assertRawValueSafe(item, secretToRedact);
		}
		return;
	}
	if (value !== null && typeof value === "object") {
		for (const [key, nested] of Object.entries(value)) {
			assertRawStringSafe(key, secretToRedact);
			assertRawValueSafe(nested, secretToRedact);
		}
	}
}

export function assertRecordingSafe(serialized: string, secretToRedact?: string): void {
	assertRawStringSafe(serialized, secretToRedact);
	try {
		const parsed: unknown = JSON.parse(serialized);
		assertRawValueSafe(parsed, secretToRedact);
	} catch (error) {
		if (error instanceof Error && error.message.startsWith("Refused to write recording:")) {
			throw error;
		}
		// Non-JSON inputs are still checked by assertRawStringSafe above.
	}
}

export function loadRecordingFile(filePath: string): V2RecordingFile {
	const raw = JSON.parse(readFileSync(filePath, "utf8")) as V2RecordingFile;
	if (raw.version !== 2 || !Array.isArray(raw.entries)) {
		throw new Error(`Invalid v2 recording file: ${filePath}`);
	}
	if (raw.mode !== "record" && raw.mode !== "mock") {
		throw new Error(
			`Recording ${filePath} has invalid mode "${String(raw.mode)}" (expected "record" or "mock")`,
		);
	}
	if (raw.split !== "tune" && raw.split !== "holdout") {
		throw new Error(`Recording ${filePath} has invalid split "${String(raw.split)}"`);
	}
	return raw;
}

const SHA256_HEX = /^[0-9a-f]{64}$/;

export function loadCandidateVectorFile(filePath: string): V2FrozenCandidateVector {
	const raw = JSON.parse(readFileSync(filePath, "utf8")) as V2FrozenCandidateVector;
	if (raw.version !== 2 || raw.split !== "tune" || !raw.thresholds) {
		throw new Error(`Invalid v2 candidate vector file: ${filePath}`);
	}
	if (raw.sourceMode !== "live" && raw.sourceMode !== "mock") {
		throw new Error(
			`Candidate vector ${filePath} has invalid sourceMode "${String(raw.sourceMode)}" (expected "live" or "mock")`,
		);
	}
	if (!SHA256_HEX.test(raw.tuneRecordingSha256 ?? "")) {
		throw new Error(`Candidate vector ${filePath} is missing valid tuneRecordingSha256`);
	}
	if (!SHA256_HEX.test(raw.cliSha256 ?? "")) {
		throw new Error(`Candidate vector ${filePath} is missing valid cliSha256`);
	}
	if (!isMonotonicThresholds(raw.thresholds)) {
		throw new Error(
			`Candidate vector ${filePath} is non-monotonic: ${JSON.stringify(raw.thresholds)}`,
		);
	}
	if (raw.zeroFnOnTuneHardRigors !== true) {
		throw new Error(
			`Refused unverified candidate vector ${filePath}: zeroFnOnTuneHardRigors is not true.`,
		);
	}
	return raw;
}

function validateRecordingEntriesComplete(
	recording: V2RecordingFile,
	scenarios: readonly V2ScenarioDefinition[],
	currentCliSha256: string,
	allSplitScenarioIds?: ReadonlySet<string>,
): Map<string, V2RecordingEntry> {
	if (recording.mode !== "record" && recording.mode !== "mock") {
		throw new Error(
			`Refused recording with invalid mode "${String(recording.mode)}" (expected "record" or "mock").`,
		);
	}
	if (recording.partial) {
		throw new Error(
			`Refused to evaluate partial recording (${recording.partialReason ?? "incomplete"}).`,
		);
	}

	if (recording.cliSha256 !== currentCliSha256) {
		throw new Error(
			`CLI binary SHA-256 mismatch: recording was captured with ${recording.cliSha256}, current CLI binary is ${currentCliSha256}.`,
		);
	}

	const allowedScenarioIds = allSplitScenarioIds ?? new Set(scenarios.map((s) => s.id));
	const allowedModels = new Set(recording.models);
	const allowedRigors = new Set(recording.rigors);

	const entriesByKey = new Map<string, V2RecordingEntry>();
	for (const entry of recording.entries) {
		if (!allowedScenarioIds.has(entry.scenarioId)) {
			throw new Error(
				`Refused recording with foreign scenario "${entry.scenarioId}" not belonging to "${recording.split}" split.`,
			);
		}
		if (!allowedModels.has(entry.model)) {
			throw new Error(
				`Refused recording with undeclared model "${entry.model}" in entry (${entry.model}, ${entry.scenarioId}, ${entry.rigor}).`,
			);
		}
		if (!allowedRigors.has(entry.rigor)) {
			throw new Error(
				`Refused recording with undeclared rigor "${entry.rigor}" in entry (${entry.model}, ${entry.scenarioId}, ${entry.rigor}).`,
			);
		}
		if (entry.httpStatus < 200 || entry.httpStatus >= 300) {
			throw new Error(
				`Refused recording with provider failure: (${entry.model}, ${entry.scenarioId}, ${entry.rigor}) has non-2xx HTTP ${String(entry.httpStatus)}.`,
			);
		}
		if (!SHA256_HEX.test(entry.requestBodySha256 ?? "")) {
			throw new Error(
				`Refused recording entry (${entry.model}, ${entry.scenarioId}, ${entry.rigor}): missing valid requestBodySha256.`,
			);
		}
		for (const job of V2_JOB_IDS) {
			if (V2_ALWAYS_JOBS.has(job)) {
				continue;
			}
			const ans = entry.answers[job];
			if (
				!ans ||
				ans.type !== "noul" ||
				typeof ans.noul !== "number" ||
				!Number.isFinite(ans.noul) ||
				ans.noul < 0 ||
				ans.noul > 1
			) {
				throw new Error(
					`Refused recording with missing/invalid model answer for non-always job "${job}" in (${entry.model}, ${entry.scenarioId}, ${entry.rigor}).`,
				);
			}
		}
		const key = recordingEntryKey(entry.scenarioId, entry.rigor, entry.model);
		if (entriesByKey.has(key)) {
			throw new Error(
				`Refused recording with duplicate entry for (${entry.model}, ${entry.scenarioId}, ${entry.rigor}).`,
			);
		}
		entriesByKey.set(key, entry);
	}

	for (const model of recording.models) {
		for (const scenario of scenarios) {
			for (const rigor of recording.rigors) {
				const key = recordingEntryKey(scenario.id, rigor, model);
				if (!entriesByKey.has(key)) {
					throw new Error(`Recording is missing entry for (${model}, ${scenario.id}, ${rigor}).`);
				}
			}
		}
	}

	return entriesByKey;
}

export interface ReplayOptions {
	recording: V2RecordingFile;
	thresholds: V2Thresholds;
	expectedSplit?: V2SplitName;
	scenarioIds?: readonly string[];
	scenarioDir?: string;
	fixtureDir?: string;
	cliPath?: string;
	concurrency?: number;
	cliTimeoutMs?: number;
	requireDefaultModelsForHardBar?: boolean;
	reevaluation?: V2ReevaluationStamp;
	/** Internal flag set only by `executeV2HoldoutEvaluation`; public `--replay` always refuses holdout. */
	internalAllowHoldout?: boolean;
}

export interface ReplayResult {
	runs: V2ScoredRunRecord[];
	summary: V2EvalSummary;
}

export async function executeV2Replay(options: ReplayOptions): Promise<ReplayResult> {
	if (options.recording.split === "holdout" && !options.internalAllowHoldout) {
		throw new Error(
			'Refused: --replay cannot read "holdout" recordings. Use --evaluate-holdout with a frozen candidate vector.',
		);
	}

	if (!isMonotonicThresholds(options.thresholds)) {
		throw new Error(
			`Refused non-monotonic thresholds: expected pedantic <= strict <= balanced <= lenient, got ${JSON.stringify(options.thresholds)}`,
		);
	}

	const scenarioDir = options.scenarioDir ?? V2_SCENARIO_DIR;
	const fixtureDir = options.fixtureDir ?? V2_FIXTURE_DIR;
	const manifest = verifySplitFreeze(scenarioDir, join(scenarioDir, "split.json"), fixtureDir);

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

	const { scenarios: splitScenarios } = loadV2Scenarios({
		directory: scenarioDir,
		fixtureDir,
		split: options.recording.split,
		verifyFreeze: false,
	});
	const scenarios = selectFilteredScenarios(splitScenarios, options.scenarioIds);

	const cliPath = options.cliPath ?? resolveMonochangeCli();
	const preconditions = verifyCliPreconditions(cliPath);
	verifyFixtureCargoMetadataOffline(fixtureDir);
	const entriesByKey = validateRecordingEntriesComplete(
		options.recording,
		scenarios,
		preconditions.sha256,
		new Set(splitScenarios.map((s) => s.id)),
	);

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
	const mismatchErrors: string[] = [];
	const rule1RunAllCache = new Map<string, boolean>();
	let nextIndex = 0;

	const workers = Array.from({ length: concurrency }, async () => {
		const proxy = await startReplayProxy(entriesByKey);
		const workspace = createV2FixtureWorkspace({
			rigor: "balanced",
			model: options.recording.models[0] ?? "gpt-6-luna-decision",
			apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
			thresholds: options.thresholds,
			fixtureDir,
		});
		const drainNext = async (): Promise<void> => {
			const currentIndex = nextIndex;
			nextIndex += 1;
			const task = tasks[currentIndex];
			if (!task) {
				return;
			}

			writeV2WorkspaceConfig(
				workspace.dir,
				{
					rigor: task.rigor,
					model: task.model,
					apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
					thresholds: options.thresholds,
				},
				fixtureDir,
			);

			try {
				proxy.clearLastMismatchError();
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

				let runAllOutputVerified: boolean | undefined;
				if (task.scenario.deterministicRunEverything) {
					const cached = rule1RunAllCache.get(task.scenario.id);
					if (cached !== undefined) {
						runAllOutputVerified = cached;
					} else {
						rmSync(join(workspace.dir, ".monochange"), { recursive: true, force: true });
						runAllOutputVerified = await verifyRule1RunAllOutput(
							cliPath,
							workspace.dir,
							task.scenario.changedFiles,
							options.cliTimeoutMs,
						);
						rmSync(join(workspace.dir, ".monochange"), { recursive: true, force: true });
						rule1RunAllCache.set(task.scenario.id, runAllOutputVerified);
					}
				}

				const mismatch = proxy.getLastMismatchError();
				if (mismatch) {
					mismatchErrors.push(mismatch);
				}

				resultMap.set(
					currentIndex,
					scoreV2CliRun({
						scenario: task.scenario,
						model: task.model,
						rigor: task.rigor,
						cliExitCode: cliResult.exitCode,
						cliDurationMs: cliResult.durationMs,
						report: cliResult.report,
						error: mismatch ?? cliResult.error,
						recordingEntry: task.entry,
						runAllOutputVerified,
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

	if (mismatchErrors.length > 0) {
		throw new Error(`Replay integrity error: ${mismatchErrors[0]}`);
	}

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
		reevaluation: options.reevaluation,
	});

	return { runs: results, summary };
}

function verdictSignatureForThreshold(entry: V2RecordingEntry, threshold: number): string {
	return V2_JOB_IDS.filter((job) => !V2_ALWAYS_JOBS.has(job))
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
	scenarioIds?: readonly string[];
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
	const fixtureDir = options.fixtureDir ?? V2_FIXTURE_DIR;
	const manifest = verifySplitFreeze(scenarioDir, join(scenarioDir, "split.json"), fixtureDir);

	if (options.recording.manifestSha256 !== manifest.manifestSha256) {
		throw new Error(
			`Tune recording manifestSha256 (${options.recording.manifestSha256}) does not match frozen split.json (${manifest.manifestSha256}).`,
		);
	}

	if (options.vectorOutputPath) {
		verifyOutputPathsWritable([options.vectorOutputPath]);
	}

	const { scenarios: splitScenarios } = loadV2Scenarios({
		directory: scenarioDir,
		fixtureDir,
		split: "tune",
		verifyFreeze: false,
	});
	const scenarios = selectFilteredScenarios(splitScenarios, options.scenarioIds);

	const cliPath = options.cliPath ?? resolveMonochangeCli();
	const preconditions = verifyCliPreconditions(cliPath);
	verifyFixtureCargoMetadataOffline(fixtureDir);
	const entriesByKey = validateRecordingEntriesComplete(
		options.recording,
		scenarios,
		preconditions.sha256,
		new Set(splitScenarios.map((s) => s.id)),
	);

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
	const mismatchErrors: string[] = [];
	let nextIndex = 0;

	const workers = Array.from({ length: concurrency }, async () => {
		const proxy = await startReplayProxy(entriesByKey);
		const workspace = createV2FixtureWorkspace({
			rigor: "balanced",
			model: options.recording.models[0] ?? "gpt-6-luna-decision",
			apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
			thresholds: V2_PROVISIONAL_THRESHOLDS,
			fixtureDir,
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

			writeV2WorkspaceConfig(
				workspace.dir,
				{
					rigor: task.rigor,
					model: task.model,
					apiKeyEnvName: V2_DEFAULT_API_KEY_ENV,
					thresholds: uniformThresholds,
				},
				fixtureDir,
			);

			try {
				proxy.clearLastMismatchError();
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

				const mismatch = proxy.getLastMismatchError();
				if (mismatch) {
					mismatchErrors.push(mismatch);
				}

				scoredByTaskMap.set(
					idx,
					scoreV2CliRun({
						scenario: task.scenario,
						model: task.model,
						rigor: task.rigor,
						cliExitCode: cliResult.exitCode,
						cliDurationMs: cliResult.durationMs,
						report: cliResult.report,
						error: mismatch ?? cliResult.error,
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

	if (mismatchErrors.length > 0) {
		throw new Error(`Sweep replay integrity error: ${mismatchErrors[0]}`);
	}

	const scoredByTask: V2ScoredRunRecord[] = sigTasks.map((task, idx) => {
		const scored = scoredByTaskMap.get(idx);
		if (!scored) {
			throw new Error(`Sweep worker missing scored result at index ${String(idx)}`);
		}
		// B1 & B2: Never treat a failed sweep CLI run as 0 FN.
		if (!scored.ok) {
			throw new Error(
				`Sweep CLI run failed for (${task.model}, ${task.scenario.id}, ${task.rigor}): ${scored.error ?? "unknown error"}`,
			);
		}
		return scored;
	});

	// Assemble per-rigor curves grouped by each job's EFFECTIVE rigor without dropping
	// observations (e.g. `security` observed in balanced/strict/pedantic/lenient workspace
	// runs all count toward the `strict` curve).
	const pointMaps: Record<RigorLevel, Map<number, V2SweepCurvePoint>> = {
		lenient: new Map(),
		balanced: new Map(),
		strict: new Map(),
		pedantic: new Map(),
	};

	for (const rigor of RIGOR_LEVELS) {
		for (const bps of V2_SWEEP_GRID_BPS) {
			const perModelGateFn: Record<string, number> = {};
			const perModelGateFp: Record<string, number> = {};
			for (const model of options.recording.models) {
				perModelGateFn[model] = 0;
				perModelGateFp[model] = 0;
			}
			pointMaps[rigor].set(bps, {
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
	}

	for (let i = 0; i < sigTasks.length; i += 1) {
		const task = sigTasks[i];
		const scored = scoredByTask[i];
		if (!task || !scored) {
			continue;
		}

		for (const bps of task.coveredBps) {
			for (const job of V2_JOB_IDS) {
				const outcome = scored.jobs[job];
				const point = pointMaps[outcome.effectiveRigor].get(bps);
				if (!point) {
					continue;
				}

				if (outcome.expected === "must-run") {
					point.gateMustRun += 1;
				} else if (outcome.expected === "must-skip") {
					point.gateMustSkip += 1;
				}

				if (!outcome.always) {
					const modelExpected = outcome.wouldRunExpected ?? outcome.expected;
					if (modelExpected === "must-run") {
						point.modelMustRun += 1;
					} else if (modelExpected === "must-skip") {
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

	const curves: Record<RigorLevel, V2SweepCurvePoint[]> = {
		lenient: [],
		balanced: [],
		strict: [],
		pedantic: [],
	};
	for (const rigor of RIGOR_LEVELS) {
		curves[rigor] = V2_SWEEP_GRID_BPS.map((bps) => {
			const point = pointMaps[rigor].get(bps);
			if (!point) {
				throw new Error(`Missing curve point for ${rigor}@${String(bps)}`);
			}
			return point;
		});
	}

	const candidateVector = selectCandidateVectorFromCurves({
		sourceMode: options.recording.mode === "mock" ? "mock" : "live",
		tuneRecordingSha256: computeRecordingContentSha256(options.recording),
		cliSha256: preconditions.sha256,
		splitSeed: manifest.seed,
		manifestSha256: manifest.manifestSha256,
		models: options.recording.models,
		curves,
	});

	// B2: If any hard-gated rigor has no zero-FN edge, refuse to write any vector.
	const missingEdges = V2_HARD_GATED_RIGORS.filter(
		(rigor) => candidateVector.zeroFnEdges[rigor] === null,
	);
	if (missingEdges.length > 0) {
		throw new Error(
			`Sweep failed: no 0-FN threshold exists on the tune split for rigor(s) [${missingEdges.join(", ")}]; no candidate vector was written.`,
		);
	}

	// Full uncached end-to-end replay verification of the selected 4-element vector
	// through the real built CLI binary on the tune split.
	const verifiedReplay = await executeV2Replay({
		recording: options.recording,
		thresholds: candidateVector.thresholds,
		expectedSplit: "tune",
		scenarioIds: options.scenarioIds,
		scenarioDir,
		fixtureDir,
		cliPath,
		concurrency: options.concurrency,
		cliTimeoutMs: options.cliTimeoutMs,
		requireDefaultModelsForHardBar: false,
	});

	candidateVector.zeroFnOnTuneHardRigors = verifiedReplay.summary.hardBarPassed;

	// B2: If tune verification fails, write NOTHING and fail loudly.
	if (!verifiedReplay.summary.hardBarPassed || !candidateVector.monotonic) {
		throw new Error(
			`Sweep verification failed on tune split (${verifiedReplay.summary.hardBarFailures.join("; ")}); no candidate vector was written.`,
		);
	}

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

const ISO_TIMESTAMP_RE = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,6})?Z$/;

function parseAndValidateHoldoutMarker(markerPath: string): V2HoldoutMarker {
	const existing = JSON.parse(readFileSync(markerPath, "utf8")) as V2HoldoutMarker;
	if (
		existing.version !== 2 ||
		!SHA256_HEX.test(existing.vectorSha256 ?? "") ||
		!SHA256_HEX.test(existing.holdoutRecordingSha256 ?? "") ||
		!ISO_TIMESTAMP_RE.test(existing.evaluatedAt ?? "") ||
		typeof existing.hardBarPassed !== "boolean" ||
		!Number.isSafeInteger(existing.reevaluationCount) ||
		existing.reevaluationCount < 0
	) {
		throw new Error(`Invalid or corrupted holdout marker at ${markerPath}.`);
	}
	return existing;
}

function assertVectorsMatch(
	supplied: V2FrozenCandidateVector,
	rederived: V2FrozenCandidateVector,
): void {
	const diffs: string[] = [];
	if (supplied.sourceMode !== rederived.sourceMode) {
		diffs.push(
			`sourceMode: supplied="${supplied.sourceMode}", re-derived="${rederived.sourceMode}"`,
		);
	}
	if (supplied.cliSha256 !== rederived.cliSha256) {
		diffs.push(`cliSha256: supplied="${supplied.cliSha256}", re-derived="${rederived.cliSha256}"`);
	}
	if (supplied.manifestSha256 !== rederived.manifestSha256) {
		diffs.push(
			`manifestSha256: supplied="${supplied.manifestSha256}", re-derived="${rederived.manifestSha256}"`,
		);
	}
	if (JSON.stringify(supplied.models) !== JSON.stringify(rederived.models)) {
		diffs.push(
			`models: supplied=${JSON.stringify(supplied.models)}, re-derived=${JSON.stringify(rederived.models)}`,
		);
	}
	for (const rigor of RIGOR_LEVELS) {
		if (supplied.thresholds[rigor] !== rederived.thresholds[rigor]) {
			diffs.push(
				`thresholds.${rigor}: supplied=${String(supplied.thresholds[rigor])}, re-derived=${String(rederived.thresholds[rigor])}`,
			);
		}
		if (supplied.zeroFnEdges[rigor] !== rederived.zeroFnEdges[rigor]) {
			diffs.push(
				`zeroFnEdges.${rigor}: supplied=${String(supplied.zeroFnEdges[rigor])}, re-derived=${String(rederived.zeroFnEdges[rigor])}`,
			);
		}
	}
	if (diffs.length > 0) {
		throw new Error(
			`Refused: supplied candidate vector does not match vector re-derived from tune recording (${diffs.join("; ")}).`,
		);
	}
}

export interface HoldoutEvalOptions {
	recording: V2RecordingFile;
	recordingPath?: string;
	tuneRecording: V2RecordingFile;
	candidateVector: V2FrozenCandidateVector;
	allowMock?: boolean;
	forceReevaluate?: boolean;
	scenarioIds?: readonly string[];
	tuneScenarioIds?: readonly string[];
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
	markerPath: string | null;
}

export async function executeV2HoldoutEvaluation(
	options: HoldoutEvalOptions,
): Promise<HoldoutEvalResult> {
	if (options.recording.mode !== "record" && options.recording.mode !== "mock") {
		throw new Error(
			`Refused: holdout recording has invalid mode "${String(options.recording.mode)}" (expected "record" or "mock").`,
		);
	}
	if (options.tuneRecording.mode !== "record" && options.tuneRecording.mode !== "mock") {
		throw new Error(
			`Refused: tune recording has invalid mode "${String(options.tuneRecording.mode)}" (expected "record" or "mock").`,
		);
	}
	if (options.recording.split !== "holdout") {
		throw new Error(
			`Refused: holdout evaluation requires a "holdout" recording, got "${options.recording.split}".`,
		);
	}
	if (options.tuneRecording.split !== "tune") {
		throw new Error(
			`Refused: --tune-recording must be a "tune" recording, got "${options.tuneRecording.split}".`,
		);
	}
	if (options.candidateVector.split !== "tune") {
		throw new Error(
			`Refused: candidate threshold vector must be derived from "tune" split, got "${String(options.candidateVector.split)}".`,
		);
	}
	if (options.candidateVector.zeroFnOnTuneHardRigors !== true) {
		throw new Error(
			"Refused: candidate vector did not pass tune verification (zeroFnOnTuneHardRigors is false).",
		);
	}

	// Bind recording modes and vector sourceMode strictly, refusing mock without --mock.
	const tuneSourceMode = options.tuneRecording.mode === "mock" ? "mock" : "live";
	const holdoutSourceMode = options.recording.mode === "mock" ? "mock" : "live";
	if (options.candidateVector.sourceMode !== tuneSourceMode) {
		throw new Error(
			`Refused source mode mismatch: candidate vector is "${options.candidateVector.sourceMode}" while tune recording is "${tuneSourceMode}".`,
		);
	}
	if (options.candidateVector.sourceMode !== holdoutSourceMode) {
		throw new Error(
			`Refused source mode mismatch: candidate vector is "${options.candidateVector.sourceMode}" while holdout recording is "${holdoutSourceMode}".`,
		);
	}
	if (
		(options.candidateVector.sourceMode === "mock" ||
			tuneSourceMode === "mock" ||
			holdoutSourceMode === "mock") &&
		!options.allowMock
	) {
		throw new Error("Refused to evaluate mock candidate vector or mock recording without --mock.");
	}

	const cliPath = options.cliPath ?? resolveMonochangeCli();
	const preconditions = verifyCliPreconditions(cliPath);
	const scenarioDir = options.scenarioDir ?? V2_SCENARIO_DIR;
	const fixtureDir = options.fixtureDir ?? V2_FIXTURE_DIR;
	verifyFixtureCargoMetadataOffline(fixtureDir);

	if (options.candidateVector.cliSha256 !== preconditions.sha256) {
		throw new Error(
			`CLI binary SHA-256 mismatch: candidate vector was built with ${options.candidateVector.cliSha256}, current CLI binary is ${preconditions.sha256}.`,
		);
	}

	const manifest = verifySplitFreeze(scenarioDir, join(scenarioDir, "split.json"), fixtureDir);

	if (options.candidateVector.manifestSha256 !== manifest.manifestSha256) {
		throw new Error(
			`Candidate vector manifestSha256 (${options.candidateVector.manifestSha256}) does not match frozen split.json (${manifest.manifestSha256}).`,
		);
	}

	// Vector provenance: verify tune recording digest AND re-derive the vector via sweep.
	const actualTuneSha256 = computeRecordingContentSha256(options.tuneRecording);
	if (actualTuneSha256 !== options.candidateVector.tuneRecordingSha256) {
		throw new Error(
			`Tune recording SHA-256 mismatch: candidate vector references ${options.candidateVector.tuneRecordingSha256}, supplied --tune-recording hashes to ${actualTuneSha256}.`,
		);
	}

	// Check existing one-time marker before doing work (and validate its fields before printing).
	const markerPath = options.recordingPath ? holdoutMarkerPathFor(options.recordingPath) : null;
	let reevaluation: V2ReevaluationStamp | undefined;
	let nextReevaluationCount = 0;

	if (markerPath && existsSync(markerPath)) {
		const existing = parseAndValidateHoldoutMarker(markerPath);
		if (!options.forceReevaluate) {
			throw new Error(
				`Refused: holdout recording was already evaluated at ${existing.evaluatedAt} (marker ${markerPath}). Re-evaluation is prohibited unless --force-reevaluate is passed.`,
			);
		}
		nextReevaluationCount = existing.reevaluationCount + 1;
		reevaluation = {
			forced: true,
			priorEvaluatedAt: existing.evaluatedAt,
			reevaluationCount: nextReevaluationCount,
		};
	}

	// Re-derive candidate vector from the supplied tune recording and require exact match.
	const rederived = await executeV2Sweep({
		recording: options.tuneRecording,
		scenarioIds: options.tuneScenarioIds,
		scenarioDir,
		fixtureDir,
		cliPath,
		concurrency: options.concurrency,
		cliTimeoutMs: options.cliTimeoutMs,
	});
	assertVectorsMatch(options.candidateVector, rederived.candidateVector);

	const replay = await executeV2Replay({
		recording: options.recording,
		thresholds: options.candidateVector.thresholds,
		expectedSplit: "holdout",
		scenarioIds: options.scenarioIds,
		scenarioDir,
		fixtureDir,
		cliPath,
		concurrency: options.concurrency,
		cliTimeoutMs: options.cliTimeoutMs,
		requireDefaultModelsForHardBar: options.requireDefaultModelsForHardBar ?? true,
		reevaluation,
		internalAllowHoldout: true,
	});

	if (markerPath) {
		const marker: V2HoldoutMarker = {
			version: 2,
			vectorSha256: computeVectorSha256(options.candidateVector),
			holdoutRecordingSha256: computeRecordingContentSha256(options.recording),
			evaluatedAt: new Date().toISOString(),
			hardBarPassed: replay.summary.hardBarPassed,
			reevaluationCount: nextReevaluationCount,
		};
		writeFileSync(markerPath, `${JSON.stringify(marker, null, "\t")}\n`, "utf8");
	}

	return {
		runs: replay.runs,
		summary: replay.summary,
		exitCode: replay.summary.hardBarPassed ? 0 : 1,
		markerPath,
	};
}
