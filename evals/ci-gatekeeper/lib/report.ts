import { readFileSync } from "node:fs";

import type { EvalSummary } from "./score.ts";
import {
	JOB_IDS,
	type PromptMode,
	type RigorLevel,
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
	modelName: string;
	providerName: string;
	plannedRequests: number;
	completedRequests: number;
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

function pct(rate: number): string {
	return `${(rate * 100).toFixed(1)}%`;
}

function escapeCell(value: string): string {
	return value.replaceAll("|", "\\|").replaceAll("\n", " ");
}

export function renderMarkdownReport(
	metadata: ReportMetadata,
	summary: EvalSummary,
	runs: SingleRunRecord[],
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
			`> **PARTIAL RESULTS:** Run stopped early (${metadata.partialReason ?? "unknown reason"}). Completed ${metadata.completedRequests}/${metadata.plannedRequests} planned matrix requests.`,
		);
		lines.push("");
	}

	lines.push("## Provenance & setup");
	lines.push("");
	lines.push(`- **Mode:** \`${metadata.mode}\``);
	lines.push(`- **Provider / model:** \`${metadata.providerName}\` / \`${metadata.modelName}\``);
	lines.push(`- **Task A commit SHA tested:** \`${metadata.taskASha}\``);
	lines.push(`- **Eval branch HEAD SHA:** \`${metadata.branchSha}\``);
	lines.push(`- **CLI binary:** \`${metadata.cliPath}\``);
	lines.push(`- **Scenarios:** ${metadata.scenarios.length}`);
	lines.push(`- **Rigor levels:** ${metadata.rigors.map((r) => `\`${r}\``).join(", ")}`);
	lines.push(`- **Prompt contexts:** ${metadata.promptModes.map((m) => `\`${m}\``).join(", ")}`);
	lines.push(`- **Repetitions per cell:** ${metadata.repetitions}`);
	lines.push(
		`- **Raw matrix requests:** ${metadata.completedRequests} completed / ${metadata.plannedRequests} planned${metadata.smoke ? " (+ 1 direct smoke request)" : ""}`,
	);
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

	lines.push("## Headline metrics by prompt mode and rigor");
	lines.push("");
	lines.push(
		"Raw model metrics score the 5 model-governed jobs (`unit`, `ios`, `android`, `desktop`, `docs-site`); `lint` (`always = true`) is bypassed by the CLI and reported separately below. Gate metrics score all 6 jobs across the 18 non-deterministic scenarios; the 2 deterministic run-everything scenarios (`Cargo.lock`, `.github/workflows/ci.yml`) are reported separately with `would_run`.",
	);
	lines.push("");
	lines.push(
		"| Prompt mode | Rigor | Runs | Model FN | Model FN rate | Model FP | Model FP rate | Model missing | Gate FN | Gate FN rate | Gate FP | Rep agreement (job) | Rep agreement (scenario) | Latency p50 / p95 / mean (ms) | Mean tokens |",
	);
	lines.push(
		"| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: |",
	);

	for (const cell of summary.cellMetrics) {
		lines.push(
			`| \`${cell.promptMode}\` | \`${cell.rigor}\` | ${cell.runs} | ${cell.modelFalseNegatives}/${cell.mustRunChecks} | ${pct(cell.modelFalseNegativeRate)} | ${cell.modelFalsePositives}/${cell.mustSkipChecks} | ${pct(cell.modelFalsePositiveRate)} | ${cell.modelMissingVerdicts} | ${cell.gateFalseNegatives}/${cell.gateMustRunChecks} | ${pct(cell.gateFalseNegativeRate)} | ${cell.gateFalsePositives}/${cell.gateMustSkipChecks} | ${pct(cell.repetitionJobAgreementRate)} (${cell.repetitionJobAgreed}/${cell.repetitionJobPairs}) | ${pct(cell.repetitionScenarioAgreementRate)} (${cell.repetitionScenarioAgreed}/${cell.repetitionScenarioGroups}) | ${cell.latency.p50Ms} / ${cell.latency.p95Ms} / ${cell.latency.meanMs} | ${cell.tokens.requestsWithUsage > 0 ? cell.tokens.meanTotalTokens : "n/a"} |`,
		);
	}
	lines.push("");

	if (summary.modeComparison.length > 0) {
		lines.push("## Prompt context comparison: `names-only` vs `names-plus-diffs`");
		lines.push("");
		lines.push(
			"| Rigor | Model FN (names) | Model FN (diffs) | FN delta | Model FP (names) | Model FP (diffs) | FP delta | Gate FN (names) | Gate FN (diffs) | Job agreement (names -> diffs) | Mean tokens (names -> diffs) | Mean latency ms (names -> diffs) |",
		);
		lines.push("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |");

		for (const row of summary.modeComparison) {
			const fnDelta = row.modelFnDelta > 0 ? `+${row.modelFnDelta}` : String(row.modelFnDelta);
			const fpDelta = row.modelFpDelta > 0 ? `+${row.modelFpDelta}` : String(row.modelFpDelta);
			lines.push(
				`| \`${row.rigor}\` | ${row.namesOnlyModelFn} | ${row.diffsModelFn} | ${fnDelta} | ${row.namesOnlyModelFp} | ${row.diffsModelFp} | ${fpDelta} | ${row.namesOnlyGateFn} | ${row.diffsGateFn} | ${pct(row.namesOnlyAgreementRate)} -> ${pct(row.diffsAgreementRate)} | ${row.namesOnlyMeanTokens} -> ${row.diffsMeanTokens} | ${row.namesOnlyMeanLatencyMs} -> ${row.diffsMeanLatencyMs} |`,
			);
		}
		lines.push("");
	}

	lines.push("## Every false negative (critical metric)");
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
				`| \`${fn.promptMode}\` | \`${fn.rigor}\` | \`${fn.scenarioId}\` | ${fn.repetition} | \`${fn.job}\` | ${fn.gateRun ? "yes" : "no"} | ${fn.gateWouldRun ? "yes" : "no"} | ${escapeCell(fn.modelReason)} |`,
			);
		}
	}
	lines.push("");

	lines.push(
		"### Final CLI gate false negatives (`must-run` skipped by gate on non-deterministic scenarios)",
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

	if (summary.deterministicRows.length > 0) {
		lines.push("## Deterministic run-everything scenarios (`would_run` vs gate `run`)");
		lines.push("");
		lines.push(
			"| Scenario | Prompt mode | Rigor | Job | Expected | Gate `run` | `would_run` | Raw model `run` | Sample model reason |",
		);
		lines.push("| --- | --- | --- | --- | --- | ---: | ---: | ---: | --- |");
		for (const row of summary.deterministicRows) {
			lines.push(
				`| \`${row.scenarioId}\` | \`${row.promptMode}\` | \`${row.rigor}\` | \`${row.job}\` | \`${row.expected}\` | ${row.gateRuns}/${row.repetitions} | ${row.wouldRunCount}/${row.repetitions} | ${row.modelRunCount}/${row.repetitions} | ${escapeCell(row.sampleModelReason)} |`,
			);
		}
		lines.push("");
	}

	lines.push("## `lint` (`always = true`) prompt observation");
	lines.push("");
	lines.push(
		'The CLI includes `lint` in the prompt payload with `default = "run"` and `graph = "n"` (without indicating `always = true`), then discards the model\'s `lint` verdict under Rule 2. Raw model `skip` counts for `lint`:',
	);
	lines.push("");
	for (const cell of summary.cellMetrics) {
		lines.push(
			`- \`${cell.promptMode}\` / \`${cell.rigor}\`: raw model said \`skip\` for \`lint\` on ${cell.lintRawModelSkipCount}/${cell.runs} runs (gate always ran \`lint\`).`,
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

	lines.push("## Raw per-scenario JSON");
	lines.push("");
	lines.push("<details>");
	lines.push("<summary>Expand raw per-scenario run records (JSON)</summary>");
	lines.push("");
	lines.push("```json");
	lines.push(JSON.stringify(runs, null, "\t"));
	lines.push("```");
	lines.push("");
	lines.push("</details>");
	lines.push("");

	return `${lines.join("\n")}`;
}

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
