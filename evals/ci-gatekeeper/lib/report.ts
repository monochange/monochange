import { existsSync, readFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";

import { collectLocalUsernames, REPO_ROOT } from "./cli.ts";
import { summarizeEvalRuns, type CellMetrics, type EvalSummary } from "./score.ts";
import {
	JOB_IDS,
	type PromptMode,
	type RigorLevel,
	type RunFailureKind,
	type ScenarioDefinition,
	type SingleRunRecord,
	type SmokeResult,
} from "./types.ts";

export interface ReportMetadata {
	mode: "mock" | "live";
	partial: boolean;
	partialReason: string | null;
	startedAt: string;
	finishedAt: string;
	taskASha: string;
	branchSha: string;
	cliPath: string;
	cliVersion: string;
	cliSha256: string;
	apiKeyEnvName: string;
	modelName: string;
	providerName: string;
	plannedRequests: number;
	attemptedRequests: number;
	okRuns: number;
	providerFailedRuns: number;
	cliFailedRuns: number;
	repetitions: number;
	rigors: RigorLevel[];
	promptModes: PromptMode[];
	smoke: SmokeResult | null;
	scenarios: ScenarioDefinition[];
}

export interface RawEvalArtifact {
	metadata: Omit<ReportMetadata, "scenarios">;
	summary: EvalSummary;
	runs: SingleRunRecord[];
}

export interface BaselineComparisonData {
	metadata: Omit<ReportMetadata, "scenarios">;
	summary: EvalSummary;
}

export function loadBaselineArtifact(filePath: string): BaselineComparisonData {
	if (!existsSync(filePath)) {
		throw new Error(`--compare-results file does not exist: ${filePath}`);
	}

	let parsed: unknown;
	try {
		parsed = JSON.parse(readFileSync(filePath, "utf8")) as unknown;
	} catch (error) {
		const message = error instanceof Error ? error.message : String(error);
		throw new Error(`--compare-results failed to parse JSON: ${message}`, { cause: error });
	}

	if (!parsed || typeof parsed !== "object") {
		throw new Error("--compare-results file must contain a JSON object");
	}

	const record = parsed as Partial<RawEvalArtifact>;
	if (
		!record.metadata ||
		typeof record.metadata.providerName !== "string" ||
		typeof record.metadata.modelName !== "string"
	) {
		throw new Error("--compare-results file is missing metadata.providerName / metadata.modelName");
	}

	if (Array.isArray(record.runs)) {
		const recomputed = summarizeEvalRuns(record.runs);
		return {
			metadata: record.metadata,
			summary: recomputed,
		};
	}

	if (!record.summary || !Array.isArray(record.summary.cellMetrics)) {
		throw new Error("--compare-results file is missing runs or summary.cellMetrics");
	}

	return {
		metadata: record.metadata,
		summary: {
			...record.summary,
			upstreamProviders: record.summary.upstreamProviders ?? {},
			usageCost: record.summary.usageCost ?? { requestsWithCost: 0, totalCostUsd: null },
		},
	};
}

function pctOrNa(rate: number | null): string {
	return rate === null ? "n/a" : `${(rate * 100).toFixed(1)}%`;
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

function escapeCell(value: string): string {
	return value.replaceAll("|", "\\|").replaceAll("\n", " ");
}

function formatUpstreamProviders(providers: Record<string, number> | undefined): string {
	const entries = Object.entries(providers ?? {});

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

function formatRatioPair(
	numerator: number | undefined,
	denominator: number | undefined,
	okRuns: number | undefined,
): string {
	if (numerator === undefined || denominator === undefined || okRuns === undefined) {
		return "n/a";
	}

	return ratioOrNa(numerator, denominator, okRuns);
}

function formatFallbackRatio(cell: CellMetrics | undefined): string {
	if (!cell || cell.failureBreakdown.providerFailedGateMustRunChecks === 0) {
		return "n/a";
	}

	return `${cell.failureBreakdown.providerFailedGateMustRunSkipped}/${cell.failureBreakdown.providerFailedGateMustRunChecks}`;
}

export function renderMarkdownReport(
	metadata: ReportMetadata,
	summary: EvalSummary,
	runs: SingleRunRecord[],
	baseline?: BaselineComparisonData | null,
): string {
	const lines: string[] = [];

	lines.push(
		metadata.partial
			? "# monochange CI gatekeeper evaluation report (PARTIAL)"
			: "# monochange CI gatekeeper evaluation report",
	);
	lines.push("");

	if (metadata.partial) {
		lines.push(
			`> **PARTIAL RESULTS:** Run stopped early (${metadata.partialReason ?? "unknown reason"}). Attempted ${metadata.attemptedRequests}/${metadata.plannedRequests} planned matrix requests (${metadata.okRuns} ok, ${metadata.providerFailedRuns} provider-failed, ${metadata.cliFailedRuns} cli-failed).`,
		);
		lines.push("");
	}

	lines.push("## Coverage & provenance");
	lines.push("");
	lines.push(`- **Mode:** \`${metadata.mode}\``);
	lines.push(`- **Provider / model:** \`${metadata.providerName}\` / \`${metadata.modelName}\``);
	lines.push(
		`- **Routed upstream providers:** ${formatUpstreamProviders(summary.upstreamProviders)}`,
	);
	if (summary.usageCost.requestsWithCost > 0 && summary.usageCost.totalCostUsd !== null) {
		lines.push(
			`- **Reported usage cost:** $${summary.usageCost.totalCostUsd.toFixed(6)} (${summary.usageCost.requestsWithCost} requests)`,
		);
	}
	lines.push(`- **Task A commit SHA (git merge-base):** \`${metadata.taskASha}\``);
	lines.push(`- **Eval branch HEAD SHA:** \`${metadata.branchSha}\``);
	lines.push(`- **CLI binary:** \`${metadata.cliPath}\``);
	lines.push(`- **CLI version:** \`${metadata.cliVersion}\``);
	lines.push(`- **CLI binary SHA-256:** \`${metadata.cliSha256}\``);
	lines.push(
		"- **Binary freshness check:** verifies binary mtime >= latest `crates/` commit (does not cryptographically prove build commit; use the SHA-256 above to identify the exact binary).",
	);
	lines.push(`- **API key env var:** \`${metadata.apiKeyEnvName}\` (value never persisted)`);
	lines.push(`- **Scenarios:** ${metadata.scenarios.length}`);
	lines.push(`- **Rigor levels:** ${metadata.rigors.map((r) => `\`${r}\``).join(", ")}`);
	lines.push(`- **Prompt contexts:** ${metadata.promptModes.map((m) => `\`${m}\``).join(", ")}`);
	lines.push(`- **Repetitions per cell:** ${metadata.repetitions}`);
	lines.push(
		`- **Run coverage:** planned=${metadata.plannedRequests}, attempted=${metadata.attemptedRequests}, ok=${metadata.okRuns}, provider-failed=${metadata.providerFailedRuns}, cli-failed=${metadata.cliFailedRuns}${metadata.smoke ? " (+ 1 direct smoke request)" : ""}`,
	);
	lines.push(`- **Failure kinds:** ${formatFailureKinds(summary.coverage.failureKinds)}`);
	lines.push(`- **Started:** ${metadata.startedAt}`);
	lines.push(`- **Finished:** ${metadata.finishedAt}`);
	lines.push(
		"- **Authorship note:** The fixture workspace, 20 scenarios, and per-rigor ground-truth expectations were written by the evaluation agent before running live requests, not by Ifiok.",
	);
	lines.push(
		"- **Snippet injection mechanism:** Implemented in the localhost evaluation proxy (Task A CLI code untouched). `names-only` forwards the CLI's exact request bytes byte-for-byte; `names-plus-diffs` appends PR title, PR description, and diff snippets to the user message while keeping the CLI's system prompt byte-identical.",
	);
	lines.push("");

	if (metadata.smoke) {
		lines.push("## Direct smoke check (preset URL, no `--api-url`)");
		lines.push("");
		lines.push(
			`- **Result:** ${metadata.smoke.ok ? "PASS" : "FAIL"} (exit ${metadata.smoke.exitCode}, ${metadata.smoke.durationMs} ms${metadata.smoke.httpStatus !== null ? `, HTTP ${metadata.smoke.httpStatus}` : ""})`,
		);
		if (metadata.smoke.error) {
			lines.push(`- **Error:** ${metadata.smoke.error}`);
		}
		lines.push("");
		lines.push("| Job | Run | Would run | Provider | Model | Real model verdict | Reason |");
		lines.push("| --- | --- | --- | --- | --- | --- | --- |");
		for (const job of metadata.smoke.jobs) {
			lines.push(
				`| \`${job.job}\` | ${job.run ? "yes" : "no"} | ${job.wouldRun ? "yes" : "no"} | \`${job.provider}\` | \`${job.model}\` | ${job.hasModelVerdict ? "yes" : "no"} | ${escapeCell(job.reason)} |`,
			);
		}
		lines.push("");
	}

	lines.push("## Headline metrics by prompt mode and rigor (`ok` runs only)");
	lines.push("");
	lines.push(
		"Headline model FN/FP, gate FN/FP, repetition agreement, latency, and token metrics cover `ok` runs only. Cells with zero `ok` runs (or zero denominator checks) print `n/a`. Raw model metrics score the 5 model-governed jobs (`unit`, `ios`, `android`, `desktop`, `docs-site`) where the model returned a verdict; omitted jobs are tracked separately as `missing verdict` and never counted as a correct skip. Gate metrics score all 6 jobs across non-deterministic `ok` runs.",
	);
	lines.push("");
	lines.push(
		"| Prompt mode | Rigor | ok / attempted | Model FN | Model FN rate | Model FP | Model FP rate | Missing verdicts | Gate FN | Gate FN rate | Gate FP | Rep agreement (job, ok runs) | Rep agreement (scenario, ok runs) | Latency p50 / p95 / mean ms (ok n) | Mean tokens (ok n) |",
	);
	lines.push(
		"| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- | --- |",
	);

	for (const cell of summary.cellMetrics) {
		const latencyText =
			cell.latency.coveredOkRuns > 0
				? `${String(cell.latency.p50Ms)} / ${String(cell.latency.p95Ms)} / ${String(cell.latency.meanMs)} (n=${cell.latency.coveredOkRuns})`
				: "n/a (n=0)";
		const tokenText =
			cell.tokens.requestsWithUsage > 0 && cell.tokens.meanTotalTokens !== null
				? `${cell.tokens.meanTotalTokens} (n=${cell.tokens.requestsWithUsage})`
				: `n/a (n=${cell.tokens.requestsWithUsage})`;
		const jobAgreeText =
			cell.repetitionJobAgreementRate !== null
				? `${pctOrNa(cell.repetitionJobAgreementRate)} (${cell.repetitionJobAgreed}/${cell.repetitionJobPairs}, n=${cell.repetitionOkRunsCovered})`
				: "n/a (n=0)";
		const scenAgreeText =
			cell.repetitionScenarioAgreementRate !== null
				? `${pctOrNa(cell.repetitionScenarioAgreementRate)} (${cell.repetitionScenarioAgreed}/${cell.repetitionScenarioGroups}, n=${cell.repetitionOkRunsCovered})`
				: "n/a (n=0)";
		const missingText =
			cell.okRuns === 0
				? "n/a"
				: `${cell.modelMissingVerdicts} (R:${cell.modelMissingMustRun}, S:${cell.modelMissingMustSkip})`;

		lines.push(
			`| \`${cell.promptMode}\` | \`${cell.rigor}\` | ${cell.okRuns}/${cell.attemptedRuns} | ${ratioOrNa(cell.modelFalseNegatives, cell.modelMustRunChecks, cell.okRuns)} | ${pctOrNa(cell.modelFalseNegativeRate)} | ${ratioOrNa(cell.modelFalsePositives, cell.modelMustSkipChecks, cell.okRuns)} | ${pctOrNa(cell.modelFalsePositiveRate)} | ${missingText} | ${ratioOrNa(cell.gateFalseNegatives, cell.gateMustRunChecks, cell.okRuns)} | ${pctOrNa(cell.gateFalseNegativeRate)} | ${ratioOrNa(cell.gateFalsePositives, cell.gateMustSkipChecks, cell.okRuns)} | ${jobAgreeText} | ${scenAgreeText} | ${latencyText} | ${tokenText} |`,
		);
	}
	lines.push("");

	lines.push("## Failed runs & gate fallback behavior");
	lines.push("");
	lines.push(
		"Failed runs are excluded from the headline rates above and reported here. For `provider-failed` runs on non-deterministic scenarios, the gate fallback columns show what the CLI actually decided without a model verdict (must-run jobs skipped and must-skip jobs run).",
	);
	lines.push("");
	lines.push(
		"| Prompt mode | Rigor | Attempted | ok | provider-failed | cli-failed | Failure kinds | Provider-failed gate fallback: must-run skipped | Provider-failed gate fallback: must-skip ran |",
	);
	lines.push("| --- | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: |");

	for (const cell of summary.cellMetrics) {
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
			`| \`${cell.promptMode}\` | \`${cell.rigor}\` | ${fb.attemptedRuns} | ${fb.okRuns} | ${fb.providerFailedRuns} | ${fb.cliFailedRuns} | ${escapeCell(formatFailureKinds(fb.failureKinds))} | ${fallbackSkipped} | ${fallbackRan} |`,
		);
	}
	lines.push("");

	if (summary.modeComparison.length > 0) {
		lines.push("## Prompt context comparison: `names-only` vs `names-plus-diffs` (`ok` runs only)");
		lines.push("");
		lines.push(
			"| Rigor | ok runs (names -> diffs) | Model FN (names -> diffs, delta) | Model FP (names -> diffs, delta) | Gate FN (names -> diffs, delta) | Job agreement (names -> diffs) | Mean tokens (names -> diffs) | Mean latency ms (names -> diffs) |",
		);
		lines.push("| --- | --- | --- | --- | --- | --- | --- | --- |");

		for (const row of summary.modeComparison) {
			const fmtPair = (a: number | null, b: number | null, delta: number | null): string =>
				`${a === null ? "n/a" : String(a)} -> ${b === null ? "n/a" : String(b)} (${deltaOrNa(delta)})`;
			lines.push(
				`| \`${row.rigor}\` | ${row.namesOnlyOkRuns} -> ${row.diffsOkRuns} | ${fmtPair(row.namesOnlyModelFn, row.diffsModelFn, row.modelFnDelta)} | ${fmtPair(row.namesOnlyModelFp, row.diffsModelFp, row.modelFpDelta)} | ${fmtPair(row.namesOnlyGateFn, row.diffsGateFn, row.gateFnDelta)} | ${pctOrNa(row.namesOnlyAgreementRate)} -> ${pctOrNa(row.diffsAgreementRate)} | ${row.namesOnlyMeanTokens === null ? "n/a" : String(row.namesOnlyMeanTokens)} -> ${row.diffsMeanTokens === null ? "n/a" : String(row.diffsMeanTokens)} | ${row.namesOnlyMeanLatencyMs === null ? "n/a" : String(row.namesOnlyMeanLatencyMs)} -> ${row.diffsMeanLatencyMs === null ? "n/a" : String(row.diffsMeanLatencyMs)} |`,
			);
		}
		lines.push("");
	}

	if (baseline) {
		const baseMap = new Map<string, CellMetrics>();
		for (const cell of baseline.summary.cellMetrics) {
			baseMap.set(`${cell.promptMode}|${cell.rigor}`, cell);
		}
		const currMap = new Map<string, CellMetrics>();
		for (const cell of summary.cellMetrics) {
			currMap.set(`${cell.promptMode}|${cell.rigor}`, cell);
		}
		const orderedKeys: Array<{ promptMode: PromptMode; rigor: RigorLevel; key: string }> = [];
		const seenKeys = new Set<string>();
		for (const cell of [...summary.cellMetrics, ...baseline.summary.cellMetrics]) {
			const key = `${cell.promptMode}|${cell.rigor}`;
			if (!seenKeys.has(key)) {
				seenKeys.add(key);
				orderedKeys.push({ promptMode: cell.promptMode, rigor: cell.rigor, key });
			}
		}

		lines.push("## Comparison with baseline run");
		lines.push("");
		lines.push(
			`- **Baseline:** \`${baseline.metadata.providerName}\` / \`${baseline.metadata.modelName}\` (taskA \`${baseline.metadata.taskASha.slice(0, 9)}\`, ok=${baseline.metadata.okRuns}/${baseline.metadata.attemptedRequests}, provider-failed=${baseline.metadata.providerFailedRuns}, cli-failed=${baseline.metadata.cliFailedRuns}, failure kinds: ${formatFailureKinds(baseline.summary.coverage.failureKinds)}, routed upstream: ${formatUpstreamProviders(baseline.summary.upstreamProviders)})`,
		);
		lines.push(
			`- **Current:** \`${metadata.providerName}\` / \`${metadata.modelName}\` (taskA \`${metadata.taskASha.slice(0, 9)}\`, ok=${metadata.okRuns}/${metadata.attemptedRequests}, provider-failed=${metadata.providerFailedRuns}, cli-failed=${metadata.cliFailedRuns}, failure kinds: ${formatFailureKinds(summary.coverage.failureKinds)}, routed upstream: ${formatUpstreamProviders(summary.upstreamProviders)})`,
		);
		lines.push("");

		lines.push("### Raw model FN/FP and latency by prompt mode and rigor (`ok` runs only)");
		lines.push("");
		lines.push(
			"| Prompt mode | Rigor | ok / attempted (base -> curr) | Model FN (base -> curr, delta) | Model FN rate (base -> curr) | Model FP (base -> curr, delta) | Model FP rate (base -> curr) | Latency p50 / p95 / mean ms (base -> curr) |",
		);
		lines.push("| --- | --- | --- | --- | --- | --- | --- | --- |");
		for (const { promptMode, rigor, key } of orderedKeys) {
			const base = baseMap.get(key);
			const curr = currMap.get(key);
			const baseOkText = base ? `${base.okRuns}/${base.attemptedRuns}` : "n/a";
			const currOkText = curr ? `${curr.okRuns}/${curr.attemptedRuns}` : "n/a";
			const baseFn = base && base.okRuns > 0 ? base.modelFalseNegatives : null;
			const currFn = curr && curr.okRuns > 0 ? curr.modelFalseNegatives : null;
			const fnDelta = baseFn !== null && currFn !== null ? currFn - baseFn : null;
			const baseFp = base && base.okRuns > 0 ? base.modelFalsePositives : null;
			const currFp = curr && curr.okRuns > 0 ? curr.modelFalsePositives : null;
			const fpDelta = baseFp !== null && currFp !== null ? currFp - baseFp : null;
			const fnPair = `${formatRatioPair(base?.modelFalseNegatives, base?.modelMustRunChecks, base?.okRuns)} -> ${formatRatioPair(curr?.modelFalseNegatives, curr?.modelMustRunChecks, curr?.okRuns)} (${deltaOrNa(fnDelta)})`;
			const fpPair = `${formatRatioPair(base?.modelFalsePositives, base?.modelMustSkipChecks, base?.okRuns)} -> ${formatRatioPair(curr?.modelFalsePositives, curr?.modelMustSkipChecks, curr?.okRuns)} (${deltaOrNa(fpDelta)})`;
			lines.push(
				`| \`${promptMode}\` | \`${rigor}\` | ${baseOkText} -> ${currOkText} | ${fnPair} | ${pctOrNa(base?.modelFalseNegativeRate ?? null)} -> ${pctOrNa(curr?.modelFalseNegativeRate ?? null)} | ${fpPair} | ${pctOrNa(base?.modelFalsePositiveRate ?? null)} -> ${pctOrNa(curr?.modelFalsePositiveRate ?? null)} | ${formatLatencyTriple(base)} -> ${formatLatencyTriple(curr)} |`,
			);
		}
		lines.push("");

		lines.push("### Failure kinds by prompt mode and rigor");
		lines.push("");
		lines.push(
			"| Prompt mode | Rigor | Attempted (base -> curr) | ok (base -> curr) | provider-failed (base -> curr) | Failure kinds (base) | Failure kinds (curr) |",
		);
		lines.push("| --- | --- | --- | --- | --- | --- | --- |");
		for (const { promptMode, rigor, key } of orderedKeys) {
			const base = baseMap.get(key);
			const curr = currMap.get(key);
			lines.push(
				`| \`${promptMode}\` | \`${rigor}\` | ${base ? String(base.attemptedRuns) : "n/a"} -> ${curr ? String(curr.attemptedRuns) : "n/a"} | ${base ? String(base.okRuns) : "n/a"} -> ${curr ? String(curr.okRuns) : "n/a"} | ${base ? String(base.providerFailedRuns) : "n/a"} -> ${curr ? String(curr.providerFailedRuns) : "n/a"} | ${base ? escapeCell(formatFailureKinds(base.failureBreakdown.failureKinds)) : "n/a"} | ${curr ? escapeCell(formatFailureKinds(curr.failureBreakdown.failureKinds)) : "n/a"} |`,
			);
		}
		lines.push("");

		lines.push("### Gate metrics by prompt mode and rigor (not comparable — gate rules changed)");
		lines.push("");
		lines.push(
			"> **Not comparable:** Gate decision rules changed between the baseline and current runs (for example, no-verdict fallback and unowned-file rules), so the gate metrics below reflect both model differences and rule changes and are not directly comparable.",
		);
		lines.push("");
		lines.push(
			"| Prompt mode | Rigor | ok / attempted (base -> curr) | Gate FN (base -> curr) | Gate FN rate (base -> curr) | Gate FP (base -> curr) | Provider-failed fallback must-run skipped (base -> curr) |",
		);
		lines.push("| --- | --- | --- | --- | --- | --- | --- |");
		for (const { promptMode, rigor, key } of orderedKeys) {
			const base = baseMap.get(key);
			const curr = currMap.get(key);
			const baseOkText = base ? `${base.okRuns}/${base.attemptedRuns}` : "n/a";
			const currOkText = curr ? `${curr.okRuns}/${curr.attemptedRuns}` : "n/a";
			lines.push(
				`| \`${promptMode}\` | \`${rigor}\` | ${baseOkText} -> ${currOkText} | ${formatRatioPair(base?.gateFalseNegatives, base?.gateMustRunChecks, base?.okRuns)} -> ${formatRatioPair(curr?.gateFalseNegatives, curr?.gateMustRunChecks, curr?.okRuns)} | ${pctOrNa(base?.gateFalseNegativeRate ?? null)} -> ${pctOrNa(curr?.gateFalseNegativeRate ?? null)} | ${formatRatioPair(base?.gateFalsePositives, base?.gateMustSkipChecks, base?.okRuns)} -> ${formatRatioPair(curr?.gateFalsePositives, curr?.gateMustSkipChecks, curr?.okRuns)} | ${formatFallbackRatio(base)} -> ${formatFallbackRatio(curr)} |`,
			);
		}
		lines.push("");
	}

	lines.push("## Every false negative (`ok` runs, critical metric)");
	lines.push("");
	lines.push("### Raw model false negatives (`must-run` skipped by model)");
	lines.push("");
	if (summary.modelFalseNegatives.length === 0) {
		lines.push("None.");
	} else {
		lines.push(
			"| Prompt mode | Rigor | Scenario | Rep | Job | Gate ran? | `would_run`? | Model reason |",
		);
		lines.push("| --- | --- | --- | ---: | --- | --- | --- | --- |");
		for (const fn of summary.modelFalseNegatives) {
			lines.push(
				`| \`${fn.promptMode}\` | \`${fn.rigor}\` | \`${fn.scenarioId}\` | ${fn.repetition} | \`${fn.job}\` | ${fn.gateRun === null ? "missing" : fn.gateRun ? "yes" : "no"} | ${fn.gateWouldRun === null ? "missing" : fn.gateWouldRun ? "yes" : "no"} | ${escapeCell(fn.modelReason)} |`,
			);
		}
	}
	lines.push("");

	lines.push(
		"### Final CLI gate false negatives (`must-run` skipped by gate on non-deterministic `ok` runs)",
	);
	lines.push("");
	if (summary.gateFalseNegatives.length === 0) {
		lines.push("None.");
	} else {
		lines.push("| Prompt mode | Rigor | Scenario | Rep | Job | Model reason | Gate reason |");
		lines.push("| --- | --- | --- | ---: | --- | --- | --- |");
		for (const fn of summary.gateFalseNegatives) {
			lines.push(
				`| \`${fn.promptMode}\` | \`${fn.rigor}\` | \`${fn.scenarioId}\` | ${fn.repetition} | \`${fn.job}\` | ${escapeCell(fn.modelReason)} | ${escapeCell(fn.gateReason)} |`,
			);
		}
	}
	lines.push("");

	if (summary.missingVerdicts.length > 0) {
		lines.push("## Missing verdicts in otherwise parsed `ok` responses");
		lines.push("");
		lines.push("| Prompt mode | Rigor | Scenario | Rep | Job | Expected | Gate ran? |");
		lines.push("| --- | --- | --- | ---: | --- | --- | --- |");
		for (const entry of summary.missingVerdicts) {
			lines.push(
				`| \`${entry.promptMode}\` | \`${entry.rigor}\` | \`${entry.scenarioId}\` | ${entry.repetition} | \`${entry.job}\` | \`${entry.expected}\` | ${entry.gateRun === null ? "missing" : entry.gateRun ? "yes" : "no"} |`,
			);
		}
		lines.push("");
	}

	if (summary.deterministicRows.length > 0) {
		lines.push("## Deterministic run-everything scenarios (`would_run` vs gate `run`, `ok` runs)");
		lines.push("");
		lines.push(
			"| Scenario | Prompt mode | Rigor | Job | Expected | ok / attempted | Gate `run` | `would_run` | Raw model `run` | Sample model reason |",
		);
		lines.push("| --- | --- | --- | --- | --- | ---: | ---: | ---: | ---: | --- |");
		for (const row of summary.deterministicRows) {
			const gateText = row.okRepetitions > 0 ? `${row.gateRuns}/${row.okRepetitions}` : "n/a";
			const wouldText = row.okRepetitions > 0 ? `${row.wouldRunCount}/${row.okRepetitions}` : "n/a";
			const modelText = row.okRepetitions > 0 ? `${row.modelRunCount}/${row.okRepetitions}` : "n/a";
			lines.push(
				`| \`${row.scenarioId}\` | \`${row.promptMode}\` | \`${row.rigor}\` | \`${row.job}\` | \`${row.expected}\` | ${row.okRepetitions}/${row.attemptedRepetitions} | ${gateText} | ${wouldText} | ${modelText} | ${escapeCell(row.sampleModelReason)} |`,
			);
		}
		lines.push("");
	}

	lines.push("## `lint` (`always = true`) prompt observation");
	lines.push("");
	lines.push(
		'The CLI includes `lint` in the prompt payload with `default = "run"` and `graph = "n"` (without indicating `always = true`), then discards the model\'s `lint` verdict under Rule 2. Raw model `skip` counts for `lint` across `ok` runs:',
	);
	lines.push("");
	for (const cell of summary.cellMetrics) {
		lines.push(
			cell.okRuns > 0
				? `- \`${cell.promptMode}\` / \`${cell.rigor}\`: raw model said \`skip\` for \`lint\` on ${cell.lintRawModelSkipCount}/${cell.okRuns} ok runs (gate always ran \`lint\`).`
				: `- \`${cell.promptMode}\` / \`${cell.rigor}\`: n/a (0 ok runs).`,
		);
	}
	lines.push("");

	lines.push("## Scenario expectations matrix");
	lines.push("");
	lines.push(
		"| Scenario | Files | Deterministic | Rigor | lint | unit | ios | android | desktop | docs-site |",
	);
	lines.push("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |");
	for (const scenario of metadata.scenarios) {
		const files = scenario.changedFiles.map((file) => `\`${file}\``).join(", ");
		for (const rigor of metadata.rigors) {
			const exp = scenario.expectations[rigor];
			const cells = JOB_IDS.map((job) => `\`${exp[job]}\``).join(" | ");
			lines.push(
				`| \`${scenario.id}\` | ${files} | ${scenario.deterministicRunEverything ? "yes" : "no"} | \`${rigor}\` | ${cells} |`,
			);
		}
	}
	lines.push("");

	lines.push("## Raw records");
	lines.push("");
	lines.push(
		`Raw per-scenario run records (${runs.length} runs) are written to the git-ignored \`results.json\` and \`results.jsonl\` files alongside this report.`,
	);
	lines.push("");

	return `${lines.join("\n")}`;
}

const LOCAL_PATH_LEAK_PATTERNS: readonly RegExp[] = [
	/\/Users\/[^\s"'`),;:]+/,
	/\/home\/[^\s"'`),;:]+/,
	/(?:\/private)?\/tmp\/[^\s"'`),;:]+/,
	/(?:\/private)?\/var\/folders\/[^\s"'`),;:]+/,
	/-(?:Users|home)-[A-Za-z0-9._-]+/,
];

export function assertNoSecretInFiles(
	filePaths: string[],
	secret: string | null | undefined,
): void {
	if (!secret || secret.length === 0) {
		return;
	}

	for (const filePath of filePaths) {
		const content = readFileSync(filePath, "utf8");

		if (content.includes(secret)) {
			throw new Error(`SECURITY VIOLATION: API key value found in written file: ${filePath}`);
		}
	}
}

export function assertSafeArtifactFiles(
	filePaths: string[],
	secret: string | null | undefined,
): void {
	assertNoSecretInFiles(filePaths, secret);

	const localRoots = [REPO_ROOT, homedir(), tmpdir().replace(/\/+$/, "")].filter(
		(root) => root.length > 1,
	);
	const usernames = collectLocalUsernames();

	for (const filePath of filePaths) {
		const content = readFileSync(filePath, "utf8");

		for (const root of localRoots) {
			if (content.includes(root)) {
				throw new Error(
					`PRIVACY VIOLATION: absolute local path found in written file: ${filePath}`,
				);
			}
		}

		for (const pattern of LOCAL_PATH_LEAK_PATTERNS) {
			if (pattern.test(content)) {
				throw new Error(
					`PRIVACY VIOLATION: local path pattern (${pattern.source}) found in written file: ${filePath}`,
				);
			}
		}

		for (const username of usernames) {
			if (content.includes(username)) {
				throw new Error(`PRIVACY VIOLATION: local username found in written file: ${filePath}`);
			}
		}
	}
}
