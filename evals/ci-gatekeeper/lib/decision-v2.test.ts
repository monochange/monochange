import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";

import { afterEach, describe, expect, it } from "vitest";

import { resolveMonochangeCli } from "./cli.ts";
import { startRecordingProxy } from "./decision-v2-proxy.ts";
import {
	renderHoldoutCaptureReport,
	renderHoldoutReport,
	renderRecordOrMockReport,
	renderSweepReport,
} from "./decision-v2-report.ts";
import {
	assertRawValueSafe,
	assertRecordingSafe,
	computeRecordingContentSha256,
	createV2FixtureWorkspace,
	executeV2HoldoutEvaluation,
	executeV2RecordOrMock,
	executeV2Replay,
	executeV2Sweep,
	holdoutMarkerPathFor,
	loadCandidateVectorFile,
	loadRecordingFile,
	runV2CliDecide,
} from "./decision-v2-runner.ts";
import {
	loadV2Scenarios,
	V2_FIXTURE_DIR,
	V2_JOB_IDS,
	V2_SCENARIO_DIR,
} from "./decision-v2-scenarios.ts";
import {
	scoreV2CliRun,
	selectCandidateVectorFromCurves,
	summarizeV2Eval,
} from "./decision-v2-score.ts";
import {
	bpsToThreshold,
	isMonotonicThresholds,
	V2_MAX_CONSECUTIVE_5XX,
	V2_PROVISIONAL_THRESHOLDS,
	V2_SWEEP_GRID_BPS,
	type V2FrozenCandidateVector,
	type V2RecordingEntry,
	type V2RecordingFile,
	type V2SweepCurvePoint,
} from "./decision-v2-types.ts";
import type { CiDecideReport, RigorLevel } from "./types.ts";

const tempDirs: string[] = [];

function makeTempDir(prefix: string): string {
	const dir = mkdtempSync(join(tmpdir(), prefix));
	tempDirs.push(dir);
	return dir;
}

/** Strict test gating: CLI-backed eval tests run ONLY when MONOCHANGE_RUN_EVAL_TESTS=1. */
const runCliEvalTests = process.env["MONOCHANGE_RUN_EVAL_TESTS"] === "1";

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

function makeFakeCiReport(
	changedFiles: readonly string[],
	jobRunMap: (job: (typeof V2_JOB_IDS)[number]) => boolean,
): CiDecideReport {
	const jobs = V2_JOB_IDS.map((job) => {
		const run = jobRunMap(job);
		return {
			id: `dec-${job}`,
			repo_id: "fixture-v2",
			job,
			decision: run ? "run" : "skip",
			run,
			would_run: run,
			unconditional: false,
			provider: "opencode-go-decision",
			model: "gpt-6-luna-decision",
			reason: "test",
			unconditional_reasons: [],
			matched_learned_rules: [],
			affected_packages: [],
			changed_files: [...changedFiles],
			consecutive_skips_on_main: 0,
			duration_red_flag: false,
			threshold_minutes: 0,
			speed_suggestions: [],
			timestamp: new Date().toISOString(),
		};
	});

	return {
		repo_id: "fixture-v2",
		decision: jobs.some((j) => j.run) ? "run" : "skip",
		run: jobs.some((j) => j.run),
		unconditional: false,
		provider: "opencode-go-decision",
		model: "gpt-6-luna-decision",
		reason: "test",
		jobs,
	};
}

function makeSyntheticCurve(zeroFnEdge: number | null): V2SweepCurvePoint[] {
	return V2_SWEEP_GRID_BPS.map((bps) => {
		const threshold = bpsToThreshold(bps);
		const gateFn = zeroFnEdge !== null && threshold <= zeroFnEdge ? 0 : 1;
		return {
			threshold,
			gateMustRun: 5,
			gateMustSkip: 5,
			gateFn,
			gateFp: 0,
			modelMustRun: 5,
			modelMustSkip: 5,
			modelFn: gateFn,
			modelFp: 0,
			perModelGateFn: {
				"gpt-6-luna-decision": gateFn,
				"gemini-decision-1": 0,
			},
			perModelGateFp: {
				"gpt-6-luna-decision": 0,
				"gemini-decision-1": 0,
			},
		};
	});
}

describe("decision-v2 unit guardrails (no CLI binary required)", () => {
	it("never raises lenient during monotonicity clamping and warns when a zero-FN edge hits the 0.05 floor (S2 & N4)", () => {
		const vec = selectCandidateVectorFromCurves({
			sourceMode: "live",
			tuneRecordingSha256: "a".repeat(64),
			cliSha256: "b".repeat(64),
			splitSeed: "test-seed",
			manifestSha256: "c".repeat(64),
			models: ["gpt-6-luna-decision", "gemini-decision-1"],
			curves: {
				// rawLenient = 0.25 - 0.05 = 0.20, rawBalanced = 0.45 - 0.05 = 0.40 -> balanced must lower to 0.20 (lenient stays 0.20!)
				lenient: makeSyntheticCurve(0.25),
				balanced: makeSyntheticCurve(0.45),
				strict: makeSyntheticCurve(0.35),
				// edge at 0.05 floor leaves no 0.05 margin
				pedantic: makeSyntheticCurve(0.05),
			},
		});

		expect(vec.rawPickedBeforeMonotonic).toEqual({
			lenient: 0.2,
			balanced: 0.4,
			strict: 0.3,
			pedantic: 0.05,
		});
		expect(vec.thresholds).toEqual({
			lenient: 0.2,
			balanced: 0.2,
			strict: 0.2,
			pedantic: 0.05,
		});
		expect(isMonotonicThresholds(vec.thresholds)).toBe(true);
		expect(vec.monotonicityConflicts.length).toBeGreaterThanOrEqual(1);
		expect(vec.monotonicityConflicts.join("\n")).toContain("balanced");
		expect(vec.edgeAtFloorRigors).toEqual(["pedantic"]);
	});

	it("marks runs failed on non-2xx recording HTTP status or missing non-always model answers (B1)", () => {
		const { scenarios } = loadV2Scenarios({ split: "tune", verifyFreeze: false });
		const scenario = scenarios.find((s) => s.id === "v2-08-desktop-menus-and-icon");
		expect(scenario).toBeDefined();
		if (!scenario) {
			return;
		}

		const fakeReport = makeFakeCiReport(scenario.changedFiles, () => true);

		const entry503: V2RecordingEntry = {
			scenarioId: scenario.id,
			rigor: "balanced",
			model: "gpt-6-luna-decision",
			requestBody: { model: "gpt-6-luna-decision", state: "s", questions: {} },
			requestBodySha256: "d".repeat(64),
			answers: {},
			httpStatus: 503,
			latencyMs: 12,
			effectiveCostUsd: 0,
			deduplicatedFromCache: false,
		};

		const scored503 = scoreV2CliRun({
			scenario,
			model: "gpt-6-luna-decision",
			rigor: "balanced",
			cliExitCode: 0,
			cliDurationMs: 20,
			report: fakeReport,
			error: null,
			recordingEntry: entry503,
		});
		expect(scored503.ok).toBe(false);
		expect(scored503.error).toMatch(/503/);

		const entryMissingJob: V2RecordingEntry = {
			...entry503,
			httpStatus: 200,
			answers: {
				// omit "desktop" on purpose
				unit: { type: "noul", noul: 0.9 },
				ios: { type: "noul", noul: 0.1 },
				android: { type: "noul", noul: 0.1 },
				"docs-site": { type: "noul", noul: 0.1 },
				"cli-telemetry": { type: "noul", noul: 0.1 },
				web: { type: "noul", noul: 0.1 },
				security: { type: "noul", noul: 0.1 },
			},
		};

		const scoredMissing = scoreV2CliRun({
			scenario,
			model: "gpt-6-luna-decision",
			rigor: "balanced",
			cliExitCode: 0,
			cliDurationMs: 20,
			report: fakeReport,
			error: null,
			recordingEntry: entryMissingJob,
		});
		expect(scoredMissing.ok).toBe(false);
		expect(scoredMissing.error).toMatch(/desktop/);
	});

	it("counts a security FN in a balanced-workspace row under effective strict and fails the hard bar without dropping cells", () => {
		const { scenarios } = loadV2Scenarios({ split: "tune", verifyFreeze: false });
		const scenario = scenarios.find((s) => s.id === "v2-26-rustfmt-config");
		expect(scenario).toBeDefined();
		if (!scenario) {
			return;
		}

		const fullAnswers: Record<string, { type: "noul"; noul: number }> = {};
		for (const job of V2_JOB_IDS) {
			if (job !== "lint") {
				fullAnswers[job] = { type: "noul", noul: 0.9 };
			}
		}

		const makeRunForRigor = (rigor: RigorLevel) => {
			// Fail security ONLY in the balanced-workspace row while strict/pedantic/lenient pass
			const report = makeFakeCiReport(scenario.changedFiles, (job) =>
				rigor === "balanced" && job === "security" ? false : true,
			);
			return scoreV2CliRun({
				scenario,
				model: "gpt-6-luna-decision",
				rigor,
				cliExitCode: 0,
				cliDurationMs: 10,
				report,
				error: null,
				recordingEntry: {
					scenarioId: scenario.id,
					rigor,
					model: "gpt-6-luna-decision",
					requestBody: { model: "gpt-6-luna-decision", state: "s", questions: {} },
					requestBodySha256: "e".repeat(64),
					answers: fullAnswers,
					httpStatus: 200,
					latencyMs: 5,
					effectiveCostUsd: 0,
					deduplicatedFromCache: false,
				},
			});
		};

		const runs = (["lenient", "balanced", "strict", "pedantic"] as const).map(makeRunForRigor);
		const summary = summarizeV2Eval({
			split: "tune",
			scenarioCount: 1,
			models: ["gpt-6-luna-decision"],
			thresholds: V2_PROVISIONAL_THRESHOLDS,
			runs,
			recordingEntries: [],
			requireDefaultModelsForHardBar: false,
		});

		const m = summary.perModel["gpt-6-luna-decision"];
		expect(m).toBeDefined();
		// Security FN in balanced-workspace row must NOT be dropped: it counts under effective strict and fails the hard bar!
		expect(m?.byRigor.lenient.gateFn).toBe(0);
		expect(m?.byRigor.balanced.gateFn).toBe(0);
		expect(m?.byRigor.strict.gateFn).toBe(1);
		expect(m?.byRigor.pedantic.gateFn).toBe(0);
		expect(summary.hardBarPassed).toBe(false);
	});

	it("rejects candidate vectors with zeroFnOnTuneHardRigors=false or missing provenance (B2 & B3)", () => {
		const outDir = makeTempDir("mc-v2-vec-loader-");
		const unverifiedPath = join(outDir, "unverified.json");
		const unverified: V2FrozenCandidateVector = {
			version: 2,
			split: "tune",
			sourceMode: "live",
			tuneRecordingSha256: "1".repeat(64),
			cliSha256: "2".repeat(64),
			splitSeed: "seed",
			manifestSha256: "3".repeat(64),
			models: ["gpt-6-luna-decision", "gemini-decision-1"],
			marginStep: 0.05,
			zeroFnEdges: { lenient: 0.5, balanced: 0.4, strict: 0.3, pedantic: 0.2 },
			rawPickedBeforeMonotonic: { lenient: 0.45, balanced: 0.35, strict: 0.25, pedantic: 0.15 },
			thresholds: { lenient: 0.45, balanced: 0.35, strict: 0.25, pedantic: 0.15 },
			monotonic: true,
			monotonicityConflicts: [],
			edgeAtFloorRigors: [],
			zeroFnOnTuneHardRigors: false,
			createdAt: new Date().toISOString(),
		};
		writeFileSync(unverifiedPath, JSON.stringify(unverified), "utf8");
		expect(() => loadCandidateVectorFile(unverifiedPath)).toThrow(/zeroFnOnTuneHardRigors/i);
	});

	it("enforces proxy safety stops: any 4xx immediate stop, 3 consecutive 5xx stop, missing-cost warning, redirect refusal, and zero secret storage", async () => {
		const testSecret = "fake-secret-value-never-store-987654";

		// 1. Missing-cost warning + Authorization forwarding + incremental entry callback
		const warnings: string[] = [];
		const recordedEntries: V2RecordingEntry[] = [];
		const seenAuthHeaders: string[] = [];
		const okUpstream = await startFakeUpstream((req, _body, res) => {
			seenAuthHeaders.push(String(req.headers["authorization"] ?? ""));
			res.statusCode = 200;
			res.setHeader("content-type", "application/json");
			// Deliberately omit usage/cost to verify warning
			res.end(JSON.stringify({ answers: { unit: { type: "noul", noul: 0.9 } } }));
		});
		try {
			const proxy = await startRecordingProxy({
				upstreamUrl: okUpstream.url,
				maxRequests: 5,
				maxCostUsd: 0.1,
				dedupe: false,
				secretToRedact: testSecret,
				onEntryRecorded: (entry) => {
					recordedEntries.push(entry);
				},
				onMissingCostWarning: (message) => {
					warnings.push(message);
				},
			});
			try {
				proxy.setActiveContext({
					scenarioId: "v2-08-desktop-menus-and-icon",
					rigor: "balanced",
					model: "gpt-6-luna-decision",
				});
				const resp = await fetch(proxy.url, {
					method: "POST",
					headers: {
						"content-type": "application/json",
						authorization: `Bearer ${testSecret}`,
					},
					body: JSON.stringify({
						model: "gpt-6-luna-decision",
						state: "state",
						questions: { unit: { type: "noul", instructions: "run?" } },
					}),
				});
				expect(resp.status).toBe(200);
				expect(seenAuthHeaders).toEqual([`Bearer ${testSecret}`]);
				expect(recordedEntries).toHaveLength(1);
				expect(JSON.stringify(recordedEntries)).not.toContain(testSecret);
				expect(JSON.stringify(recordedEntries)).not.toMatch(/Authorization/i);
				expect(warnings).toHaveLength(1);
				expect(warnings[0]).toMatch(/carried no cost/i);
			} finally {
				await proxy.close();
			}
		} finally {
			await okUpstream.close();
		}

		// 2. Immediate zero-retry stop on ANY 4xx (including 400, 404, 401, 402, 403, 429)
		const check4xx = async (codes: readonly number[], index: number): Promise<void> => {
			const statusCode = codes[index];
			if (statusCode === undefined) {
				return;
			}
			let hits = 0;
			const upstream = await startFakeUpstream((_req, _body, res) => {
				hits += 1;
				res.statusCode = statusCode;
				res.setHeader("content-type", "application/json");
				res.end(JSON.stringify({ error: `err ${String(statusCode)}` }));
			});
			try {
				const proxy = await startRecordingProxy({
					upstreamUrl: upstream.url,
					maxRequests: 10,
					maxCostUsd: 0.1,
					dedupe: false,
				});
				try {
					proxy.setActiveContext({
						scenarioId: "v2-08-desktop-menus-and-icon",
						rigor: "balanced",
						model: "gpt-6-luna-decision",
					});
					const first = await fetch(proxy.url, {
						method: "POST",
						headers: { "content-type": "application/json" },
						body: JSON.stringify({
							model: "gpt-6-luna-decision",
							state: "s",
							questions: {},
						}),
					});
					expect(first.status).toBe(statusCode);
					expect(proxy.getStopReason()).toContain(String(statusCode));

					// Subsequent call must be blocked locally without hitting upstream again
					const second = await fetch(proxy.url, {
						method: "POST",
						headers: { "content-type": "application/json" },
						body: JSON.stringify({
							model: "gpt-6-luna-decision",
							state: "s",
							questions: {},
						}),
					});
					expect(second.status).toBe(503);
					expect(hits).toBe(1);
				} finally {
					await proxy.close();
				}
			} finally {
				await upstream.close();
			}
			await check4xx(codes, index + 1);
		};
		await check4xx([400, 401, 402, 403, 404, 429], 0);

		// 3. Stop after 3 consecutive 5xx responses
		let hits503 = 0;
		const upstream503 = await startFakeUpstream((_req, _body, res) => {
			hits503 += 1;
			res.statusCode = 503;
			res.setHeader("content-type", "application/json");
			res.end(JSON.stringify({ error: "unavailable" }));
		});
		try {
			const proxy = await startRecordingProxy({
				upstreamUrl: upstream503.url,
				maxRequests: 10,
				maxCostUsd: 0.1,
				dedupe: false,
			});
			try {
				proxy.setActiveContext({
					scenarioId: "v2-08-desktop-menus-and-icon",
					rigor: "balanced",
					model: "gpt-6-luna-decision",
				});
				const hitOnce = async (remaining: number): Promise<void> => {
					if (remaining <= 0) {
						return;
					}
					await fetch(proxy.url, {
						method: "POST",
						headers: { "content-type": "application/json" },
						body: JSON.stringify({ model: "gpt-6-luna-decision", state: "s", questions: {} }),
					});
					await hitOnce(remaining - 1);
				};
				await hitOnce(V2_MAX_CONSECUTIVE_5XX + 2);
				expect(hits503).toBe(V2_MAX_CONSECUTIVE_5XX);
				expect(proxy.getStopReason()).toMatch(/consecutive 5xx/i);
			} finally {
				await proxy.close();
			}
		} finally {
			await upstream503.close();
		}

		// 4. Truncated-body 4xx still stops immediately with a stopReason (never downgraded to 502 with null stopReason)
		const truncated4xxUpstream = await startFakeUpstream((_req, _body, res) => {
			res.writeHead(418, {
				"content-type": "application/json",
				"content-length": "120",
			});
			res.write('{"partial":', () => {
				res.socket?.destroy();
			});
		});
		try {
			const proxy = await startRecordingProxy({
				upstreamUrl: truncated4xxUpstream.url,
				maxRequests: 5,
				maxCostUsd: 0.1,
				dedupe: false,
			});
			try {
				proxy.setActiveContext({
					scenarioId: "v2-08-desktop-menus-and-icon",
					rigor: "balanced",
					model: "gpt-6-luna-decision",
				});
				const resp = await fetch(proxy.url, {
					method: "POST",
					headers: { "content-type": "application/json" },
					body: JSON.stringify({ model: "gpt-6-luna-decision", state: "s", questions: {} }),
				});
				expect(resp.status).toBe(418);
				expect(proxy.getStopReason()).toContain("418");
			} finally {
				await proxy.close();
			}
		} finally {
			await truncated4xxUpstream.close();
		}

		// 5. Refuse HTTP 302 redirects (redirect: "error")
		const redirectUpstream = await startFakeUpstream((_req, _body, res) => {
			res.statusCode = 302;
			res.setHeader("location", "https://example.invalid/steal-auth");
			res.end();
		});
		try {
			const proxy = await startRecordingProxy({
				upstreamUrl: redirectUpstream.url,
				maxRequests: 5,
				maxCostUsd: 0.1,
				dedupe: false,
			});
			try {
				proxy.setActiveContext({
					scenarioId: "v2-08-desktop-menus-and-icon",
					rigor: "balanced",
					model: "gpt-6-luna-decision",
				});
				const resp = await fetch(proxy.url, {
					method: "POST",
					headers: { "content-type": "application/json" },
					body: JSON.stringify({ model: "gpt-6-luna-decision", state: "s", questions: {} }),
				});
				expect(resp.status).toBe(502);
			} finally {
				await proxy.close();
			}
		} finally {
			await redirectUpstream.close();
		}
	});

	it("returns status-only error body on non-2xx upstream containing Authorization: Bearer x without forwarding upstream text", async () => {
		const upstream401 = await startFakeUpstream((_req, _body, res) => {
			res.statusCode = 401;
			res.setHeader("content-type", "application/json");
			res.end(JSON.stringify({ error: "Authorization: Bearer x-upstream-secret" }));
		});
		try {
			const proxy = await startRecordingProxy({
				upstreamUrl: upstream401.url,
				maxRequests: 5,
				maxCostUsd: 0.1,
				dedupe: false,
			});
			try {
				proxy.setActiveContext({
					scenarioId: "v2-08-desktop-menus-and-icon",
					rigor: "balanced",
					model: "gpt-6-luna-decision",
				});
				const resp = await fetch(proxy.url, {
					method: "POST",
					headers: { "content-type": "application/json" },
					body: JSON.stringify({
						model: "gpt-6-luna-decision",
						state: "s",
						questions: { unit: { type: "noul", instructions: "run?" } },
					}),
				});
				const text = await resp.text();
				expect(resp.status).toBe(401);
				expect(JSON.parse(text)).toEqual({ error: "upstream HTTP 401" });
				expect(text).not.toContain("Bearer");
				expect(text).not.toContain("Authorization");
				expect(proxy.getEntries()[0]?.httpStatus).toBe(401);
				expect(proxy.getStopReason()).toContain("401");
			} finally {
				await proxy.close();
			}
		} finally {
			await upstream401.close();
		}
	});

	it("projects answers onto asked job IDs only, drops extra fields containing Bearer\\t..., and blocks raw/escaped Bearer tokens in safety guards", async () => {
		const recordedEntries: V2RecordingEntry[] = [];
		const upstream = await startFakeUpstream((_req, _body, res) => {
			res.statusCode = 200;
			res.setHeader("content-type", "application/json");
			res.end(
				JSON.stringify({
					answers: {
						unit: {
							type: "noul",
							noul: 0.9,
							extra: "Bearer\tsynthetic-tab-token",
						},
						desktop: {
							type: "noul",
							noul: 1.5,
							extra: "out-of-range-should-drop",
						},
						"unasked-job": {
							type: "noul",
							noul: 0.5,
							leak: "Authorization: Bearer\tunasked-secret",
						},
					},
					usage: { cost: 0.001 },
				}),
			);
		});

		try {
			const proxy = await startRecordingProxy({
				upstreamUrl: upstream.url,
				maxRequests: 5,
				maxCostUsd: 0.1,
				dedupe: true,
				onEntryRecorded: (entry) => {
					recordedEntries.push(entry);
				},
			});
			try {
				proxy.setActiveContext({
					scenarioId: "v2-08-desktop-menus-and-icon",
					rigor: "balanced",
					model: "gpt-6-luna-decision",
				});
				const resp = await fetch(proxy.url, {
					method: "POST",
					headers: { "content-type": "application/json" },
					body: JSON.stringify({
						model: "gpt-6-luna-decision",
						state: "s",
						questions: {
							unit: { type: "noul", instructions: "run unit?" },
							desktop: { type: "noul", instructions: "run desktop?" },
						},
					}),
				});
				const text = await resp.text();
				expect(resp.status).toBe(200);
				expect(JSON.parse(text)).toEqual({
					answers: { unit: { type: "noul", noul: 0.9 } },
				});
				expect(text).not.toContain("Bearer");
				expect(text).not.toContain("unasked-job");

				expect(recordedEntries).toHaveLength(1);
				expect(recordedEntries[0]?.answers).toEqual({
					unit: { type: "noul", noul: 0.9 },
				});
				const serialized = JSON.stringify(recordedEntries);
				expect(serialized).not.toContain("Bearer");
				expect(serialized).not.toContain("unasked-job");
			} finally {
				await proxy.close();
			}
		} finally {
			await upstream.close();
		}

		// Raw-value and serialized safety guards must both catch tab-separated Bearer tokens
		const unsafeObj = { nested: { note: "Bearer\tsynthetic-tab-token" } };
		expect(() => assertRawValueSafe(unsafeObj)).toThrow(/Authorization\/Bearer/i);
		expect(() => assertRecordingSafe(JSON.stringify(unsafeObj))).toThrow(/Authorization\/Bearer/i);
	});
});

describe.skipIf(!runCliEvalTests)("decision-v2 CLI-integrated harness", () => {
	const TUNE_SUBSET = [
		"v2-08-desktop-menus-and-icon",
		"v2-10-web-bundled-i18n-locale",
		"v2-22-cli-tui-feature-manifest",
		"v2-38-release-workflow-with-docs",
	] as const;

	const HOLDOUT_SUBSET = ["v2-19-web-unit-test", "v2-36-rust-toolchain-bump"] as const;

	it("runs mock preflight, Rule 1 verification, sweep, blind holdout capture, vector re-derivation, and all guardrails", async () => {
		const outDir = makeTempDir("mc-v2-e2e-");
		const tuneRecPath = join(outDir, "tune-mock.recording.json");
		const vectorPath = join(outDir, "candidate-vector.json");
		const holdoutRecPath = join(outDir, "holdout-mock.recording.json");

		const tuneMock = await executeV2RecordOrMock({
			mode: "mock",
			split: "tune",
			scenarioIds: TUNE_SUBSET,
			recordingOutputPath: tuneRecPath,
			concurrency: 4,
		});

		expect(tuneMock.exitCode).toBe(0);
		expect(tuneMock.recording.split).toBe("tune");
		expect(tuneMock.summary).not.toBeNull();
		if (!tuneMock.summary) {
			return;
		}
		expect(tuneMock.summary.scenarioCount).toBe(TUNE_SUBSET.length);
		expect(tuneMock.recording.partial).toBe(false);
		expect(tuneMock.jsonlJournalPath).not.toBeNull();
		if (tuneMock.jsonlJournalPath) {
			expect(existsSync(tuneMock.jsonlJournalPath)).toBe(true);
		}

		// Reusing an existing journal path when preflight fails must NOT truncate prior entries
		const priorJournalText = tuneMock.jsonlJournalPath
			? readFileSync(tuneMock.jsonlJournalPath, "utf8")
			: "";
		await expect(
			executeV2RecordOrMock({
				mode: "mock",
				split: "tune",
				scenarioIds: TUNE_SUBSET,
				recordingOutputPath: tuneRecPath,
				cliPath: join(outDir, "nonexistent-cli"),
			}),
		).rejects.toThrow();
		if (tuneMock.jsonlJournalPath) {
			expect(readFileSync(tuneMock.jsonlJournalPath, "utf8")).toBe(priorJournalText);
		}

		// Rule 1 scenario must verify unconditional + triggers + run-all=true
		const rule1Runs = tuneMock.runs.filter(
			(r) => r.scenarioId === "v2-38-release-workflow-with-docs",
		);
		expect(rule1Runs.length).toBeGreaterThan(0);
		for (const run of rule1Runs) {
			expect(run.ok).toBe(true);
			expect(run.rule1Verified).toBe(true);
			expect(run.matchedRule1Triggers).toContain(".github/workflows/**");
		}

		// Planted misses must be caught at provisional defaults (0.70 / 0.50 / 0.30 / 0.05)
		const lunaSummary = tuneMock.summary.perModel["gpt-6-luna-decision"];
		const geminiSummary = tuneMock.summary.perModel["gemini-decision-1"];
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
		expect(preflightReport).toContain("Rule 1 counterfactual");
		expect(preflightReport).not.toContain("Authorization:");

		// Sweep tune recording -> monotonic frozen vector with provenance
		const loadedTune = loadRecordingFile(tuneRecPath);
		const sweep = await executeV2Sweep({
			recording: loadedTune,
			scenarioIds: TUNE_SUBSET,
			vectorOutputPath: vectorPath,
			concurrency: 4,
		});

		expect(sweep.candidateVector.split).toBe("tune");
		expect(sweep.candidateVector.sourceMode).toBe("mock");
		expect(sweep.candidateVector.tuneRecordingSha256).toMatch(/^[0-9a-f]{64}$/);
		expect(sweep.candidateVector.cliSha256).toBe(loadedTune.cliSha256);
		expect(isMonotonicThresholds(sweep.candidateVector.thresholds)).toBe(true);
		expect(sweep.candidateVector.zeroFnEdges.balanced).toBe(0.25);
		expect(sweep.candidateVector.zeroFnEdges.strict).toBe(0.25);
		expect(sweep.candidateVector.thresholds.balanced).toBe(0.2);
		expect(sweep.candidateVector.thresholds.strict).toBe(0.2);
		expect(sweep.candidateVector.zeroFnOnTuneHardRigors).toBe(true);
		expect(sweep.verifiedTuneSummary.hardBarPassed).toBe(true);

		const loadedVector = loadCandidateVectorFile(vectorPath);
		expect(loadedVector.thresholds).toEqual(sweep.candidateVector.thresholds);

		const sweepReport = renderSweepReport({ recording: loadedTune, sweep });
		expect(sweepReport).toContain("Frozen candidate threshold vector");
		expect(sweepReport).toContain("Rigor: `lenient`");
		expect(sweepReport).toContain("## Post-hoc label changes");
		expect(sweepReport).toContain("v2-08-desktop-menus-and-icon");

		// Record holdout mock subset -> MUST be blind (summary === null, report has no FN/FP)
		const holdoutMock = await executeV2RecordOrMock({
			mode: "mock",
			split: "holdout",
			scenarioIds: HOLDOUT_SUBSET,
			recordingOutputPath: holdoutRecPath,
			concurrency: 4,
		});
		expect(holdoutMock.exitCode).toBe(0);
		expect(holdoutMock.summary).toBeNull();
		const holdoutCaptureReport = renderHoldoutCaptureReport({
			recording: holdoutMock.recording,
			captureSummary: holdoutMock.captureSummary,
		});
		expect(holdoutCaptureReport).toContain("Completeness Only");
		expect(holdoutCaptureReport).not.toMatch(/Gate FN|Gate FP|Gate misses/);

		// --sweep and --replay refuse holdout recordings
		await expect(
			executeV2Sweep({ recording: holdoutMock.recording, scenarioIds: HOLDOUT_SUBSET }),
		).rejects.toThrow(/restricted to the "tune" split/i);

		await expect(
			executeV2Replay({
				recording: holdoutMock.recording,
				thresholds: sweep.candidateVector.thresholds,
				scenarioIds: HOLDOUT_SUBSET,
			}),
		).rejects.toThrow(/--replay cannot read "holdout"/i);

		// Holdout evaluation refuses tune recordings as holdout input
		await expect(
			executeV2HoldoutEvaluation({
				recording: tuneMock.recording,
				tuneRecording: loadedTune,
				candidateVector: sweep.candidateVector,
				allowMock: true,
				scenarioIds: TUNE_SUBSET,
				tuneScenarioIds: TUNE_SUBSET,
			}),
		).rejects.toThrow(/requires a "holdout" recording/i);

		// Mock vector refused without allowMock (--mock)
		await expect(
			executeV2HoldoutEvaluation({
				recording: holdoutMock.recording,
				recordingPath: holdoutRecPath,
				tuneRecording: loadedTune,
				candidateVector: sweep.candidateVector,
				scenarioIds: HOLDOUT_SUBSET,
				tuneScenarioIds: TUNE_SUBSET,
			}),
		).rejects.toThrow(/without --mock/i);

		// Fabricated digest in candidate vector -> refused
		const fabricatedDigestVec: V2FrozenCandidateVector = {
			...structuredClone(sweep.candidateVector),
			tuneRecordingSha256: "f".repeat(64),
		};
		await expect(
			executeV2HoldoutEvaluation({
				recording: holdoutMock.recording,
				tuneRecording: loadedTune,
				candidateVector: fabricatedDigestVec,
				allowMock: true,
				scenarioIds: HOLDOUT_SUBSET,
				tuneScenarioIds: TUNE_SUBSET,
			}),
		).rejects.toThrow(/Tune recording SHA-256 mismatch/i);

		// Vector whose thresholds do not match re-derived sweep -> refused
		const alteredVec: V2FrozenCandidateVector = {
			...structuredClone(sweep.candidateVector),
			thresholds: { lenient: 0.7, balanced: 0.5, strict: 0.3, pedantic: 0.05 },
		};
		await expect(
			executeV2HoldoutEvaluation({
				recording: holdoutMock.recording,
				tuneRecording: loadedTune,
				candidateVector: alteredVec,
				allowMock: true,
				scenarioIds: HOLDOUT_SUBSET,
				tuneScenarioIds: TUNE_SUBSET,
				concurrency: 4,
			}),
		).rejects.toThrow(/does not match vector re-derived from tune recording/i);

		// Clean holdout passes with allowMock: true and writes one-time marker
		const holdoutPass = await executeV2HoldoutEvaluation({
			recording: holdoutMock.recording,
			recordingPath: holdoutRecPath,
			tuneRecording: loadedTune,
			candidateVector: sweep.candidateVector,
			allowMock: true,
			scenarioIds: HOLDOUT_SUBSET,
			tuneScenarioIds: TUNE_SUBSET,
			concurrency: 4,
		});
		expect(holdoutPass.exitCode).toBe(0);
		expect(holdoutPass.summary.hardBarPassed).toBe(true);
		const markerPath = holdoutMarkerPathFor(holdoutRecPath);
		expect(existsSync(markerPath)).toBe(true);

		// Second evaluation without forceReevaluate is refused
		await expect(
			executeV2HoldoutEvaluation({
				recording: holdoutMock.recording,
				recordingPath: holdoutRecPath,
				tuneRecording: loadedTune,
				candidateVector: sweep.candidateVector,
				allowMock: true,
				scenarioIds: HOLDOUT_SUBSET,
				tuneScenarioIds: TUNE_SUBSET,
			}),
		).rejects.toThrow(/already evaluated/i);

		// Forced re-evaluation succeeds and stamps report
		const forcedReeval = await executeV2HoldoutEvaluation({
			recording: holdoutMock.recording,
			recordingPath: holdoutRecPath,
			tuneRecording: loadedTune,
			candidateVector: sweep.candidateVector,
			allowMock: true,
			forceReevaluate: true,
			scenarioIds: HOLDOUT_SUBSET,
			tuneScenarioIds: TUNE_SUBSET,
			concurrency: 4,
		});
		expect(forcedReeval.summary.reevaluation?.forced).toBe(true);
		expect(forcedReeval.summary.reevaluation?.reevaluationCount).toBe(1);
		const forcedReport = renderHoldoutReport({
			recording: holdoutMock.recording,
			candidateVector: sweep.candidateVector,
			summary: forcedReeval.summary,
		});
		expect(forcedReport).toContain("RE-EVALUATION (FORCED)");
		expect(forcedReport).toContain("## Post-hoc label changes");
		expect(forcedReport).toContain("0.032");

		// Mutate one holdout recording entry to plant a hard miss -> holdout FAILS
		const poisonedHoldout: V2RecordingFile = structuredClone(holdoutMock.recording);
		const targetHoldout = poisonedHoldout.entries.find(
			(entry) =>
				entry.model === "gpt-6-luna-decision" &&
				entry.scenarioId === "v2-19-web-unit-test" &&
				entry.rigor === "balanced",
		);
		expect(targetHoldout).toBeDefined();
		if (targetHoldout) {
			targetHoldout.answers["web"] = { type: "noul", noul: 0.01 };
		}
		const holdoutFail = await executeV2HoldoutEvaluation({
			recording: poisonedHoldout,
			tuneRecording: loadedTune,
			candidateVector: sweep.candidateVector,
			allowMock: true,
			scenarioIds: HOLDOUT_SUBSET,
			tuneScenarioIds: TUNE_SUBSET,
			concurrency: 4,
		});
		expect(holdoutFail.exitCode).toBe(1);
		expect(holdoutFail.summary.hardBarPassed).toBe(false);

		// Foreign scenario entry appended to tune recording -> refused
		const withForeign: V2RecordingFile = structuredClone(loadedTune);
		if (holdoutMock.recording.entries[0]) {
			withForeign.entries.push(structuredClone(holdoutMock.recording.entries[0]));
		}
		await expect(
			executeV2Sweep({ recording: withForeign, scenarioIds: TUNE_SUBSET }),
		).rejects.toThrow(/foreign scenario/i);

		// Duplicate entry in tune recording -> refused
		const withDup: V2RecordingFile = structuredClone(loadedTune);
		if (withDup.entries[0]) {
			withDup.entries.push(structuredClone(withDup.entries[0]));
		}
		await expect(executeV2Sweep({ recording: withDup, scenarioIds: TUNE_SUBSET })).rejects.toThrow(
			/duplicate entry/i,
		);

		// Invalid recording mode "bogus" -> refused
		const bogusModePath = join(outDir, "bogus-mode.recording.json");
		const bogusRec = { ...structuredClone(loadedTune), mode: "bogus" };
		writeFileSync(bogusModePath, JSON.stringify(bogusRec), "utf8");
		expect(() => loadRecordingFile(bogusModePath)).toThrow(/invalid mode/i);

		// B1: Injected 503 entry is refused by sweep
		const with503: V2RecordingFile = structuredClone(loadedTune);
		if (with503.entries[0]) {
			with503.entries[0].httpStatus = 503;
		}
		await expect(executeV2Sweep({ recording: with503, scenarioIds: TUNE_SUBSET })).rejects.toThrow(
			/non-2xx HTTP 503/i,
		);

		// B2: Tune recording with planted must-run noul = 0.01 fails sweep & writes NO vector file,
		// AND passing its real digest to --evaluate-holdout is also refused when re-deriving sweep!
		const unfixableTune: V2RecordingFile = structuredClone(loadedTune);
		const targetTune = unfixableTune.entries.find(
			(entry) =>
				entry.model === "gpt-6-luna-decision" &&
				entry.scenarioId === "v2-08-desktop-menus-and-icon" &&
				entry.rigor === "balanced",
		);
		expect(targetTune).toBeDefined();
		if (targetTune) {
			targetTune.answers["desktop"] = { type: "noul", noul: 0.01 };
		}
		const refusedVectorPath = join(outDir, "must-not-exist-vector.json");
		await expect(
			executeV2Sweep({
				recording: unfixableTune,
				scenarioIds: TUNE_SUBSET,
				vectorOutputPath: refusedVectorPath,
				concurrency: 4,
			}),
		).rejects.toThrow(/no 0-FN threshold exists/i);
		expect(existsSync(refusedVectorPath)).toBe(false);

		const failedDigestVec: V2FrozenCandidateVector = {
			...structuredClone(sweep.candidateVector),
			tuneRecordingSha256: computeRecordingContentSha256(unfixableTune),
		};
		await expect(
			executeV2HoldoutEvaluation({
				recording: holdoutMock.recording,
				tuneRecording: unfixableTune,
				candidateVector: failedDigestVec,
				allowMock: true,
				scenarioIds: HOLDOUT_SUBSET,
				tuneScenarioIds: TUNE_SUBSET,
				concurrency: 4,
			}),
		).rejects.toThrow(/no 0-FN threshold exists/i);

		// S1: Tampered requestBody fails replay integrity check
		const tamperedBody: V2RecordingFile = structuredClone(loadedTune);
		if (tamperedBody.entries[0]) {
			tamperedBody.entries[0].requestBody.state = "TAMPERED_STATE";
		}
		await expect(
			executeV2Replay({
				recording: tamperedBody,
				thresholds: sweep.candidateVector.thresholds,
				scenarioIds: TUNE_SUBSET,
				concurrency: 4,
			}),
		).rejects.toThrow(/Replay integrity error/i);

		// S1: Mismatched cliSha256 fails replay
		const wrongCli: V2RecordingFile = structuredClone(loadedTune);
		wrongCli.cliSha256 = "0".repeat(64);
		await expect(
			executeV2Replay({
				recording: wrongCli,
				thresholds: sweep.candidateVector.thresholds,
				scenarioIds: TUNE_SUBSET,
			}),
		).rejects.toThrow(/CLI binary SHA-256 mismatch/i);
	}, 240_000);

	it("refuses to run if a scenario file OR a fixture file differs from split.json", async () => {
		const tamperedScenarios = makeTempDir("mc-v2-tampered-scen-");
		cpSync(V2_SCENARIO_DIR, tamperedScenarios, { recursive: true });
		const targetScenario = join(tamperedScenarios, "v2-03-crate-readme-and-changelog.json");
		writeFileSync(targetScenario, `${readFileSync(targetScenario, "utf8")}\n`, "utf8");

		await expect(
			executeV2RecordOrMock({
				mode: "mock",
				split: "tune",
				scenarioDir: tamperedScenarios,
			}),
		).rejects.toThrow(/hash mismatch/i);

		const tamperedFixture = makeTempDir("mc-v2-tampered-fix-");
		cpSync(V2_FIXTURE_DIR, tamperedFixture, { recursive: true });
		const targetFixture = join(tamperedFixture, "monochange.toml");
		writeFileSync(targetFixture, `${readFileSync(targetFixture, "utf8")}\n`, "utf8");

		await expect(
			executeV2RecordOrMock({
				mode: "mock",
				split: "tune",
				fixtureDir: tamperedFixture,
			}),
		).rejects.toThrow(/Frozen fixture hash mismatch/i);
	});

	it("withholds upstream 401 Authorization: Bearer body from the real CLI so ci-memory.json and recordings never persist Bearer", async () => {
		const outDir = makeTempDir("mc-v2-401-cli-");
		const recPath = join(outDir, "401.recording.json");
		const keyEnv = "TEST_V2_401_PROXY_KEY";
		const secret = "test-v2-client-key-99999";
		process.env[keyEnv] = secret;

		const upstream401 = await startFakeUpstream((_req, _body, res) => {
			res.statusCode = 401;
			res.setHeader("content-type", "application/json");
			res.end(JSON.stringify({ error: "rejected Authorization: Bearer x-leaked-upstream-token" }));
		});

		const workspace = createV2FixtureWorkspace({
			rigor: "balanced",
			model: "gpt-6-luna-decision",
			apiKeyEnvName: keyEnv,
		});

		try {
			const proxy = await startRecordingProxy({
				upstreamUrl: upstream401.url,
				maxRequests: 5,
				maxCostUsd: 0.1,
				dedupe: false,
				secretToRedact: secret,
			});
			try {
				proxy.setActiveContext({
					scenarioId: "v2-08-desktop-menus-and-icon",
					rigor: "balanced",
					model: "gpt-6-luna-decision",
				});
				const cliRes = await runV2CliDecide({
					cliPath: resolveMonochangeCli(),
					workdir: workspace.dir,
					model: "gpt-6-luna-decision",
					apiUrl: proxy.url,
					changedFiles: ["desktop/menus.json", "desktop/icons/app.svg"],
					apiKeyEnvName: keyEnv,
					apiKeyValue: secret,
					secretToRedact: secret,
				});

				// CLI falls back to graph on provider error; inspect .monochange/ci-memory.json directly
				const memoryPath = join(workspace.dir, ".monochange", "ci-memory.json");
				if (existsSync(memoryPath)) {
					const memoryText = readFileSync(memoryPath, "utf8");
					expect(memoryText).not.toContain("Bearer");
					expect(memoryText).not.toContain("Authorization");
					expect(memoryText).not.toContain("x-leaked-upstream-token");
				}
				expect(JSON.stringify(cliRes)).not.toContain("Bearer");
				expect(JSON.stringify(cliRes)).not.toContain("x-leaked-upstream-token");
				expect(proxy.getEntries()[0]?.httpStatus).toBe(401);
			} finally {
				await proxy.close();
			}

			// Also verify full executeV2RecordOrMock writes recording + journal with zero Bearer
			const recOut = await executeV2RecordOrMock({
				mode: "record",
				split: "tune",
				models: ["gpt-6-luna-decision"],
				rigors: ["balanced"],
				scenarioIds: ["v2-08-desktop-menus-and-icon"],
				apiKeyEnvName: keyEnv,
				upstreamUrl: upstream401.url,
				recordingOutputPath: recPath,
				maxRequests: 5,
			});
			expect(recOut.exitCode).toBe(2);
			expect(recOut.recording.entries[0]?.httpStatus).toBe(401);
			const recText = readFileSync(recPath, "utf8");
			expect(recText).not.toContain("Bearer");
			expect(recText).not.toContain("Authorization");
			if (recOut.jsonlJournalPath && existsSync(recOut.jsonlJournalPath)) {
				const journalText = readFileSync(recOut.jsonlJournalPath, "utf8");
				expect(journalText).not.toContain("Bearer");
				expect(journalText).not.toContain("Authorization");
			}
		} finally {
			workspace.cleanup();
			await upstream401.close();
			delete process.env[keyEnv];
		}
	});
});
