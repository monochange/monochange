import { V2_JOB_IDS, type V2JobId, type V2ScenarioDefinition } from "./decision-v2-scenarios.ts";
import {
	bpsToThreshold,
	isMonotonicThresholds,
	thresholdToBps,
	V2_DEFAULT_MODELS,
	V2_HARD_GATED_RIGORS,
	V2_SWEEP_GRID_BPS,
	V2_SWEEP_STEP_BPS,
	type V2CaptureSummary,
	type V2EvalSummary,
	type V2FrozenCandidateVector,
	type V2JobEvalOutcome,
	type V2LatencySummary,
	type V2MissDetail,
	type V2ModelEvalSummary,
	type V2RecordingEntry,
	type V2RecordingFile,
	type V2ReevaluationStamp,
	type V2RigorMetrics,
	type V2ScoredRunRecord,
	type V2SweepCurvePoint,
	type V2Thresholds,
} from "./decision-v2-types.ts";
import { RIGOR_LEVELS, type CiDecideReport, type Expectation, type RigorLevel } from "./types.ts";

/** Jobs in workspace-v2 that override `[ci].rigor`. */
const V2_JOB_RIGOR_OVERRIDES: Partial<Record<V2JobId, RigorLevel>> = {
	security: "strict",
};

/** Jobs in workspace-v2 with `always = true`. */
export const V2_ALWAYS_JOBS = new Set<V2JobId>(["lint"]);

export function effectiveRigorForV2Job(job: V2JobId, repoRigor: RigorLevel): RigorLevel {
	return V2_JOB_RIGOR_OVERRIDES[job] ?? repoRigor;
}

export function extractModelVerdictFromReason(reason: string): boolean | null {
	if (/model said run \(/.test(reason)) {
		return true;
	}
	if (/model said skip \(/.test(reason)) {
		return false;
	}
	return null;
}

function classifyBoolean(
	actual: boolean | null,
	expected: Expectation,
): "ok" | "false-negative" | "false-positive" | "missing" {
	if (actual === null) {
		return "missing";
	}
	if (expected === "must-run") {
		return actual ? "ok" : "false-negative";
	}
	if (expected === "must-skip") {
		return actual ? "false-positive" : "ok";
	}
	return "ok";
}

export function scoreV2CliRun(options: {
	scenario: V2ScenarioDefinition;
	model: string;
	rigor: RigorLevel;
	cliExitCode: number;
	cliDurationMs: number;
	report: CiDecideReport | null;
	error: string | null;
	recordingEntry?: V2RecordingEntry;
	runAllOutputVerified?: boolean;
}): V2ScoredRunRecord {
	const deterministic = Boolean(options.scenario.deterministicRunEverything);
	const recordByJob = new Map(
		(options.report?.jobs ?? []).map((record) => [record.job, record] as const),
	);

	let ok = options.cliExitCode === 0 && options.report !== null && options.error === null;
	let error = options.error;

	// B1: Non-2xx upstream provider response MUST fail the run.
	if (
		options.recordingEntry &&
		(options.recordingEntry.httpStatus < 200 || options.recordingEntry.httpStatus >= 300)
	) {
		ok = false;
		error =
			error ??
			`Provider returned non-2xx HTTP ${String(options.recordingEntry.httpStatus)} for (${options.model}, ${options.scenario.id}, ${options.rigor})`;
	}

	let rule1Verified: boolean | null = null;
	const matchedRule1Triggers: string[] = [];

	if (deterministic && options.report) {
		const expectedTriggers = options.scenario.expectedRule1Triggers ?? [];
		const allReasons = new Set<string>();
		let allJobsUnconditional = true;
		let allJobsRun = true;

		for (const job of V2_JOB_IDS) {
			const rec = recordByJob.get(job);
			if (!rec || !rec.unconditional) {
				allJobsUnconditional = false;
			}
			if (!rec || !rec.run) {
				allJobsRun = false;
			}
			for (const reason of rec?.unconditional_reasons ?? []) {
				allReasons.add(reason);
			}
		}

		const joinedReasons = [...allReasons].join("; ");
		for (const trigger of expectedTriggers) {
			if (joinedReasons.includes(trigger)) {
				matchedRule1Triggers.push(trigger);
			}
		}

		const triggersMatched = matchedRule1Triggers.length === expectedTriggers.length;
		const runAllOk = options.runAllOutputVerified !== false;
		rule1Verified =
			options.report.unconditional === true &&
			allJobsUnconditional &&
			allJobsRun &&
			triggersMatched &&
			runAllOk;

		if (!rule1Verified) {
			ok = false;
			error =
				error ??
				`Rule 1 verification failed for ${options.scenario.id}: report.unconditional=${String(options.report.unconditional)}, allJobsUnconditional=${String(allJobsUnconditional)}, allJobsRun=${String(allJobsRun)}, matchedTriggers=[${matchedRule1Triggers.join(",")}] vs expected=[${expectedTriggers.join(",")}], runAllOutputOk=${String(runAllOk)}`;
		}
	}

	const jobs = {} as Record<V2JobId, V2JobEvalOutcome>;

	for (const job of V2_JOB_IDS) {
		const expected = options.scenario.expectations[options.rigor][job];
		const always = V2_ALWAYS_JOBS.has(job);
		const effectiveRigor = effectiveRigorForV2Job(job, options.rigor);
		const record = recordByJob.get(job);
		const wouldRunExpected =
			deterministic && options.scenario.wouldRunExpectations
				? options.scenario.wouldRunExpectations[options.rigor][job]
				: null;

		const recordedAnswer = options.recordingEntry?.answers[job];
		const noul =
			recordedAnswer &&
			recordedAnswer.type === "noul" &&
			typeof recordedAnswer.noul === "number" &&
			Number.isFinite(recordedAnswer.noul)
				? recordedAnswer.noul
				: null;

		if (!record) {
			ok = false;
			error = error ?? `CLI report missing job "${job}"`;
			jobs[job] = {
				job,
				expected,
				always,
				effectiveRigor,
				noul,
				modelVerdict: null,
				gateRun: null,
				gateWouldRun: null,
				evaluatedValue: null,
				gateReason: "",
				modelStatus: always ? "not-applicable" : "missing",
				gateStatus: "missing",
				wouldRunExpected,
				wouldRunStatus: wouldRunExpected ? "missing" : "not-applicable",
			};
			continue;
		}

		const modelVerdict = always ? null : extractModelVerdictFromReason(record.reason);

		// B1: Any non-always job without a real model verdict fails the run (never silently pass on graph fallback).
		if (!always && modelVerdict === null) {
			ok = false;
			error =
				error ??
				`Missing model verdict for non-always job "${job}" (${options.model}, ${options.scenario.id}, ${options.rigor}): ${record.reason}`;
		}

		// Gate expectations ALWAYS score the gate's real `record.run` decision.
		const evaluatedValue = record.run;
		const gateStatus = classifyBoolean(evaluatedValue, expected);
		// For Rule 1 scenarios, raw model verdict is scored against counterfactual wouldRunExpected
		// (since gate expectations are always must-run due to Rule 1 bypass).
		const modelExpected = wouldRunExpected ?? expected;
		const modelStatus = always ? "not-applicable" : classifyBoolean(modelVerdict, modelExpected);
		const wouldRunStatus = wouldRunExpected
			? classifyBoolean(record.would_run, wouldRunExpected)
			: "not-applicable";

		jobs[job] = {
			job,
			expected,
			always,
			effectiveRigor,
			noul,
			modelVerdict,
			gateRun: record.run,
			gateWouldRun: record.would_run,
			evaluatedValue,
			gateReason: record.reason,
			modelStatus,
			gateStatus,
			wouldRunExpected,
			wouldRunStatus,
		};
	}

	return {
		scenarioId: options.scenario.id,
		stratum: options.scenario.stratum,
		deterministicRunEverything: deterministic,
		rule1Verified,
		matchedRule1Triggers,
		model: options.model,
		rigor: options.rigor,
		cliExitCode: options.cliExitCode,
		cliDurationMs: options.cliDurationMs,
		ok,
		error,
		jobs,
	};
}

function quantile(sorted: readonly number[], q: number): number | null {
	if (sorted.length === 0) {
		return null;
	}
	const index = Math.min(sorted.length - 1, Math.max(0, Math.floor((sorted.length - 1) * q)));
	return sorted[index] ?? null;
}

export function summarizeLatency(entries: readonly V2RecordingEntry[]): V2LatencySummary {
	const samples = entries
		.filter(
			(entry) => !entry.deduplicatedFromCache && entry.httpStatus >= 200 && entry.httpStatus < 300,
		)
		.map((entry) => entry.latencyMs)
		.toSorted((a, b) => a - b);

	return {
		samples: samples.length,
		p50Ms: quantile(samples, 0.5),
		p95Ms: quantile(samples, 0.95),
	};
}

function emptyRigorMetrics(rigor: RigorLevel): V2RigorMetrics {
	return {
		rigor,
		runs: 0,
		failedRuns: 0,
		gateMustRun: 0,
		gateMustSkip: 0,
		gateEither: 0,
		gateFn: 0,
		gateFp: 0,
		modelMustRun: 0,
		modelMustSkip: 0,
		modelFn: 0,
		modelFp: 0,
		wouldRunMustRun: 0,
		wouldRunMustSkip: 0,
		wouldRunFn: 0,
		wouldRunFp: 0,
	};
}

export function summarizeV2Capture(options: {
	recording: V2RecordingFile;
	scenarioCount: number;
	runs: readonly V2ScoredRunRecord[];
}): V2CaptureSummary {
	const { recording, scenarioCount, runs } = options;
	const okRuns = runs.filter((run) => run.ok).length;
	const failedRuns = runs.length - okRuns;
	const non2xxCount = recording.entries.filter(
		(entry) => entry.httpStatus < 200 || entry.httpStatus >= 300,
	).length;

	return {
		split: recording.split,
		mode: recording.mode,
		scenarioCount,
		models: [...recording.models],
		rigors: [...recording.rigors],
		expectedEntries: scenarioCount * recording.models.length * recording.rigors.length,
		recordedEntries: recording.entries.length,
		okRuns,
		failedRuns,
		non2xxCount,
		upstreamRequestCount: recording.upstreamRequestCount,
		totalEffectiveCostUsd: recording.totalEffectiveCostUsd,
		overallLatency: summarizeLatency(recording.entries),
		partial: recording.partial,
		partialReason: recording.partialReason,
	};
}

export function summarizeV2Eval(options: {
	split: V2RecordingFile["split"];
	scenarioCount: number;
	models: readonly string[];
	thresholds: V2Thresholds;
	runs: readonly V2ScoredRunRecord[];
	recordingEntries: readonly V2RecordingEntry[];
	requireDefaultModelsForHardBar?: boolean;
	reevaluation?: V2ReevaluationStamp;
}): V2EvalSummary {
	const perModel: Record<string, V2ModelEvalSummary> = {};

	for (const model of options.models) {
		const modelRuns = options.runs.filter((run) => run.model === model);
		const byRigor: Record<RigorLevel, V2RigorMetrics> = {
			lenient: emptyRigorMetrics("lenient"),
			balanced: emptyRigorMetrics("balanced"),
			strict: emptyRigorMetrics("strict"),
			pedantic: emptyRigorMetrics("pedantic"),
		};
		const misses: V2MissDetail[] = [];

		for (const run of modelRuns) {
			const runBucket = byRigor[run.rigor];
			runBucket.runs += 1;
			if (!run.ok) {
				runBucket.failedRuns += 1;
			}

			for (const job of V2_JOB_IDS) {
				const outcome = run.jobs[job];
				// Bucket every observation by its effective rigor without dropping observations
				// (e.g. `security` evaluated in balanced/strict/pedantic/lenient workspace runs
				// always counts toward `strict` and the hard bar).
				const bucket = byRigor[outcome.effectiveRigor];

				if (outcome.expected === "must-run") {
					bucket.gateMustRun += 1;
				} else if (outcome.expected === "must-skip") {
					bucket.gateMustSkip += 1;
				} else {
					bucket.gateEither += 1;
				}

				if (!outcome.always) {
					const modelExpected = outcome.wouldRunExpected ?? outcome.expected;
					if (modelExpected === "must-run") {
						bucket.modelMustRun += 1;
					} else if (modelExpected === "must-skip") {
						bucket.modelMustSkip += 1;
					}
				}

				if (outcome.wouldRunExpected === "must-run") {
					bucket.wouldRunMustRun += 1;
				} else if (outcome.wouldRunExpected === "must-skip") {
					bucket.wouldRunMustSkip += 1;
				}

				if (outcome.gateStatus === "false-negative") {
					bucket.gateFn += 1;
					misses.push({
						model,
						scenarioId: run.scenarioId,
						stratum: run.stratum,
						rigor: outcome.effectiveRigor,
						job,
						kind: "gate-fn",
						deterministicRunEverything: run.deterministicRunEverything,
						noul: outcome.noul,
						gateReason: outcome.gateReason,
					});
				} else if (outcome.gateStatus === "false-positive") {
					bucket.gateFp += 1;
					misses.push({
						model,
						scenarioId: run.scenarioId,
						stratum: run.stratum,
						rigor: outcome.effectiveRigor,
						job,
						kind: "gate-fp",
						deterministicRunEverything: run.deterministicRunEverything,
						noul: outcome.noul,
						gateReason: outcome.gateReason,
					});
				}

				if (outcome.modelStatus === "false-negative") {
					bucket.modelFn += 1;
				} else if (outcome.modelStatus === "false-positive") {
					bucket.modelFp += 1;
				}

				if (outcome.wouldRunStatus === "false-negative") {
					bucket.wouldRunFn += 1;
				} else if (outcome.wouldRunStatus === "false-positive") {
					bucket.wouldRunFp += 1;
				}
			}
		}

		let totalGateMustRun = 0;
		let totalGateMustSkip = 0;
		let totalGateFn = 0;
		let totalGateFp = 0;
		let totalModelMustRun = 0;
		let totalModelMustSkip = 0;
		let totalModelFn = 0;
		let totalModelFp = 0;

		for (const rigor of RIGOR_LEVELS) {
			const bucket = byRigor[rigor];
			totalGateMustRun += bucket.gateMustRun;
			totalGateMustSkip += bucket.gateMustSkip;
			totalGateFn += bucket.gateFn;
			totalGateFp += bucket.gateFp;
			totalModelMustRun += bucket.modelMustRun;
			totalModelMustSkip += bucket.modelMustSkip;
			totalModelFn += bucket.modelFn;
			totalModelFp += bucket.modelFp;
		}

		const modelEntries = options.recordingEntries.filter((entry) => entry.model === model);
		perModel[model] = {
			model,
			byRigor,
			totalGateMustRun,
			totalGateMustSkip,
			totalGateFn,
			totalGateFp,
			totalModelMustRun,
			totalModelMustSkip,
			totalModelFn,
			totalModelFp,
			latency: summarizeLatency(modelEntries),
			misses,
		};
	}

	const hardBarFailures: string[] = [];
	const requiredModels =
		options.requireDefaultModelsForHardBar === false ? options.models : V2_DEFAULT_MODELS;

	for (const requiredModel of requiredModels) {
		const summary = perModel[requiredModel];
		if (!summary) {
			hardBarFailures.push(`Missing required model "${requiredModel}" in evaluation results.`);
			continue;
		}

		// Any failed run at ANY rigor (including lenient) fails reliability.
		for (const rigor of RIGOR_LEVELS) {
			const metrics = summary.byRigor[rigor];
			if (metrics.failedRuns > 0) {
				hardBarFailures.push(
					`Model "${requiredModel}" has ${String(metrics.failedRuns)} failed run(s) at rigor "${rigor}".`,
				);
			}
		}

		for (const rigor of V2_HARD_GATED_RIGORS) {
			const metrics = summary.byRigor[rigor];
			if (metrics.runs === 0) {
				hardBarFailures.push(`Model "${requiredModel}" has 0 evaluated runs at rigor "${rigor}".`);
			}
			if (metrics.gateFn > 0) {
				hardBarFailures.push(
					`Model "${requiredModel}" has ${String(metrics.gateFn)}/${String(metrics.gateMustRun)} gate FN at rigor "${rigor}" (hard bar requires 0).`,
				);
			}
		}
	}

	return {
		split: options.split,
		scenarioCount: options.scenarioCount,
		models: [...options.models],
		thresholds: { ...options.thresholds },
		perModel,
		overallLatency: summarizeLatency(options.recordingEntries),
		hardBarPassed: hardBarFailures.length === 0,
		hardBarFailures,
		reevaluation: options.reevaluation,
	};
}

export function selectCandidateVectorFromCurves(options: {
	sourceMode: "live" | "mock";
	tuneRecordingSha256: string;
	cliSha256: string;
	splitSeed: string;
	manifestSha256: string;
	models: readonly string[];
	curves: Record<RigorLevel, V2SweepCurvePoint[]>;
}): V2FrozenCandidateVector {
	const zeroFnEdges: Record<RigorLevel, number | null> = {
		lenient: null,
		balanced: null,
		strict: null,
		pedantic: null,
	};

	const minGridBps = V2_SWEEP_GRID_BPS[0] ?? 500;
	const rawBps: Record<RigorLevel, number> = {
		lenient: minGridBps,
		balanced: minGridBps,
		strict: minGridBps,
		pedantic: minGridBps,
	};

	const edgeAtFloorRigors: RigorLevel[] = [];

	for (const rigor of RIGOR_LEVELS) {
		const points = options.curves[rigor];
		let highestZeroFnBps: number | null = null;

		for (const point of points) {
			if (point.gateFn === 0) {
				const bps = thresholdToBps(point.threshold);
				if (highestZeroFnBps === null || bps > highestZeroFnBps) {
					highestZeroFnBps = bps;
				}
			}
		}

		if (highestZeroFnBps !== null) {
			zeroFnEdges[rigor] = bpsToThreshold(highestZeroFnBps);
			if (highestZeroFnBps === minGridBps) {
				edgeAtFloorRigors.push(rigor);
			}
			rawBps[rigor] = Math.max(minGridBps, highestZeroFnBps - V2_SWEEP_STEP_BPS);
		} else {
			zeroFnEdges[rigor] = null;
			rawBps[rigor] = minGridBps;
		}
	}

	const rawPickedBeforeMonotonic: V2Thresholds = {
		lenient: bpsToThreshold(rawBps.lenient),
		balanced: bpsToThreshold(rawBps.balanced),
		strict: bpsToThreshold(rawBps.strict),
		pedantic: bpsToThreshold(rawBps.pedantic),
	};

	// S2: Enforce monotonic ordering `pedantic <= strict <= balanced <= lenient`
	// strictly downward — NEVER raise lenient (or any rigor) above its safe pick.
	const monotonicityConflicts: string[] = [];
	const lenientBps = rawBps.lenient;
	let balancedBps = rawBps.balanced;
	if (balancedBps > lenientBps) {
		monotonicityConflicts.push(
			`lenient safe pick (${bpsToThreshold(lenientBps).toFixed(2)}) < balanced safe pick (${bpsToThreshold(balancedBps).toFixed(2)}); lowered balanced to ${bpsToThreshold(lenientBps).toFixed(2)} to keep monotonic order without raising lenient.`,
		);
		balancedBps = lenientBps;
	}
	let strictBps = rawBps.strict;
	if (strictBps > balancedBps) {
		monotonicityConflicts.push(
			`strict safe pick (${bpsToThreshold(strictBps).toFixed(2)}) > balanced (${bpsToThreshold(balancedBps).toFixed(2)}); lowered strict to ${bpsToThreshold(balancedBps).toFixed(2)}.`,
		);
		strictBps = balancedBps;
	}
	let pedanticBps = rawBps.pedantic;
	if (pedanticBps > strictBps) {
		monotonicityConflicts.push(
			`pedantic safe pick (${bpsToThreshold(pedanticBps).toFixed(2)}) > strict (${bpsToThreshold(strictBps).toFixed(2)}); lowered pedantic to ${bpsToThreshold(strictBps).toFixed(2)}.`,
		);
		pedanticBps = strictBps;
	}

	const thresholds: V2Thresholds = {
		lenient: bpsToThreshold(lenientBps),
		balanced: bpsToThreshold(balancedBps),
		strict: bpsToThreshold(strictBps),
		pedantic: bpsToThreshold(pedanticBps),
	};

	const zeroFnOnTuneHardRigors = V2_HARD_GATED_RIGORS.every((rigor) => zeroFnEdges[rigor] !== null);

	return {
		version: 2,
		split: "tune",
		sourceMode: options.sourceMode,
		tuneRecordingSha256: options.tuneRecordingSha256,
		cliSha256: options.cliSha256,
		splitSeed: options.splitSeed,
		manifestSha256: options.manifestSha256,
		models: [...options.models],
		marginStep: bpsToThreshold(V2_SWEEP_STEP_BPS),
		zeroFnEdges,
		rawPickedBeforeMonotonic,
		thresholds,
		monotonic: isMonotonicThresholds(thresholds),
		monotonicityConflicts,
		edgeAtFloorRigors,
		zeroFnOnTuneHardRigors,
		createdAt: new Date().toISOString(),
	};
}
