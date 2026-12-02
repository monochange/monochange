import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import {
	renderHoldoutReport,
	renderRecordOrMockReport,
	renderSweepReport,
} from "./decision-v2-report.ts";
import {
	executeV2HoldoutEvaluation,
	executeV2RecordOrMock,
	executeV2Sweep,
	loadCandidateVectorFile,
	loadRecordingFile,
} from "./decision-v2-runner.ts";
import { V2_SCENARIO_DIR } from "./decision-v2-scenarios.ts";
import { isMonotonicThresholds, type V2RecordingFile } from "./decision-v2-types.ts";

const tempDirs: string[] = [];

function makeTempDir(prefix: string): string {
	const dir = mkdtempSync(join(tmpdir(), prefix));
	tempDirs.push(dir);
	return dir;
}

afterEach(() => {
	while (tempDirs.length > 0) {
		const dir = tempDirs.pop();
		if (dir) {
			rmSync(dir, { recursive: true, force: true });
		}
	}
});

async function startFakeUpstream(
	handler: (req: IncomingMessage, body: string, res: ServerResponse) => void,
): Promise<{ url: string; close: () => Promise<void> }> {
	const server = createServer((req, res) => {
		const chunks: Buffer[] = [];
		req.on("data", (chunk: Buffer) => {
			chunks.push(chunk);
		});
		req.on("end", () => {
			handler(req, Buffer.concat(chunks).toString("utf8"), res);
		});
	});

	await new Promise<void>((resolvePromise, rejectPromise) => {
		server.once("error", rejectPromise);
		server.listen(0, "127.0.0.1", () => {
			resolvePromise();
		});
	});

	const address = server.address();
	if (!address || typeof address === "string") {
		throw new Error("Failed to bind fake upstream server");
	}

	return {
		url: `http://127.0.0.1:${String(address.port)}/v1/systemone`,
		close: () =>
			new Promise<void>((resolvePromise, rejectPromise) => {
				server.close((error) => {
					if (error) {
						rejectPromise(error);
					} else {
						resolvePromise();
					}
				});
			}),
	};
}

describe("decision-v2 offline tuning harness", () => {
	it("runs mock preflight, catches planted misses, sweeps a monotonic frozen vector, evaluates holdout pass/fail, and refuses to sweep holdout data", async () => {
		const outDir = makeTempDir("mc-v2-e2e-");
		const tuneRecPath = join(outDir, "tune-mock.json");
		const vectorPath = join(outDir, "candidate-vector.json");
		const holdoutRecPath = join(outDir, "holdout-mock.json");

		const tuneMock = await executeV2RecordOrMock({
			mode: "mock",
			split: "tune",
			recordingOutputPath: tuneRecPath,
			concurrency: 4,
		});

		expect(tuneMock.exitCode).toBe(0);
		expect(tuneMock.recording.split).toBe("tune");
		expect(tuneMock.summary.scenarioCount).toBe(20);
		expect(tuneMock.recording.partial).toBe(false);

		// Planted misses must be caught at provisional defaults (0.70 / 0.50 / 0.30 / 0.05)
		const lunaSummary = tuneMock.summary.perModel["gpt-6-luna-decision"];
		const geminiSummary = tuneMock.summary.perModel["gemini-decision-1"];
		expect(lunaSummary).toBeDefined();
		expect(geminiSummary).toBeDefined();
		expect(lunaSummary?.byRigor.balanced.gateFn).toBeGreaterThanOrEqual(1);
		expect(lunaSummary?.byRigor.strict.gateFn).toBeGreaterThanOrEqual(1);
		expect(geminiSummary?.byRigor.balanced.gateFn).toBeGreaterThanOrEqual(1);
		expect(geminiSummary?.byRigor.lenient.gateFn).toBeGreaterThanOrEqual(1);
		expect(geminiSummary?.byRigor.pedantic.gateFp).toBeGreaterThanOrEqual(1);

		const preflightReport = renderRecordOrMockReport({
			recording: tuneMock.recording,
			summary: tuneMock.summary,
		});
		expect(preflightReport).toContain("v2-08-desktop-menus-and-icon");
		expect(preflightReport).not.toContain("Authorization:");

		// Sweep the tune recording and produce a monotonic frozen candidate vector
		const loadedRecording = loadRecordingFile(tuneRecPath);
		const sweep = await executeV2Sweep({
			recording: loadedRecording,
			vectorOutputPath: vectorPath,
			concurrency: 4,
		});

		expect(sweep.candidateVector.split).toBe("tune");
		expect(isMonotonicThresholds(sweep.candidateVector.thresholds)).toBe(true);
		expect(sweep.candidateVector.zeroFnEdges.balanced).toBe(0.25);
		expect(sweep.candidateVector.zeroFnEdges.strict).toBe(0.25);
		expect(sweep.candidateVector.thresholds.balanced).toBe(0.2);
		expect(sweep.candidateVector.thresholds.strict).toBe(0.2);
		expect(sweep.candidateVector.thresholds.pedantic).toBeLessThanOrEqual(
			sweep.candidateVector.thresholds.strict,
		);
		expect(sweep.candidateVector.zeroFnOnTuneHardRigors).toBe(true);
		expect(sweep.verifiedTuneSummary.hardBarPassed).toBe(true);

		const loadedVector = loadCandidateVectorFile(vectorPath);
		expect(loadedVector.thresholds).toEqual(sweep.candidateVector.thresholds);

		const sweepReport = renderSweepReport({ recording: loadedRecording, sweep });
		expect(sweepReport).toContain("Frozen candidate threshold vector");
		expect(sweepReport).toContain("Rigor: `lenient`");

		// Record holdout mock and verify strict tune/holdout separation
		const holdoutMock = await executeV2RecordOrMock({
			mode: "mock",
			split: "holdout",
			recordingOutputPath: holdoutRecPath,
			concurrency: 4,
		});

		await expect(executeV2Sweep({ recording: holdoutMock.recording })).rejects.toThrow(
			/restricted to the "tune" split/i,
		);

		await expect(
			executeV2HoldoutEvaluation({
				recording: tuneMock.recording,
				candidateVector: sweep.candidateVector,
			}),
		).rejects.toThrow(/requires a "holdout" recording/i);

		// Clean holdout passes hard bar
		const holdoutPass = await executeV2HoldoutEvaluation({
			recording: holdoutMock.recording,
			candidateVector: sweep.candidateVector,
			concurrency: 4,
		});
		expect(holdoutPass.exitCode).toBe(0);
		expect(holdoutPass.summary.hardBarPassed).toBe(true);
		expect(holdoutPass.summary.scenarioCount).toBe(20);
		const passReport = renderHoldoutReport({
			recording: holdoutMock.recording,
			candidateVector: sweep.candidateVector,
			summary: holdoutPass.summary,
		});
		expect(passReport).toContain("PASS");

		// Mutate one holdout recording entry to plant a hard miss and prove holdout FAILS
		const poisoned: V2RecordingFile = structuredClone(holdoutMock.recording);
		const targetEntry = poisoned.entries.find(
			(entry) =>
				entry.model === "gpt-6-luna-decision" &&
				entry.scenarioId === "v2-06-apple-plist-and-assets" &&
				entry.rigor === "balanced",
		);
		expect(targetEntry).toBeDefined();
		if (targetEntry) {
			targetEntry.answers["ios"] = { type: "noul", noul: 0.01 };
		}

		const holdoutFail = await executeV2HoldoutEvaluation({
			recording: poisoned,
			candidateVector: sweep.candidateVector,
			concurrency: 4,
		});
		expect(holdoutFail.exitCode).toBe(1);
		expect(holdoutFail.summary.hardBarPassed).toBe(false);
		expect(holdoutFail.summary.hardBarFailures.join("\n")).toContain("gpt-6-luna-decision");
	}, 180_000);

	it("forwards Authorization unchanged in record mode without storing it, enforces caps, and stops with zero retries on 401/402/403/429", async () => {
		const outDir = makeTempDir("mc-v2-record-proxy-");
		const recordingPath = join(outDir, "recorded.json");
		const testKeyEnv = "TEST_DECISION_V2_FAKE_KEY";
		const testSecret = "fake-secret-value-never-store-987654";
		process.env[testKeyEnv] = testSecret;

		const seenAuthHeaders: string[] = [];
		let upstreamHits = 0;

		const upstream = await startFakeUpstream((req, body, res) => {
			upstreamHits += 1;
			seenAuthHeaders.push(String(req.headers["authorization"] ?? ""));
			const parsed = JSON.parse(body) as { questions: Record<string, unknown> };
			const answers: Record<string, { type: "noul"; noul: number }> = {};
			for (const jobId of Object.keys(parsed.questions)) {
				answers[jobId] = { type: "noul", noul: 0.9 };
			}
			res.statusCode = 200;
			res.setHeader("content-type", "application/json");
			res.end(JSON.stringify({ answers, usage: { cost: 0.04 } }));
		});

		try {
			// maxCostUsd = 0.06 allows 2 upstream calls (0.04 + 0.04 = 0.08 >= 0.06 -> stops before 3rd)
			const recorded = await executeV2RecordOrMock({
				mode: "record",
				split: "tune",
				models: ["gpt-6-luna-decision"],
				rigors: ["balanced"],
				apiKeyEnvName: testKeyEnv,
				upstreamUrl: upstream.url,
				maxRequests: 10,
				maxCostUsd: 0.06,
				recordingOutputPath: recordingPath,
			});

			expect(upstreamHits).toBe(2);
			expect(recorded.recording.partial).toBe(true);
			expect(recorded.recording.partialReason).toMatch(/max-cost-usd cap reached/i);
			expect(recorded.exitCode).toBe(2);
			expect(seenAuthHeaders).toEqual([`Bearer ${testSecret}`, `Bearer ${testSecret}`]);

			const rawFile = readFileSync(recordingPath, "utf8");
			expect(rawFile).not.toContain(testSecret);
			expect(rawFile).not.toMatch(/Authorization/i);
			expect(rawFile).not.toMatch(/Bearer\s+/i);
		} finally {
			await upstream.close();
			delete process.env[testKeyEnv];
		}

		// Verify immediate zero-retry stop on each of 401, 402, 403, and 429
		for (const fatalCode of [401, 402, 403, 429]) {
			let fatalHits = 0;
			process.env[testKeyEnv] = testSecret;
			const fatalUpstream = await startFakeUpstream((_req, _body, res) => {
				fatalHits += 1;
				res.statusCode = fatalCode;
				res.setHeader("content-type", "application/json");
				res.end(JSON.stringify({ error: `fatal ${String(fatalCode)}` }));
			});

			try {
				const res = await executeV2RecordOrMock({
					mode: "record",
					split: "tune",
					models: ["gpt-6-luna-decision"],
					rigors: ["balanced"],
					apiKeyEnvName: testKeyEnv,
					upstreamUrl: fatalUpstream.url,
					maxRequests: 10,
					maxCostUsd: 0.1,
				});

				expect(fatalHits).toBe(1);
				expect(res.recording.partial).toBe(true);
				expect(res.recording.partialReason).toContain(String(fatalCode));
				expect(res.exitCode).toBe(2);
			} finally {
				await fatalUpstream.close();
				delete process.env[testKeyEnv];
			}
		}
	}, 60_000);

	it("refuses to run if a scenario file hash differs from split.json", async () => {
		const tamperedDir = makeTempDir("mc-v2-tampered-");
		cpSync(V2_SCENARIO_DIR, tamperedDir, { recursive: true });
		const target = join(tamperedDir, "v2-03-crate-readme-and-changelog.json");
		writeFileSync(target, `${readFileSync(target, "utf8")}\n`, "utf8");

		await expect(
			executeV2RecordOrMock({
				mode: "mock",
				split: "tune",
				scenarioDir: tamperedDir,
			}),
		).rejects.toThrow(/hash mismatch/i);
	});
});
