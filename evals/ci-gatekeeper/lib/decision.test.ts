import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

import { resolveMonochangeCli } from "./cli.ts";
import {
	assertDecisionModelsAllowed,
	DECISION_USER_AGENT,
	extractEffectiveCostUsd,
	parseSystemOneResponse,
	sendSystemOneRequest,
	startMockSystemOneServer,
} from "./decision-client.ts";
import {
	buildThresholdedChatVerdicts,
	evaluateGateThroughCli,
	startCliGateBridgeServer,
	thresholdNoul,
	UNTUNED_RIGOR_THRESHOLDS,
} from "./decision-gate-bridge.ts";
import { executeDecisionMatrix, runDecisionSmoke } from "./decision-matrix.ts";
import { buildDecisionQuestions } from "./decision-prompts.ts";
import { summarizeDecisionEval } from "./decision-score.ts";
import type { DecisionCallRecord, DecisionScoredRunRecord } from "./decision-types.ts";
import { OPENCODE_SESSION_HEADER } from "./proxy.ts";
import { assertSafeArtifactFiles } from "./report.ts";
import { loadScenarios } from "./scenarios.ts";
import { MODEL_GOVERNED_JOBS } from "./score.ts";
import { RIGOR_LEVELS, type RigorLevel } from "./types.ts";

function makeTempOutputPaths(): {
	dir: string;
	outputPath: string;
	rawOutputPath: string;
	jsonlOutputPath: string;
	cleanup: () => void;
} {
	const dir = mkdtempSync(join(tmpdir(), "mc-decision-test-"));
	return {
		dir,
		outputPath: join(dir, "decision-report.md"),
		rawOutputPath: join(dir, "decision-results.json"),
		jsonlOutputPath: join(dir, "decision-results.jsonl"),
		cleanup: () => rmSync(dir, { recursive: true, force: true }),
	};
}

function getScenario(id: string) {
	const found = loadScenarios().find((scenario) => scenario.id === id);
	if (!found) {
		throw new Error(`Missing test scenario: ${id}`);
	}
	return found;
}

describe("decision-model thresholds (untuned, single set for both defaults)", () => {
	it("maps each rigor threshold with exact tie running and both sides verified", () => {
		const cases: Array<{ rigor: RigorLevel; threshold: number }> = [
			{ rigor: "lenient", threshold: 0.7 },
			{ rigor: "balanced", threshold: 0.5 },
			{ rigor: "strict", threshold: 0.3 },
			{ rigor: "pedantic", threshold: 0.05 },
		];

		for (const { rigor, threshold } of cases) {
			expect(UNTUNED_RIGOR_THRESHOLDS[rigor]).toBe(threshold);
			// Just below threshold -> skip
			expect(thresholdNoul(Number((threshold - 0.0001).toFixed(4)), rigor)).toBe(false);
			// Exact tie -> run (p >= threshold)
			expect(thresholdNoul(threshold, rigor)).toBe(true);
			// Just above threshold -> run
			expect(thresholdNoul(Number((threshold + 0.0001).toFixed(4)), rigor)).toBe(true);
		}
	});

	it("applies identical threshold to default=run (unit) and default=skip (ios/android/desktop/docs-site)", () => {
		const answers = parseSystemOneResponse(
			JSON.stringify({
				model: "gemini-decision-1",
				answers: {
					unit: { type: "noul", noul: 0.5 },
					ios: { type: "noul", noul: 0.5 },
					android: { type: "noul", noul: 0.4999 },
					desktop: { type: "noul", noul: 0.05 },
					"docs-site": { type: "noul", noul: 0.0499 },
				},
			}),
			MODEL_GOVERNED_JOBS,
		).answers;

		const balanced = buildThresholdedChatVerdicts("gemini-decision-1", "balanced", answers);
		expect(balanced["unit"]?.run).toBe(true);
		expect(balanced["ios"]?.run).toBe(true);
		expect(balanced["android"]?.run).toBe(false);
		expect(balanced["desktop"]?.run).toBe(false);
		expect(balanced["docs-site"]?.run).toBe(false);

		const pedantic = buildThresholdedChatVerdicts("gemini-decision-1", "pedantic", answers);
		expect(pedantic["desktop"]?.run).toBe(true);
		expect(pedantic["docs-site"]?.run).toBe(false);
	});

	it("returns null for invalid, NaN, and out-of-range noul values", () => {
		for (const rigor of RIGOR_LEVELS) {
			expect(thresholdNoul(null, rigor)).toBeNull();
			expect(thresholdNoul(Number.NaN, rigor)).toBeNull();
			expect(thresholdNoul(Number.POSITIVE_INFINITY, rigor)).toBeNull();
			expect(thresholdNoul(-0.001, rigor)).toBeNull();
			expect(thresholdNoul(1.001, rigor)).toBeNull();
		}
	});
});

describe("System One parsing, effective cost, headers, and banned-model guard", () => {
	it("omits missing, non-numeric, wrong-type, and out-of-range noul jobs and tracks extra IDs", () => {
		const raw = JSON.stringify({
			model: "gemini-decision-1",
			answers: {
				unit: { type: "noul", noul: 0.85, confidence: 0.85 },
				// ios intentionally missing
				android: { type: "noul", noul: "yes" },
				desktop: { type: "noul", noul: 1.5 },
				"docs-site": { type: "choice", noul: 0.1 },
				extra_unexpected: { type: "noul", noul: 0.5 },
			},
			usage: {
				input_tokens: 200,
				output_tokens: 0,
				cost: 0,
				opencode: {
					billing_source: "go",
					list_cost: 0.00002,
					allowance: 0.00002,
				},
			},
		});

		const parsed = parseSystemOneResponse(raw, MODEL_GOVERNED_JOBS);
		expect(parsed.parseError).toBeNull();
		expect(parsed.answers["unit"]?.valid).toBe(true);
		expect(parsed.answers["unit"]?.noul).toBe(0.85);
		expect(parsed.answers["unit"]?.confidence).toBe(0.85);
		expect(parsed.answers["ios"]?.valid).toBe(false);
		expect(parsed.answers["android"]?.valid).toBe(false);
		expect(parsed.answers["desktop"]?.valid).toBe(false);
		expect(parsed.answers["docs-site"]?.valid).toBe(false);
		expect(parsed.extraAnswerIds).toEqual(["extra_unexpected"]);
		expect(parsed.effectiveCostUsd).toBe(0.00002);

		const verdicts = buildThresholdedChatVerdicts("gemini-decision-1", "balanced", parsed.answers);
		expect(Object.keys(verdicts)).toEqual(["unit"]);
		expect(verdicts["unit"]?.run).toBe(true);
		expect(verdicts["ios"]).toBeUndefined();
		expect(verdicts["android"]).toBeUndefined();
		expect(verdicts["desktop"]).toBeUndefined();
		expect(verdicts["docs-site"]).toBeUndefined();
	});

	it("computes effective cost from usage.cost, falling back to opencode.list_cost when cost is 0 or missing", () => {
		expect(extractEffectiveCostUsd({ cost: 0.004, opencode: { list_cost: 0.009 } })).toBe(0.004);
		expect(extractEffectiveCostUsd({ cost: 0, opencode: { list_cost: 0.009 } })).toBe(0.009);
		expect(extractEffectiveCostUsd({ opencode: { list_cost: 0.007 } })).toBe(0.007);
		expect(extractEffectiveCostUsd({ cost: 0 })).toBe(0);
		expect(extractEffectiveCostUsd({})).toBeNull();
	});

	it("sends generic User-Agent ci-gatekeeper-eval/1.0 and omits x-opencode-session and HTTP-Referer", async () => {
		const mock = await startMockSystemOneServer();
		try {
			const res = await sendSystemOneRequest({
				url: mock.url,
				apiKey: mock.apiKey,
				body: {
					model: "gemini-decision-1",
					state: 'Changed files: ["README.md"]',
					questions: buildDecisionQuestions(),
				},
				expectedQuestionIds: MODEL_GOVERNED_JOBS,
			});

			expect(res.statusCode).toBe(200);
			expect(res.parsed?.parseError).toBeNull();
			expect(mock.requestCount()).toBe(1);

			const headers = mock.capturedHeaders()[0];
			expect(headers?.["user-agent"]).toBe(DECISION_USER_AGENT);
			expect(headers?.["user-agent"]).toBe("ci-gatekeeper-eval/1.0");
			expect(headers?.[OPENCODE_SESSION_HEADER]).toBeUndefined();
			expect(headers?.["http-referer"]).toBeUndefined();
			expect(headers?.["referer"]).toBeUndefined();
			expect(headers?.["x-title"]).toBeUndefined();
		} finally {
			await mock.close();
		}
	});

	it("refuses banned DeepSeek Pro models before making any request", () => {
		expect(() => assertDecisionModelsAllowed(["deepseek-v4-pro"])).toThrow(/prohibited/i);
		expect(() => assertDecisionModelsAllowed(["opencode-go/deepseek-v4-pro"])).toThrow(
			/prohibited/i,
		);
		expect(() =>
			assertDecisionModelsAllowed(["gemini-decision-1", "gpt-6-luna-decision"]),
		).not.toThrow();
	});
});

describe("missing/invalid/out-of-range noul omits job and triggers real CLI graph fallback", () => {
	it("feeds partial verdicts (omitting missing, non-numeric, and out-of-range jobs) to the built CLI", async () => {
		const cliPath = resolveMonochangeCli();
		const bridge = await startCliGateBridgeServer();
		const scenario = getScenario("05-core-logic-change");

		try {
			// unit valid=false (0.10), ios missing, android non-numeric, desktop negative (-0.2), docs-site > 1 (1.3)
			const parsed = parseSystemOneResponse(
				JSON.stringify({
					model: "gemini-decision-1",
					answers: {
						unit: { type: "noul", noul: 0.1 },
						android: { type: "noul", noul: "not-a-number" },
						desktop: { type: "noul", noul: -0.2 },
						"docs-site": { type: "noul", noul: 1.3 },
					},
				}),
				MODEL_GOVERNED_JOBS,
			);

			for (const rigor of RIGOR_LEVELS) {
				const verdicts = buildThresholdedChatVerdicts("gemini-decision-1", rigor, parsed.answers);
				// Only `unit` is present; the 4 invalid/missing jobs are omitted.
				expect(Object.keys(verdicts)).toEqual(["unit"]);

				// oxlint-disable-next-line no-await-in-loop
				const cliRes = await evaluateGateThroughCli({
					cliPath,
					bridge,
					slotId: `fallback-${rigor}`,
					scenario,
					rigor,
					verdicts,
				});

				expect(cliRes.exitCode).toBe(0);
				expect(cliRes.report).not.toBeNull();
				const byJob = new Map((cliRes.report?.jobs ?? []).map((j) => [j.job, j]));

				// Every omitted job must show the CLI's omitted-job graph fallback.
				for (const omitted of ["ios", "android", "desktop"] as const) {
					const rec = byJob.get(omitted);
					expect(rec?.reason).toContain("provider response omitted this job");
					// Core changed -> graph says run for ios, android, desktop -> CLI falls back to graph (run=true) at every rigor!
					expect(rec?.run).toBe(true);
				}

				const docsRec = byJob.get("docs-site");
				expect(docsRec?.reason).toContain("provider response omitted this job");
				// Core changed -> graph says skip for docs-site -> CLI falls back to graph (run=false).
				expect(docsRec?.run).toBe(false);
			}
		} finally {
			await bridge.close();
		}
	}, 30_000);
});

describe("caps and fatal HTTP status stops (401/402/403/429) with partial report", () => {
	it("stops immediately with zero retries on each of 401, 402, 403, and 429 and writes a partial report", async () => {
		const cliPath = resolveMonochangeCli();
		const scenarios = [getScenario("05-core-logic-change"), getScenario("02-docs-only")];

		for (const fatalStatus of [401, 402, 403, 429] as const) {
			const paths = makeTempOutputPaths();
			// oxlint-disable-next-line no-await-in-loop
			const mock = await startMockSystemOneServer({
				behavior: (_body, _headers, reqNum) =>
					reqNum === 2 ? { statusCode: fatalStatus } : undefined,
			});

			try {
				// oxlint-disable-next-line no-await-in-loop
				const result = await executeDecisionMatrix({
					mode: "mock",
					models: ["gemini-decision-1", "gpt-6-luna-decision"],
					skipSmoke: true,
					repetitions: 1,
					rigors: ["balanced"],
					promptModes: ["names-only"],
					scenarios,
					outputPath: paths.outputPath,
					rawOutputPath: paths.rawOutputPath,
					jsonlOutputPath: paths.jsonlOutputPath,
					upstreamUrl: mock.url,
					realApiKey: mock.apiKey,
					cliPath,
					skipCliFreshnessCheck: true,
					log: () => {},
				});

				expect(mock.requestCount()).toBe(2);
				expect(result.partial).toBe(true);
				expect(result.exitCode).toBe(2);
				expect(result.partialReason).toContain(String(fatalStatus));
				expect(existsSync(paths.outputPath)).toBe(true);
				expect(existsSync(paths.rawOutputPath)).toBe(true);
				expect(existsSync(paths.jsonlOutputPath)).toBe(true);

				const md = readFileSync(paths.outputPath, "utf8");
				expect(md).toContain("(PARTIAL)");
				expect(md).not.toContain("```json");
				assertSafeArtifactFiles(
					[paths.outputPath, paths.rawOutputPath, paths.jsonlOutputPath],
					mock.apiKey,
				);
			} finally {
				// oxlint-disable-next-line no-await-in-loop
				await mock.close();
				paths.cleanup();
			}
		}
	}, 30_000);

	it("enforces --max-requests before sending the next request and writes a partial report", async () => {
		const cliPath = resolveMonochangeCli();
		const paths = makeTempOutputPaths();
		const scenarios = [getScenario("05-core-logic-change"), getScenario("02-docs-only")];
		const mock = await startMockSystemOneServer();

		try {
			const result = await executeDecisionMatrix({
				mode: "mock",
				models: ["gemini-decision-1", "gpt-6-luna-decision"],
				skipSmoke: true,
				repetitions: 2,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				maxRequests: 2,
				outputPath: paths.outputPath,
				rawOutputPath: paths.rawOutputPath,
				jsonlOutputPath: paths.jsonlOutputPath,
				upstreamUrl: mock.url,
				realApiKey: mock.apiKey,
				cliPath,
				skipCliFreshnessCheck: true,
				log: () => {},
			});

			expect(mock.requestCount()).toBe(2);
			expect(result.partial).toBe(true);
			expect(result.exitCode).toBe(2);
			expect(result.partialReason).toContain("request cap reached");
			expect(readFileSync(paths.outputPath, "utf8")).toContain("(PARTIAL)");
		} finally {
			await mock.close();
			paths.cleanup();
		}
	});

	it("enforces --max-cost-usd using opencode.list_cost when usage.cost is 0 and stops before exceeding cap", async () => {
		const cliPath = resolveMonochangeCli();
		const paths = makeTempOutputPaths();
		const scenarios = [getScenario("05-core-logic-change"), getScenario("02-docs-only")];
		const mock = await startMockSystemOneServer({
			behavior: (body) => ({
				statusCode: 200,
				bodyObject: {
					model: body.model,
					answers: {
						unit: { type: "noul", noul: 0.9 },
						ios: { type: "noul", noul: 0.9 },
						android: { type: "noul", noul: 0.9 },
						desktop: { type: "noul", noul: 0.9 },
						"docs-site": { type: "noul", noul: 0.05 },
					},
					usage: {
						input_tokens: 500,
						output_tokens: 0,
						cost: 0,
						opencode: {
							billing_source: "go",
							list_cost: 0.03,
							allowance: 0.03,
						},
					},
				},
			}),
		});

		try {
			const result = await executeDecisionMatrix({
				mode: "mock",
				models: ["gemini-decision-1", "gpt-6-luna-decision"],
				skipSmoke: true,
				repetitions: 2,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				maxCostUsd: 0.05,
				outputPath: paths.outputPath,
				rawOutputPath: paths.rawOutputPath,
				jsonlOutputPath: paths.jsonlOutputPath,
				upstreamUrl: mock.url,
				realApiKey: mock.apiKey,
				cliPath,
				skipCliFreshnessCheck: true,
				log: () => {},
			});

			// Call 1 -> $0.03 (< $0.05), Call 2 -> $0.06 (>= $0.05), Call 3 blocked before sending.
			expect(mock.requestCount()).toBe(2);
			expect(result.partial).toBe(true);
			expect(result.exitCode).toBe(2);
			expect(result.partialReason).toContain("cost cap reached");
			expect(result.summary.totalEffectiveCostUsd).toBeCloseTo(0.06, 6);
		} finally {
			await mock.close();
			paths.cleanup();
		}
	});
});

describe("end-to-end mock run through built CLI and reliability/metrics verification", () => {
	it("runs smoke and multi-model matrix through the real built CLI with pedantic graph view splitting", async () => {
		const cliPath = resolveMonochangeCli();
		const paths = makeTempOutputPaths();
		const scenarios = [
			getScenario("01-readme-typo"), // pedantic graph differs from standard
			getScenario("05-core-logic-change"), // standard === pedantic
			getScenario("12-cargo-lock-deterministic"), // deterministic run-everything
		];
		const mock = await startMockSystemOneServer();

		try {
			const smoke = await runDecisionSmoke({
				mode: "mock",
				model: "gemini-decision-1",
				url: mock.url,
				apiKey: mock.apiKey,
				gitSha: "0000000",
			});
			expect(smoke.ok).toBe(true);
			expect(smoke.refundNoul).toBeGreaterThanOrEqual(0.7);
			expect(smoke.passwordResetNoul).toBeLessThanOrEqual(0.3);

			const result = await executeDecisionMatrix({
				mode: "mock",
				models: ["gemini-decision-1", "gpt-6-luna-decision"],
				skipSmoke: true,
				repetitions: 2,
				rigors: [...RIGOR_LEVELS],
				promptModes: ["names-only", "names-plus-diffs"],
				scenarios,
				outputPath: paths.outputPath,
				rawOutputPath: paths.rawOutputPath,
				jsonlOutputPath: paths.jsonlOutputPath,
				upstreamUrl: mock.url,
				realApiKey: mock.apiKey,
				cliPath,
				skipCliFreshnessCheck: true,
				log: () => {},
			});

			expect(result.exitCode).toBe(0);
			expect(result.partial).toBe(false);
			// 3 scenarios -> 4 scenario-graph views (01-readme-typo has standard + pedantic)
			// 2 models x 2 promptModes x 4 views x 2 reps = 32 decision calls
			expect(result.metadata.scenarioGraphViews).toBe(4);
			expect(result.metadata.pedanticDiffScenarioIds).toEqual(["01-readme-typo"]);
			expect(result.metadata.plannedDecisionRequests).toBe(32);
			expect(result.metadata.okDecisionRequests).toBe(32);
			// 2 models x 2 modes x 3 scenarios x 4 rigors x 2 reps = 96 CLI-evaluated runs
			expect(result.metadata.plannedScoredRuns).toBe(96);
			expect(result.metadata.okScoredRuns).toBe(96);
			expect(result.metadata.cliFailedScoredRuns).toBe(0);

			// Verify exact question wording and headers on every mock request
			const bodies = mock.capturedBodies().slice(1); // skip smoke
			expect(bodies.length).toBe(32);
			for (const body of bodies) {
				expect(Object.keys(body.questions)).toEqual([...MODEL_GOVERNED_JOBS]);
				for (const job of MODEL_GOVERNED_JOBS) {
					expect(body.questions[job]?.type).toBe("noul");
					expect(body.questions[job]?.instructions).toBe(
						`Does this change affect what ${job} builds or tests?`,
					);
				}
			}

			// Verify Luna hard-0/1 share > Gemini hard-0/1 share in mock data
			const geminiSummary = result.summary.models["gemini-decision-1"];
			const lunaSummary = result.summary.models["gpt-6-luna-decision"];
			expect(geminiSummary).toBeDefined();
			expect(lunaSummary).toBeDefined();
			expect(lunaSummary?.hardExtremes.exactHardRate).toBe(1);
			expect(geminiSummary?.hardExtremes.exactHardRate).toBe(0);

			// Verify `either` excluded from reliability counts
			const relBal = geminiSummary?.reliability.find(
				(r) => r.promptMode === "names-only" && r.rigor === "balanced",
			);
			const spreadsBal =
				geminiSummary?.labelSpreads.filter(
					(s) => s.promptMode === "names-only" && s.rigor === "balanced",
				) ?? [];
			const mustRunPlusSkip = spreadsBal
				.filter((s) => s.expected !== "either")
				.reduce((acc, s) => acc + s.count, 0);
			expect(relBal?.labeledCount).toBe(mustRunPlusSkip);

			// Verify report hygiene: untuned label present, descriptive banner present, no raw JSON
			const md = readFileSync(paths.outputPath, "utf8");
			expect(md).toContain("Untuned thresholds");
			expect(md).toContain("Descriptive only");
			expect(md).not.toContain("```json");
			assertSafeArtifactFiles(
				[paths.outputPath, paths.rawOutputPath, paths.jsonlOutputPath],
				mock.apiKey,
			);
		} finally {
			await mock.close();
			paths.cleanup();
		}
	}, 60_000);

	it("excludes invalid noul answers from reliability and sweep while tracking them as missing verdicts", () => {
		const call: DecisionCallRecord = {
			callId: "c1",
			model: "gemini-decision-1",
			responseModel: "gemini-decision-1",
			scenarioId: "05-core-logic-change",
			scenarioTitle: "Core logic change",
			graphView: "standard",
			rigorsCovered: ["balanced"],
			promptMode: "names-only",
			repetition: 1,
			status: "ok",
			failureKind: null,
			failureDetail: null,
			httpStatusCode: 200,
			latencyMs: 120,
			usage: { input_tokens: 150, output_tokens: 0, cost: 0.000015 },
			effectiveCostUsd: 0.000015,
			answers: {
				unit: { job: "unit", valid: true, noul: 0.9, confidence: 0.9, invalidReason: null },
				ios: {
					job: "ios",
					valid: false,
					noul: null,
					confidence: null,
					invalidReason: "missing answer key",
				},
				android: { job: "android", valid: true, noul: 0.8, confidence: 0.8, invalidReason: null },
				desktop: { job: "desktop", valid: true, noul: 0.7, confidence: 0.7, invalidReason: null },
				"docs-site": {
					job: "docs-site",
					valid: true,
					noul: 0.05,
					confidence: 0.95,
					invalidReason: null,
				},
			},
			extraAnswerIds: [],
		};

		const run: DecisionScoredRunRecord = {
			runId: "c1-balanced",
			model: "gemini-decision-1",
			callId: "c1",
			graphView: "standard",
			scenarioId: "05-core-logic-change",
			scenarioTitle: "Core logic change",
			deterministicRunEverything: false,
			rigor: "balanced",
			promptMode: "names-only",
			repetition: 1,
			runStatus: "ok",
			failureKind: null,
			failureDetail: null,
			cliExitCode: 0,
			cliDurationMs: 40,
			providerLatencyMs: 120,
			httpStatusCode: 200,
			usage: { promptTokens: 150, completionTokens: 0, totalTokens: 150, cost: 0.000015 },
			forwardedExactBytes: null,
			providerError: null,
			effectiveCostUsd: 0.000015,
			jobProbabilities: {
				unit: 0.9,
				ios: null,
				android: 0.8,
				desktop: 0.7,
				"docs-site": 0.05,
			},
			jobConfidences: {
				unit: 0.9,
				ios: null,
				android: 0.8,
				desktop: 0.7,
				"docs-site": 0.95,
			},
			invalidAnswerReasons: { ios: "missing answer key" },
			extraAnswerIds: [],
			jobs: {
				lint: {
					job: "lint",
					expected: "must-run",
					modelVerdict: null,
					modelReason: null,
					gateRun: true,
					gateWouldRun: true,
					gateReason: "always",
					unconditional: false,
					modelStatus: "missing",
					gateStatus: "ok",
					wouldRunStatus: "ok",
				},
				unit: {
					job: "unit",
					expected: "must-run",
					modelVerdict: true,
					modelReason: "ok",
					gateRun: true,
					gateWouldRun: true,
					gateReason: "ok",
					unconditional: false,
					modelStatus: "ok",
					gateStatus: "ok",
					wouldRunStatus: "ok",
				},
				ios: {
					job: "ios",
					expected: "must-run",
					modelVerdict: null,
					modelReason: null,
					gateRun: true,
					gateWouldRun: true,
					gateReason: "fallback",
					unconditional: false,
					modelStatus: "missing",
					gateStatus: "ok",
					wouldRunStatus: "ok",
				},
				android: {
					job: "android",
					expected: "must-run",
					modelVerdict: true,
					modelReason: "ok",
					gateRun: true,
					gateWouldRun: true,
					gateReason: "ok",
					unconditional: false,
					modelStatus: "ok",
					gateStatus: "ok",
					wouldRunStatus: "ok",
				},
				desktop: {
					job: "desktop",
					expected: "must-run",
					modelVerdict: true,
					modelReason: "ok",
					gateRun: true,
					gateWouldRun: true,
					gateReason: "ok",
					unconditional: false,
					modelStatus: "ok",
					gateStatus: "ok",
					wouldRunStatus: "ok",
				},
				"docs-site": {
					job: "docs-site",
					expected: "must-skip",
					modelVerdict: false,
					modelReason: "ok",
					gateRun: false,
					gateWouldRun: false,
					gateReason: "ok",
					unconditional: false,
					modelStatus: "ok",
					gateStatus: "ok",
					wouldRunStatus: "ok",
				},
			},
		};

		const summary = summarizeDecisionEval(["gemini-decision-1"], [call], [run]);
		const modelSummary = summary.models["gemini-decision-1"];
		expect(modelSummary?.invalidAnswers).toHaveLength(1);
		expect(modelSummary?.invalidAnswers[0]?.job).toBe("ios");
		expect(modelSummary?.evalSummary.missingVerdicts).toHaveLength(1);
		expect(modelSummary?.evalSummary.missingVerdicts[0]?.job).toBe("ios");
		expect(modelSummary?.reliability[0]?.labeledCount).toBe(4);
	});
});
