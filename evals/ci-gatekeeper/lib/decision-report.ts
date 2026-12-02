import type {
	DecisionEvalSummary,
	DecisionModelSummary,
	DecisionReportMetadata,
	DecisionScoredRunRecord,
} from "./decision-types.ts";
import type { BaselineComparisonData } from "./report.ts";
import type { CellMetrics } from "./score.ts";
import { RIGOR_LEVELS, type PromptMode, type RigorLevel, type RunFailureKind } from "./types.ts";

function pctOrNa(rate: number | null): string {
	return rate === null ? "n/a" : `${(rate * 100).toFixed(1)}%`;
}

function numOrNa(value: number | null, digits = 3): string {
	return value === null ? "n/a" : value.toFixed(digits);
}

function ratioOrNa(numerator: number, denominator: number, okRuns: number): string {
	if (okRuns === 0 || denominator === 0) {
		return "n/a";
	}

	return `${numerator}/${denominator}`;
}

function deltaOrNa(value: number | null): string {
	if (value === null) {
		return "n/a";
	}

	return value > 0 ? `+${value}` : String(value);
}

function escapeCell(value: string): string {
	return value.replaceAll("|", "\\|").replaceAll("\n", " ");
}

function formatFailureKinds(kinds: Partial<Record<RunFailureKind, number>>): string {
	const entries = Object.entries(kinds);
	if (entries.length === 0) {
		return "none";
	}

	return entries
		.toSorted(([a], [b]) => a.localeCompare(b))
		.map(([kind, count]) => `${kind}=${String(count)}`)
		.join(", ");
}

function formatBillingSources(sources: Record<string, number>): string {
	const entries = Object.entries(sources);
	if (entries.length === 0) {
		return "none reported";
	}

	return entries
		.toSorted((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
		.map(([name, count]) => `\`${escapeCell(name)}\`=${String(count)}`)
		.join(", ");
}

function formatLatencyTriple(cell: CellMetrics | undefined): string {
	if (!cell || cell.latency.coveredOkRuns === 0) {
		return "n/a";
	}

	return `${String(cell.latency.p50Ms)} / ${String(cell.latency.p95Ms)} / ${String(cell.latency.meanMs)}`;
}

function renderModelSection(modelSummary: DecisionModelSummary, lines: string[]): void {
	const { model, evalSummary, cost, hardExtremes, repeatSpread } = modelSummary;

	lines.push(`## Model: \`${model}\``);
	lines.push("");
	lines.push(
		`- **Decision API calls:** total=${cost.totalCalls}, ok=${cost.okCalls}, input_tokens=${cost.inputTokens} (mean=${cost.meanInputTokens ?? "n/a"}), output_tokens=${cost.outputTokens}`,
	);
	lines.push(
		`- **Cost:** effective=$${cost.effectiveCostUsd.toFixed(6)} (reported \`usage.cost\`=$${cost.reportedCostUsd.toFixed(6)}, \`opencode.list_cost\`=$${cost.listCostUsd.toFixed(6)}${cost.allowanceUsd !== null ? `, \`opencode.allowance\`=$${cost.allowanceUsd.toFixed(6)}` : ""}); billing sources: ${formatBillingSources(cost.billingSources)}`,
	);
	lines.push(
		`- **Hard 0/1 share:** ${hardExtremes.exactHardCount}/${hardExtremes.validAnswers} (${pctOrNa(hardExtremes.exactHardRate)}) exact 0/1 (0=${hardExtremes.exactZeroCount}, 1=${hardExtremes.exactOneCount}); near-extreme (<=0.01 or >=0.99): ${hardExtremes.nearExtremeCount}/${hardExtremes.validAnswers} (${pctOrNa(hardExtremes.nearExtremeRate)})`,
	);
	lines.push(
		`- **Probability repeat spread across repetitions:** mean=${numOrNa(repeatSpread.meanSpread, 4)}, max=${numOrNa(repeatSpread.maxSpread, 4)} (non-zero spread in ${repeatSpread.nonZeroSpreadGroups}/${repeatSpread.groupsCovered} job groups)`,
	);
	lines.push("");

	lines.push(
		`### Headline metrics for \`${model}\` (untuned thresholds, real CLI gate, \`ok\` runs only)`,
	);
	lines.push("");
	lines.push(
		"| Prompt mode | Rigor | ok / attempted | Model FN | Model FN rate | Model FP | Model FP rate | Missing / invalid | CLI Gate FN | CLI Gate FN rate | CLI Gate FP | Rep agreement (job) | Rep agreement (scenario) | Latency p50 / p95 / mean ms |",
	);
	lines.push(
		"| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |",
	);

	for (const cell of evalSummary.cellMetrics) {
		const missingText =
			cell.okRuns === 0
				? "n/a"
				: `${cell.modelMissingVerdicts} (R:${cell.modelMissingMustRun}, S:${cell.modelMissingMustSkip})`;
		const jobAgree =
			cell.repetitionJobAgreementRate !== null
				? `${pctOrNa(cell.repetitionJobAgreementRate)} (${cell.repetitionJobAgreed}/${cell.repetitionJobPairs})`
				: "n/a";
		const scenAgree =
			cell.repetitionScenarioAgreementRate !== null
				? `${pctOrNa(cell.repetitionScenarioAgreementRate)} (${cell.repetitionScenarioAgreed}/${cell.repetitionScenarioGroups})`
				: "n/a";
		lines.push(
			`| \`${cell.promptMode}\` | \`${cell.rigor}\` | ${cell.okRuns}/${cell.attemptedRuns} | ${ratioOrNa(cell.modelFalseNegatives, cell.modelMustRunChecks, cell.okRuns)} | ${pctOrNa(cell.modelFalseNegativeRate)} | ${ratioOrNa(cell.modelFalsePositives, cell.modelMustSkipChecks, cell.okRuns)} | ${pctOrNa(cell.modelFalsePositiveRate)} | ${missingText} | ${ratioOrNa(cell.gateFalseNegatives, cell.gateMustRunChecks, cell.okRuns)} | ${pctOrNa(cell.gateFalseNegativeRate)} | ${ratioOrNa(cell.gateFalsePositives, cell.gateMustSkipChecks, cell.okRuns)} | ${jobAgree} | ${scenAgree} | ${formatLatencyTriple(cell)} |`,
		);
	}
	lines.push("");

	if (evalSummary.modeComparison.length > 0) {
		lines.push(
			`### Prompt context comparison for \`${model}\`: \`names-only\` vs \`names-plus-diffs\``,
		);
		lines.push("");
		lines.push(
			"| Rigor | ok runs (names -> diffs) | Model FN (names -> diffs, delta) | Model FP (names -> diffs, delta) | CLI Gate FN (names -> diffs, delta) | Job agreement (names -> diffs) | Mean latency ms (names -> diffs) |",
		);
		lines.push("| --- | --- | --- | --- | --- | --- | --- |");

		for (const row of evalSummary.modeComparison) {
			const fmtPair = (a: number | null, b: number | null, delta: number | null): string =>
				`${a === null ? "n/a" : String(a)} -> ${b === null ? "n/a" : String(b)} (${deltaOrNa(delta)})`;
			lines.push(
				`| \`${row.rigor}\` | ${row.namesOnlyOkRuns} -> ${row.diffsOkRuns} | ${fmtPair(row.namesOnlyModelFn, row.diffsModelFn, row.modelFnDelta)} | ${fmtPair(row.namesOnlyModelFp, row.diffsModelFp, row.modelFpDelta)} | ${fmtPair(row.namesOnlyGateFn, row.diffsGateFn, row.gateFnDelta)} | ${pctOrNa(row.namesOnlyAgreementRate)} -> ${pctOrNa(row.diffsAgreementRate)} | ${row.namesOnlyMeanLatencyMs === null ? "n/a" : String(row.namesOnlyMeanLatencyMs)} -> ${row.diffsMeanLatencyMs === null ? "n/a" : String(row.diffsMeanLatencyMs)} |`,
			);
		}
		lines.push("");
	}

	lines.push(
		`### Reliability / calibration table for \`${model}\` (\`either\` excluded, \`ok\` runs only)`,
	);
	lines.push("");
	lines.push(
		"> **Small-sample caveat:** Each rigor covers at most 20 scenarios (correlated across repetitions); per-bin counts are small and Brier/ECE numbers are indicative rather than statistically conclusive.",
	);
	lines.push("");
	lines.push(
		"| Prompt mode | Rigor | Labeled n | Brier | ECE | [0.0,0.1) n / pred / emp | [0.1,0.3) n / pred / emp | [0.3,0.5) n / pred / emp | [0.5,0.7) n / pred / emp | [0.7,0.9) n / pred / emp | [0.9,1.0] n / pred / emp |",
	);
	lines.push("| --- | --- | ---: | ---: | ---: | --- | --- | --- | --- | --- | --- |");

	for (const rel of modelSummary.reliability) {
		const binCells = rel.bins.map((bin) =>
			bin.count === 0
				? "0 / n/a / n/a"
				: `${bin.count} / ${numOrNa(bin.meanPredicted, 2)} / ${numOrNa(bin.empiricalRunRate, 2)}`,
		);
		lines.push(
			`| \`${rel.promptMode}\` | \`${rel.rigor}\` | ${rel.labeledCount} | ${numOrNa(rel.brierScore, 4)} | ${numOrNa(rel.ece, 4)} | ${binCells.join(" | ")} |`,
		);
	}
	lines.push("");

	lines.push(`### Probability spread per expected label for \`${model}\` (\`ok\` runs only)`);
	lines.push("");
	lines.push("| Prompt mode | Rigor | Expected | n | Min | p25 | Median | p75 | Max | Mean |");
	lines.push("| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
	for (const spread of modelSummary.labelSpreads) {
		lines.push(
			`| \`${spread.promptMode}\` | \`${spread.rigor}\` | \`${spread.expected}\` | ${spread.count} | ${numOrNa(spread.min, 3)} | ${numOrNa(spread.p25, 3)} | ${numOrNa(spread.median, 3)} | ${numOrNa(spread.p75, 3)} | ${numOrNa(spread.max, 3)} | ${numOrNa(spread.mean, 3)} |`,
		);
	}
	lines.push("");

	lines.push(
		`### Descriptive threshold sweep for \`${model}\` (sensitivity only — NOT used to pick thresholds)`,
	);
	lines.push("");
	lines.push(
		"> **Descriptive only:** The untuned thresholds (`lenient=0.70`, `balanced=0.50`, `strict=0.30`, `pedantic=0.05`) were fixed prior to any live run and are **not** tuned from this sweep.",
	);
	lines.push("");
	lines.push(
		"| Prompt mode | Rigor | Threshold (`p >= τ`) | Model FN | Model FN rate | Model FP | Model FP rate |",
	);
	lines.push("| --- | --- | ---: | ---: | ---: | ---: | ---: |");
	for (const row of modelSummary.thresholdSweep) {
		lines.push(
			`| \`${row.promptMode}\` | \`${row.rigor}\` | ${row.threshold.toFixed(2)} | ${row.falseNegatives}/${row.mustRunChecks} | ${pctOrNa(row.falseNegativeRate)} | ${row.falsePositives}/${row.mustSkipChecks} | ${pctOrNa(row.falsePositiveRate)} |`,
		);
	}
	lines.push("");

	lines.push(`### False negatives for \`${model}\` (\`ok\` runs, untuned thresholds)`);
	lines.push("");
	lines.push("#### Raw model false negatives (`must-run` below untuned threshold)");
	lines.push("");
	if (evalSummary.modelFalseNegatives.length === 0) {
		lines.push("None.");
	} else {
		lines.push(
			"| Prompt mode | Rigor | Scenario | Rep | Job | Gate ran? | `would_run`? | Model verdict note |",
		);
		lines.push("| --- | --- | --- | ---: | --- | --- | --- | --- |");
		for (const fn of evalSummary.modelFalseNegatives) {
			lines.push(
				`| \`${fn.promptMode}\` | \`${fn.rigor}\` | \`${fn.scenarioId}\` | ${fn.repetition} | \`${fn.job}\` | ${fn.gateRun === null ? "missing" : fn.gateRun ? "yes" : "no"} | ${fn.gateWouldRun === null ? "missing" : fn.gateWouldRun ? "yes" : "no"} | ${escapeCell(fn.modelReason)} |`,
			);
		}
	}
	lines.push("");

	lines.push(
		"#### Final CLI gate false negatives (`must-run` skipped by CLI gate on non-deterministic `ok` runs)",
	);
	lines.push("");
	if (evalSummary.gateFalseNegatives.length === 0) {
		lines.push("None.");
	} else {
		lines.push(
			"| Prompt mode | Rigor | Scenario | Rep | Job | Model verdict note | CLI gate reason |",
		);
		lines.push("| --- | --- | --- | ---: | --- | --- | --- |");
		for (const fn of evalSummary.gateFalseNegatives) {
			lines.push(
				`| \`${fn.promptMode}\` | \`${fn.rigor}\` | \`${fn.scenarioId}\` | ${fn.repetition} | \`${fn.job}\` | ${escapeCell(fn.modelReason)} | ${escapeCell(fn.gateReason)} |`,
			);
		}
	}
	lines.push("");

	if (modelSummary.invalidAnswers.length > 0) {
		lines.push(
			`### Missing or invalid \`noul\` answers for \`${model}\` (omitted from CLI mock reply)`,
		);
		lines.push("");
		lines.push("| Call ID | Prompt mode | Graph view | Scenario | Rep | Job | Defect |");
		lines.push("| --- | --- | --- | --- | ---: | --- | --- |");
		for (const entry of modelSummary.invalidAnswers) {
			lines.push(
				`| \`${escapeCell(entry.callId)}\` | \`${entry.promptMode}\` | \`${entry.graphView}\` | \`${entry.scenarioId}\` | ${entry.repetition} | \`${entry.job}\` | ${escapeCell(entry.reason)} |`,
			);
		}
		lines.push("");
	}

	if (modelSummary.extraAnswerCalls.length > 0) {
		lines.push(`### Extra unexpected answer IDs for \`${model}\``);
		lines.push("");
		for (const entry of modelSummary.extraAnswerCalls) {
			lines.push(
				`- \`${entry.callId}\` (${entry.promptMode}, \`${entry.scenarioId}\`, rep ${entry.repetition}): ${entry.extraAnswerIds.map((id) => `\`${id}\``).join(", ")}`,
			);
		}
		lines.push("");
	}
}

export function renderDecisionMarkdownReport(
	metadata: DecisionReportMetadata,
	summary: DecisionEvalSummary,
	runs: readonly DecisionScoredRunRecord[],
	baseline?: BaselineComparisonData | null,
): string {
	const lines: string[] = [];

	lines.push(
		metadata.partial
			? "# monochange CI gatekeeper decision-model evaluation report (PARTIAL)"
			: "# monochange CI gatekeeper decision-model evaluation report",
	);
	lines.push("");

	if (metadata.partial) {
		lines.push(
			`> **PARTIAL RESULTS:** Run stopped early (${metadata.partialReason ?? "unknown reason"}). Attempted ${metadata.attemptedDecisionRequests}/${metadata.plannedDecisionRequests} planned decision requests (${metadata.okDecisionRequests} ok, ${metadata.failedDecisionRequests} failed); scored ${metadata.okScoredRuns}/${metadata.attemptedScoredRuns} CLI-evaluated runs.`,
		);
		lines.push("");
	}

	lines.push("## Coverage & provenance");
	lines.push("");
	lines.push(`- **Mode:** \`${metadata.mode}\``);
	lines.push(`- **Endpoint:** \`${metadata.endpoint}\``);
	lines.push(`- **User-Agent:** \`${metadata.userAgent}\` (no \`x-opencode-session\` header sent)`);
	lines.push(`- **Models:** ${metadata.models.map((m) => `\`${m}\``).join(", ")}`);
	lines.push(
		`- **Untuned thresholds (single set for \`default = "run"\` and \`default = "skip"\`, tie \`p >= τ\` runs):** ${RIGOR_LEVELS.map((r) => `\`${r}=${metadata.untunedThresholds[r].toFixed(2)}\``).join(", ")}`,
	);
	lines.push(
		`- **Hard caps (checked before every request):** max requests=${metadata.maxRequestsCap}, max effective cost=$${metadata.maxCostUsdCap.toFixed(2)}`,
	);
	lines.push(
		`- **Decision API coverage:** planned=${metadata.plannedDecisionRequests}, attempted=${metadata.attemptedDecisionRequests}, ok=${metadata.okDecisionRequests}, failed=${metadata.failedDecisionRequests} (smoke calls=${metadata.smokes.length})`,
	);
	lines.push(
		`- **CLI-evaluated scored runs:** planned=${metadata.plannedScoredRuns}, attempted=${metadata.attemptedScoredRuns}, ok=${metadata.okScoredRuns}, provider-failed=${metadata.providerFailedScoredRuns}, cli-failed=${metadata.cliFailedScoredRuns}`,
	);
	lines.push(
		`- **Cumulative effective cost:** $${summary.totalEffectiveCostUsd.toFixed(6)} (sum of \`usage.cost\`, or \`opencode.list_cost\` when \`cost\` is 0 or missing)`,
	);
	lines.push(`- **Task A commit SHA (git merge-base):** \`${metadata.taskASha}\``);
	lines.push(`- **Eval branch HEAD SHA:** \`${metadata.branchSha}\``);
	lines.push(
		`- **CLI binary:** \`${metadata.cliPath}\` (\`${metadata.cliVersion}\`, sha256=\`${metadata.cliSha256}\`)`,
	);
	lines.push(`- **API key env var:** \`${metadata.apiKeyEnvName}\` (value never persisted)`);
	lines.push(
		`- **Scenario-graph views:** ${metadata.scenarioGraphViews} across ${metadata.scenarios.length} scenarios (separate \`pedantic\` graph view for: ${metadata.pedanticDiffScenarioIds.length > 0 ? metadata.pedanticDiffScenarioIds.map((id) => `\`${id}\``).join(", ") : "none"})`,
	);
	lines.push(`- **Rigor levels:** ${metadata.rigors.map((r) => `\`${r}\``).join(", ")}`);
	lines.push(`- **Prompt contexts:** ${metadata.promptModes.map((m) => `\`${m}\``).join(", ")}`);
	lines.push(`- **Repetitions:** ${metadata.repetitions}`);
	lines.push(`- **Started:** ${metadata.startedAt}`);
	lines.push(`- **Finished:** ${metadata.finishedAt}`);
	lines.push(
		"- **Gate execution:** Every gate decision was produced by the built `monochange` CLI binary fed thresholded verdicts via a local mock chat server (invalid/missing `noul` answers omitted so the CLI applies its own no-verdict fallback).",
	);
	lines.push(
		"- **Small-sample caveat:** Results cover 20 author-written scenarios (20–47 `must-run` and 32–53 `must-skip` checks per rigor before repetitions). Repetitions measure model stability on the same 20 scenarios, not independent samples.",
	);
	lines.push("");

	if (metadata.smokes.length > 0) {
		lines.push("## Direct smoke checks");
		lines.push("");
		lines.push(
			"| Model | Result | HTTP | Duration ms | Refund `noul` (conf) | Password-reset `noul` (conf) | Effective cost USD | Error |",
		);
		lines.push("| --- | --- | ---: | ---: | --- | --- | ---: | --- |");
		for (const smoke of metadata.smokes) {
			const refundText = `${numOrNa(smoke.refundNoul, 4)}${smoke.refundConfidence !== null ? ` (${smoke.refundConfidence.toFixed(3)})` : ""}`;
			const pwText = `${numOrNa(smoke.passwordResetNoul, 4)}${smoke.passwordResetConfidence !== null ? ` (${smoke.passwordResetConfidence.toFixed(3)})` : ""}`;
			lines.push(
				`| \`${smoke.model}\` | ${smoke.ok ? "PASS" : "FAIL"} | ${smoke.httpStatus === null ? "n/a" : String(smoke.httpStatus)} | ${smoke.durationMs} | ${refundText} | ${pwText} | ${smoke.effectiveCostUsd === null ? "n/a" : `$${smoke.effectiveCostUsd.toFixed(6)}`} | ${smoke.error ? escapeCell(smoke.error) : "none"} |`,
			);
		}
		lines.push("");
	}

	// Side-by-side summary table across models (+ optional DeepSeek baseline)
	lines.push("## Side-by-side summary (untuned thresholds, `ok` runs only)");
	lines.push("");
	lines.push(
		"| Arm / Model | Prompt mode | Rigor | ok / attempted | Model FN | Model FN rate | Model FP | Model FP rate | CLI Gate FN | CLI Gate FP | Latency p50 / mean ms |",
	);
	lines.push("| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |");

	const orderedCells: Array<{ promptMode: PromptMode; rigor: RigorLevel }> = [];
	for (const promptMode of metadata.promptModes) {
		for (const rigor of metadata.rigors) {
			orderedCells.push({ promptMode, rigor });
		}
	}

	for (const { promptMode, rigor } of orderedCells) {
		if (baseline) {
			const baseCell = baseline.summary.cellMetrics.find(
				(c) => c.promptMode === promptMode && c.rigor === rigor,
			);
			if (baseCell) {
				lines.push(
					`| \`${baseline.metadata.providerName}/${baseline.metadata.modelName}\` (baseline) | \`${promptMode}\` | \`${rigor}\` | ${baseCell.okRuns}/${baseCell.attemptedRuns} | ${ratioOrNa(baseCell.modelFalseNegatives, baseCell.modelMustRunChecks, baseCell.okRuns)} | ${pctOrNa(baseCell.modelFalseNegativeRate)} | ${ratioOrNa(baseCell.modelFalsePositives, baseCell.modelMustSkipChecks, baseCell.okRuns)} | ${pctOrNa(baseCell.modelFalsePositiveRate)} | ${ratioOrNa(baseCell.gateFalseNegatives, baseCell.gateMustRunChecks, baseCell.okRuns)} | ${ratioOrNa(baseCell.gateFalsePositives, baseCell.gateMustSkipChecks, baseCell.okRuns)} | ${baseCell.latency.coveredOkRuns > 0 ? `${String(baseCell.latency.p50Ms)} / ${String(baseCell.latency.meanMs)}` : "n/a"} |`,
				);
			}
		}

		for (const model of metadata.models) {
			const modelSummary = summary.models[model];
			const cell = modelSummary?.evalSummary.cellMetrics.find(
				(c) => c.promptMode === promptMode && c.rigor === rigor,
			);
			if (!cell) {
				continue;
			}
			lines.push(
				`| \`${model}\` | \`${promptMode}\` | \`${rigor}\` | ${cell.okRuns}/${cell.attemptedRuns} | ${ratioOrNa(cell.modelFalseNegatives, cell.modelMustRunChecks, cell.okRuns)} | ${pctOrNa(cell.modelFalseNegativeRate)} | ${ratioOrNa(cell.modelFalsePositives, cell.modelMustSkipChecks, cell.okRuns)} | ${pctOrNa(cell.modelFalsePositiveRate)} | ${ratioOrNa(cell.gateFalseNegatives, cell.gateMustRunChecks, cell.okRuns)} | ${ratioOrNa(cell.gateFalsePositives, cell.gateMustSkipChecks, cell.okRuns)} | ${cell.latency.coveredOkRuns > 0 ? `${String(cell.latency.p50Ms)} / ${String(cell.latency.meanMs)}` : "n/a"} |`,
			);
		}
	}
	lines.push("");

	lines.push("## Failed runs & CLI gate fallback summary");
	lines.push("");
	lines.push(
		"| Model | Prompt mode | Rigor | Attempted | ok | provider-failed | cli-failed | Failure kinds | Provider-failed CLI fallback: must-run skipped | Provider-failed CLI fallback: must-skip ran |",
	);
	lines.push("| --- | --- | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: |");
	for (const model of metadata.models) {
		const modelSummary = summary.models[model];
		if (!modelSummary) {
			continue;
		}
		for (const cell of modelSummary.evalSummary.cellMetrics) {
			const fb = cell.failureBreakdown;
			const fallbackSkipped =
				fb.providerFailedGateMustRunChecks > 0
					? `${fb.providerFailedGateMustRunSkipped}/${fb.providerFailedGateMustRunChecks}`
					: "n/a";
			const fallbackRan =
				fb.providerFailedGateMustSkipChecks > 0
					? `${fb.providerFailedGateMustSkipRan}/${fb.providerFailedGateMustSkipChecks}`
					: "n/a";
			lines.push(
				`| \`${model}\` | \`${cell.promptMode}\` | \`${cell.rigor}\` | ${fb.attemptedRuns} | ${fb.okRuns} | ${fb.providerFailedRuns} | ${fb.cliFailedRuns} | ${escapeCell(formatFailureKinds(fb.failureKinds))} | ${fallbackSkipped} | ${fallbackRan} |`,
			);
		}
	}
	lines.push("");

	for (const model of metadata.models) {
		const modelSummary = summary.models[model];
		if (modelSummary) {
			renderModelSection(modelSummary, lines);
		}
	}

	lines.push("## Raw records");
	lines.push("");
	lines.push(
		`Raw per-call and per-run records (${summary.totalDecisionCalls} decision calls, ${runs.length} CLI-evaluated runs) are written to the git-ignored \`decision-results.json\` and \`decision-results.jsonl\` files alongside this report (no raw JSON is embedded in this markdown report).`,
	);
	lines.push("");

	return `${lines.join("\n")}`;
}
