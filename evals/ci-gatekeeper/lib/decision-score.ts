import { extractEffectiveCostUsd } from "./decision-client.ts";
import type {
	DecisionCallRecord,
	DecisionCostSummary,
	DecisionEvalSummary,
	DecisionInvalidAnswerEntry,
	DecisionModelSummary,
	DecisionScoredRunRecord,
	HardExtremeStats,
	LabelSpreadRow,
	ProbabilityRepeatSpread,
	ReliabilityBinRow,
	ReliabilitySummary,
	ThresholdSweepRow,
} from "./decision-types.ts";
import { MODEL_GOVERNED_JOBS, summarizeEvalRuns } from "./score.ts";
import {
	PROMPT_MODES,
	RIGOR_LEVELS,
	type Expectation,
	type PromptMode,
	type RigorLevel,
} from "./types.ts";

export const DESCRIPTIVE_SWEEP_THRESHOLDS: readonly number[] = [
	0.05, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95,
];

interface BinSpec {
	label: string;
	lowerInclusive: number;
	upper: number;
	upperInclusive: boolean;
}

const RELIABILITY_BINS: readonly BinSpec[] = [
	{ label: "[0.0, 0.1)", lowerInclusive: 0.0, upper: 0.1, upperInclusive: false },
	{ label: "[0.1, 0.3)", lowerInclusive: 0.1, upper: 0.3, upperInclusive: false },
	{ label: "[0.3, 0.5)", lowerInclusive: 0.3, upper: 0.5, upperInclusive: false },
	{ label: "[0.5, 0.7)", lowerInclusive: 0.5, upper: 0.7, upperInclusive: false },
	{ label: "[0.7, 0.9)", lowerInclusive: 0.7, upper: 0.9, upperInclusive: false },
	{ label: "[0.9, 1.0]", lowerInclusive: 0.9, upper: 1.0, upperInclusive: true },
];

const EXPECTATION_ORDER: readonly Expectation[] = ["must-run", "must-skip", "either"];

function quantile(sorted: readonly number[], q: number): number | null {
	if (sorted.length === 0) {
		return null;
	}

	const index = Math.min(sorted.length - 1, Math.max(0, Math.floor((sorted.length - 1) * q)));
	return sorted[index] ?? null;
}

function round4(value: number): number {
	return Number(value.toFixed(4));
}

function summarizeCost(calls: readonly DecisionCallRecord[]): DecisionCostSummary {
	let okCalls = 0;
	let callsWithUsage = 0;
	let inputTokens = 0;
	let outputTokens = 0;
	let reportedCostUsd = 0;
	let listCostUsd = 0;
	let effectiveCostUsd = 0;
	let allowanceSum = 0;
	let hasAllowance = false;
	const billingSources: Record<string, number> = {};

	for (const call of calls) {
		if (call.status === "ok") {
			okCalls += 1;
		}

		const usage = call.usage;
		if (!usage) {
			continue;
		}

		callsWithUsage += 1;
		if (typeof usage.input_tokens === "number") {
			inputTokens += usage.input_tokens;
		}
		if (typeof usage.output_tokens === "number") {
			outputTokens += usage.output_tokens;
		}
		if (typeof usage.cost === "number") {
			reportedCostUsd += usage.cost;
		}
		if (typeof usage.opencode?.list_cost === "number") {
			listCostUsd += usage.opencode.list_cost;
		}
		const effective = call.effectiveCostUsd ?? extractEffectiveCostUsd(usage);
		if (effective !== null) {
			effectiveCostUsd += effective;
		}
		if (typeof usage.opencode?.allowance === "number") {
			hasAllowance = true;
			allowanceSum += usage.opencode.allowance;
		}
		if (usage.opencode?.billing_source) {
			const src = usage.opencode.billing_source;
			billingSources[src] = (billingSources[src] ?? 0) + 1;
		}
	}

	return {
		totalCalls: calls.length,
		okCalls,
		callsWithUsage,
		inputTokens,
		outputTokens,
		meanInputTokens: callsWithUsage > 0 ? Math.round(inputTokens / callsWithUsage) : null,
		reportedCostUsd: Number(reportedCostUsd.toFixed(8)),
		listCostUsd: Number(listCostUsd.toFixed(8)),
		effectiveCostUsd: Number(effectiveCostUsd.toFixed(8)),
		allowanceUsd: hasAllowance ? Number(allowanceSum.toFixed(8)) : null,
		billingSources,
	};
}

function summarizeHardExtremes(calls: readonly DecisionCallRecord[]): HardExtremeStats {
	let validAnswers = 0;
	let exactZeroCount = 0;
	let exactOneCount = 0;
	let nearExtremeCount = 0;

	for (const call of calls) {
		if (call.status !== "ok") {
			continue;
		}

		for (const job of MODEL_GOVERNED_JOBS) {
			const parsed = call.answers[job];
			if (!parsed || !parsed.valid || parsed.noul === null) {
				continue;
			}

			validAnswers += 1;
			if (parsed.noul === 0) {
				exactZeroCount += 1;
			} else if (parsed.noul === 1) {
				exactOneCount += 1;
			}
			if (parsed.noul <= 0.01 || parsed.noul >= 0.99) {
				nearExtremeCount += 1;
			}
		}
	}

	const exactHardCount = exactZeroCount + exactOneCount;

	return {
		validAnswers,
		exactZeroCount,
		exactOneCount,
		exactHardCount,
		exactHardRate: validAnswers > 0 ? exactHardCount / validAnswers : null,
		nearExtremeCount,
		nearExtremeRate: validAnswers > 0 ? nearExtremeCount / validAnswers : null,
	};
}

function summarizeProbabilityRepeatSpread(
	calls: readonly DecisionCallRecord[],
): ProbabilityRepeatSpread {
	const groups = new Map<string, number[]>();

	for (const call of calls) {
		if (call.status !== "ok") {
			continue;
		}

		for (const job of MODEL_GOVERNED_JOBS) {
			const parsed = call.answers[job];
			if (!parsed || !parsed.valid || parsed.noul === null) {
				continue;
			}

			const key = `${call.promptMode}|${call.graphView}|${call.scenarioId}|${job}`;
			const list = groups.get(key) ?? [];
			list.push(parsed.noul);
			groups.set(key, list);
		}
	}

	const spreads: number[] = [];
	let nonZeroSpreadGroups = 0;

	for (const values of groups.values()) {
		if (values.length < 2) {
			continue;
		}

		const min = Math.min(...values);
		const max = Math.max(...values);
		const spread = max - min;
		spreads.push(spread);
		if (spread > 1e-9) {
			nonZeroSpreadGroups += 1;
		}
	}

	if (spreads.length === 0) {
		return {
			groupsCovered: 0,
			meanSpread: null,
			maxSpread: null,
			nonZeroSpreadGroups: 0,
		};
	}

	const sum = spreads.reduce((acc, value) => acc + value, 0);

	return {
		groupsCovered: spreads.length,
		meanSpread: round4(sum / spreads.length),
		maxSpread: round4(Math.max(...spreads)),
		nonZeroSpreadGroups,
	};
}

function inBin(value: number, spec: BinSpec): boolean {
	if (value < spec.lowerInclusive) {
		return false;
	}

	return spec.upperInclusive ? value <= spec.upper : value < spec.upper;
}

function summarizeReliability(
	okRuns: readonly DecisionScoredRunRecord[],
	promptMode: PromptMode,
	rigor: RigorLevel,
): ReliabilitySummary {
	const labeledPairs: Array<{ p: number; y: 0 | 1 }> = [];

	for (const run of okRuns) {
		if (run.promptMode !== promptMode || run.rigor !== rigor) {
			continue;
		}

		for (const job of MODEL_GOVERNED_JOBS) {
			const outcome = run.jobs[job];
			const p = run.jobProbabilities[job];
			if (p === undefined || p === null) {
				continue;
			}

			// Exclude `either` from reliability/calibration calculations.
			if (outcome.expected === "either") {
				continue;
			}

			labeledPairs.push({ p, y: outcome.expected === "must-run" ? 1 : 0 });
		}
	}

	const bins: ReliabilityBinRow[] = RELIABILITY_BINS.map((spec) => {
		const members = labeledPairs.filter((pair) => inBin(pair.p, spec));
		if (members.length === 0) {
			return {
				label: spec.label,
				lowerInclusive: spec.lowerInclusive,
				upper: spec.upper,
				upperInclusive: spec.upperInclusive,
				count: 0,
				meanPredicted: null,
				empiricalRunRate: null,
			};
		}

		const meanPredicted = members.reduce((acc, m) => acc + m.p, 0) / members.length;
		const empiricalRunRate = members.reduce((acc, m) => acc + m.y, 0) / members.length;

		return {
			label: spec.label,
			lowerInclusive: spec.lowerInclusive,
			upper: spec.upper,
			upperInclusive: spec.upperInclusive,
			count: members.length,
			meanPredicted: round4(meanPredicted),
			empiricalRunRate: round4(empiricalRunRate),
		};
	});

	if (labeledPairs.length === 0) {
		return {
			promptMode,
			rigor,
			labeledCount: 0,
			brierScore: null,
			ece: null,
			bins,
		};
	}

	const brierScore =
		labeledPairs.reduce((acc, pair) => acc + (pair.p - pair.y) ** 2, 0) / labeledPairs.length;

	let ece = 0;
	for (const bin of bins) {
		if (bin.count > 0 && bin.meanPredicted !== null && bin.empiricalRunRate !== null) {
			ece += (bin.count / labeledPairs.length) * Math.abs(bin.meanPredicted - bin.empiricalRunRate);
		}
	}

	return {
		promptMode,
		rigor,
		labeledCount: labeledPairs.length,
		brierScore: round4(brierScore),
		ece: round4(ece),
		bins,
	};
}

function summarizeLabelSpreads(
	okRuns: readonly DecisionScoredRunRecord[],
	promptMode: PromptMode,
	rigor: RigorLevel,
): LabelSpreadRow[] {
	const buckets: Record<Expectation, number[]> = {
		"must-run": [],
		"must-skip": [],
		either: [],
	};

	for (const run of okRuns) {
		if (run.promptMode !== promptMode || run.rigor !== rigor) {
			continue;
		}

		for (const job of MODEL_GOVERNED_JOBS) {
			const p = run.jobProbabilities[job];
			if (p === undefined || p === null) {
				continue;
			}

			buckets[run.jobs[job].expected].push(p);
		}
	}

	return EXPECTATION_ORDER.map((expected) => {
		const sorted = buckets[expected].toSorted((a, b) => a - b);
		if (sorted.length === 0) {
			return {
				promptMode,
				rigor,
				expected,
				count: 0,
				min: null,
				p25: null,
				median: null,
				p75: null,
				max: null,
				mean: null,
			};
		}

		const mean = sorted.reduce((acc, v) => acc + v, 0) / sorted.length;
		return {
			promptMode,
			rigor,
			expected,
			count: sorted.length,
			min: round4(sorted[0] ?? 0),
			p25: round4(quantile(sorted, 0.25) ?? 0),
			median: round4(quantile(sorted, 0.5) ?? 0),
			p75: round4(quantile(sorted, 0.75) ?? 0),
			max: round4(sorted[sorted.length - 1] ?? 0),
			mean: round4(mean),
		};
	});
}

function summarizeThresholdSweep(
	okRuns: readonly DecisionScoredRunRecord[],
	promptMode: PromptMode,
	rigor: RigorLevel,
): ThresholdSweepRow[] {
	const cellRuns = okRuns.filter((run) => run.promptMode === promptMode && run.rigor === rigor);

	return DESCRIPTIVE_SWEEP_THRESHOLDS.map((threshold) => {
		let mustRunChecks = 0;
		let mustSkipChecks = 0;
		let falseNegatives = 0;
		let falsePositives = 0;

		for (const run of cellRuns) {
			for (const job of MODEL_GOVERNED_JOBS) {
				const p = run.jobProbabilities[job];
				if (p === undefined || p === null) {
					continue;
				}

				const expected = run.jobs[job].expected;
				const predictedRun = p >= threshold;

				if (expected === "must-run") {
					mustRunChecks += 1;
					if (!predictedRun) {
						falseNegatives += 1;
					}
				} else if (expected === "must-skip") {
					mustSkipChecks += 1;
					if (predictedRun) {
						falsePositives += 1;
					}
				}
			}
		}

		return {
			promptMode,
			rigor,
			threshold,
			mustRunChecks,
			mustSkipChecks,
			falseNegatives,
			falseNegativeRate: mustRunChecks > 0 ? falseNegatives / mustRunChecks : null,
			falsePositives,
			falsePositiveRate: mustSkipChecks > 0 ? falsePositives / mustSkipChecks : null,
		};
	});
}

export function summarizeDecisionEval(
	models: readonly string[],
	calls: readonly DecisionCallRecord[],
	runs: readonly DecisionScoredRunRecord[],
): DecisionEvalSummary {
	const perModel: Record<string, DecisionModelSummary> = {};
	let totalEffectiveCostUsd = 0;

	for (const model of models) {
		const modelCalls = calls.filter((call) => call.model === model);
		const modelRuns = runs.filter((run) => run.model === model);
		const okRuns = modelRuns.filter((run) => run.runStatus === "ok");
		const evalSummary = summarizeEvalRuns(modelRuns);
		const cost = summarizeCost(modelCalls);
		totalEffectiveCostUsd += cost.effectiveCostUsd;

		const reliability: ReliabilitySummary[] = [];
		const labelSpreads: LabelSpreadRow[] = [];
		const thresholdSweep: ThresholdSweepRow[] = [];

		for (const promptMode of PROMPT_MODES) {
			for (const rigor of RIGOR_LEVELS) {
				const hasCell = modelRuns.some(
					(run) => run.promptMode === promptMode && run.rigor === rigor,
				);
				if (!hasCell) {
					continue;
				}

				reliability.push(summarizeReliability(okRuns, promptMode, rigor));
				labelSpreads.push(...summarizeLabelSpreads(okRuns, promptMode, rigor));
				thresholdSweep.push(...summarizeThresholdSweep(okRuns, promptMode, rigor));
			}
		}

		const invalidAnswers: DecisionInvalidAnswerEntry[] = [];
		const extraAnswerCalls: DecisionModelSummary["extraAnswerCalls"] = [];

		for (const call of modelCalls) {
			if (call.status !== "ok") {
				continue;
			}

			for (const job of MODEL_GOVERNED_JOBS) {
				const parsed = call.answers[job];
				if (parsed && !parsed.valid) {
					invalidAnswers.push({
						callId: call.callId,
						model: call.model,
						scenarioId: call.scenarioId,
						graphView: call.graphView,
						promptMode: call.promptMode,
						repetition: call.repetition,
						job,
						reason: parsed.invalidReason ?? "invalid noul answer",
					});
				}
			}

			if (call.extraAnswerIds.length > 0) {
				extraAnswerCalls.push({
					callId: call.callId,
					scenarioId: call.scenarioId,
					promptMode: call.promptMode,
					repetition: call.repetition,
					extraAnswerIds: call.extraAnswerIds,
				});
			}
		}

		perModel[model] = {
			model,
			evalSummary,
			cost,
			hardExtremes: summarizeHardExtremes(modelCalls),
			repeatSpread: summarizeProbabilityRepeatSpread(modelCalls),
			reliability,
			labelSpreads,
			thresholdSweep,
			invalidAnswers,
			extraAnswerCalls,
		};
	}

	const okDecisionCalls = calls.filter((call) => call.status === "ok").length;
	const okScoredRuns = runs.filter((run) => run.runStatus === "ok").length;
	const providerFailedScoredRuns = runs.filter((run) => run.runStatus === "provider-failed").length;
	const cliFailedScoredRuns = runs.filter((run) => run.runStatus === "cli-failed").length;

	return {
		models: perModel,
		totalDecisionCalls: calls.length,
		okDecisionCalls,
		failedDecisionCalls: calls.length - okDecisionCalls,
		totalScoredRuns: runs.length,
		okScoredRuns,
		providerFailedScoredRuns,
		cliFailedScoredRuns,
		totalEffectiveCostUsd: Number(totalEffectiveCostUsd.toFixed(8)),
	};
}
