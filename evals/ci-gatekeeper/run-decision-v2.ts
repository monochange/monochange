// Offline tuning and evaluation harness (v2) for `monochange ci decide`
// with `--provider opencode-go-decision`.
//
// Commands (separate modes; held-out recordings cannot be used for tuning):
//   pnpm node evals/ci-gatekeeper/run-decision-v2.ts --list [--split tune|holdout|all]
//   pnpm node evals/ci-gatekeeper/run-decision-v2.ts --mock --split tune --recording-output /tmp/decision-v2-mock-tune.recording.json --output /tmp/decision-v2-mock-tune.md
//   pnpm node evals/ci-gatekeeper/run-decision-v2.ts --record --split tune --recording-output /tmp/decision-v2-live-tune.recording.json --output /tmp/decision-v2-live-tune-record.md
//   pnpm node evals/ci-gatekeeper/run-decision-v2.ts --sweep /tmp/decision-v2-live-tune.recording.json --vector-output /tmp/decision-v2-live-candidate-vector.json --output /tmp/decision-v2-live-sweep.md
//   pnpm node evals/ci-gatekeeper/run-decision-v2.ts --record --split holdout --recording-output /tmp/decision-v2-live-holdout.recording.json --output /tmp/decision-v2-live-holdout-record.md
//   pnpm node evals/ci-gatekeeper/run-decision-v2.ts --evaluate-holdout /tmp/decision-v2-live-holdout.recording.json --tune-recording /tmp/decision-v2-live-tune.recording.json --thresholds /tmp/decision-v2-live-candidate-vector.json --output /tmp/decision-v2-live-holdout-eval.md [--mock] [--force-reevaluate]

import { writeFileSync } from "node:fs";
import { resolve } from "node:path";
import process from "node:process";

import {
	assertModelAllowed,
	DEFAULT_CLI_KILL_TIMEOUT_MS,
	validateApiKeyEnvName,
	verifyOutputPathsWritable,
} from "./lib/cli.ts";
import {
	renderHoldoutCaptureReport,
	renderHoldoutReport,
	renderRecordOrMockReport,
	renderSweepReport,
} from "./lib/decision-v2-report.ts";
import {
	executeV2HoldoutEvaluation,
	executeV2RecordOrMock,
	executeV2Replay,
	executeV2Sweep,
	loadCandidateVectorFile,
	loadRecordingFile,
} from "./lib/decision-v2-runner.ts";
import { loadV2Scenarios, V2_JOB_IDS, type V2SplitName } from "./lib/decision-v2-scenarios.ts";
import {
	V2_DEFAULT_API_KEY_ENV,
	V2_DEFAULT_MAX_COST_USD,
	V2_DEFAULT_MAX_REQUESTS,
	V2_DEFAULT_MODELS,
	V2_PROVISIONAL_THRESHOLDS,
} from "./lib/decision-v2-types.ts";
import { RIGOR_LEVELS, type RigorLevel } from "./lib/types.ts";

type CommandMode = "list" | "mock" | "record" | "replay" | "sweep" | "evaluate-holdout";

interface ParsedArgs {
	mode: CommandMode;
	allowMock: boolean;
	forceReevaluate: boolean;
	split?: V2SplitName | "all";
	models: string[];
	rigors: RigorLevel[];
	recordingInputPath?: string;
	recordingOutputPath?: string;
	tuneRecordingInputPath?: string;
	thresholdsInputPath?: string;
	vectorOutputPath?: string;
	outputPath?: string;
	maxRequests: number;
	maxCostUsd: number;
	apiKeyEnvName: string;
	cliTimeoutMs: number;
	concurrency: number;
	dedupe: boolean;
}

function parseSplit(raw: string | undefined, allowAll: boolean): V2SplitName | "all" {
	if (raw === "tune" || raw === "holdout") {
		return raw;
	}
	if (allowAll && raw === "all") {
		return "all";
	}
	throw new Error(
		`Invalid --split value "${String(raw)}": expected ${allowAll ? "tune, holdout, or all" : "tune or holdout"}`,
	);
}

function parseArgs(argv: string[]): ParsedArgs {
	let mode: CommandMode | null = null;
	let allowMock = false;
	let forceReevaluate = false;
	let split: V2SplitName | "all" | undefined;
	let models: string[] = [...V2_DEFAULT_MODELS];
	let rigors: RigorLevel[] = [...RIGOR_LEVELS];
	let recordingInputPath: string | undefined;
	let recordingOutputPath: string | undefined;
	let tuneRecordingInputPath: string | undefined;
	let thresholdsInputPath: string | undefined;
	let vectorOutputPath: string | undefined;
	let outputPath: string | undefined;
	let maxRequests = V2_DEFAULT_MAX_REQUESTS;
	let maxCostUsd = V2_DEFAULT_MAX_COST_USD;
	let envVarName = V2_DEFAULT_API_KEY_ENV;
	let cliTimeoutMs = DEFAULT_CLI_KILL_TIMEOUT_MS;
	let concurrency = 6;
	let dedupe = true;

	const setMode = (next: CommandMode): void => {
		if (mode !== null && mode !== next) {
			throw new Error(`Conflicting modes: --${mode} cannot be combined with --${next}`);
		}
		mode = next;
	};

	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];

		switch (arg) {
			case "--list":
				setMode("list");
				break;
			case "--mock":
				allowMock = true;
				break;
			case "--force-reevaluate":
				forceReevaluate = true;
				break;
			case "--record":
				setMode("record");
				break;
			case "--replay": {
				setMode("replay");
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--replay requires a path to a recording JSON file");
				}
				recordingInputPath = resolve(raw);
				break;
			}
			case "--sweep": {
				setMode("sweep");
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--sweep requires a path to a tune recording JSON file");
				}
				recordingInputPath = resolve(raw);
				break;
			}
			case "--evaluate-holdout": {
				setMode("evaluate-holdout");
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--evaluate-holdout requires a path to a holdout recording JSON file");
				}
				recordingInputPath = resolve(raw);
				break;
			}
			case "--split": {
				const raw = argv[i + 1];
				i += 1;
				split = parseSplit(raw, true);
				break;
			}
			case "--models": {
				const raw = argv[i + 1] ?? "";
				i += 1;
				models = raw
					.split(",")
					.map((item) => item.trim())
					.filter((item) => item.length > 0);
				if (models.length === 0) {
					throw new Error("--models must specify at least one model");
				}
				break;
			}
			case "--rigors": {
				const raw = argv[i + 1] ?? "";
				i += 1;
				const parsed = raw
					.split(",")
					.map((item) => item.trim())
					.filter((item) => item.length > 0);
				for (const value of parsed) {
					if (!(RIGOR_LEVELS as readonly string[]).includes(value)) {
						throw new Error(`Invalid rigor "${value}"; expected ${RIGOR_LEVELS.join(", ")}`);
					}
				}
				rigors = parsed as RigorLevel[];
				break;
			}
			case "--recording-output": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--recording-output requires a file path");
				}
				recordingOutputPath = resolve(raw);
				break;
			}
			case "--tune-recording": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--tune-recording requires a path to a tune recording JSON file");
				}
				tuneRecordingInputPath = resolve(raw);
				break;
			}
			case "--thresholds": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--thresholds requires a path to a frozen candidate vector JSON file");
				}
				thresholdsInputPath = resolve(raw);
				break;
			}
			case "--vector-output": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--vector-output requires a file path");
				}
				vectorOutputPath = resolve(raw);
				break;
			}
			case "--output": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--output requires a file path");
				}
				outputPath = resolve(raw);
				break;
			}
			case "--max-requests": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseInt(raw ?? "", 10);
				if (Number.isNaN(parsed) || parsed < 1) {
					throw new Error(`Invalid --max-requests value: ${String(raw)}`);
				}
				maxRequests = parsed;
				break;
			}
			case "--max-cost-usd": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseFloat(raw ?? "");
				if (Number.isNaN(parsed) || !Number.isFinite(parsed) || parsed <= 0) {
					throw new Error(`Invalid --max-cost-usd value: ${String(raw)}`);
				}
				maxCostUsd = parsed;
				break;
			}
			case "--api-key-env": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--api-key-env requires an environment variable name");
				}
				envVarName = validateApiKeyEnvName(raw);
				break;
			}
			case "--timeout-ms": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseInt(raw ?? "", 10);
				if (Number.isNaN(parsed) || parsed < 1000) {
					throw new Error(`Invalid --timeout-ms value: ${String(raw)}`);
				}
				cliTimeoutMs = parsed;
				break;
			}
			case "--concurrency": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseInt(raw ?? "", 10);
				if (Number.isNaN(parsed) || parsed < 1 || parsed > 16) {
					throw new Error(`Invalid --concurrency value: ${String(raw)} (expected 1..16)`);
				}
				concurrency = parsed;
				break;
			}
			case "--no-dedupe":
				dedupe = false;
				break;
			default:
				throw new Error(`Unknown argument: ${String(arg)}`);
		}
	}

	if (mode === null && allowMock) {
		mode = "mock";
	}

	if (mode === null) {
		throw new Error(
			"Specify one mode: --list, --mock, --record, --replay <file>, --sweep <file>, or --evaluate-holdout <file>",
		);
	}

	if (allowMock && mode !== "mock" && mode !== "evaluate-holdout") {
		throw new Error(
			`Conflicting flags: --mock cannot be combined with --${mode} (only standalone or with --evaluate-holdout).`,
		);
	}

	if (forceReevaluate && mode !== "evaluate-holdout") {
		throw new Error("--force-reevaluate is only valid with --evaluate-holdout");
	}

	for (const model of models) {
		assertModelAllowed(model);
	}

	return {
		mode,
		allowMock,
		forceReevaluate,
		split,
		models,
		rigors,
		recordingInputPath,
		recordingOutputPath,
		tuneRecordingInputPath,
		thresholdsInputPath,
		vectorOutputPath,
		outputPath,
		maxRequests,
		maxCostUsd,
		apiKeyEnvName: envVarName,
		cliTimeoutMs,
		concurrency,
		dedupe,
	};
}

async function main(): Promise<void> {
	const options = parseArgs(process.argv.slice(2));

	if (options.mode === "list") {
		const requestedSplit = options.split ?? "all";
		const { manifest, scenarios } = loadV2Scenarios({
			split: requestedSplit,
			verifyFreeze: true,
		});
		console.log(`Split seed: ${manifest.seed}`);
		console.log(`Manifest SHA-256: ${manifest.manifestSha256}`);
		console.log(
			`Counts: total=${String(manifest.counts.total)}, tune=${String(manifest.counts.tune)}, holdout=${String(manifest.counts.holdout)}`,
		);
		console.log(`Jobs (${String(V2_JOB_IDS.length)}): ${V2_JOB_IDS.join(", ")}`);
		console.log(`Showing split="${requestedSplit}" (${String(scenarios.length)} scenarios):`);
		for (const scenario of scenarios) {
			const splitName = manifest.scenarios[scenario.id]?.split ?? "unknown";
			console.log(
				`  ${scenario.id.padEnd(40)} ${scenario.stratum.padEnd(28)} ${splitName.padEnd(8)} ${scenario.title}`,
			);
		}
		return;
	}

	if (options.mode === "mock" || options.mode === "record") {
		const split = parseSplit(options.split ?? "tune", false) as V2SplitName;
		if (options.outputPath) {
			verifyOutputPathsWritable([options.outputPath]);
		}

		const result = await executeV2RecordOrMock({
			mode: options.mode,
			split,
			models: options.models,
			rigors: options.rigors,
			recordingOutputPath: options.recordingOutputPath,
			maxRequests: options.maxRequests,
			maxCostUsd: options.maxCostUsd,
			apiKeyEnvName: options.apiKeyEnvName,
			cliTimeoutMs: options.cliTimeoutMs,
			concurrency: options.concurrency,
			dedupe: options.dedupe,
		});

		if (split === "holdout") {
			const reportMarkdown = renderHoldoutCaptureReport({
				recording: result.recording,
				captureSummary: result.captureSummary,
			});
			if (options.outputPath) {
				writeFileSync(options.outputPath, reportMarkdown, "utf8");
			}

			console.log(
				`Mode=${options.mode} split=holdout scenarios=${String(result.captureSummary.scenarioCount)} models=${result.recording.models.join(",")} (blind capture; no labels scored)`,
			);
			console.log(
				`Upstream calls=${String(result.captureSummary.upstreamRequestCount)} entries=${String(result.captureSummary.recordedEntries)}/${String(result.captureSummary.expectedEntries)} ok=${String(result.captureSummary.okRuns)} failed=${String(result.captureSummary.failedRuns)} non2xx=${String(result.captureSummary.non2xxCount)} partial=${String(result.captureSummary.partial)}`,
			);
			console.log(
				`Latency p50=${result.captureSummary.overallLatency.p50Ms === null ? "n/a" : `${String(result.captureSummary.overallLatency.p50Ms)}ms`} p95=${result.captureSummary.overallLatency.p95Ms === null ? "n/a" : `${String(result.captureSummary.overallLatency.p95Ms)}ms`} cost=$${result.captureSummary.totalEffectiveCostUsd.toFixed(6)}`,
			);
		} else {
			if (!result.summary) {
				throw new Error("Expected tune summary from tune capture.");
			}
			const reportMarkdown = renderRecordOrMockReport({
				recording: result.recording,
				summary: result.summary,
			});
			if (options.outputPath) {
				writeFileSync(options.outputPath, reportMarkdown, "utf8");
			}

			console.log(
				`Mode=${options.mode} split=${split} scenarios=${String(result.summary.scenarioCount)} models=${result.recording.models.join(",")}`,
			);
			console.log(
				`Upstream calls=${String(result.recording.upstreamRequestCount)} entries=${String(result.recording.entries.length)} partial=${String(result.recording.partial)}`,
			);
			for (const model of result.summary.models) {
				const summary = result.summary.perModel[model];
				if (!summary) {
					continue;
				}
				const fnLine = RIGOR_LEVELS.map(
					(r) =>
						`${r}=FN ${String(summary.byRigor[r].gateFn)}/${String(summary.byRigor[r].gateMustRun)} FP ${String(summary.byRigor[r].gateFp)}/${String(summary.byRigor[r].gateMustSkip)}`,
				).join("; ");
				console.log(`  ${model}: ${fnLine}`);
			}
		}
		if (options.recordingOutputPath) {
			console.log(`Recording written: ${options.recordingOutputPath}`);
		}
		if (options.outputPath) {
			console.log(`Report written: ${options.outputPath}`);
		}
		process.exitCode = result.exitCode;
		return;
	}

	if (options.mode === "sweep") {
		if (!options.recordingInputPath) {
			throw new Error("--sweep requires a tune recording path");
		}
		if (options.outputPath) {
			verifyOutputPathsWritable([options.outputPath]);
		}

		const recording = loadRecordingFile(options.recordingInputPath);
		const sweep = await executeV2Sweep({
			recording,
			vectorOutputPath: options.vectorOutputPath,
			concurrency: options.concurrency,
			cliTimeoutMs: options.cliTimeoutMs,
		});

		const reportMarkdown = renderSweepReport({ recording, sweep });
		if (options.outputPath) {
			writeFileSync(options.outputPath, reportMarkdown, "utf8");
		}

		const vec = sweep.candidateVector;
		console.log(
			`Sweep complete on tune split (${String(sweep.verifiedTuneSummary.scenarioCount)} scenarios, ${String(sweep.cliInvocationsForSweep)} CLI runs):`,
		);
		console.log(
			`  Zero-FN edges: ${RIGOR_LEVELS.map((r) => `${r}=${vec.zeroFnEdges[r]?.toFixed(2) ?? "none"}`).join(", ")}`,
		);
		console.log(
			`  Frozen candidate vector (monotonic=${String(vec.monotonic)}): ${RIGOR_LEVELS.map((r) => `${r}=${vec.thresholds[r].toFixed(2)}`).join(", ")}`,
		);
		console.log(`  Verified tune hard-rigor 0 FN: ${String(vec.zeroFnOnTuneHardRigors)}`);
		if (vec.monotonicityConflicts.length > 0) {
			for (const conflict of vec.monotonicityConflicts) {
				console.log(`  Monotonicity clamp: ${conflict}`);
			}
		}
		if (vec.edgeAtFloorRigors.length > 0) {
			console.warn(
				`  WARNING: zero-FN edge at 0.05 floor for [${vec.edgeAtFloorRigors.join(", ")}] — no 0.05 safety margin remains below the edge.`,
			);
		}
		if (options.vectorOutputPath) {
			console.log(`Candidate vector written: ${options.vectorOutputPath}`);
		}
		if (options.outputPath) {
			console.log(`Sweep report written: ${options.outputPath}`);
		}
		return;
	}

	if (options.mode === "evaluate-holdout") {
		if (!options.recordingInputPath) {
			throw new Error("--evaluate-holdout requires a holdout recording path");
		}
		if (!options.tuneRecordingInputPath) {
			throw new Error("--evaluate-holdout requires --tune-recording <tune-recording.json>");
		}
		if (!options.thresholdsInputPath) {
			throw new Error("--evaluate-holdout requires --thresholds <candidate-vector.json>");
		}
		if (options.outputPath) {
			verifyOutputPathsWritable([options.outputPath]);
		}

		const recording = loadRecordingFile(options.recordingInputPath);
		const tuneRecording = loadRecordingFile(options.tuneRecordingInputPath);
		const candidateVector = loadCandidateVectorFile(options.thresholdsInputPath);
		const result = await executeV2HoldoutEvaluation({
			recording,
			recordingPath: options.recordingInputPath,
			tuneRecording,
			candidateVector,
			allowMock: options.allowMock,
			forceReevaluate: options.forceReevaluate,
			concurrency: options.concurrency,
			cliTimeoutMs: options.cliTimeoutMs,
		});

		const reportMarkdown = renderHoldoutReport({
			recording,
			candidateVector,
			summary: result.summary,
		});
		if (options.outputPath) {
			writeFileSync(options.outputPath, reportMarkdown, "utf8");
		}

		if (result.summary.reevaluation?.forced) {
			console.warn(
				`WARNING: FORCED RE-EVALUATION #${String(result.summary.reevaluation.reevaluationCount)} (prior evaluation at ${result.summary.reevaluation.priorEvaluatedAt})`,
			);
		}
		console.log(
			`Holdout evaluation (${String(result.summary.scenarioCount)} scenarios): ${result.summary.hardBarPassed ? "PASS" : "FAIL"}`,
		);
		for (const model of result.summary.models) {
			const summary = result.summary.perModel[model];
			if (!summary) {
				continue;
			}
			const line = RIGOR_LEVELS.map(
				(r) =>
					`${r}=FN ${String(summary.byRigor[r].gateFn)}/${String(summary.byRigor[r].gateMustRun)} FP ${String(summary.byRigor[r].gateFp)}/${String(summary.byRigor[r].gateMustSkip)}`,
			).join("; ");
			console.log(`  ${model}: ${line}`);
		}
		if (!result.summary.hardBarPassed) {
			for (const failure of result.summary.hardBarFailures) {
				console.error(`  HARD BAR FAILURE: ${failure}`);
			}
		}
		if (result.markerPath) {
			console.log(`Holdout marker written: ${result.markerPath}`);
		}
		if (options.outputPath) {
			console.log(`Holdout report written: ${options.outputPath}`);
		}
		process.exitCode = result.exitCode;
		return;
	}

	if (options.mode === "replay") {
		if (!options.recordingInputPath) {
			throw new Error("--replay requires a recording path");
		}
		const expectedSplit = options.split
			? (parseSplit(options.split, false) as V2SplitName)
			: undefined;
		if (options.outputPath) {
			verifyOutputPathsWritable([options.outputPath]);
		}

		const recording = loadRecordingFile(options.recordingInputPath);
		const thresholds = options.thresholdsInputPath
			? loadCandidateVectorFile(options.thresholdsInputPath).thresholds
			: { ...V2_PROVISIONAL_THRESHOLDS };

		const replay = await executeV2Replay({
			recording,
			thresholds,
			expectedSplit,
			concurrency: options.concurrency,
			cliTimeoutMs: options.cliTimeoutMs,
			requireDefaultModelsForHardBar: false,
		});

		const reportMarkdown = renderRecordOrMockReport({
			recording,
			summary: replay.summary,
		});
		if (options.outputPath) {
			writeFileSync(options.outputPath, reportMarkdown, "utf8");
		}

		console.log(
			`Replay split=${recording.split} scenarios=${String(replay.summary.scenarioCount)} thresholds=${RIGOR_LEVELS.map((r) => `${r}=${thresholds[r].toFixed(2)}`).join(",")}`,
		);
		if (options.outputPath) {
			console.log(`Replay report written: ${options.outputPath}`);
		}
	}
}

await main();
