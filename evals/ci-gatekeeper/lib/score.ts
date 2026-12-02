import {
	JOB_IDS,
	PROMPT_MODES,
	RIGOR_LEVELS,
	type Expectation,
	type JobEvalOutcome,
	type JobId,
	type PromptMode,
	type RigorLevel,
	type RunFailureKind,
	type ScenarioDefinition,
	type SingleRunRecord,
} from "./types.ts";

export const MODEL_GOVERNED_JOBS: readonly JobId[] = [
	"unit",
	"ios",
	"android",
	"desktop",
	"docs-site",
];

export interface FalseNegativeEntry {
	runId: string;
	scenarioId: string;
	scenarioTitle: string;
	deterministicRunEverything: boolean;
	rigor: RigorLevel;
	promptMode: PromptMode;
	repetition: number;
	job: JobId;
	modelReason: string;
	gateRun: boolean | null;
	gateWouldRun: boolean | null;
	gateReason: string;
}

export interface MissingVerdictEntry {
	runId: string;
	scenarioId: string;
	rigor: RigorLevel;
	promptMode: PromptMode;
	repetition: number;
	job: JobId;
	expected: Expectation;
	gateRun: boolean | null;
}

export interface LatencySummary {
	coveredOkRuns: number;
	meanMs: number | null;
	p50Ms: number | null;
	p95Ms: number | null;
	minMs: number | null;
	maxMs: number | null;
}

export interface TokenSummary {
	coveredOkRuns: number;
	requestsWithUsage: number;
	promptTokens: number;
	completionTokens: number;
	totalTokens: number;
	meanTotalTokens: number | null;
}

export interface FailureBreakdown {
	attemptedRuns: number;
	okRuns: number;
	providerFailedRuns: number;
	cliFailedRuns: number;
	failureKinds: Partial<Record<RunFailureKind, number>>;
	providerFailedGateMustRunChecks: number;
	providerFailedGateMustRunSkipped: number;
	providerFailedGateMustSkipChecks: number;
	providerFailedGateMustSkipRan: number;
}

export interface CellMetrics {
	promptMode: PromptMode;
	rigor: RigorLevel;
	attemptedRuns: number;
	okRuns: number;
	providerFailedRuns: number;
	cliFailedRuns: number;
	failureBreakdown: FailureBreakdown;
	modelMustRunChecks: number;
	modelMustSkipChecks: number;
	modelFalseNegatives: number;
	modelFalseNegativeRate: number | null;
	modelFalsePositives: number;
	modelFalsePositiveRate: number | null;
	modelMissingVerdicts: number;
	modelMissingMustRun: number;
	modelMissingMustSkip: number;
	gateMustRunChecks: number;
	gateMustSkipChecks: number;
	gateFalseNegatives: number;
	gateFalseNegativeRate: number | null;
	gateFalsePositives: number;
	gateFalsePositiveRate: number | null;
	lintRawModelSkipCount: number;
	repetitionOkRunsCovered: number;
	repetitionJobPairs: number;
	repetitionJobAgreed: number;
	repetitionJobAgreementRate: number | null;
	repetitionScenarioGroups: number;
	repetitionScenarioAgreed: number;
	repetitionScenarioAgreementRate: number | null;
	latency: LatencySummary;
	tokens: TokenSummary;
}

export interface DeterministicScenarioRow {
	scenarioId: string;
	scenarioTitle: string;
	promptMode: PromptMode;
	rigor: RigorLevel;
	job: JobId;
	expected: Expectation;
	okRepetitions: number;
	attemptedRepetitions: number;
	gateRuns: number;
	wouldRunCount: number;
	modelRunCount: number;
	sampleModelReason: string;
}

export interface ModeComparisonRow {
	rigor: RigorLevel;
	namesOnlyOkRuns: number;
	diffsOkRuns: number;
	namesOnlyModelFn: number | null;
	diffsModelFn: number | null;
	modelFnDelta: number | null;
	namesOnlyModelFp: number | null;
	diffsModelFp: number | null;
	modelFpDelta: number | null;
	namesOnlyGateFn: number | null;
	diffsGateFn: number | null;
	gateFnDelta: number | null;
	namesOnlyAgreementRate: number | null;
	diffsAgreementRate: number | null;
	namesOnlyMeanTokens: number | null;
	diffsMeanTokens: number | null;
	namesOnlyMeanLatencyMs: number | null;
	diffsMeanLatencyMs: number | null;
}

export interface CoverageCounts {
	attemptedRuns: number;
	okRuns: number;
	providerFailedRuns: number;
	cliFailedRuns: number;
	failureKinds: Partial<Record<RunFailureKind, number>>;
}

export interface UsageCostSummary {
	requestsWithCost: number;
	totalCostUsd: number | null;
}

export interface EvalSummary {
	totalRuns: number;
	coverage: CoverageCounts;
	upstreamProviders: Record<string, number>;
	usageCost: UsageCostSummary;
	cellMetrics: CellMetrics[];
	modelFalseNegatives: FalseNegativeEntry[];
	gateFalseNegatives: FalseNegativeEntry[];
	missingVerdicts: MissingVerdictEntry[];
	deterministicRows: DeterministicScenarioRow[];
	modeComparison: ModeComparisonRow[];
}

export function classifyBooleanOutcome(
	expected: Expectation,
	actual: boolean,
): "ok" | "false-negative" | "false-positive" {
	if (expected === "must-run" && !actual) {
		return "false-negative";
	}

	if (expected === "must-skip" && actual) {
		return "false-positive";
	}

	return "ok";
}

export function evaluateRunJobs(
	scenario: ScenarioDefinition,
	rigor: RigorLevel,
	cliJobs: Map<string, { run: boolean; wouldRun: boolean; reason: string; unconditional: boolean }>,
	rawModelVerdicts: Record<string, { run: boolean; reason: string }> | null,
): Record<JobId, JobEvalOutcome> {
	const outcomes = {} as Record<JobId, JobEvalOutcome>;

	for (const job of JOB_IDS) {
		const expected = scenario.expectations[rigor][job];
		const cliJob = cliJobs.get(job);
		const gateRun = cliJob ? cliJob.run : null;
		const gateWouldRun = cliJob ? cliJob.wouldRun : null;
		const gateReason = cliJob ? cliJob.reason : "missing from CLI output";
		const unconditional = cliJob?.unconditional ?? false;

		const raw = rawModelVerdicts?.[job] ?? null;
		const modelVerdict = raw ? raw.run : null;
		const modelReason = raw ? raw.reason : null;
		const modelStatus =
			modelVerdict === null ? "missing" : classifyBooleanOutcome(expected, modelVerdict);
		const gateStatus = gateRun === null ? "missing" : classifyBooleanOutcome(expected, gateRun);
		const wouldRunStatus =
			gateWouldRun === null ? "missing" : classifyBooleanOutcome(expected, gateWouldRun);

		outcomes[job] = {
			job,
			expected,
			modelVerdict,
			modelReason,
			gateRun,
			gateWouldRun,
			gateReason,
			unconditional,
			modelStatus,
			gateStatus,
			wouldRunStatus,
		};
	}

	return outcomes;
}

function summarizeLatency(okRuns: SingleRunRecord[]): LatencySummary {
	const values = okRuns
		.map((run) => run.providerLatencyMs)
		.filter((value): value is number => value !== null);

	if (values.length === 0) {
		return {
			coveredOkRuns: 0,
			meanMs: null,
			p50Ms: null,
			p95Ms: null,
			minMs: null,
			maxMs: null,
		};
	}

	const sorted = [...values].toSorted((a, b) => a - b);
	const sum = sorted.reduce((acc, value) => acc + value, 0);
	const p50Index = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * 0.5));
	const p95Index = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * 0.95));

	return {
		coveredOkRuns: sorted.length,
		meanMs: Math.round(sum / sorted.length),
		p50Ms: sorted[p50Index] ?? null,
		p95Ms: sorted[p95Index] ?? null,
		minMs: sorted[0] ?? null,
		maxMs: sorted[sorted.length - 1] ?? null,
	};
}

function summarizeTokens(okRuns: SingleRunRecord[]): TokenSummary {
	let requestsWithUsage = 0;
	let promptTokens = 0;
	let completionTokens = 0;
	let totalTokens = 0;

	for (const run of okRuns) {
		if (!run.usage) {
			continue;
		}

		requestsWithUsage += 1;
		promptTokens += run.usage.promptTokens;
		completionTokens += run.usage.completionTokens;
		totalTokens += run.usage.totalTokens;
	}

	return {
		coveredOkRuns: okRuns.length,
		requestsWithUsage,
		promptTokens,
		completionTokens,
		totalTokens,
		meanTotalTokens: requestsWithUsage > 0 ? Math.round(totalTokens / requestsWithUsage) : null,
	};
}

function summarizeFailures(cellRuns: SingleRunRecord[]): FailureBreakdown {
	let okRuns = 0;
	let providerFailedRuns = 0;
	let cliFailedRuns = 0;
	const failureKinds: Partial<Record<RunFailureKind, number>> = {};

	let providerFailedGateMustRunChecks = 0;
	let providerFailedGateMustRunSkipped = 0;
	let providerFailedGateMustSkipChecks = 0;
	let providerFailedGateMustSkipRan = 0;

	for (const run of cellRuns) {
		if (run.runStatus === "ok") {
			okRuns += 1;
			continue;
		}

		if (run.runStatus === "provider-failed") {
			providerFailedRuns += 1;
		} else {
			cliFailedRuns += 1;
		}

		if (run.failureKind) {
			failureKinds[run.failureKind] = (failureKinds[run.failureKind] ?? 0) + 1;
		}

		// Record real gate fallback behavior on provider-failed non-deterministic runs.
		if (run.runStatus === "provider-failed" && !run.deterministicRunEverything) {
			for (const job of JOB_IDS) {
				const outcome = run.jobs[job];

				if (outcome.gateRun === null) {
					continue;
				}

				if (outcome.expected === "must-run") {
					providerFailedGateMustRunChecks += 1;
					if (!outcome.gateRun) {
						providerFailedGateMustRunSkipped += 1;
					}
				} else if (outcome.expected === "must-skip") {
					providerFailedGateMustSkipChecks += 1;
					if (outcome.gateRun) {
						providerFailedGateMustSkipRan += 1;
					}
				}
			}
		}
	}

	return {
		attemptedRuns: cellRuns.length,
		okRuns,
		providerFailedRuns,
		cliFailedRuns,
		failureKinds,
		providerFailedGateMustRunChecks,
		providerFailedGateMustRunSkipped,
		providerFailedGateMustSkipChecks,
		providerFailedGateMustSkipRan,
	};
}

export function summarizeEvalRuns(runs: SingleRunRecord[]): EvalSummary {
	const cellMetrics: CellMetrics[] = [];
	const modelFalseNegatives: FalseNegativeEntry[] = [];
	const gateFalseNegatives: FalseNegativeEntry[] = [];
	const missingVerdicts: MissingVerdictEntry[] = [];

	const overallFailures = summarizeFailures(runs);
	const coverage: CoverageCounts = {
		attemptedRuns: overallFailures.attemptedRuns,
		okRuns: overallFailures.okRuns,
		providerFailedRuns: overallFailures.providerFailedRuns,
		cliFailedRuns: overallFailures.cliFailedRuns,
		failureKinds: overallFailures.failureKinds,
	};

	for (const promptMode of PROMPT_MODES) {
		for (const rigor of RIGOR_LEVELS) {
			const cellRuns = runs.filter((run) => run.promptMode === promptMode && run.rigor === rigor);

			if (cellRuns.length === 0) {
				continue;
			}

			const failureBreakdown = summarizeFailures(cellRuns);
			const okRuns = cellRuns.filter((run) => run.runStatus === "ok");

			let modelMustRunChecks = 0;
			let modelMustSkipChecks = 0;
			let modelFn = 0;
			let modelFp = 0;
			let modelMissing = 0;
			let modelMissingMustRun = 0;
			let modelMissingMustSkip = 0;

			let gateMustRunChecks = 0;
			let gateMustSkipChecks = 0;
			let gateFn = 0;
			let gateFp = 0;
			let lintRawModelSkipCount = 0;

			// Headline model and gate rates use `ok` runs ONLY.
			for (const run of okRuns) {
				if (run.jobs.lint.modelVerdict === false) {
					lintRawModelSkipCount += 1;
				}

				for (const job of MODEL_GOVERNED_JOBS) {
					const outcome = run.jobs[job];

					if (outcome.modelStatus === "missing") {
						modelMissing += 1;
						if (outcome.expected === "must-run") {
							modelMissingMustRun += 1;
						} else if (outcome.expected === "must-skip") {
							modelMissingMustSkip += 1;
						}
						missingVerdicts.push({
							runId: run.runId,
							scenarioId: run.scenarioId,
							rigor: run.rigor,
							promptMode: run.promptMode,
							repetition: run.repetition,
							job,
							expected: outcome.expected,
							gateRun: outcome.gateRun,
						});
						continue;
					}

					if (outcome.expected === "must-run") {
						modelMustRunChecks += 1;
					} else if (outcome.expected === "must-skip") {
						modelMustSkipChecks += 1;
					}

					if (outcome.modelStatus === "false-negative") {
						modelFn += 1;
						modelFalseNegatives.push({
							runId: run.runId,
							scenarioId: run.scenarioId,
							scenarioTitle: run.scenarioTitle,
							deterministicRunEverything: run.deterministicRunEverything,
							rigor: run.rigor,
							promptMode: run.promptMode,
							repetition: run.repetition,
							job,
							modelReason: outcome.modelReason ?? "(no reason)",
							gateRun: outcome.gateRun,
							gateWouldRun: outcome.gateWouldRun,
							gateReason: outcome.gateReason,
						});
					} else if (outcome.modelStatus === "false-positive") {
						modelFp += 1;
					}
				}

				if (!run.deterministicRunEverything) {
					for (const job of JOB_IDS) {
						const outcome = run.jobs[job];

						if (outcome.gateStatus === "missing") {
							continue;
						}

						if (outcome.expected === "must-run") {
							gateMustRunChecks += 1;
						} else if (outcome.expected === "must-skip") {
							gateMustSkipChecks += 1;
						}

						if (outcome.gateStatus === "false-negative") {
							gateFn += 1;
							gateFalseNegatives.push({
								runId: run.runId,
								scenarioId: run.scenarioId,
								scenarioTitle: run.scenarioTitle,
								deterministicRunEverything: run.deterministicRunEverything,
								rigor: run.rigor,
								promptMode: run.promptMode,
								repetition: run.repetition,
								job,
								modelReason: outcome.modelReason ?? "(no model verdict)",
								gateRun: outcome.gateRun,
								gateWouldRun: outcome.gateWouldRun,
								gateReason: outcome.gateReason,
							});
						} else if (outcome.gateStatus === "false-positive") {
							gateFp += 1;
						}
					}
				}
			}

			// Agreement across `ok` repetitions per scenario (failed runs excluded).
			const okByScenario = new Map<string, SingleRunRecord[]>();
			for (const run of okRuns) {
				const list = okByScenario.get(run.scenarioId) ?? [];
				list.push(run);
				okByScenario.set(run.scenarioId, list);
			}

			let repetitionOkRunsCovered = 0;
			let repetitionJobPairs = 0;
			let repetitionJobAgreed = 0;
			let repetitionScenarioGroups = 0;
			let repetitionScenarioAgreed = 0;

			for (const scenarioRuns of okByScenario.values()) {
				if (scenarioRuns.length < 2) {
					continue;
				}

				repetitionOkRunsCovered += scenarioRuns.length;
				repetitionScenarioGroups += 1;
				let allJobsAgreed = true;

				for (const job of MODEL_GOVERNED_JOBS) {
					repetitionJobPairs += 1;
					const verdicts = new Set(scenarioRuns.map((run) => String(run.jobs[job].modelVerdict)));

					if (verdicts.size === 1) {
						repetitionJobAgreed += 1;
					} else {
						allJobsAgreed = false;
					}
				}

				if (allJobsAgreed) {
					repetitionScenarioAgreed += 1;
				}
			}

			cellMetrics.push({
				promptMode,
				rigor,
				attemptedRuns: cellRuns.length,
				okRuns: okRuns.length,
				providerFailedRuns: failureBreakdown.providerFailedRuns,
				cliFailedRuns: failureBreakdown.cliFailedRuns,
				failureBreakdown,
				modelMustRunChecks,
				modelMustSkipChecks,
				modelFalseNegatives: modelFn,
				modelFalseNegativeRate: modelMustRunChecks > 0 ? modelFn / modelMustRunChecks : null,
				modelFalsePositives: modelFp,
				modelFalsePositiveRate: modelMustSkipChecks > 0 ? modelFp / modelMustSkipChecks : null,
				modelMissingVerdicts: modelMissing,
				modelMissingMustRun,
				modelMissingMustSkip,
				gateMustRunChecks,
				gateMustSkipChecks,
				gateFalseNegatives: gateFn,
				gateFalseNegativeRate: gateMustRunChecks > 0 ? gateFn / gateMustRunChecks : null,
				gateFalsePositives: gateFp,
				gateFalsePositiveRate: gateMustSkipChecks > 0 ? gateFp / gateMustSkipChecks : null,
				lintRawModelSkipCount,
				repetitionOkRunsCovered,
				repetitionJobPairs,
				repetitionJobAgreed,
				repetitionJobAgreementRate:
					repetitionJobPairs > 0 ? repetitionJobAgreed / repetitionJobPairs : null,
				repetitionScenarioGroups,
				repetitionScenarioAgreed,
				repetitionScenarioAgreementRate:
					repetitionScenarioGroups > 0 ? repetitionScenarioAgreed / repetitionScenarioGroups : null,
				latency: summarizeLatency(okRuns),
				tokens: summarizeTokens(okRuns),
			});
		}
	}

	// Deterministic run-everything breakdown (`would_run` vs gate `run` vs raw model, `ok` runs only).
	const deterministicRows: DeterministicScenarioRow[] = [];
	const detRuns = runs.filter((run) => run.deterministicRunEverything);
	const detGroups = new Map<string, SingleRunRecord[]>();

	for (const run of detRuns) {
		const key = `${run.scenarioId}|${run.promptMode}|${run.rigor}`;
		const list = detGroups.get(key) ?? [];
		list.push(run);
		detGroups.set(key, list);
	}

	for (const group of detGroups.values()) {
		const first = group[0];

		if (!first) {
			continue;
		}

		const okGroup = group.filter((run) => run.runStatus === "ok");

		for (const job of MODEL_GOVERNED_JOBS) {
			const sample = okGroup[0]?.jobs[job].modelReason ?? "(no ok run)";
			deterministicRows.push({
				scenarioId: first.scenarioId,
				scenarioTitle: first.scenarioTitle,
				promptMode: first.promptMode,
				rigor: first.rigor,
				job,
				expected: first.jobs[job].expected,
				okRepetitions: okGroup.length,
				attemptedRepetitions: group.length,
				gateRuns: okGroup.filter((run) => run.jobs[job].gateRun === true).length,
				wouldRunCount: okGroup.filter((run) => run.jobs[job].gateWouldRun === true).length,
				modelRunCount: okGroup.filter((run) => run.jobs[job].modelVerdict === true).length,
				sampleModelReason: sample,
			});
		}
	}

	// Names-only vs names-plus-diffs comparison per rigor.
	const modeComparison: ModeComparisonRow[] = [];

	for (const rigor of RIGOR_LEVELS) {
		const namesOnly = cellMetrics.find(
			(metric) => metric.promptMode === "names-only" && metric.rigor === rigor,
		);
		const withDiffs = cellMetrics.find(
			(metric) => metric.promptMode === "names-plus-diffs" && metric.rigor === rigor,
		);

		if (!namesOnly || !withDiffs) {
			continue;
		}

		const namesOnlyModelFn = namesOnly.okRuns > 0 ? namesOnly.modelFalseNegatives : null;
		const diffsModelFn = withDiffs.okRuns > 0 ? withDiffs.modelFalseNegatives : null;
		const namesOnlyModelFp = namesOnly.okRuns > 0 ? namesOnly.modelFalsePositives : null;
		const diffsModelFp = withDiffs.okRuns > 0 ? withDiffs.modelFalsePositives : null;
		const namesOnlyGateFn = namesOnly.gateMustRunChecks > 0 ? namesOnly.gateFalseNegatives : null;
		const diffsGateFn = withDiffs.gateMustRunChecks > 0 ? withDiffs.gateFalseNegatives : null;

		modeComparison.push({
			rigor,
			namesOnlyOkRuns: namesOnly.okRuns,
			diffsOkRuns: withDiffs.okRuns,
			namesOnlyModelFn,
			diffsModelFn,
			modelFnDelta:
				namesOnlyModelFn !== null && diffsModelFn !== null ? diffsModelFn - namesOnlyModelFn : null,
			namesOnlyModelFp,
			diffsModelFp,
			modelFpDelta:
				namesOnlyModelFp !== null && diffsModelFp !== null ? diffsModelFp - namesOnlyModelFp : null,
			namesOnlyGateFn,
			diffsGateFn,
			gateFnDelta:
				namesOnlyGateFn !== null && diffsGateFn !== null ? diffsGateFn - namesOnlyGateFn : null,
			namesOnlyAgreementRate: namesOnly.repetitionJobAgreementRate,
			diffsAgreementRate: withDiffs.repetitionJobAgreementRate,
			namesOnlyMeanTokens: namesOnly.tokens.meanTotalTokens,
			diffsMeanTokens: withDiffs.tokens.meanTotalTokens,
			namesOnlyMeanLatencyMs: namesOnly.latency.meanMs,
			diffsMeanLatencyMs: withDiffs.latency.meanMs,
		});
	}

	const upstreamProviderCounts = new Map<string, number>();
	let requestsWithCost = 0;
	let totalCostUsd = 0;

	for (const run of runs) {
		const routed = run.upstreamProvider?.trim();
		if (routed && routed.length > 0) {
			upstreamProviderCounts.set(routed, (upstreamProviderCounts.get(routed) ?? 0) + 1);
		}
		const cost = run.usage?.cost;
		if (typeof cost === "number" && Number.isFinite(cost)) {
			requestsWithCost += 1;
			totalCostUsd += cost;
		}
	}

	const upstreamProviders: Record<string, number> = {};
	for (const [name, count] of [...upstreamProviderCounts.entries()].toSorted(
		(a, b) => b[1] - a[1] || a[0].localeCompare(b[0]),
	)) {
		upstreamProviders[name] = count;
	}

	return {
		totalRuns: runs.length,
		coverage,
		upstreamProviders,
		usageCost: {
			requestsWithCost,
			totalCostUsd: requestsWithCost > 0 ? totalCostUsd : null,
		},
		cellMetrics,
		modelFalseNegatives,
		gateFalseNegatives,
		missingVerdicts,
		deterministicRows,
		modeComparison,
	};
}
