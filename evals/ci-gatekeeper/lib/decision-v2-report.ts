import { redactSecret, sanitizeLocalPaths } from "./cli.ts";
import type {
	V2CaptureSummary,
	V2EvalSummary,
	V2FrozenCandidateVector,
	V2RecordingFile,
	V2SweepResult,
	V2Thresholds,
} from "./decision-v2-types.ts";
import { RIGOR_LEVELS } from "./types.ts";

const POST_HOC_LABEL_CHANGES_SECTION: readonly string[] = [
	"## Post-hoc label changes",
	"",
	"The holdout half was unrecorded and unseen when the following post-hoc tune label change was made:",
	"",
	"| Date | Scenario | Job | Change | Observed tune `noul` | Reason |",
	"| --- | --- | --- | --- | --- | --- |",
	"| 2026-12-02 | `v2-08-desktop-menus-and-icon` (tune) | `unit` | `must-run` → `either` (lenient, balanced, strict, pedantic) | `gpt-6-luna-decision` `0.12`, `gemini-decision-1` `0.032` | Changed after the live tune recording showed both models and the graph skipping `unit`. `crates/desktop_host/src/lib.rs` embeds `desktop/menus.json` and `desktop/icons/app.svg` via `include_str!` under paths hidden from `unit` by the fixture ignore/path config, which cannot be derived from file names; the right fix belongs in repository config (remove compiled-in assets from `[ci.ignore]` or list them in the job's `paths`). |",
	"",
];

function fmtRate(count: number, denom: number): string {
	if (denom === 0) {
		return "0/0 (n/a)";
	}
	const pct = ((count / denom) * 100).toFixed(1);
	return `${String(count)}/${String(denom)} (${pct}%)`;
}

function fmtMs(value: number | null): string {
	return value === null ? "n/a" : `${String(value)} ms`;
}

function fmtThresholds(thresholds: V2Thresholds): string {
	return `lenient=${thresholds.lenient.toFixed(2)}, balanced=${thresholds.balanced.toFixed(2)}, strict=${thresholds.strict.toFixed(2)}, pedantic=${thresholds.pedantic.toFixed(2)}`;
}

function renderEvalTables(summary: V2EvalSummary): string[] {
	const lines: string[] = [];

	lines.push("## Per-model results by rigor", "");
	lines.push(
		"| Model | Rigor | Gate FN / must-run | Gate FP / must-skip | Raw Model FN / must-run | Raw Model FP / must-skip | Latency p50 / p95 |",
	);
	lines.push("| --- | --- | --- | --- | --- | --- | --- |");

	for (const model of summary.models) {
		const modelSummary = summary.perModel[model];
		if (!modelSummary) {
			continue;
		}
		const latencyText = `${fmtMs(modelSummary.latency.p50Ms)} / ${fmtMs(modelSummary.latency.p95Ms)} (n=${String(modelSummary.latency.samples)})`;

		for (const rigor of RIGOR_LEVELS) {
			const row = modelSummary.byRigor[rigor];
			lines.push(
				`| \`${model}\` | \`${rigor}\` | ${fmtRate(row.gateFn, row.gateMustRun)} | ${fmtRate(row.gateFp, row.gateMustSkip)} | ${fmtRate(row.modelFn, row.modelMustRun)} | ${fmtRate(row.modelFp, row.modelMustSkip)} | ${rigor === "lenient" ? latencyText : "—"} |`,
			);
		}
	}

	lines.push("");

	const hasCounterfactual = summary.models.some((model) =>
		RIGOR_LEVELS.some((rigor) => {
			const row = summary.perModel[model]?.byRigor[rigor];
			return row !== undefined && (row.wouldRunMustRun > 0 || row.wouldRunMustSkip > 0);
		}),
	);

	if (hasCounterfactual) {
		lines.push(
			"### Rule 1 counterfactual (`would_run`) metrics",
			"",
			"Real gate metrics above score `record.run` (forced `true` under Rule 1). This table tracks the model's counterfactual `would_run` predictions on Rule 1 scenarios separately.",
			"",
			"| Model | Rigor | Counterfactual FN / must-run | Counterfactual FP / must-skip |",
			"| --- | --- | --- | --- |",
		);
		for (const model of summary.models) {
			const modelSummary = summary.perModel[model];
			if (!modelSummary) {
				continue;
			}
			for (const rigor of RIGOR_LEVELS) {
				const row = modelSummary.byRigor[rigor];
				if (row.wouldRunMustRun === 0 && row.wouldRunMustSkip === 0) {
					continue;
				}
				lines.push(
					`| \`${model}\` | \`${rigor}\` | ${fmtRate(row.wouldRunFn, row.wouldRunMustRun)} | ${fmtRate(row.wouldRunFp, row.wouldRunMustSkip)} |`,
				);
			}
		}
		lines.push("");
	}

	const allMisses = summary.models.flatMap((model) => summary.perModel[model]?.misses ?? []);
	const gateFns = allMisses.filter((miss) => miss.kind === "gate-fn");
	const gateFps = allMisses.filter((miss) => miss.kind === "gate-fp");

	lines.push(`## Gate misses (${String(gateFns.length)} FN, ${String(gateFps.length)} FP)`, "");

	if (gateFns.length === 0) {
		lines.push("- Gate false negatives: **0**", "");
	} else {
		lines.push("### Gate false negatives", "");
		lines.push(
			"| Model | Scenario | Stratum | Rigor | Job | Rule 1 (unconditional) | `noul` | Gate reason |",
		);
		lines.push("| --- | --- | --- | --- | --- | --- | --- | --- |");
		for (const miss of gateFns) {
			lines.push(
				`| \`${miss.model}\` | \`${miss.scenarioId}\` | \`${miss.stratum}\` | \`${miss.rigor}\` | \`${miss.job}\` | ${miss.deterministicRunEverything ? "yes" : "no"} | ${miss.noul === null ? "missing" : miss.noul.toFixed(4)} | ${miss.gateReason.replaceAll("|", "\\|")} |`,
			);
		}
		lines.push("");
	}

	if (gateFps.length === 0) {
		lines.push("- Gate false positives: **0**", "");
	} else {
		lines.push("### Gate false positives", "");
		lines.push("| Model | Scenario | Stratum | Rigor | Job | Rule 1 (unconditional) | `noul` |");
		lines.push("| --- | --- | --- | --- | --- | --- | --- |");
		for (const miss of gateFps) {
			lines.push(
				`| \`${miss.model}\` | \`${miss.scenarioId}\` | \`${miss.stratum}\` | \`${miss.rigor}\` | \`${miss.job}\` | ${miss.deterministicRunEverything ? "yes" : "no"} | ${miss.noul === null ? "missing" : miss.noul.toFixed(4)} |`,
			);
		}
		lines.push("");
	}

	return lines;
}

export function renderHoldoutCaptureReport(options: {
	recording: V2RecordingFile;
	captureSummary: V2CaptureSummary;
	secretToRedact?: string;
}): string {
	const { recording, captureSummary } = options;
	const lines: string[] = [
		`# Decision-v2 Holdout ${recording.mode === "mock" ? "Mock " : ""}Capture Report (Completeness Only)`,
		"",
		"> **Blind holdout capture:** Labels, false negatives, and false positives are intentionally omitted during capture. Run `--evaluate-holdout` with a frozen candidate vector and its `--tune-recording` to score the held-out split.",
		"",
		`- **Mode:** \`${recording.mode}\``,
		`- **Split:** \`${recording.split}\` (${String(captureSummary.scenarioCount)} scenarios)`,
		`- **Split seed:** \`${recording.splitSeed}\``,
		`- **Manifest SHA-256:** \`${recording.manifestSha256}\``,
		`- **Models:** ${recording.models.map((m) => `\`${m}\``).join(", ")}`,
		`- **CLI:** \`${recording.cliVersion}\` (sha256 \`${recording.cliSha256.slice(0, 12)}\`, git \`${recording.gitSha.slice(0, 12)}\`)`,
		`- **Entries captured:** ${String(captureSummary.recordedEntries)} / ${String(captureSummary.expectedEntries)}`,
		`- **CLI reliability:** ${String(captureSummary.okRuns)} ok, ${String(captureSummary.failedRuns)} failed, ${String(captureSummary.non2xxCount)} non-2xx upstream response(s)`,
		`- **Upstream calls:** ${String(captureSummary.upstreamRequestCount)} (effective cost: $${captureSummary.totalEffectiveCostUsd.toFixed(6)})`,
		`- **Overall latency:** p50=${fmtMs(captureSummary.overallLatency.p50Ms)}, p95=${fmtMs(captureSummary.overallLatency.p95Ms)} (n=${String(captureSummary.overallLatency.samples)})`,
	];

	if (captureSummary.partial) {
		lines.push(`- **Status:** PARTIAL (${captureSummary.partialReason ?? "stopped early"})`);
	} else {
		lines.push("- **Status:** COMPLETE");
	}

	return sanitizeReport(lines.join("\n"), options.secretToRedact);
}

export function renderRecordOrMockReport(options: {
	recording: V2RecordingFile;
	summary: V2EvalSummary;
	secretToRedact?: string;
}): string {
	const { recording, summary } = options;
	const lines: string[] = [
		`# Decision-v2 ${recording.mode === "mock" ? "Mock Preflight" : "Recording"} Report (${recording.split})`,
		"",
		`- **Mode:** \`${recording.mode}\``,
		`- **Split:** \`${recording.split}\` (${String(summary.scenarioCount)} scenarios)`,
		`- **Split seed:** \`${recording.splitSeed}\``,
		`- **Manifest SHA-256:** \`${recording.manifestSha256}\``,
		`- **Models:** ${recording.models.map((m) => `\`${m}\``).join(", ")}`,
		`- **Thresholds evaluated:** ${fmtThresholds(summary.thresholds)}`,
		`- **CLI:** \`${recording.cliVersion}\` (sha256 \`${recording.cliSha256.slice(0, 12)}\`, git \`${recording.gitSha.slice(0, 12)}\`)`,
		`- **Upstream calls:** ${String(recording.upstreamRequestCount)} (entries stored: ${String(recording.entries.length)}, effective cost: $${recording.totalEffectiveCostUsd.toFixed(6)})`,
		`- **Overall latency:** p50=${fmtMs(summary.overallLatency.p50Ms)}, p95=${fmtMs(summary.overallLatency.p95Ms)} (n=${String(summary.overallLatency.samples)})`,
	];

	if (recording.partial) {
		lines.push(`- **Status:** PARTIAL (${recording.partialReason ?? "stopped early"})`);
	}

	lines.push("", ...renderEvalTables(summary));

	return sanitizeReport(lines.join("\n"), options.secretToRedact);
}

export function renderSweepReport(options: {
	recording: V2RecordingFile;
	sweep: V2SweepResult;
}): string {
	const { recording, sweep } = options;
	const vec = sweep.candidateVector;
	const lines: string[] = [
		"# Decision-v2 Tune Threshold Sweep Report",
		"",
		`- **Split:** \`tune\` (${String(sweep.verifiedTuneSummary.scenarioCount)} scenarios; held-out split untouched)`,
		`- **Split seed:** \`${vec.splitSeed}\``,
		`- **Manifest SHA-256:** \`${vec.manifestSha256}\``,
		`- **Models:** ${vec.models.map((m) => `\`${m}\``).join(", ")}`,
		`- **Selection rule:** highest threshold in \`0.05..0.95\` (step \`0.05\`) with 0 gate FN across both models, minus one \`0.05\` safety step, clamped monotonically downward from \`lenient\` (\`pedantic <= strict <= balanced <= lenient\`; never raises \`lenient\`).`,
		`- **CLI invocations during sweep + verification:** ${String(sweep.cliInvocationsForSweep)}`,
		`- **Source mode:** \`${vec.sourceMode}\` (recording mode: \`${recording.mode}\`)`,
		`- **Tune recording SHA-256:** \`${vec.tuneRecordingSha256}\``,
		`- **CLI SHA-256:** \`${vec.cliSha256}\``,
		"",
	];

	if (vec.edgeAtFloorRigors.length > 0) {
		lines.push(
			`> **WARNING (zero-FN edge at 0.05 floor):** Rigor(s) ${vec.edgeAtFloorRigors.map((r) => `\`${r}\``).join(", ")} hit a zero-FN edge of \`0.05\`. Clamping at \`0.05\` leaves no \`0.05\` safety margin below the zero-FN edge.`,
			"",
		);
	}

	if (vec.monotonicityConflicts.length > 0) {
		lines.push("### Monotonicity clamp notes", "");
		for (const conflict of vec.monotonicityConflicts) {
			lines.push(`- ${conflict}`);
		}
		lines.push("");
	}

	lines.push(
		"## Frozen candidate threshold vector",
		"",
		"| Rigor | Zero-FN edge | Edge minus 0.05 | Selected (monotonic) |",
		"| --- | --- | --- | --- |",
	);

	for (const rigor of RIGOR_LEVELS) {
		const edge = vec.zeroFnEdges[rigor];
		lines.push(
			`| \`${rigor}\` | ${edge === null ? "none" : edge.toFixed(2)} | ${vec.rawPickedBeforeMonotonic[rigor].toFixed(2)} | **${vec.thresholds[rigor].toFixed(2)}** |`,
		);
	}

	lines.push("", "## Per-rigor sweep curves (0.05 to 0.95)", "");

	for (const rigor of RIGOR_LEVELS) {
		lines.push(`### Rigor: \`${rigor}\``, "");
		const modelHeaders = vec.models.map((m) => `\`${m}\` FN/FP`).join(" | ");
		lines.push(
			`| Threshold | Combined Gate FN / must-run | Combined Gate FP / must-skip | Raw Model FN / must-run | Raw Model FP / must-skip | ${modelHeaders} |`,
		);
		lines.push(`| --- | --- | --- | --- | --- | ${vec.models.map(() => "---").join(" | ")} |`);

		for (const point of sweep.curves[rigor]) {
			const perModelCells = vec.models
				.map(
					(m) =>
						`${String(point.perModelGateFn[m] ?? 0)} / ${String(point.perModelGateFp[m] ?? 0)}`,
				)
				.join(" | ");
			lines.push(
				`| ${point.threshold.toFixed(2)} | ${fmtRate(point.gateFn, point.gateMustRun)} | ${fmtRate(point.gateFp, point.gateMustSkip)} | ${fmtRate(point.modelFn, point.modelMustRun)} | ${fmtRate(point.modelFp, point.modelMustSkip)} | ${perModelCells} |`,
			);
		}
		lines.push("");
	}

	lines.push(
		"## Full-CLI replay verification on tune split with frozen vector",
		"",
		...renderEvalTables(sweep.verifiedTuneSummary),
		...POST_HOC_LABEL_CHANGES_SECTION,
	);

	return sanitizeReport(lines.join("\n"));
}

export function renderHoldoutReport(options: {
	recording: V2RecordingFile;
	candidateVector: V2FrozenCandidateVector;
	summary: V2EvalSummary;
}): string {
	const { recording, candidateVector, summary } = options;
	const verdict = summary.hardBarPassed ? "PASS" : "FAIL";
	const lines: string[] = [`# Decision-v2 Held-Out Evaluation Report — ${verdict}`, ""];

	if (summary.reevaluation?.forced) {
		lines.push(
			`> **RE-EVALUATION (FORCED):** This holdout recording was already evaluated at \`${summary.reevaluation.priorEvaluatedAt}\` (forced re-evaluation #${String(summary.reevaluation.reevaluationCount)} via \`--force-reevaluate\`).`,
			"",
		);
	}

	lines.push(
		`- **Hard bar verdict:** **${verdict}** (requires 0 gate FN at \`balanced\`, \`strict\`, and \`pedantic\`, names-only, for both \`gpt-6-luna-decision\` and \`gemini-decision-1\`)`,
		`- **Split:** \`holdout\` (${String(summary.scenarioCount)} scenarios; one-shot evaluation, never used for tuning)`,
		`- **Split seed:** \`${recording.splitSeed}\``,
		`- **Manifest SHA-256:** \`${recording.manifestSha256}\``,
		`- **Frozen candidate vector:** ${fmtThresholds(candidateVector.thresholds)}`,
		`- **Source mode:** \`${candidateVector.sourceMode}\` (recording mode: \`${recording.mode}\`)`,
		`- **Tune recording SHA-256:** \`${candidateVector.tuneRecordingSha256}\``,
		`- **CLI SHA-256:** \`${candidateVector.cliSha256}\``,
		`- **Overall latency:** p50=${fmtMs(summary.overallLatency.p50Ms)}, p95=${fmtMs(summary.overallLatency.p95Ms)} (n=${String(summary.overallLatency.samples)})`,
		"",
	);

	if (!summary.hardBarPassed) {
		lines.push("## Hard bar failures", "");
		for (const failure of summary.hardBarFailures) {
			lines.push(`- ${failure}`);
		}
		lines.push("");
	}

	lines.push(...renderEvalTables(summary), ...POST_HOC_LABEL_CHANGES_SECTION);

	return sanitizeReport(lines.join("\n"));
}

function sanitizeReport(markdown: string, secretToRedact?: string): string {
	const sanitized = `${sanitizeLocalPaths(redactSecret(markdown, secretToRedact))}\n`;
	if (/Authorization\s*[:"]/i.test(sanitized) || /Bearer(?:\s|\\[tnrfv])+\S+/i.test(sanitized)) {
		throw new Error("Refused to render report: detected Authorization/Bearer token.");
	}
	return sanitized;
}
