import {
	JOB_IDS,
	PROMPT_MODES,
	RIGOR_LEVELS,
	type Expectation,
	type JobEvalOutcome,
	type JobId,
	type PromptMode,
	type RigorLevel,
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
	scenarioId: string;
	scenarioTitle: string;
	deterministicRunEverything: boolean;
	rigor: RigorLevel;
	promptMode: PromptMode;
	repetition: number;
	job: JobId;
	modelReason: string;
	gateRun: boolean;
	gateWouldRun: boolean;
	gateReason: string;
}

export interface LatencySummary {
	count: number;
	meanMs: number;
	p50Ms: number;
	p95Ms: number;
	minMs: number;
	maxMs: number;
}

export interface TokenSummary {
	requestsWithUsage: number;
	promptTokens: number;
	completionTokens: number;
	totalTokens: number;
	meanTotalTokens: number;
}

export interface CellMetrics {
	promptMode: PromptMode;
	rigor: RigorLevel;
	runs: number;
	mustRunChecks: number;
	mustSkipChecks: number;
	modelFalseNegatives: number;
	modelFalseNegativeRate: number;
	modelFalsePositives: number;
	modelFalsePositiveRate: number;
	modelMissingVerdicts: number;
	gateMustRunChecks: number;
	gateMustSkipChecks: number;
	gateFalseNegatives: number;
	gateFalseNegativeRate: number;
	gateFalsePositives: number;
	gateFalsePositiveRate: number;
	lintRawModelSkipCount: number;
	repetitionJobPairs: number;
	repetitionJobAgreed: number;
	repetitionJobAgreementRate: number;
	repetitionScenarioGroups: number;
	repetitionScenarioAgreed: number;
	repetitionScenarioAgreementRate: number;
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
	gateRuns: number;
	wouldRunCount: number;
	modelRunCount: number;
	repetitions: number;
	sampleModelReason: string;
}

export interface ModeComparisonRow {
	rigor: RigorLevel;
	namesOnlyModelFn: number;
	diffsModelFn: number;
	modelFnDelta: number;
	namesOnlyModelFp: number;
	diffsModelFp: number;
	modelFpDelta: number;
	namesOnlyGateFn: number;
	diffsGateFn: number;
	gateFnDelta: number;
	namesOnlyAgreementRate: number;
	diffsAgreementRate: number;
	namesOnlyMeanTokens: number;
	diffsMeanTokens: number;
	namesOnlyMeanLatencyMs: number;
	diffsMeanLatencyMs: number;
}

export interface EvalSummary {
	totalRuns: number;
	cellMetrics: CellMetrics[];
	modelFalseNegatives: FalseNegativeEntry[];
	gateFalseNegatives: FalseNegativeEntry[];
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
		const gateRun = cliJob?.run ?? false;
		const gateWouldRun = cliJob?.wouldRun ?? false;
		const gateReason = cliJob?.reason ?? "missing from CLI output";
		const unconditional = cliJob?.unconditional ?? false;

		const raw = rawModelVerdicts?.[job] ?? null;
		const modelVerdict = raw ? raw.run : null;
		const modelReason = raw ? raw.reason : null;
		const modelStatus =
			modelVerdict === null ? "missing" : classifyBooleanOutcome(expected, modelVerdict);
		const gateStatus = classifyBooleanOutcome(expected, gateRun);
		const wouldRunStatus = classifyBooleanOutcome(expected, gateWouldRun);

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

function summarizeLatency(values: number[]): LatencySummary {
	if (values.length === 0) {
		return { count: 0, meanMs: 0, p50Ms: 0, p95Ms: 0, minMs: 0, maxMs: 0 };
	}

	const sorted = [...values].toSorted((a, b) => a - b);
	const sum = sorted.reduce((acc, value) => acc + value, 0);
	const p50Index = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * 0.5));
	const p95Index = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * 0.95));

	return {
		count: sorted.length,
		meanMs: Math.round(sum / sorted.length),
		p50Ms: sorted[p50Index] ?? 0,
		p95Ms: sorted[p95Index] ?? 0,
		minMs: sorted[0] ?? 0,
		maxMs: sorted[sorted.length - 1] ?? 0,
	};
}

function summarizeTokens(runs: SingleRunRecord[]): TokenSummary {
	let requestsWithUsage = 0;
	let promptTokens = 0;
	let completionTokens = 0;
	let totalTokens = 0;

	for (const run of runs) {
		if (!run.usage) {
			continue;
		}

		requestsWithUsage += 1;
		promptTokens += run.usage.promptTokens;
		completionTokens += run.usage.completionTokens;
		totalTokens += run.usage.totalTokens;
	}

	return {
		requestsWithUsage,
		promptTokens,
		completionTokens,
		totalTokens,
		meanTotalTokens: requestsWithUsage > 0 ? Math.round(totalTokens / requestsWithUsage) : 0,
	};
}

export function summarizeEvalRuns(runs: SingleRunRecord[]): EvalSummary {
	const cellMetrics: CellMetrics[] = [];
	const modelFalseNegatives: FalseNegativeEntry[] = [];
	const gateFalseNegatives: FalseNegativeEntry[] = [];

	for (const promptMode of PROMPT_MODES) {
		for (const rigor of RIGOR_LEVELS) {
			const cellRuns = runs.filter((run) => run.promptMode === promptMode && run.rigor === rigor);

			if (cellRuns.length === 0) {
				continue;
			}

			let mustRunChecks = 0;
			let mustSkipChecks = 0;
			let modelFn = 0;
			let modelFp = 0;
			let modelMissing = 0;

			let gateMustRunChecks = 0;
			let gateMustSkipChecks = 0;
			let gateFn = 0;
			let gateFp = 0;
			let lintRawModelSkipCount = 0;

			const latencies: number[] = [];

			for (const run of cellRuns) {
				if (run.providerLatencyMs !== null) {
					latencies.push(run.providerLatencyMs);
				}

				if (run.jobs.lint.modelVerdict === false) {
					lintRawModelSkipCount += 1;
				}

				// Raw model scoring covers the 5 model-governed jobs (`lint` is bypassed by `always = true`).
				for (const job of MODEL_GOVERNED_JOBS) {
					const outcome = run.jobs[job];

					if (outcome.expected === "must-run") {
						mustRunChecks += 1;
					} else if (outcome.expected === "must-skip") {
						mustSkipChecks += 1;
					}

					if (outcome.modelStatus === "missing") {
						modelMissing += 1;
					} else if (outcome.modelStatus === "false-negative") {
						modelFn += 1;
						modelFalseNegatives.push({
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

				// Gate scoring covers all 6 jobs on non-deterministic scenarios.
				// Deterministic run-everything scenarios are reported separately via `would_run`.
				if (!run.deterministicRunEverything) {
					for (const job of JOB_IDS) {
						const outcome = run.jobs[job];

						if (outcome.expected === "must-run") {
							gateMustRunChecks += 1;
						} else if (outcome.expected === "must-skip") {
							gateMustSkipChecks += 1;
						}

						if (outcome.gateStatus === "false-negative") {
							gateFn += 1;
							gateFalseNegatives.push({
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

			// Agreement across repetitions per scenario.
			const byScenario = new Map<string, SingleRunRecord[]>();
			for (const run of cellRuns) {
				const list = byScenario.get(run.scenarioId) ?? [];
				list.push(run);
				byScenario.set(run.scenarioId, list);
			}

			let repetitionJobPairs = 0;
			let repetitionJobAgreed = 0;
			let repetitionScenarioGroups = 0;
			let repetitionScenarioAgreed = 0;

			for (const scenarioRuns of byScenario.values()) {
				if (scenarioRuns.length < 2) {
					continue;
				}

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
				runs: cellRuns.length,
				mustRunChecks,
				mustSkipChecks,
				modelFalseNegatives: modelFn,
				modelFalseNegativeRate: mustRunChecks > 0 ? modelFn / mustRunChecks : 0,
				modelFalsePositives: modelFp,
				modelFalsePositiveRate: mustSkipChecks > 0 ? modelFp / mustSkipChecks : 0,
				modelMissingVerdicts: modelMissing,
				gateMustRunChecks,
				gateMustSkipChecks,
				gateFalseNegatives: gateFn,
				gateFalseNegativeRate: gateMustRunChecks > 0 ? gateFn / gateMustRunChecks : 0,
				gateFalsePositives: gateFp,
				gateFalsePositiveRate: gateMustSkipChecks > 0 ? gateFp / gateMustSkipChecks : 0,
				lintRawModelSkipCount,
				repetitionJobPairs,
				repetitionJobAgreed,
				repetitionJobAgreementRate:
					repetitionJobPairs > 0 ? repetitionJobAgreed / repetitionJobPairs : 1,
				repetitionScenarioGroups,
				repetitionScenarioAgreed,
				repetitionScenarioAgreementRate:
					repetitionScenarioGroups > 0 ? repetitionScenarioAgreed / repetitionScenarioGroups : 1,
				latency: summarizeLatency(latencies),
				tokens: summarizeTokens(cellRuns),
			});
		}
	}

	// Deterministic run-everything breakdown (`would_run` vs gate `run` vs raw model).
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

		for (const job of MODEL_GOVERNED_JOBS) {
			deterministicRows.push({
				scenarioId: first.scenarioId,
				scenarioTitle: first.scenarioTitle,
				promptMode: first.promptMode,
				rigor: first.rigor,
				job,
				expected: first.jobs[job].expected,
				gateRuns: group.filter((run) => run.jobs[job].gateRun).length,
				wouldRunCount: group.filter((run) => run.jobs[job].gateWouldRun).length,
				modelRunCount: group.filter((run) => run.jobs[job].modelVerdict === true).length,
				repetitions: group.length,
				sampleModelReason: first.jobs[job].modelReason ?? "(no model verdict)",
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

		modeComparison.push({
			rigor,
			namesOnlyModelFn: namesOnly.modelFalseNegatives,
			diffsModelFn: withDiffs.modelFalseNegatives,
			modelFnDelta: withDiffs.modelFalseNegatives - namesOnly.modelFalseNegatives,
			namesOnlyModelFp: namesOnly.modelFalsePositives,
			diffsModelFp: withDiffs.modelFalsePositives,
			modelFpDelta: withDiffs.modelFalsePositives - namesOnly.modelFalsePositives,
			namesOnlyGateFn: namesOnly.gateFalseNegatives,
			diffsGateFn: withDiffs.gateFalseNegatives,
			gateFnDelta: withDiffs.gateFalseNegatives - namesOnly.gateFalseNegatives,
			namesOnlyAgreementRate: namesOnly.repetitionJobAgreementRate,
			diffsAgreementRate: withDiffs.repetitionJobAgreementRate,
			namesOnlyMeanTokens: namesOnly.tokens.meanTotalTokens,
			diffsMeanTokens: withDiffs.tokens.meanTotalTokens,
			namesOnlyMeanLatencyMs: namesOnly.latency.meanMs,
			diffsMeanLatencyMs: withDiffs.latency.meanMs,
		});
	}

	return {
		totalRuns: runs.length,
		cellMetrics,
		modelFalseNegatives,
		gateFalseNegatives,
		deterministicRows,
		modeComparison,
	};
}
