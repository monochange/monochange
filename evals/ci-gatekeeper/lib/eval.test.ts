import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import {
	createServer,
	type IncomingHttpHeaders,
	type IncomingMessage,
	type ServerResponse,
} from "node:http";
import type { AddressInfo } from "node:net";
import { homedir, tmpdir, userInfo } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { describe, expect, it } from "vitest";

import {
	assertModelAllowed,
	buildAllowlistedEnv,
	DEFAULT_CLI_KILL_TIMEOUT_MS,
	DEFAULT_CLI_REQUEST_TIMEOUT_MS,
	DEFAULT_OPENCODE_GO_MODEL,
	DEFAULT_OPENCODE_GO_URL,
	DEFAULT_OPENROUTER_URL,
	DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS,
	HARNESS_ROOT,
	readApiKeyFromEnv,
	redactSecret,
	REPO_ROOT,
	resolveMonochangeCli,
	resolveProviderAndModel,
	sanitizeLocalPaths,
	toRepoRelativePath,
	validateApiKeyEnvName,
	validateEvalProvider,
	type RunCiDecideOptions,
	type RunCiDecideResult,
} from "./cli.ts";
import { executeMatrix, MAX_CONSECUTIVE_NON_OK_RUNS } from "./matrix.ts";
import {
	classifyFatalError,
	OPENCODE_SESSION_HEADER,
	parseModelVerdicts,
	startEvalProxy,
} from "./proxy.ts";
import {
	assertNoSecretInFiles,
	assertSafeArtifactFiles,
	loadBaselineArtifact,
	renderMarkdownReport,
	type RawEvalArtifact,
	type ReportMetadata,
} from "./report.ts";
import { loadScenarios } from "./scenarios.ts";
import { evaluateRunJobs, summarizeEvalRuns } from "./score.ts";
import {
	JOB_IDS,
	type CiDecideReport,
	type CiDecisionRecord,
	type SingleRunRecord,
} from "./types.ts";

function makeRecord(
	job: string,
	run: boolean,
	reason: string,
	provider = "opencode-go",
	model = "deepseek-v4.1-flash",
): CiDecisionRecord {
	return {
		id: `dec-${job}`,
		repo_id: "local:test",
		job,
		decision: run ? "y" : "n",
		run,
		would_run: run,
		unconditional: false,
		provider,
		model,
		reason,
		unconditional_reasons: [],
		matched_learned_rules: [],
		affected_packages: [],
		changed_files: [],
		consecutive_skips_on_main: 0,
		duration_red_flag: false,
		threshold_minutes: 20,
		speed_suggestions: [],
		timestamp: "2026-12-01T00:00:00Z",
	};
}

/**
 * Simulates `monochange ci decide`'s HTTP client against the real localhost proxy:
 * posts a chat-completion body with a short HTTP timeout (simulating reqwest's 60s
 * `REQUEST_TIMEOUT`) and falls back to `model: none (provider failed: ...)` on timeout.
 */
function makeSimulatedCliRunner(
	httpTimeoutMs: number,
	extraHeaders?: Record<string, string>,
	sessionHeaderOverride?: string | null,
) {
	return async (options: RunCiDecideOptions): Promise<RunCiDecideResult> => {
		const startedAt = performance.now();
		const body = JSON.stringify({
			model: "deepseek-v4.1-flash",
			temperature: 0,
			messages: [
				{ role: "system", content: "You are monochange's CI gatekeeper." },
				{
					role: "user",
					content:
						'Jobs with graph verdicts: [Object {"default": String("run"), "graph": String("n"), "job": String("lint"), "reason": String("skip"), "rigor": String("balanced")}, Object {"default": String("run"), "graph": String("y"), "job": String("unit"), "reason": String("core"), "rigor": String("balanced")}, Object {"default": String("skip"), "graph": String("y"), "job": String("ios"), "reason": String("core"), "rigor": String("balanced")}, Object {"default": String("skip"), "graph": String("y"), "job": String("android"), "reason": String("core"), "rigor": String("balanced")}, Object {"default": String("skip"), "graph": String("y"), "job": String("desktop"), "reason": String("core"), "rigor": String("balanced")}, Object {"default": String("skip"), "graph": String("n"), "job": String("docs-site"), "reason": String("skip"), "rigor": String("balanced")}].',
				},
			],
		});

		const url = options.apiUrl;
		if (!url) {
			throw new Error("simulated CLI requires apiUrl");
		}

		const headers: Record<string, string> = {
			"content-type": "application/json",
			authorization: `Bearer ${options.apiKeyForEnv ?? ""}`,
			...extraHeaders,
		};

		if (sessionHeaderOverride === undefined) {
			headers[OPENCODE_SESSION_HEADER] = randomUUID();
		} else if (sessionHeaderOverride !== null) {
			headers[OPENCODE_SESSION_HEADER] = sessionHeaderOverride;
		}

		try {
			const response = await fetch(url, {
				method: "POST",
				headers,
				body,
				signal: AbortSignal.timeout(httpTimeoutMs),
			});

			const text = await response.text();
			if (!response.ok) {
				const excerpt = redactSecret(text, options.secretToRedact).slice(0, 200);
				const failReason = `default skip, rigor balanced: model: none (provider failed: opencode-go returned HTTP ${response.status}: ${excerpt}); graph: skip`;
				const report: CiDecideReport = {
					repo_id: "local:test",
					decision: "y",
					run: true,
					unconditional: false,
					provider: "graph",
					model: "deepseek-v4.1-flash",
					reason: failReason,
					jobs: JOB_IDS.map((job) =>
						makeRecord(job, job === "lint" || job === "unit", failReason, "graph"),
					),
				};
				return {
					exitCode: 0,
					stdout: JSON.stringify(report),
					stderr: "",
					durationMs: Math.round(performance.now() - startedAt),
					timedOut: false,
					report,
					parseError: null,
				};
			}

			const parsed = JSON.parse(text) as {
				choices?: Array<{ message?: { content?: string } }>;
			};
			const verdicts =
				parseModelVerdicts(parsed.choices?.[0]?.message?.content ?? "").verdicts ?? {};
			const report: CiDecideReport = {
				repo_id: "local:test",
				decision: "y",
				run: true,
				unconditional: false,
				provider: "opencode-go",
				model: "deepseek-v4.1-flash",
				reason: "ok",
				jobs: JOB_IDS.map((job) => {
					const v = verdicts[job];
					const run = job === "lint" ? true : (v?.run ?? false);
					const reason =
						job === "lint"
							? "default run, rigor balanced: `always = true` in `[ci.jobs]`"
							: v
								? `default skip, rigor balanced: model said ${v.run ? "run" : "skip"} (${v.reason}); graph: run`
								: "default skip, rigor balanced: model: none (provider response omitted this job); graph: skip";
					return makeRecord(job, run, reason);
				}),
			};
			return {
				exitCode: 0,
				stdout: JSON.stringify(report),
				stderr: "",
				durationMs: Math.round(performance.now() - startedAt),
				timedOut: false,
				report,
				parseError: null,
			};
		} catch (error) {
			const msg = error instanceof Error ? error.message : String(error);
			const timeoutReason = `default skip, rigor balanced: model: none (provider failed: opencode-go request failed: operation timed out: ${msg}); graph: run`;
			const report: CiDecideReport = {
				repo_id: "local:test",
				decision: "y",
				run: true,
				unconditional: false,
				provider: "graph",
				model: "deepseek-v4.1-flash",
				reason: timeoutReason,
				jobs: JOB_IDS.map((job) =>
					makeRecord(job, job === "lint" || job === "unit", timeoutReason, "graph"),
				),
			};
			return {
				exitCode: 0,
				stdout: JSON.stringify(report),
				stderr: "",
				durationMs: Math.round(performance.now() - startedAt),
				timedOut: false,
				report,
				parseError: null,
			};
		}
	};
}

describe("ci-gatekeeper eval harness", () => {
	it("loads all 20 valid scenarios with complete rigor expectations", () => {
		const scenarios = loadScenarios();
		expect(scenarios.length).toBe(20);
		expect(scenarios.filter((s) => s.deterministicRunEverything).map((s) => s.id)).toEqual([
			"12-cargo-lock-deterministic",
			"13-workflow-edit-deterministic",
		]);
	});

	it("redacts secrets and strips non-allowlisted env vars", () => {
		const fakeKey = "sk-test-secret-value-999";
		expect(redactSecret(`failed with ${fakeKey} in header`, fakeKey)).toBe(
			"failed with [REDACTED] in header",
		);

		const originalSecret = process.env["OPENCODE_API_KEY"];
		process.env["OPENCODE_API_KEY"] = fakeKey;
		try {
			const env = buildAllowlistedEnv({ OPENCODE_GO_API_KEY: "dummy-only" });
			expect(env["OPENCODE_API_KEY"]).toBeUndefined();
			expect(env["OPENCODE_GO_API_KEY"]).toBe("dummy-only");
			expect(env["NO_COLOR"]).toBe("1");
			expect(env["PATH"]).toBeTruthy();
		} finally {
			if (originalSecret === undefined) {
				delete process.env["OPENCODE_API_KEY"];
			} else {
				process.env["OPENCODE_API_KEY"] = originalSecret;
			}
		}
	});

	it("detects secrets in written files via assertNoSecretInFiles", () => {
		const dir = mkdtempSync(join(tmpdir(), "mc-leak-check-"));
		const cleanFile = join(dir, "clean.md");
		const leakyFile = join(dir, "leaky.md");
		const fakeSecret = "super-secret-dummy-token-xyz";

		try {
			writeFileSync(cleanFile, "no secrets here\n", "utf8");
			writeFileSync(leakyFile, `oops ${fakeSecret} leaked\n`, "utf8");

			expect(() => assertNoSecretInFiles([cleanFile], fakeSecret)).not.toThrow();
			expect(() => assertNoSecretInFiles([cleanFile, leakyFile], fakeSecret)).toThrow(
				/SECURITY VIOLATION/,
			);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("classifies auth and rate-limit errors accurately", () => {
		expect(classifyFatalError(401, null)).toBe("auth");
		expect(classifyFatalError(403, null)).toBe("auth");
		expect(classifyFatalError(429, null)).toBe("rate_limit");
		expect(classifyFatalError(402, null)).toBe("rate_limit");
		expect(classifyFatalError(200, "usage limit reached")).toBe("rate_limit");
		expect(classifyFatalError(500, "internal server error")).toBeNull();
	});

	it("parses raw JSON and fenced JSON model verdicts", () => {
		const fenced = '```json\n{"unit":{"run":true,"reason":"core changed"}}\n```';
		const parsed = parseModelVerdicts(fenced);
		expect(parsed.error).toBeNull();
		expect(parsed.verdicts).toEqual({
			unit: { run: true, reason: "core changed" },
		});
	});

	it("enforces dummy-key auth on localhost proxy and forwards exact bytes in names-only mode", async () => {
		const scenarios = loadScenarios();
		const scenario = scenarios[0];
		if (!scenario) {
			throw new Error("missing first scenario");
		}

		const proxy = await startEvalProxy({ mode: "mock" });
		try {
			const slot = proxy.beginRun({
				runId: "auth-check-1",
				scenario,
				promptMode: "names-only",
				repetition: 1,
			});

			const unauth = await fetch(slot.apiUrl, {
				method: "POST",
				headers: { "content-type": "application/json" },
				body: JSON.stringify({ model: "deepseek-v4.1-flash", messages: [] }),
			});
			expect(unauth.status).toBe(401);

			const validRes = await fetch(slot.apiUrl, {
				method: "POST",
				headers: {
					"content-type": "application/json",
					authorization: `Bearer ${proxy.dummyApiKey}`,
					[OPENCODE_SESSION_HEADER]: randomUUID(),
				},
				body: JSON.stringify({
					model: "deepseek-v4.1-flash",
					messages: [
						{ role: "system", content: "system prompt" },
						{ role: "user", content: "user prompt" },
					],
				}),
			});
			expect(validRes.status).toBe(200);
			const capture = await proxy.finishRun(slot.runId);
			expect(capture?.forwardedExactBytes).toBe(true);
			expect(capture?.statusCode).toBe(200);
			expect(capture?.runId).toBe("auth-check-1");
		} finally {
			await proxy.close();
		}
	});

	it("handles slow upstream exceeding CLI timeout followed by a fast run without leaking across runs", async () => {
		const scenarios = loadScenarios();
		const s1 = scenarios.find((s) => s.id === "05-core-logic-change");
		const s2 = scenarios.find((s) => s.id === "02-docs-only");
		if (!s1 || !s2) {
			throw new Error("missing scenarios");
		}

		const dir = mkdtempSync(join(tmpdir(), "mc-slow-upstream-"));
		try {
			const result = await executeMatrix({
				mode: "mock",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios: [s1, s2],
				outputPath: join(dir, "report.md"),
				rawOutputPath: join(dir, "results.json"),
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(120),
				mockBehavior: (_ctx, requestNumber) => {
					if (requestNumber === 1) {
						return { delayMs: 320 };
					}
					return { delayMs: 5 };
				},
				log: () => {},
			});

			expect(result.exitCode).toBe(0);
			expect(result.partial).toBe(false);
			expect(result.runs.length).toBe(2);

			const [run1, run2] = result.runs;
			expect(run1?.scenarioId).toBe("05-core-logic-change");
			expect(run1?.runStatus).toBe("provider-failed");
			expect(run1?.failureKind).toBe("cli-timeout");
			expect((run1?.providerLatencyMs ?? 0) >= 280).toBe(true);

			expect(run2?.scenarioId).toBe("02-docs-only");
			expect(run2?.runStatus).toBe("ok");
			expect(run2?.failureKind).toBeNull();
			expect((run2?.providerLatencyMs ?? 9999) < 150).toBe(true);

			// Headline coverage and latency cover only the single `ok` run (run2).
			expect(result.summary.coverage.attemptedRuns).toBe(2);
			expect(result.summary.coverage.okRuns).toBe(1);
			expect(result.summary.coverage.providerFailedRuns).toBe(1);
			expect(result.summary.cellMetrics[0]?.latency.coveredOkRuns).toBe(1);
			expect((result.summary.cellMetrics[0]?.latency.meanMs ?? 9999) < 150).toBe(true);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("stops the matrix with exit 2 and sends no further request when a late 429 arrives after CLI timeout", async () => {
		const scenarios = loadScenarios();
		const s1 = scenarios.find((s) => s.id === "05-core-logic-change");
		const s2 = scenarios.find((s) => s.id === "02-docs-only");
		if (!s1 || !s2) {
			throw new Error("missing scenarios");
		}

		const dir = mkdtempSync(join(tmpdir(), "mc-late-429-"));
		try {
			const reportPath = join(dir, "report.md");
			const result = await executeMatrix({
				mode: "mock",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios: [s1, s2],
				outputPath: reportPath,
				rawOutputPath: join(dir, "results.json"),
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(120),
				mockBehavior: () => ({ delayMs: 300, statusCode: 429 }),
				log: () => {},
			});

			expect(result.exitCode).toBe(2);
			expect(result.partial).toBe(true);
			expect(result.partialReason).toContain("429");
			expect(result.proxyRequestCount).toBe(1);
			expect(result.runs.length).toBe(1);
			expect(result.runs[0]?.httpStatusCode).toBe(429);
			expect(result.runs[0]?.runStatus).toBe("provider-failed");

			const written = readFileSync(reportPath, "utf8");
			expect(written).toContain("(PARTIAL)");
			expect(written).toContain("planned=2, attempted=1, ok=0, provider-failed=1, cli-failed=0");
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("stops before matrix with exit 2 and writes a partial report when live smoke fails", async () => {
		const scenarios = loadScenarios();
		const s1 = scenarios[0];
		if (!s1) {
			throw new Error("missing scenario");
		}

		const dir = mkdtempSync(join(tmpdir(), "mc-failed-smoke-"));
		const fakeSecret = "dummy-live-smoke-secret-never-sent";
		try {
			const reportPath = join(dir, "report.md");
			const rawPath = join(dir, "results.json");
			const result = await executeMatrix({
				mode: "live",
				skipSmoke: false,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios: [s1],
				outputPath: reportPath,
				rawOutputPath: rawPath,
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				realApiKey: fakeSecret,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				smokeRunner: async () => ({
					mode: "live",
					cliPath: "/fake/monochange",
					cliVersion: "monochange 0.23.0",
					cliSha256: "0".repeat(64),
					gitSha: "deadbeef",
					exitCode: 0,
					durationMs: 42,
					ok: false,
					httpStatus: 401,
					error: "Direct smoke did not receive real model verdicts (unit): HTTP 401",
					jobs: [],
				}),
				log: () => {},
			});

			expect(result.exitCode).toBe(2);
			expect(result.partial).toBe(true);
			expect(result.proxyRequestCount).toBe(0);
			expect(result.runs.length).toBe(0);
			const reportText = readFileSync(reportPath, "utf8");
			expect(reportText).toContain("(PARTIAL)");
			expect(reportText).toContain("HTTP 401");
			expect(reportText).not.toContain(fakeSecret);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("does not score a missing CLI record as a gate FN or a correct skip", () => {
		const scenarios = loadScenarios();
		const coreScenario = scenarios.find((s) => s.id === "05-core-logic-change");
		if (!coreScenario) {
			throw new Error("missing 05-core-logic-change");
		}

		// Empty CLI map simulates a CLI crash / missing records.
		const outcomes = evaluateRunJobs(coreScenario, "balanced", new Map(), null);
		expect(outcomes.unit.gateRun).toBeNull();
		expect(outcomes.unit.gateStatus).toBe("missing");
		expect(outcomes["docs-site"].gateRun).toBeNull();
		expect(outcomes["docs-site"].gateStatus).toBe("missing");

		const cliFailedRun: SingleRunRecord = {
			runId: "cli-fail-1",
			scenarioId: coreScenario.id,
			scenarioTitle: coreScenario.title,
			deterministicRunEverything: false,
			rigor: "balanced",
			promptMode: "names-only",
			repetition: 1,
			runStatus: "cli-failed",
			failureKind: "cli-nonzero-exit",
			failureDetail: "CLI exited with code 1",
			cliExitCode: 1,
			cliDurationMs: 25,
			providerLatencyMs: null,
			httpStatusCode: null,
			usage: null,
			forwardedExactBytes: null,
			providerError: null,
			jobs: outcomes,
		};

		const summary = summarizeEvalRuns([cliFailedRun]);
		expect(summary.coverage.cliFailedRuns).toBe(1);
		expect(summary.coverage.okRuns).toBe(0);
		expect(summary.gateFalseNegatives.length).toBe(0);
		expect(summary.cellMetrics[0]?.gateMustRunChecks).toBe(0);
		expect(summary.cellMetrics[0]?.gateMustSkipChecks).toBe(0);
		expect(summary.cellMetrics[0]?.gateFalseNegativeRate).toBeNull();
		expect(summary.cellMetrics[0]?.gateFalsePositiveRate).toBeNull();
	});

	it("keeps provider failures out of headline rates, reports gate fallback behavior, and prints n/a for cells with no ok runs", () => {
		const scenarios = loadScenarios();
		const coreScenario = scenarios.find((s) => s.id === "05-core-logic-change");
		if (!coreScenario) {
			throw new Error("missing 05-core-logic-change");
		}

		// On provider failure at balanced rigor, default=skip jobs (`ios`, `android`, `desktop`)
		// are skipped by the gate even though `core` changed (`must-run`), while `docs-site` is
		// forced to run here to prove must-skip fallback runs are also tracked.
		const cliJobs = new Map([
			["lint", { run: true, wouldRun: true, reason: "always", unconditional: false }],
			["unit", { run: true, wouldRun: true, reason: "graph run", unconditional: false }],
			[
				"ios",
				{
					run: false,
					wouldRun: false,
					reason: "model: none (provider failed: HTTP 500)",
					unconditional: false,
				},
			],
			[
				"android",
				{
					run: false,
					wouldRun: false,
					reason: "model: none (provider failed: HTTP 500)",
					unconditional: false,
				},
			],
			[
				"desktop",
				{
					run: false,
					wouldRun: false,
					reason: "model: none (provider failed: HTTP 500)",
					unconditional: false,
				},
			],
			[
				"docs-site",
				{ run: true, wouldRun: true, reason: "unowned fallback", unconditional: false },
			],
		]);

		const providerFailedRun: SingleRunRecord = {
			runId: "prov-fail-1",
			scenarioId: coreScenario.id,
			scenarioTitle: coreScenario.title,
			deterministicRunEverything: false,
			rigor: "balanced",
			promptMode: "names-only",
			repetition: 1,
			runStatus: "provider-failed",
			failureKind: "http-error",
			failureDetail: "HTTP 500",
			cliExitCode: 0,
			cliDurationMs: 80,
			providerLatencyMs: 65,
			httpStatusCode: 500,
			usage: null,
			forwardedExactBytes: true,
			providerError: "HTTP 500",
			jobs: evaluateRunJobs(coreScenario, "balanced", cliJobs, null),
		};

		const summary = summarizeEvalRuns([providerFailedRun]);
		const cell = summary.cellMetrics[0];
		expect(cell?.okRuns).toBe(0);
		expect(cell?.providerFailedRuns).toBe(1);
		expect(cell?.modelFalseNegativeRate).toBeNull();
		expect(cell?.gateFalseNegativeRate).toBeNull();
		expect(cell?.latency.coveredOkRuns).toBe(0);
		expect(cell?.latency.meanMs).toBeNull();
		expect(cell?.repetitionJobAgreementRate).toBeNull();

		// Gate fallback metrics capture the real provider-failed behavior separately.
		expect(cell?.failureBreakdown.providerFailedGateMustRunSkipped).toBe(3);
		expect(cell?.failureBreakdown.providerFailedGateMustRunChecks).toBe(5);
		expect(cell?.failureBreakdown.providerFailedGateMustSkipRan).toBe(1);
		expect(cell?.failureBreakdown.providerFailedGateMustSkipChecks).toBe(1);

		const meta: ReportMetadata = {
			mode: "mock",
			partial: false,
			partialReason: null,
			startedAt: "2026-12-01T00:00:00Z",
			finishedAt: "2026-12-01T00:00:01Z",
			taskASha: "abc",
			branchSha: "def",
			cliPath: "<external>/monochange",
			cliVersion: "monochange 0.23.0",
			cliSha256: "0".repeat(64),
			apiKeyEnvName: "OPENCODE_API_KEY",
			modelName: "deepseek-v4.1-flash",
			providerName: "opencode-go",
			plannedRequests: 1,
			attemptedRequests: 1,
			okRuns: 0,
			providerFailedRuns: 1,
			cliFailedRuns: 0,
			repetitions: 1,
			rigors: ["balanced"],
			promptModes: ["names-only"],
			smoke: null,
			scenarios: [coreScenario],
		};

		const md = renderMarkdownReport(meta, summary, [providerFailedRun]);
		expect(md).toContain("planned=1, attempted=1, ok=0, provider-failed=1, cli-failed=0");
		expect(md).toContain(
			"| `names-only` | `balanced` | 0/1 | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a (n=0) | n/a (n=0) | n/a (n=0) | n/a (n=0) |",
		);
		expect(md).toContain("## Failed runs & gate fallback behavior");
		expect(md).toContain(
			"| `names-only` | `balanced` | 1 | 0 | 1 | 0 | http-error=1 | 3/5 | 1/1 |",
		);
		expect(md).not.toContain("## Raw per-scenario JSON");
		expect(md).not.toContain("<details>");
		expect(md).toContain("## Raw records");
		expect(md).toContain("git-ignored `results.json` and `results.jsonl`");
	});

	it("orders CLI request, proxy upstream, and CLI kill timeouts strictly at 60s < 75s < 90s", () => {
		expect(DEFAULT_CLI_REQUEST_TIMEOUT_MS).toBe(60_000);
		expect(DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS).toBe(75_000);
		expect(DEFAULT_CLI_KILL_TIMEOUT_MS).toBe(90_000);
		expect(DEFAULT_CLI_REQUEST_TIMEOUT_MS).toBeLessThan(DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS);
		expect(DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS).toBeLessThan(DEFAULT_CLI_KILL_TIMEOUT_MS);
	});

	it("reports omitted verdicts in an ok response as missing verdict and never as a correct skip", () => {
		const scenarios = loadScenarios();
		const coreScenario = scenarios.find((s) => s.id === "05-core-logic-change");
		if (!coreScenario) {
			throw new Error("missing 05-core-logic-change");
		}

		const cliJobs = new Map([
			["lint", { run: true, wouldRun: true, reason: "always", unconditional: false }],
			["unit", { run: true, wouldRun: true, reason: "model said run", unconditional: false }],
			[
				"ios",
				{ run: false, wouldRun: false, reason: "model: none (omitted)", unconditional: false },
			],
			["android", { run: true, wouldRun: true, reason: "model said run", unconditional: false }],
			["desktop", { run: true, wouldRun: true, reason: "model said run", unconditional: false }],
			[
				"docs-site",
				{ run: false, wouldRun: false, reason: "model: none (omitted)", unconditional: false },
			],
		]);

		// Model omitted both `ios` (must-run) and `docs-site` (must-skip).
		const rawVerdicts = {
			unit: { run: true, reason: "core changed" },
			android: { run: true, reason: "depends on core" },
			desktop: { run: true, reason: "depends on core" },
		};

		const okRun: SingleRunRecord = {
			runId: "omitted-1",
			scenarioId: coreScenario.id,
			scenarioTitle: coreScenario.title,
			deterministicRunEverything: false,
			rigor: "balanced",
			promptMode: "names-only",
			repetition: 1,
			runStatus: "ok",
			failureKind: null,
			failureDetail: null,
			cliExitCode: 0,
			cliDurationMs: 100,
			providerLatencyMs: 50,
			httpStatusCode: 200,
			usage: { promptTokens: 200, completionTokens: 100, totalTokens: 300 },
			forwardedExactBytes: true,
			providerError: null,
			jobs: evaluateRunJobs(coreScenario, "balanced", cliJobs, rawVerdicts),
		};

		const summary = summarizeEvalRuns([okRun]);
		const cell = summary.cellMetrics[0];
		expect(cell?.modelMissingVerdicts).toBe(2);
		expect(cell?.modelMissingMustRun).toBe(1);
		expect(cell?.modelMissingMustSkip).toBe(1);
		// `docs-site` (must-skip) was missing, so mustSkip denominator is 0 (never counted as correct skip).
		expect(cell?.modelMustSkipChecks).toBe(0);
		expect(cell?.modelFalsePositiveRate).toBeNull();
		expect(summary.missingVerdicts.map((m) => m.job)).toEqual(["ios", "docs-site"]);
	});

	it("scores model FNs and gate FNs separately on ok runs", () => {
		const scenarios = loadScenarios();
		const coreScenario = scenarios.find((s) => s.id === "05-core-logic-change");
		if (!coreScenario) {
			throw new Error("missing 05-core-logic-change");
		}

		const cliJobs = new Map([
			["lint", { run: true, wouldRun: true, reason: "always", unconditional: false }],
			["unit", { run: true, wouldRun: true, reason: "graph run", unconditional: false }],
			["ios", { run: false, wouldRun: false, reason: "model skip", unconditional: false }],
			["android", { run: true, wouldRun: true, reason: "model run", unconditional: false }],
			["desktop", { run: true, wouldRun: true, reason: "model run", unconditional: false }],
			["docs-site", { run: false, wouldRun: false, reason: "skip", unconditional: false }],
		]);

		const rawVerdicts = {
			lint: { run: false, reason: "ignored by always" },
			unit: { run: false, reason: "skipped unit mistakenly" },
			ios: { run: false, reason: "skipped ios mistakenly" },
			android: { run: true, reason: "ok" },
			desktop: { run: true, reason: "ok" },
			"docs-site": { run: false, reason: "ok" },
		};

		const outcomes = evaluateRunJobs(coreScenario, "strict", cliJobs, rawVerdicts);
		const summary = summarizeEvalRuns([
			{
				runId: "ok-1",
				scenarioId: coreScenario.id,
				scenarioTitle: coreScenario.title,
				deterministicRunEverything: false,
				rigor: "strict",
				promptMode: "names-only",
				repetition: 1,
				runStatus: "ok",
				failureKind: null,
				failureDetail: null,
				cliExitCode: 0,
				cliDurationMs: 100,
				providerLatencyMs: 50,
				httpStatusCode: 200,
				usage: { promptTokens: 200, completionTokens: 100, totalTokens: 300 },
				forwardedExactBytes: true,
				providerError: null,
				jobs: outcomes,
			},
		]);

		expect(summary.modelFalseNegatives.map((fn) => fn.job)).toEqual(["unit", "ios"]);
		expect(summary.gateFalseNegatives.map((fn) => fn.job)).toEqual(["ios"]);
	});

	it("captures a thrown error inside proxy request handling as provider-failed rather than an unhandled rejection", async () => {
		const scenarios = loadScenarios();
		const s1 = scenarios[0];
		if (!s1) {
			throw new Error("missing scenario");
		}

		const dir = mkdtempSync(join(tmpdir(), "mc-proxy-throw-"));
		try {
			const result = await executeMatrix({
				mode: "mock",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios: [s1],
				outputPath: join(dir, "report.md"),
				rawOutputPath: join(dir, "results.json"),
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(2000),
				mockBehavior: () => {
					throw new Error("simulated proxy boom");
				},
				log: () => {},
			});

			expect(result.exitCode).toBe(0);
			expect(result.runs.length).toBe(1);
			expect(result.runs[0]?.runStatus).toBe("provider-failed");
			expect(result.runs[0]?.failureKind).toBe("proxy-internal-error");
			expect(result.runs[0]?.failureDetail).toContain("simulated proxy boom");
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("preserves completed runs in report and JSONL and redacts secrets when an exception is thrown at run 3", async () => {
		const scenarios = loadScenarios().slice(0, 5);
		const dir = mkdtempSync(join(tmpdir(), "mc-exception-run3-"));
		const reportPath = join(dir, "report.md");
		const rawPath = join(dir, "results.json");
		const fakeSecret = "dummy-secret-value-never-leak";
		const simCli = makeSimulatedCliRunner(2000);
		let calls = 0;

		try {
			const result = await executeMatrix({
				mode: "mock",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: reportPath,
				rawOutputPath: rawPath,
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				realApiKey: fakeSecret,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: async (opts) => {
					calls += 1;
					if (calls === 3) {
						throw new Error(`fixture failure carrying ${fakeSecret}`);
					}
					return await simCli(opts);
				},
				log: () => {},
			});

			expect(result.exitCode).toBe(1);
			expect(result.partial).toBe(true);
			expect(result.partialReason).toContain("fixture failure carrying [REDACTED]");
			expect(result.partialReason).not.toContain(fakeSecret);
			expect(result.runs.length).toBe(2);

			const reportText = readFileSync(reportPath, "utf8");
			expect(reportText).toContain("(PARTIAL)");
			expect(reportText).toContain("planned=5, attempted=2, ok=2, provider-failed=0, cli-failed=0");
			expect(reportText).not.toContain(fakeSecret);

			const jsonlLines = readFileSync(result.jsonlOutputPath, "utf8")
				.trim()
				.split("\n")
				.filter((line) => line.length > 0);
			expect(jsonlLines.length).toBe(2);
			expect((JSON.parse(jsonlLines[0] ?? "{}") as SingleRunRecord).scenarioId).toBe(
				scenarios[0]?.id,
			);
			expect((JSON.parse(jsonlLines[1] ?? "{}") as SingleRunRecord).scenarioId).toBe(
				scenarios[1]?.id,
			);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("handles SIGINT on real run.ts in mock mode, preserving completed runs in PARTIAL report and JSONL", async () => {
		const dir = mkdtempSync(join(tmpdir(), "mc-sigint-child-"));
		const reportPath = join(dir, "report.md");
		const rawPath = join(dir, "results.json");
		const jsonlPath = join(dir, "results.jsonl");
		const runScript = join(HARNESS_ROOT, "run.ts");

		try {
			const child = spawn(
				process.execPath,
				[runScript, "--mock", "--output", reportPath, "--raw-output", rawPath],
				{
					cwd: HARNESS_ROOT,
					stdio: ["ignore", "pipe", "pipe"],
				},
			);

			let sentSigint = false;
			const waitForRuns = setInterval(() => {
				if (sentSigint || !existsSync(jsonlPath)) {
					return;
				}
				const lines = readFileSync(jsonlPath, "utf8")
					.trim()
					.split("\n")
					.filter((line) => line.length > 0);
				if (lines.length >= 2) {
					sentSigint = true;
					child.kill("SIGINT");
				}
			}, 50);

			const exitCode = await new Promise<number>((resolveExit, rejectExit) => {
				const hardTimeout = setTimeout(() => {
					clearInterval(waitForRuns);
					child.kill("SIGKILL");
					rejectExit(new Error("run.ts did not exit promptly after SIGINT"));
				}, 15_000);

				child.on("close", (code, signal) => {
					clearInterval(waitForRuns);
					clearTimeout(hardTimeout);
					resolveExit(code ?? (signal ? 130 : 1));
				});
				child.on("error", (err) => {
					clearInterval(waitForRuns);
					clearTimeout(hardTimeout);
					rejectExit(err);
				});
			});

			expect(sentSigint).toBe(true);
			expect(exitCode).toBe(130);
			expect(existsSync(reportPath)).toBe(true);
			expect(existsSync(rawPath)).toBe(true);
			expect(existsSync(jsonlPath)).toBe(true);

			const reportText = readFileSync(reportPath, "utf8");
			expect(reportText).toContain("(PARTIAL)");
			expect(reportText).toContain("interrupted by SIGINT");

			const rawParsed = JSON.parse(readFileSync(rawPath, "utf8")) as {
				metadata: { partial: boolean; attemptedRequests: number; plannedRequests: number };
				runs: SingleRunRecord[];
			};
			const jsonlLines = readFileSync(jsonlPath, "utf8")
				.trim()
				.split("\n")
				.filter((line) => line.length > 0);

			expect(rawParsed.metadata.partial).toBe(true);
			expect(rawParsed.metadata.plannedRequests).toBe(480);
			expect(rawParsed.runs.length).toBeGreaterThanOrEqual(2);
			expect(rawParsed.runs.length).toBeLessThan(480);
			expect(jsonlLines.length).toBe(rawParsed.runs.length);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	}, 20_000);

	it("stops the matrix with exit 2 and a PARTIAL report after 10 consecutive non-ok runs", async () => {
		const scenarios = loadScenarios().slice(0, 12);
		const dir = mkdtempSync(join(tmpdir(), "mc-consec-10-"));
		const reportPath = join(dir, "report.md");

		try {
			const result = await executeMatrix({
				mode: "mock",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: reportPath,
				rawOutputPath: join(dir, "results.json"),
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(2000),
				mockBehavior: () => ({ statusCode: 500 }),
				log: () => {},
			});

			expect(MAX_CONSECUTIVE_NON_OK_RUNS).toBe(10);
			expect(result.exitCode).toBe(2);
			expect(result.partial).toBe(true);
			expect(result.partialReason).toContain("10 consecutive non-ok runs");
			expect(result.runs.length).toBe(10);
			expect(result.proxyRequestCount).toBe(10);

			const reportText = readFileSync(reportPath, "utf8");
			expect(reportText).toContain("(PARTIAL)");
			expect(reportText).toContain(
				"planned=12, attempted=10, ok=0, provider-failed=10, cli-failed=0",
			);

			const jsonlLines = readFileSync(result.jsonlOutputPath, "utf8")
				.trim()
				.split("\n")
				.filter((line) => line.length > 0);
			expect(jsonlLines.length).toBe(10);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("does not stop the matrix when 9 consecutive failures are followed by an ok run", async () => {
		const scenarios = loadScenarios().slice(0, 12);
		const dir = mkdtempSync(join(tmpdir(), "mc-consec-9-ok-"));

		try {
			const result = await executeMatrix({
				mode: "mock",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: join(dir, "report.md"),
				rawOutputPath: join(dir, "results.json"),
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(2000),
				mockBehavior: (_ctx, requestNumber) => {
					if (requestNumber === 10) {
						return undefined; // 200 ok resets the streak at run 10
					}
					return { statusCode: 500 };
				},
				log: () => {},
			});

			expect(result.exitCode).toBe(0);
			expect(result.partial).toBe(false);
			expect(result.runs.length).toBe(12);
			expect(result.proxyRequestCount).toBe(12);
			expect(result.summary.coverage.attemptedRuns).toBe(12);
			expect(result.summary.coverage.okRuns).toBe(1);
			expect(result.summary.coverage.providerFailedRuns).toBe(11);

			const jsonlLines = readFileSync(result.jsonlOutputPath, "utf8")
				.trim()
				.split("\n")
				.filter((line) => line.length > 0);
			expect(jsonlLines.length).toBe(12);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("writes repo-relative cliPath and strips home, repo, and tmp paths from all artifacts including failure cases", async () => {
		const scenarios = loadScenarios().slice(0, 3);
		const dir = mkdtempSync(join(tmpdir(), "mc-path-privacy-"));
		const home = homedir();
		const tmp = tmpdir().replace(/\/+$/, "");
		const realCliPath = join(REPO_ROOT, "target", "debug", "monochange");

		expect(toRepoRelativePath(realCliPath)).toBe("target/debug/monochange");
		expect(sanitizeLocalPaths(`err at ${REPO_ROOT}/foo and ${home}/bar and ${tmp}/baz`)).toBe(
			"err at <repo>/foo and <home>/bar and <tmp>/baz",
		);

		const assertNoLocalPaths = (paths: string[]): void => {
			for (const filePath of paths) {
				const content = readFileSync(filePath, "utf8");
				expect(content).not.toContain(home);
				expect(content).not.toContain(REPO_ROOT);
				expect(content).not.toContain(tmp);
			}
		};

		try {
			// Case 1: ok run + provider-failed run + runner exception carrying repo, home, and tmp paths.
			const reportPath = join(dir, "matrix-report.md");
			const rawPath = join(dir, "matrix-results.json");
			const simCli = makeSimulatedCliRunner(2000);
			let calls = 0;

			const matrixResult = await executeMatrix({
				mode: "mock",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: reportPath,
				rawOutputPath: rawPath,
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				cliPath: realCliPath,
				skipCliFreshnessCheck: true,
				cliRunner: async (opts) => {
					calls += 1;
					if (calls === 3) {
						throw new Error(`boom at ${REPO_ROOT}/x, ${home}/secret-dir, and ${tmp}/scratch`);
					}
					return await simCli(opts);
				},
				mockBehavior: (_ctx, requestNumber) => {
					if (requestNumber === 2) {
						return {
							statusCode: 500,
							bodyText: JSON.stringify({
								error: {
									message: `upstream saw ${home}/monosecret.toml and ${REPO_ROOT}/Cargo.toml`,
								},
							}),
						};
					}
					return undefined;
				},
				log: () => {},
			});

			expect(matrixResult.metadata.cliPath).toBe("target/debug/monochange");
			expect(matrixResult.partialReason).toContain("<repo>/x");
			expect(matrixResult.partialReason).toContain("<home>/secret-dir");
			expect(matrixResult.partialReason).toContain("<tmp>/scratch");
			assertNoLocalPaths([reportPath, rawPath, matrixResult.jsonlOutputPath]);

			// Case 2: failed smoke carrying local paths in cliPath, error, and job reasons.
			const smokeReport = join(dir, "smoke-report.md");
			const smokeRaw = join(dir, "smoke-results.json");
			const smokeResult = await executeMatrix({
				mode: "live",
				skipSmoke: false,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios: scenarios.slice(0, 1),
				outputPath: smokeReport,
				rawOutputPath: smokeRaw,
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				realApiKey: "dummy-privacy-smoke-key",
				cliPath: realCliPath,
				skipCliFreshnessCheck: true,
				smokeRunner: async () => ({
					mode: "live",
					cliPath: `${tmp}/monochange-ci-eval-bin-123/monochange`,
					cliVersion: "monochange 0.23.0",
					cliSha256: "0".repeat(64),
					gitSha: "deadbeef",
					exitCode: 1,
					durationMs: 12,
					ok: false,
					httpStatus: 401,
					error: `failed running ${realCliPath} from ${home}/work in ${tmp}/run`,
					jobs: [
						{
							job: "unit",
							run: false,
							wouldRun: false,
							provider: "graph",
							model: "deepseek-v4.1-flash",
							reason: `provider error referencing ${REPO_ROOT}/monochange.toml and ${home}/cfg`,
							hasModelVerdict: false,
						},
					],
				}),
				log: () => {},
			});

			expect(smokeResult.smoke?.cliPath).toBe("target/debug/monochange");
			expect(smokeResult.metadata.cliPath).toBe("target/debug/monochange");
			assertNoLocalPaths([smokeReport, smokeRaw, smokeResult.jsonlOutputPath]);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("points DEFAULT_OPENCODE_GO_URL at inference/go/openai endpoint", () => {
		expect(DEFAULT_OPENCODE_GO_URL).toBe(
			"https://opencode.ai/inference/go/openai/v1/chat/completions",
		);
	});

	it("forwards only x-opencode-session UUID upstream, rejects missing/non-UUID locally, and omits session id from artifacts", async () => {
		const scenarios = loadScenarios().slice(0, 1);
		const dir = mkdtempSync(join(tmpdir(), "mc-session-header-"));
		const seenHeaders: IncomingHttpHeaders[] = [];

		const upstream = createServer((req: IncomingMessage, res: ServerResponse) => {
			seenHeaders.push({ ...req.headers });
			const chunks: Buffer[] = [];
			req.on("data", (c: Buffer) => chunks.push(c));
			req.on("end", () => {
				res.writeHead(200, { "content-type": "application/json" });
				res.end(
					JSON.stringify({
						id: "chatcmpl-upstream-mock",
						object: "chat.completion",
						choices: [
							{
								index: 0,
								message: {
									role: "assistant",
									content: JSON.stringify({
										unit: { run: true, reason: "ok" },
										ios: { run: false, reason: "ok" },
										android: { run: false, reason: "ok" },
										desktop: { run: false, reason: "ok" },
										"docs-site": { run: false, reason: "ok" },
									}),
								},
								finish_reason: "stop",
							},
						],
						usage: { prompt_tokens: 100, completion_tokens: 50, total_tokens: 150 },
					}),
				);
			});
		});

		await new Promise<void>((resolveListen, rejectListen) => {
			upstream.once("error", rejectListen);
			upstream.listen(0, "127.0.0.1", () => resolveListen());
		});
		const upstreamAddr = upstream.address() as AddressInfo;
		const upstreamUrl = `http://127.0.0.1:${upstreamAddr.port}/v1/chat/completions`;
		const sessionUuid = "123e4567-e89b-42d3-a456-426614174000";
		const fakeKey = "sk-proxy-session-test-key";

		try {
			// 1. Valid UUID forwarded unchanged; extra client headers stripped; UUID absent from artifacts.
			const reportPath = join(dir, "ok-report.md");
			const rawPath = join(dir, "ok-results.json");
			const okResult = await executeMatrix({
				mode: "live",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: reportPath,
				rawOutputPath: rawPath,
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				realApiKey: fakeKey,
				upstreamUrl,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(
					2000,
					{
						"x-extra-client-header": "should-not-forward",
						cookie: "session=do-not-forward",
					},
					sessionUuid,
				),
				log: () => {},
			});

			expect(okResult.exitCode).toBe(0);
			expect(okResult.runs[0]?.runStatus).toBe("ok");
			expect(seenHeaders.length).toBe(1);
			expect(seenHeaders[0]?.[OPENCODE_SESSION_HEADER]).toBe(sessionUuid);
			expect(seenHeaders[0]?.authorization).toBe(`Bearer ${fakeKey}`);
			expect(seenHeaders[0]?.["x-extra-client-header"]).toBeUndefined();
			expect(seenHeaders[0]?.cookie).toBeUndefined();

			for (const artifactPath of [reportPath, rawPath, okResult.jsonlOutputPath]) {
				const text = readFileSync(artifactPath, "utf8");
				expect(text).not.toContain(sessionUuid);
				expect(text).not.toContain(fakeKey);
			}

			// 2. Missing x-opencode-session fails locally without hitting upstream.
			const missingResult = await executeMatrix({
				mode: "live",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: join(dir, "missing-report.md"),
				rawOutputPath: join(dir, "missing-results.json"),
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				realApiKey: fakeKey,
				upstreamUrl,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(2000, undefined, null),
				log: () => {},
			});

			expect(seenHeaders.length).toBe(1);
			expect(missingResult.runs[0]?.runStatus).toBe("provider-failed");
			expect(missingResult.runs[0]?.failureKind).toBe("proxy-internal-error");
			expect(missingResult.runs[0]?.failureDetail).toContain("x-opencode-session");

			// 3. Invalid non-UUID x-opencode-session fails locally without hitting upstream.
			const invalidResult = await executeMatrix({
				mode: "live",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: join(dir, "invalid-report.md"),
				rawOutputPath: join(dir, "invalid-results.json"),
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				realApiKey: fakeKey,
				upstreamUrl,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(2000, undefined, "not-a-valid-uuid"),
				log: () => {},
			});

			expect(seenHeaders.length).toBe(1);
			expect(invalidResult.runs[0]?.runStatus).toBe("provider-failed");
			expect(invalidResult.runs[0]?.failureKind).toBe("proxy-internal-error");
			expect(invalidResult.runs[0]?.failureDetail).toContain("x-opencode-session");
		} finally {
			await new Promise<void>((resolveClose) => upstream.close(() => resolveClose()));
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("maps external CLI paths to <external>/monochange, sanitizes /private/tmp, /tmp, and encoded home paths, and fails artifact checks on leaks", () => {
		const username = userInfo().username;
		expect(toRepoRelativePath(`/Users/${username}/scratch-dir/monochange`)).toBe(
			"<external>/monochange",
		);
		expect(toRepoRelativePath("/opt/custom/bin/monochange")).toBe("<external>/monochange");

		const raw = `err /private/tmp/run1 and /tmp/run2 and -Users-${username}-worktree-monochange and ${username}`;
		const cleaned = sanitizeLocalPaths(raw);
		expect(cleaned).not.toContain("/private/tmp");
		expect(cleaned).not.toContain("/tmp/");
		expect(cleaned).not.toContain(`-Users-${username}`);
		expect(cleaned).not.toContain(username);

		const dir = mkdtempSync(join(tmpdir(), "mc-artifact-privacy-check-"));
		try {
			const safeFile = join(dir, "safe.md");
			const badPathFile = join(dir, "bad-path.md");
			const badUserFile = join(dir, "bad-user.md");
			writeFileSync(safeFile, "CLI binary: `<external>/monochange`\n", "utf8");
			writeFileSync(badPathFile, "leaked /private/tmp/foo/bar\n", "utf8");
			writeFileSync(badUserFile, `leaked ${username}\n`, "utf8");

			expect(() => assertSafeArtifactFiles([safeFile], null)).not.toThrow();
			expect(() => assertSafeArtifactFiles([badPathFile], null)).toThrow(/PRIVACY VIOLATION/);
			expect(() => assertSafeArtifactFiles([badUserFile], null)).toThrow(/PRIVACY VIOLATION/);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("validates --api-key-env, reads only that variable, keeps it out of child env, and redacts it from all artifacts", async () => {
		expect(validateApiKeyEnvName("CUSTOM_EVAL_TEST_KEY")).toBe("CUSTOM_EVAL_TEST_KEY");
		expect(() => validateApiKeyEnvName("bad-name")).toThrow(/Invalid --api-key-env/);
		expect(() => validateApiKeyEnvName("123_BAD")).toThrow(/Invalid --api-key-env/);
		expect(() => validateApiKeyEnvName("lower_key")).toThrow(/Invalid --api-key-env/);
		expect(() => validateApiKeyEnvName("PATH")).toThrow(/allowlisted/);

		const customEnvName = "CUSTOM_EVAL_TEST_KEY";
		const fakeCustomKey = "sk-custom-env-secret-987654";
		const fakeDefaultKey = "sk-default-should-not-be-used";
		expect(
			readApiKeyFromEnv(customEnvName, {
				OPENCODE_API_KEY: fakeDefaultKey,
				[customEnvName]: fakeCustomKey,
			}),
		).toBe(fakeCustomKey);
		expect(readApiKeyFromEnv(customEnvName, { OPENCODE_API_KEY: fakeDefaultKey })).toBeNull();

		const originalCustom = process.env[customEnvName];
		process.env[customEnvName] = fakeCustomKey;
		const dir = mkdtempSync(join(tmpdir(), "mc-custom-env-key-"));
		try {
			// Child allowlisted env must never inherit the custom key variable.
			const childEnv = buildAllowlistedEnv({ OPENCODE_GO_API_KEY: "dummy-proxy-key" });
			expect(childEnv[customEnvName]).toBeUndefined();
			expect(childEnv["OPENCODE_GO_API_KEY"]).toBe("dummy-proxy-key");

			const scenarios = loadScenarios().slice(0, 1);
			const reportPath = join(dir, "report.md");
			const rawPath = join(dir, "results.json");
			const result = await executeMatrix({
				mode: "mock",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: reportPath,
				rawOutputPath: rawPath,
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				apiKeyEnvName: customEnvName,
				realApiKey: fakeCustomKey,
				cliPath: "/Users/other/scratch/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: makeSimulatedCliRunner(2000),
				mockBehavior: () => ({
					statusCode: 401,
					bodyText: JSON.stringify({ error: { message: `rejected key ${fakeCustomKey}` } }),
				}),
				log: () => {},
			});

			expect(result.exitCode).toBe(2);
			expect(result.metadata.apiKeyEnvName).toBe(customEnvName);
			expect(result.metadata.cliPath).toBe("<external>/monochange");
			for (const filePath of [reportPath, rawPath, result.jsonlOutputPath]) {
				const content = readFileSync(filePath, "utf8");
				expect(content).not.toContain(fakeCustomKey);
				expect(content).toContain("[REDACTED]");
			}
		} finally {
			if (originalCustom === undefined) {
				delete process.env[customEnvName];
			} else {
				process.env[customEnvName] = originalCustom;
			}
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("stops immediately with exit 2, readable error excerpt, and no further request on 401, 402, 403, and 429 in both matrix and direct smoke", async () => {
		const scenarios = loadScenarios().slice(0, 2);
		const statuses = [401, 402, 403, 429] as const;

		for (const status of statuses) {
			const dir = mkdtempSync(join(tmpdir(), `mc-stop-${status}-`));
			try {
				// 1. Matrix stop test (2 planned scenarios; must stop after request 1).
				const matrixReport = join(dir, "matrix-report.md");
				const matrixRaw = join(dir, "matrix-results.json");
				// oxlint-disable-next-line no-await-in-loop
				const matrixResult = await executeMatrix({
					mode: "mock",
					skipSmoke: true,
					repetitions: 1,
					rigors: ["balanced"],
					promptModes: ["names-only"],
					scenarios,
					outputPath: matrixReport,
					rawOutputPath: matrixRaw,
					cliTimeoutMs: 5000,
					upstreamTimeoutMs: 5000,
					cliPath: "/fake/monochange",
					skipCliFreshnessCheck: true,
					cliRunner: makeSimulatedCliRunner(2000),
					mockBehavior: () => ({
						statusCode: status,
						bodyText: JSON.stringify({
							error: { message: `provider rejected with status ${status}` },
						}),
					}),
					log: () => {},
				});

				expect(matrixResult.exitCode).toBe(2);
				expect(matrixResult.partial).toBe(true);
				expect(matrixResult.proxyRequestCount).toBe(1);
				expect(matrixResult.runs.length).toBe(1);
				expect(matrixResult.runs[0]?.httpStatusCode).toBe(status);
				const matrixMd = readFileSync(matrixReport, "utf8");
				expect(matrixMd).toContain("(PARTIAL)");
				expect(matrixMd).toContain(`HTTP ${status}`);
				expect(matrixMd).toContain(`provider rejected with status ${status}`);

				// 2. Direct smoke stop test (must send 0 matrix requests).
				const smokeReport = join(dir, "smoke-report.md");
				const smokeRaw = join(dir, "smoke-results.json");
				// oxlint-disable-next-line no-await-in-loop
				const smokeResult = await executeMatrix({
					mode: "live",
					skipSmoke: false,
					repetitions: 1,
					rigors: ["balanced"],
					promptModes: ["names-only"],
					scenarios,
					outputPath: smokeReport,
					rawOutputPath: smokeRaw,
					cliTimeoutMs: 5000,
					upstreamTimeoutMs: 5000,
					realApiKey: "dummy-smoke-stop-key",
					cliPath: "/fake/monochange",
					skipCliFreshnessCheck: true,
					smokeRunner: async () => ({
						mode: "live",
						cliPath: "/fake/monochange",
						cliVersion: "monochange 0.23.0",
						cliSha256: "0".repeat(64),
						gitSha: "deadbeef",
						exitCode: 0,
						durationMs: 30,
						ok: false,
						httpStatus: status,
						error: `Direct smoke failed (unit): opencode-go returned HTTP ${status}: smoke error body ${status}`,
						jobs: [],
					}),
					log: () => {},
				});

				expect(smokeResult.exitCode).toBe(2);
				expect(smokeResult.partial).toBe(true);
				expect(smokeResult.proxyRequestCount).toBe(0);
				expect(smokeResult.runs.length).toBe(0);
				const smokeMd = readFileSync(smokeReport, "utf8");
				expect(smokeMd).toContain("(PARTIAL)");
				expect(smokeMd).toContain(`HTTP ${status}`);
				expect(smokeMd).toContain(`smoke error body ${status}`);
			} finally {
				rmSync(dir, { recursive: true, force: true });
			}
		}
	});

	it("validates provider/model options, requires --model on openrouter, and refuses all DeepSeek Pro variants before smoke or any request", async () => {
		expect(validateEvalProvider("opencode-go")).toBe("opencode-go");
		expect(validateEvalProvider("openrouter")).toBe("openrouter");
		expect(() => validateEvalProvider("anthropic")).toThrow(/Invalid --provider/);
		expect(DEFAULT_OPENROUTER_URL).toBe("https://openrouter.ai/api/v1/chat/completions");

		expect(resolveProviderAndModel("opencode-go")).toEqual({
			provider: "opencode-go",
			model: DEFAULT_OPENCODE_GO_MODEL,
		});
		expect(() => resolveProviderAndModel("openrouter")).toThrow(/--model <id> is required/);
		expect(() => resolveProviderAndModel("openrouter", "   ")).toThrow(/--model <id> is required/);

		for (const allowed of [
			"deepseek-v4.1-flash",
			"deepseek/deepseek-v4.1-flash",
			"deepseek/deepseek-v4.1-flash-1017",
		]) {
			expect(() => assertModelAllowed(allowed)).not.toThrow();
			expect(resolveProviderAndModel("openrouter", allowed)).toEqual({
				provider: "openrouter",
				model: allowed,
			});
		}

		for (const banned of [
			"deepseek-v4-pro",
			"opencode-go/deepseek-v4-pro",
			"deepseek/deepseek-v4-pro-0813",
			"~deepseek/deepseek-pro-latest",
			"DEEPSEEK/DEEPSEEK-PRO-LATEST",
			"DEEPSEEK-V4-PRO:latest",
		]) {
			expect(() => assertModelAllowed(banned)).toThrow(/Refused banned model/);
			expect(() => resolveProviderAndModel("opencode-go", banned)).toThrow(/Refused banned model/);
			expect(() => resolveProviderAndModel("openrouter", banned)).toThrow(/Refused banned model/);
		}

		// Confirm executeMatrix rejects banned models BEFORE smoke test and before any request.
		let calledSmoke = false;
		let calledRunner = false;
		const dir = mkdtempSync(join(tmpdir(), "mc-eval-banned-model-"));
		try {
			const scenarios = loadScenarios().slice(0, 1);
			await expect(
				executeMatrix({
					mode: "live",
					provider: "openrouter",
					model: "~deepseek/deepseek-pro-latest",
					skipSmoke: false,
					repetitions: 1,
					rigors: ["balanced"],
					promptModes: ["names-only"],
					scenarios,
					outputPath: join(dir, "report.md"),
					rawOutputPath: join(dir, "results.json"),
					cliTimeoutMs: 5000,
					upstreamTimeoutMs: 5000,
					realApiKey: "fake-should-never-be-used",
					cliPath: "/fake/monochange",
					skipCliFreshnessCheck: true,
					smokeRunner: async () => {
						calledSmoke = true;
						throw new Error("smoke should not be called");
					},
					cliRunner: async () => {
						calledRunner = true;
						throw new Error("cli should not be called");
					},
					log: () => {},
				}),
			).rejects.toThrow(/Refused banned model/);
			expect(calledSmoke).toBe(false);
			expect(calledRunner).toBe(false);
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	it("preserves openrouter provider/reasoning fields across modes, strips extra headers, and records routed upstream provider and cost", async () => {
		const upstreamRequests: Array<{
			headers: IncomingHttpHeaders;
			rawBody: string;
			body: Record<string, unknown>;
		}> = [];

		const upstream = createServer((req: IncomingMessage, res: ServerResponse) => {
			const chunks: Buffer[] = [];
			req.on("data", (chunk: Buffer) => chunks.push(chunk));
			req.on("end", () => {
				const rawBody = Buffer.concat(chunks).toString("utf8");
				upstreamRequests.push({
					headers: { ...req.headers },
					rawBody,
					body: JSON.parse(rawBody) as Record<string, unknown>,
				});

				const content = JSON.stringify({
					unit: { run: true, reason: "core changed" },
					ios: { run: true, reason: "ios depends on core" },
					android: { run: true, reason: "android depends on core" },
					desktop: { run: true, reason: "desktop depends on core" },
					"docs-site": { run: false, reason: "docs untouched" },
				});
				res.writeHead(200, { "content-type": "application/json" });
				res.end(
					JSON.stringify({
						id: "chatcmpl-or-test",
						object: "chat.completion",
						provider: "DeepInfra",
						choices: [{ index: 0, message: { role: "assistant", content } }],
						usage: {
							prompt_tokens: 300,
							completion_tokens: 90,
							total_tokens: 390,
							cost: 0.00042,
						},
					}),
				);
			});
		});

		await new Promise<void>((resolveListen) => {
			upstream.listen(0, "127.0.0.1", () => resolveListen());
		});
		const upstreamAddress = upstream.address() as AddressInfo;
		const upstreamUrl = `http://127.0.0.1:${upstreamAddress.port}/api/v1/chat/completions`;

		const dir = mkdtempSync(join(tmpdir(), "mc-eval-openrouter-proxy-"));
		const sentBodies: string[] = [];
		const openRouterSimCli = async (options: RunCiDecideOptions): Promise<RunCiDecideResult> => {
			const bodyObj = {
				model: "deepseek/deepseek-chat",
				temperature: 0,
				provider: { sort: "throughput" },
				reasoning: { effort: "low" },
				messages: [
					{ role: "system", content: "You are monochange's CI gatekeeper." },
					{
						role: "user",
						content:
							'Jobs with graph verdicts: [{"default": String("run"), "graph": String("y"), "job": String("unit"), "reason": String("affected"), "rigor": String("balanced")}].',
					},
				],
			};
			const rawBody = JSON.stringify(bodyObj);
			sentBodies.push(rawBody);
			const response = await fetch(options.apiUrl ?? "", {
				method: "POST",
				headers: {
					"content-type": "application/json",
					authorization: `Bearer ${options.apiKeyForEnv ?? ""}`,
					[OPENCODE_SESSION_HEADER]: randomUUID(),
					"http-referer": "https://example.invalid/should-not-forward",
					"x-title": "should-not-forward",
					"x-custom-id": "strip-me",
				},
				body: rawBody,
			});
			const parsed = (await response.json()) as {
				choices?: Array<{ message?: { content?: string } }>;
			};
			const decisions = JSON.parse(parsed.choices?.[0]?.message?.content ?? "{}") as Record<
				string,
				{ run: boolean; reason: string }
			>;
			const jobs = JOB_IDS.map((job) =>
				job === "lint"
					? makeRecord("lint", true, "always")
					: makeRecord(
							job,
							decisions[job]?.run ?? false,
							`default skip, rigor balanced: model said ${decisions[job]?.run ? "run" : "skip"} (${decisions[job]?.reason ?? ""}); graph: run`,
						),
			);
			const report: CiDecideReport = {
				repo_id: "local:test",
				decision: "y",
				run: true,
				unconditional: false,
				provider: "openrouter",
				model: "deepseek/deepseek-chat",
				reason: "ok",
				jobs,
			};
			return {
				exitCode: 0,
				stdout: JSON.stringify(report),
				stderr: "",
				durationMs: 25,
				timedOut: false,
				report,
				parseError: null,
			};
		};

		try {
			const scenarios = loadScenarios().filter((s) => s.id === "05-core-logic-change");
			const result = await executeMatrix({
				mode: "live",
				provider: "openrouter",
				model: "deepseek/deepseek-chat",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only", "names-plus-diffs"],
				scenarios,
				outputPath: join(dir, "report.md"),
				rawOutputPath: join(dir, "results.json"),
				cliTimeoutMs: 5000,
				upstreamTimeoutMs: 5000,
				apiKeyEnvName: "OPENROUTER_API_KEY",
				realApiKey: "fake-openrouter-secret-key",
				upstreamUrl,
				cliPath: "/fake/monochange",
				skipCliFreshnessCheck: true,
				cliRunner: openRouterSimCli,
				log: () => {},
			});

			expect(result.exitCode).toBe(0);
			expect(upstreamRequests.length).toBe(2);

			for (const captured of upstreamRequests) {
				expect(captured.headers["authorization"]).toBe("Bearer fake-openrouter-secret-key");
				expect(captured.headers["content-type"]).toBe("application/json");
				expect(captured.headers[OPENCODE_SESSION_HEADER]).toBeUndefined();
				expect(captured.headers["http-referer"]).toBeUndefined();
				expect(captured.headers["x-title"]).toBeUndefined();
				expect(captured.headers["x-custom-id"]).toBeUndefined();
				expect(captured.body["provider"]).toEqual({ sort: "throughput" });
				expect(captured.body["reasoning"]).toEqual({ effort: "low" });
			}

			// names-only forwards exact bytes byte-for-byte
			expect(upstreamRequests[0]?.rawBody).toBe(sentBodies[0]);
			// names-plus-diffs modifies ONLY the user message and preserves provider/reasoning/system
			const diffsBody = upstreamRequests[1]?.body;
			const diffsMessages = diffsBody?.["messages"] as Array<{ role: string; content: string }>;
			expect(diffsMessages[0]?.content).toBe("You are monochange's CI gatekeeper.");
			expect(diffsMessages[1]?.content).toContain(
				"Additional pull request context and diff snippets:",
			);

			expect(result.runs.length).toBe(2);
			expect(result.runs[0]?.upstreamProvider).toBe("DeepInfra");
			expect(result.runs[0]?.usage?.cost).toBe(0.00042);
		} finally {
			rmSync(dir, { recursive: true, force: true });
			await new Promise<void>((resolveClose) => upstream.close(() => resolveClose()));
		}
	});

	it("runs both opencode-go and openrouter end-to-end with the built CLI against mock upstreams and stops openrouter on fatal 402/429", async () => {
		const cliPath = resolveMonochangeCli();
		const capturedRequests: Array<{
			route: string;
			headers: IncomingHttpHeaders;
			body: Record<string, unknown>;
		}> = [];
		let failOpenRouterWithStatus: number | null = null;

		const upstream = createServer((req: IncomingMessage, res: ServerResponse) => {
			const chunks: Buffer[] = [];
			req.on("data", (chunk: Buffer) => chunks.push(chunk));
			req.on("end", () => {
				const body = JSON.parse(Buffer.concat(chunks).toString("utf8")) as Record<string, unknown>;
				const route = req.url ?? "";
				capturedRequests.push({ route, headers: { ...req.headers }, body });

				if (route === "/openrouter" && failOpenRouterWithStatus !== null) {
					res.writeHead(failOpenRouterWithStatus, { "content-type": "application/json" });
					res.end(
						JSON.stringify({
							error: { message: `mock openrouter fatal ${failOpenRouterWithStatus}` },
						}),
					);
					return;
				}

				const content = JSON.stringify({
					unit: { run: true, reason: "core changed" },
					ios: { run: true, reason: "ios depends on core" },
					android: { run: true, reason: "android depends on core" },
					desktop: { run: true, reason: "desktop depends on core" },
					"docs-site": { run: false, reason: "docs untouched" },
				});
				res.writeHead(200, { "content-type": "application/json" });
				res.end(
					JSON.stringify({
						id: "chatcmpl-built-cli",
						object: "chat.completion",
						...(route === "/openrouter" ? { provider: "Novita" } : {}),
						choices: [{ index: 0, message: { role: "assistant", content } }],
						usage: {
							prompt_tokens: 200,
							completion_tokens: 80,
							total_tokens: 280,
							...(route === "/openrouter" ? { cost: 0.00025 } : {}),
						},
					}),
				);
			});
		});

		await new Promise<void>((resolveListen) => {
			upstream.listen(0, "127.0.0.1", () => resolveListen());
		});
		const addr = upstream.address() as AddressInfo;
		const baseUrl = `http://127.0.0.1:${addr.port}`;
		const scenarios = loadScenarios().filter((s) => s.id === "05-core-logic-change");
		const dir = mkdtempSync(join(tmpdir(), "mc-eval-built-cli-providers-"));

		try {
			// 1. opencode-go with built CLI
			const goResult = await executeMatrix({
				mode: "live",
				provider: "opencode-go",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: join(dir, "go-report.md"),
				rawOutputPath: join(dir, "go-results.json"),
				cliTimeoutMs: 15_000,
				upstreamTimeoutMs: 10_000,
				apiKeyEnvName: "OPENCODE_API_KEY",
				realApiKey: "fake-go-built-cli-key",
				upstreamUrl: `${baseUrl}/opencode-go`,
				cliPath,
				log: () => {},
			});

			expect(goResult.exitCode).toBe(0);
			expect(goResult.runs[0]?.runStatus).toBe("ok");
			const goReq = capturedRequests.find((entry) => entry.route === "/opencode-go");
			expect(goReq).toBeDefined();
			expect(goReq?.headers["authorization"]).toBe("Bearer fake-go-built-cli-key");
			expect(typeof goReq?.headers[OPENCODE_SESSION_HEADER]).toBe("string");
			expect(goReq?.body["model"]).toBe("deepseek-v4.1-flash");
			expect(goReq?.body["provider"]).toBeUndefined();
			expect(goReq?.body["reasoning"]).toBeUndefined();

			// 2. openrouter with built CLI
			const orResult = await executeMatrix({
				mode: "live",
				provider: "openrouter",
				model: "deepseek/deepseek-chat",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only", "names-plus-diffs"],
				scenarios,
				outputPath: join(dir, "or-report.md"),
				rawOutputPath: join(dir, "or-results.json"),
				cliTimeoutMs: 15_000,
				upstreamTimeoutMs: 10_000,
				apiKeyEnvName: "OPENROUTER_API_KEY",
				realApiKey: "fake-or-built-cli-key",
				upstreamUrl: `${baseUrl}/openrouter`,
				cliPath,
				skipCliFreshnessCheck: true,
				log: () => {},
			});

			expect(orResult.exitCode).toBe(0);
			expect(orResult.runs.length).toBe(2);
			expect(orResult.runs[0]?.runStatus).toBe("ok");
			expect(orResult.runs[0]?.upstreamProvider).toBe("Novita");
			expect(orResult.runs[0]?.usage?.cost).toBe(0.00025);
			const orReqs = capturedRequests.filter((entry) => entry.route === "/openrouter");
			expect(orReqs.length).toBe(2);
			for (const orReq of orReqs) {
				expect(orReq.headers["authorization"]).toBe("Bearer fake-or-built-cli-key");
				expect(orReq.headers[OPENCODE_SESSION_HEADER]).toBeUndefined();
				expect(orReq.headers["http-referer"]).toBeUndefined();
				expect(orReq.headers["x-title"]).toBeUndefined();
				expect(orReq.body["model"]).toBe("deepseek/deepseek-chat");
				// Once #926 merges its openrouter preset fields into the CLI, assert exact values here:
				if (orReq.body["provider"] !== undefined) {
					expect(orReq.body["provider"]).toEqual({ sort: "throughput" });
				}
				if (orReq.body["reasoning"] !== undefined) {
					expect(orReq.body["reasoning"]).toEqual({ effort: "low" });
				}
			}

			// 3. openrouter fatal 402 stop with built CLI sends no second request
			failOpenRouterWithStatus = 402;
			const countBeforeFatal = capturedRequests.filter((e) => e.route === "/openrouter").length;
			const fatalResult = await executeMatrix({
				mode: "live",
				provider: "openrouter",
				model: "deepseek/deepseek-chat",
				skipSmoke: true,
				repetitions: 2,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: join(dir, "or-fatal-report.md"),
				rawOutputPath: join(dir, "or-fatal-results.json"),
				cliTimeoutMs: 15_000,
				upstreamTimeoutMs: 10_000,
				apiKeyEnvName: "OPENROUTER_API_KEY",
				realApiKey: "fake-or-fatal-key",
				upstreamUrl: `${baseUrl}/openrouter`,
				cliPath,
				skipCliFreshnessCheck: true,
				log: () => {},
			});

			expect(fatalResult.exitCode).toBe(2);
			expect(fatalResult.partial).toBe(true);
			expect(capturedRequests.filter((e) => e.route === "/openrouter").length).toBe(
				countBeforeFatal + 1,
			);
			expect(readFileSync(join(dir, "or-fatal-report.md"), "utf8")).toContain("HTTP 402");
		} finally {
			rmSync(dir, { recursive: true, force: true });
			await new Promise<void>((resolveClose) => upstream.close(() => resolveClose()));
		}
	}, 30_000);

	it("records routed upstream providers and cost in coverage and renders --compare-results against a fixture baseline", async () => {
		const scenarios = loadScenarios().filter((s) => s.id === "05-core-logic-change");
		const coreScenario = scenarios[0];
		if (!coreScenario) {
			throw new Error("missing 05-core-logic-change");
		}

		// Build a small baseline results.json fixture (simulating an earlier opencode-go run
		// with 1 ok run having 1 model FN and 1 timeout run).
		const okJobs = evaluateRunJobs(
			coreScenario,
			"balanced",
			new Map([
				["lint", { run: true, wouldRun: true, reason: "always", unconditional: false }],
				["unit", { run: true, wouldRun: true, reason: "model said run", unconditional: false }],
				["ios", { run: false, wouldRun: false, reason: "model said skip", unconditional: false }],
				["android", { run: true, wouldRun: true, reason: "model said run", unconditional: false }],
				["desktop", { run: true, wouldRun: true, reason: "model said run", unconditional: false }],
				[
					"docs-site",
					{ run: false, wouldRun: false, reason: "model said skip", unconditional: false },
				],
			]),
			{
				unit: { run: true, reason: "core changed" },
				ios: { run: false, reason: "missed ios" },
				android: { run: true, reason: "core changed" },
				desktop: { run: true, reason: "core changed" },
				"docs-site": { run: false, reason: "docs untouched" },
			},
		);
		const failedJobs = evaluateRunJobs(
			coreScenario,
			"balanced",
			new Map([
				["lint", { run: true, wouldRun: true, reason: "always", unconditional: false }],
				["unit", { run: true, wouldRun: true, reason: "graph: run", unconditional: false }],
				["ios", { run: false, wouldRun: false, reason: "model: none", unconditional: false }],
				["android", { run: false, wouldRun: false, reason: "model: none", unconditional: false }],
				["desktop", { run: false, wouldRun: false, reason: "model: none", unconditional: false }],
				["docs-site", { run: false, wouldRun: false, reason: "model: none", unconditional: false }],
			]),
			null,
		);

		const baselineRuns: SingleRunRecord[] = [
			{
				runId: "base-1",
				scenarioId: coreScenario.id,
				scenarioTitle: coreScenario.title,
				deterministicRunEverything: false,
				rigor: "balanced",
				promptMode: "names-only",
				repetition: 1,
				runStatus: "ok",
				failureKind: null,
				failureDetail: null,
				cliExitCode: 0,
				cliDurationMs: 9100,
				providerLatencyMs: 9000,
				httpStatusCode: 200,
				usage: { promptTokens: 500, completionTokens: 200, totalTokens: 700 },
				forwardedExactBytes: true,
				providerError: null,
				jobs: okJobs,
			},
			{
				runId: "base-2",
				scenarioId: coreScenario.id,
				scenarioTitle: coreScenario.title,
				deterministicRunEverything: false,
				rigor: "balanced",
				promptMode: "names-only",
				repetition: 2,
				runStatus: "provider-failed",
				failureKind: "cli-timeout",
				failureDetail: "operation timed out",
				cliExitCode: 0,
				cliDurationMs: 15_000,
				providerLatencyMs: 18_500,
				httpStatusCode: 200,
				usage: null,
				forwardedExactBytes: true,
				providerError: null,
				jobs: failedJobs,
			},
		];
		const baselineSummary = summarizeEvalRuns(baselineRuns);
		const baselineArtifact: RawEvalArtifact = {
			metadata: {
				mode: "live",
				partial: false,
				partialReason: null,
				startedAt: "2026-12-01T18:36:47.864Z",
				finishedAt: "2026-12-01T20:02:20.906Z",
				taskASha: "6c6ac1254ed8a7cf152d0f903d444dc515ecd800",
				branchSha: "130a8a792a5b274de92e4a9dbbb5e04c0428339c",
				cliPath: "<external>/monochange",
				cliVersion: "monochange 0.23.0",
				cliSha256: "0".repeat(64),
				apiKeyEnvName: "OPENCODE_API_KEY",
				modelName: "deepseek-v4.1-flash",
				providerName: "opencode-go",
				plannedRequests: 2,
				attemptedRequests: 2,
				okRuns: 1,
				providerFailedRuns: 1,
				cliFailedRuns: 0,
				repetitions: 2,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				smoke: null,
			},
			summary: baselineSummary,
			runs: baselineRuns,
		};

		const dir = mkdtempSync(join(tmpdir(), "mc-eval-compare-fixture-"));
		try {
			const baselinePath = join(dir, "baseline-results.json");
			writeFileSync(baselinePath, `${JSON.stringify(baselineArtifact, null, "\t")}\n`, "utf8");
			const loaded = loadBaselineArtifact(baselinePath);
			expect(loaded.metadata.providerName).toBe("opencode-go");
			expect(loaded.summary.coverage.failureKinds["cli-timeout"]).toBe(1);

			const reportPath = join(dir, "or-compare-report.md");
			const rawPath = join(dir, "or-compare-results.json");
			const cliPath = resolveMonochangeCli();
			const result = await executeMatrix({
				mode: "mock",
				provider: "openrouter",
				model: "deepseek/deepseek-chat",
				skipSmoke: true,
				repetitions: 1,
				rigors: ["balanced"],
				promptModes: ["names-only"],
				scenarios,
				outputPath: reportPath,
				rawOutputPath: rawPath,
				compareResultsPath: baselinePath,
				cliTimeoutMs: 15_000,
				upstreamTimeoutMs: 10_000,
				cliPath,
				skipCliFreshnessCheck: true,
				log: () => {},
			});

			expect(result.exitCode).toBe(0);
			const md = readFileSync(reportPath, "utf8");
			expect(md).toContain("- **Provider / model:** `openrouter` / `deepseek/deepseek-chat`");
			expect(md).toContain("- **Routed upstream providers:** `MockUpstream`=1");
			expect(md).toContain("- **Reported usage cost:** $0.000120 (1 requests)");
			expect(md).toContain("## Comparison with baseline run");
			expect(md).toContain(
				"### Raw model FN/FP and latency by prompt mode and rigor (`ok` runs only)",
			);
			expect(md).toContain("### Failure kinds by prompt mode and rigor");
			expect(md).toContain("cli-timeout=1");
			expect(md).toContain(
				"### Gate metrics by prompt mode and rigor (not comparable — gate rules changed)",
			);
			expect(md).toContain("**Not comparable:** Gate decision rules changed");
			expect(md).not.toContain("## Raw per-scenario JSON");
			expect(md).not.toContain(baselinePath);
			expect(md).toContain("## Raw records");
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	}, 20_000);
});
