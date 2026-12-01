import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

import { buildAllowlistedEnv, redactSecret } from "./cli.ts";
import { classifyFatalError, parseModelVerdicts, startEvalProxy } from "./proxy.ts";
import { assertNoSecretInFiles } from "./report.ts";
import { loadScenarios } from "./scenarios.ts";
import { evaluateRunJobs, summarizeEvalRuns } from "./score.ts";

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
			// Reject missing or wrong Authorization header.
			const unauth = await fetch(proxy.url, {
				method: "POST",
				headers: { "content-type": "application/json" },
				body: JSON.stringify({ model: "deepseek-v4.1-flash", messages: [] }),
			});
			expect(unauth.status).toBe(401);

			// Valid dummy key in names-only mode forwards exact bytes.
			proxy.setContext({ scenario, promptMode: "names-only", repetition: 1 });
			const validRes = await fetch(proxy.url, {
				method: "POST",
				headers: {
					"content-type": "application/json",
					authorization: `Bearer ${proxy.dummyApiKey}`,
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
			const capture = proxy.consumeLastCapture();
			expect(capture?.forwardedExactBytes).toBe(true);
			expect(capture?.statusCode).toBe(200);
		} finally {
			await proxy.close();
		}
	});

	it("scores model FNs and gate FNs separately", () => {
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
				scenarioId: coreScenario.id,
				scenarioTitle: coreScenario.title,
				deterministicRunEverything: false,
				rigor: "strict",
				promptMode: "names-only",
				repetition: 1,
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

		// Raw model missed both `unit` and `ios` (2 model FNs); gate saved `unit` via strict+graph, leaving only `ios` (1 gate FN).
		expect(summary.modelFalseNegatives.map((fn) => fn.job)).toEqual(["unit", "ios"]);
		expect(summary.gateFalseNegatives.map((fn) => fn.job)).toEqual(["ios"]);
	});
});
