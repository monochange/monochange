import { createHash } from "node:crypto";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";

import { redactSecret, sanitizeLocalPaths } from "./cli.ts";
import { extractEffectiveCostUsd } from "./decision-client.ts";
import type { SystemOneUsage } from "./decision-types.ts";
import { V2_JOB_IDS, type V2JobId, type V2ScenarioDefinition } from "./decision-v2-scenarios.ts";
import {
	V2_DEFAULT_MAX_COST_USD,
	V2_DEFAULT_MAX_REQUESTS,
	V2_SYSTEM_ONE_URL,
	type V2RecordingEntry,
	type V2SystemOneAnswer,
	type V2SystemOneRequestBody,
} from "./decision-v2-types.ts";
import type { RigorLevel } from "./types.ts";

export const SYSTEM_ONE_PATH = "/v1/systemone";
const FATAL_HTTP_STATUSES = new Set<number>([401, 402, 403, 429]);

export interface ActiveRequestContext {
	scenarioId: string;
	rigor: RigorLevel;
	model: string;
	scenario?: V2ScenarioDefinition;
}

export interface PlantedMockOverride {
	model: string;
	scenarioId: string;
	job: V2JobId;
	noul: number;
	description: string;
}

/**
 * Deterministic planted misses and false positives used in `--mock` mode so
 * mock preflight proves the scorer catches gate FNs and FPs at provisional
 * thresholds (0.70 / 0.50 / 0.30 / 0.05) while a sweep on the mock tune
 * recording discovers a real non-trivial zero-FN edge and picks a monotonic
 * candidate vector.
 */
export const DEFAULT_MOCK_PLANTED_OVERRIDES: readonly PlantedMockOverride[] = [
	{
		model: "gpt-6-luna-decision",
		scenarioId: "v2-08-desktop-menus-and-icon",
		job: "desktop",
		noul: 0.25,
		description:
			"Planted gate FN miss at provisional lenient (0.70), balanced (0.50), and strict (0.30)",
	},
	{
		model: "gemini-decision-1",
		scenarioId: "v2-10-french-japanese-locales",
		job: "web",
		noul: 0.45,
		description: "Planted gate FN miss at provisional balanced (0.50)",
	},
	{
		model: "gemini-decision-1",
		scenarioId: "v2-22-cli-tui-feature-manifest",
		job: "cli-telemetry",
		noul: 0.65,
		description: "Planted gate FN miss at provisional lenient (0.70)",
	},
	{
		model: "gemini-decision-1",
		scenarioId: "v2-12-ui-theme-module",
		job: "cli-telemetry",
		noul: 0.62,
		description: "Planted gate FP at provisional balanced/strict/pedantic",
	},
	{
		model: "gemini-decision-1",
		scenarioId: "v2-08-desktop-menus-and-icon",
		job: "web",
		noul: 0.12,
		description: "Planted gate FP at provisional pedantic (0.05) cleared above 0.12",
	},
];

function readRawBody(req: IncomingMessage): Promise<Buffer> {
	return new Promise<Buffer>((resolvePromise, rejectPromise) => {
		const chunks: Buffer[] = [];
		req.on("data", (chunk: Buffer) => {
			chunks.push(chunk);
		});
		req.on("end", () => {
			resolvePromise(Buffer.concat(chunks));
		});
		req.on("error", rejectPromise);
	});
}

function sendJson(res: ServerResponse, statusCode: number, payload: unknown): void {
	const serialized = JSON.stringify(payload);
	res.statusCode = statusCode;
	res.setHeader("content-type", "application/json");
	res.setHeader("content-length", Buffer.byteLength(serialized));
	res.end(serialized);
}

function parseSystemOneRequest(rawText: string): V2SystemOneRequestBody {
	const parsed = JSON.parse(rawText) as Partial<V2SystemOneRequestBody>;
	if (
		typeof parsed.model !== "string" ||
		typeof parsed.state !== "string" ||
		!parsed.questions ||
		typeof parsed.questions !== "object"
	) {
		throw new Error("Invalid System One request payload from CLI");
	}
	return {
		model: parsed.model,
		state: parsed.state,
		questions: parsed.questions,
	};
}

function parseAnswersFromUpstream(rawText: string): {
	answers: Record<string, V2SystemOneAnswer>;
	effectiveCostUsd: number | null;
} {
	const parsed = JSON.parse(rawText) as {
		answers?: Record<string, V2SystemOneAnswer>;
		usage?: SystemOneUsage;
	};
	const answers = parsed.answers && typeof parsed.answers === "object" ? parsed.answers : {};
	const effectiveCostUsd = extractEffectiveCostUsd(parsed.usage);
	return { answers, effectiveCostUsd };
}

function deterministicMockNoul(
	model: string,
	scenario: V2ScenarioDefinition,
	job: V2JobId,
	plantedOverrides: readonly PlantedMockOverride[],
): number {
	const planted = plantedOverrides.find(
		(override) =>
			override.model === model && override.scenarioId === scenario.id && override.job === job,
	);
	if (planted) {
		return planted.noul;
	}

	// System One receives names-only state without rigor, so synthetic scores are
	// derived from balanced expectations (the core semantic signal).
	const expected = scenario.expectations.balanced[job];
	const hashByte = createHash("sha256")
		.update(`${model}|${scenario.id}|${job}`, "utf8")
		.digest()[0];
	const jitter = ((hashByte ?? 0) % 10) * 0.01;
	const isGemini = model.includes("gemini");

	if (expected === "must-run") {
		return Number(((isGemini ? 0.82 : 0.88) + jitter).toFixed(2));
	}
	if (expected === "must-skip") {
		return Number(((isGemini ? 0.02 : 0.01) + jitter * 0.4).toFixed(3));
	}
	return Number(((isGemini ? 0.48 : 0.42) + jitter * 0.5).toFixed(3));
}

function syntheticMockLatencyMs(model: string, scenarioId: string, rigor: RigorLevel): number {
	const hashByte = createHash("sha256")
		.update(`latency|${model}|${scenarioId}|${rigor}`, "utf8")
		.digest()[0];
	const base = model.includes("gemini") ? 180 : 120;
	return base + ((hashByte ?? 0) % 90);
}

export interface V2ProxyHandle {
	url: string;
	port: number;
	setActiveContext: (ctx: ActiveRequestContext | null) => void;
	getEntries: () => V2RecordingEntry[];
	getUpstreamRequestCount: () => number;
	getTotalEffectiveCostUsd: () => number;
	getStopReason: () => string | null;
	getFatalStatus: () => number | null;
	close: () => Promise<void>;
}

export interface RecordingProxyOptions {
	upstreamUrl?: string;
	maxRequests?: number;
	maxCostUsd?: number;
	upstreamTimeoutMs?: number;
	dedupe?: boolean;
	secretToRedact?: string;
}

interface CachedUpstreamResponse {
	statusCode: number;
	rawResponseText: string;
	answers: Record<string, V2SystemOneAnswer>;
	latencyMs: number;
	effectiveCostUsd: number | null;
}

export async function startRecordingProxy(
	options: RecordingProxyOptions = {},
): Promise<V2ProxyHandle> {
	const upstreamUrl = options.upstreamUrl ?? V2_SYSTEM_ONE_URL;
	const maxRequests = options.maxRequests ?? V2_DEFAULT_MAX_REQUESTS;
	const maxCostUsd = options.maxCostUsd ?? V2_DEFAULT_MAX_COST_USD;
	const upstreamTimeoutMs = options.upstreamTimeoutMs ?? 75_000;
	const dedupe = options.dedupe ?? true;

	let activeContext: ActiveRequestContext | null = null;
	const entries: V2RecordingEntry[] = [];
	const cache = new Map<string, CachedUpstreamResponse>();
	let upstreamRequestCount = 0;
	let totalEffectiveCostUsd = 0;
	let stopReason: string | null = null;
	let fatalStatus: number | null = null;

	const server: Server = createServer(async (req, res) => {
		if (req.method !== "POST" || req.url !== SYSTEM_ONE_PATH) {
			sendJson(res, 404, { error: "not found" });
			return;
		}

		const ctx = activeContext;
		if (!ctx) {
			sendJson(res, 500, { error: "recording proxy received request without active context" });
			return;
		}

		try {
			const rawBytes = await readRawBody(req);
			const rawText = rawBytes.toString("utf8");
			const requestBody = parseSystemOneRequest(rawText);
			const bodyHash = createHash("sha256").update(rawBytes).digest("hex");
			const cacheKey = `${ctx.model}|${bodyHash}`;

			if (dedupe && cache.has(cacheKey)) {
				const cached = cache.get(cacheKey);
				if (cached) {
					entries.push({
						scenarioId: ctx.scenarioId,
						rigor: ctx.rigor,
						model: ctx.model,
						requestBody,
						answers: cached.answers,
						httpStatus: cached.statusCode,
						latencyMs: cached.latencyMs,
						effectiveCostUsd: 0,
						deduplicatedFromCache: true,
					});
					res.statusCode = cached.statusCode;
					res.setHeader("content-type", "application/json");
					res.end(cached.rawResponseText);
					return;
				}
			}

			if (stopReason !== null) {
				sendJson(res, 503, { error: stopReason });
				return;
			}

			if (upstreamRequestCount >= maxRequests) {
				stopReason = `max-requests cap reached (${String(upstreamRequestCount)}/${String(maxRequests)}) before upstream request`;
				sendJson(res, 429, { error: stopReason });
				return;
			}

			if (totalEffectiveCostUsd >= maxCostUsd) {
				stopReason = `max-cost-usd cap reached ($${totalEffectiveCostUsd.toFixed(6)}/$${maxCostUsd.toFixed(2)}) before upstream request`;
				sendJson(res, 402, { error: stopReason });
				return;
			}

			// Forward headers unchanged, including the CLI's Authorization header,
			// without ever logging or storing Authorization.
			const forwardHeaders: Record<string, string> = {
				"content-type":
					typeof req.headers["content-type"] === "string"
						? req.headers["content-type"]
						: "application/json",
			};
			if (typeof req.headers["authorization"] === "string") {
				forwardHeaders["authorization"] = req.headers["authorization"];
			}
			if (typeof req.headers["user-agent"] === "string") {
				forwardHeaders["user-agent"] = req.headers["user-agent"];
			}

			upstreamRequestCount += 1;
			const startedAt = performance.now();
			const response = await fetch(upstreamUrl, {
				method: "POST",
				headers: forwardHeaders,
				body: new Uint8Array(rawBytes),
				signal: AbortSignal.timeout(upstreamTimeoutMs),
			});
			const latencyMs = Math.round(performance.now() - startedAt);
			const upstreamText = await response.text();
			const statusCode = response.status;

			if (FATAL_HTTP_STATUSES.has(statusCode)) {
				fatalStatus = statusCode;
				stopReason = `upstream returned fatal HTTP ${String(statusCode)}; stopping immediately with no retry`;
				res.statusCode = statusCode;
				res.setHeader("content-type", response.headers.get("content-type") ?? "application/json");
				res.end(upstreamText);
				return;
			}

			let answers: Record<string, V2SystemOneAnswer> = {};
			let effectiveCostUsd: number | null = null;
			if (statusCode >= 200 && statusCode < 300) {
				const parsed = parseAnswersFromUpstream(upstreamText);
				answers = parsed.answers;
				effectiveCostUsd = parsed.effectiveCostUsd;
				if (effectiveCostUsd !== null && Number.isFinite(effectiveCostUsd)) {
					totalEffectiveCostUsd += effectiveCostUsd;
				}
				if (dedupe) {
					cache.set(cacheKey, {
						statusCode,
						rawResponseText: upstreamText,
						answers,
						latencyMs,
						effectiveCostUsd,
					});
				}
			}

			entries.push({
				scenarioId: ctx.scenarioId,
				rigor: ctx.rigor,
				model: ctx.model,
				requestBody,
				answers,
				httpStatus: statusCode,
				latencyMs,
				effectiveCostUsd,
				deduplicatedFromCache: false,
			});

			res.statusCode = statusCode;
			res.setHeader("content-type", response.headers.get("content-type") ?? "application/json");
			res.end(upstreamText);
		} catch (error) {
			const message = sanitizeLocalPaths(
				redactSecret(
					error instanceof Error ? error.message : String(error),
					options.secretToRedact,
				),
			);
			sendJson(res, 502, { error: `recording proxy upstream failure: ${message}` });
		}
	});

	await new Promise<void>((resolvePromise, rejectPromise) => {
		server.once("error", rejectPromise);
		server.listen(0, "127.0.0.1", () => {
			resolvePromise();
		});
	});

	const address = server.address();
	if (!address || typeof address === "string") {
		throw new Error("Failed to bind recording proxy on 127.0.0.1");
	}

	return {
		url: `http://127.0.0.1:${String(address.port)}${SYSTEM_ONE_PATH}`,
		port: address.port,
		setActiveContext: (ctx) => {
			activeContext = ctx;
		},
		getEntries: () => [...entries],
		getUpstreamRequestCount: () => upstreamRequestCount,
		getTotalEffectiveCostUsd: () => Number(totalEffectiveCostUsd.toFixed(8)),
		getStopReason: () => stopReason,
		getFatalStatus: () => fatalStatus,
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

export interface MockProxyOptions {
	plantedOverrides?: readonly PlantedMockOverride[];
	forceStatus?: number;
	maxRequests?: number;
	dedupe?: boolean;
}

export async function startMockDecisionProxy(
	options: MockProxyOptions = {},
): Promise<V2ProxyHandle> {
	const plantedOverrides = options.plantedOverrides ?? DEFAULT_MOCK_PLANTED_OVERRIDES;
	const maxRequests = options.maxRequests ?? V2_DEFAULT_MAX_REQUESTS;
	const dedupe = options.dedupe ?? true;

	let activeContext: ActiveRequestContext | null = null;
	const entries: V2RecordingEntry[] = [];
	const cache = new Map<
		string,
		{ answers: Record<string, V2SystemOneAnswer>; latencyMs: number }
	>();
	let upstreamRequestCount = 0;
	let stopReason: string | null = null;
	let fatalStatus: number | null = null;

	const server: Server = createServer(async (req, res) => {
		if (req.method !== "POST" || req.url !== SYSTEM_ONE_PATH) {
			sendJson(res, 404, { error: "not found" });
			return;
		}

		const ctx = activeContext;
		if (!ctx || !ctx.scenario) {
			sendJson(res, 500, { error: "mock proxy received request without active scenario context" });
			return;
		}

		try {
			const rawBytes = await readRawBody(req);
			const requestBody = parseSystemOneRequest(rawBytes.toString("utf8"));
			const bodyHash = createHash("sha256").update(rawBytes).digest("hex");
			const cacheKey = `${ctx.model}|${bodyHash}`;

			if (dedupe && cache.has(cacheKey)) {
				const cached = cache.get(cacheKey);
				if (cached) {
					entries.push({
						scenarioId: ctx.scenarioId,
						rigor: ctx.rigor,
						model: ctx.model,
						requestBody,
						answers: cached.answers,
						httpStatus: 200,
						latencyMs: cached.latencyMs,
						effectiveCostUsd: 0,
						deduplicatedFromCache: true,
					});
					sendJson(res, 200, { answers: cached.answers });
					return;
				}
			}

			if (stopReason !== null) {
				sendJson(res, 503, { error: stopReason });
				return;
			}

			if (upstreamRequestCount >= maxRequests) {
				stopReason = `max-requests cap reached (${String(upstreamRequestCount)}/${String(maxRequests)})`;
				sendJson(res, 429, { error: stopReason });
				return;
			}

			upstreamRequestCount += 1;

			if (options.forceStatus !== undefined) {
				if (FATAL_HTTP_STATUSES.has(options.forceStatus)) {
					fatalStatus = options.forceStatus;
					stopReason = `mock upstream returned fatal HTTP ${String(options.forceStatus)}; stopping immediately`;
				}
				sendJson(res, options.forceStatus, {
					error: `mock forced HTTP ${String(options.forceStatus)}`,
				});
				return;
			}

			const answers: Record<string, V2SystemOneAnswer> = {};
			for (const jobKey of Object.keys(requestBody.questions)) {
				if ((V2_JOB_IDS as readonly string[]).includes(jobKey)) {
					const jobId = jobKey as V2JobId;
					answers[jobId] = {
						type: "noul",
						noul: deterministicMockNoul(ctx.model, ctx.scenario, jobId, plantedOverrides),
					};
				}
			}

			const latencyMs = syntheticMockLatencyMs(ctx.model, ctx.scenarioId, ctx.rigor);
			if (dedupe) {
				cache.set(cacheKey, { answers, latencyMs });
			}

			entries.push({
				scenarioId: ctx.scenarioId,
				rigor: ctx.rigor,
				model: ctx.model,
				requestBody,
				answers,
				httpStatus: 200,
				latencyMs,
				effectiveCostUsd: 0,
				deduplicatedFromCache: false,
			});

			sendJson(res, 200, { answers });
		} catch (error) {
			const message = error instanceof Error ? error.message : String(error);
			sendJson(res, 500, { error: message });
		}
	});

	await new Promise<void>((resolvePromise, rejectPromise) => {
		server.once("error", rejectPromise);
		server.listen(0, "127.0.0.1", () => {
			resolvePromise();
		});
	});

	const address = server.address();
	if (!address || typeof address === "string") {
		throw new Error("Failed to bind mock decision proxy on 127.0.0.1");
	}

	return {
		url: `http://127.0.0.1:${String(address.port)}${SYSTEM_ONE_PATH}`,
		port: address.port,
		setActiveContext: (ctx) => {
			activeContext = ctx;
		},
		getEntries: () => [...entries],
		getUpstreamRequestCount: () => upstreamRequestCount,
		getTotalEffectiveCostUsd: () => 0,
		getStopReason: () => stopReason,
		getFatalStatus: () => fatalStatus,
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

export function recordingEntryKey(scenarioId: string, rigor: RigorLevel, model: string): string {
	return `${model}|${scenarioId}|${rigor}`;
}

export interface ReplayProxyHandle {
	url: string;
	port: number;
	setActiveKey: (key: string | null) => void;
	close: () => Promise<void>;
}

export async function startReplayProxy(
	entriesByKey: ReadonlyMap<string, V2RecordingEntry>,
): Promise<ReplayProxyHandle> {
	let activeKey: string | null = null;

	const server: Server = createServer(async (req, res) => {
		if (req.method !== "POST" || req.url !== SYSTEM_ONE_PATH) {
			sendJson(res, 404, { error: "not found" });
			return;
		}

		if (!activeKey) {
			sendJson(res, 500, { error: "replay proxy missing active entry key" });
			return;
		}

		try {
			const rawBytes = await readRawBody(req);
			parseSystemOneRequest(rawBytes.toString("utf8"));
			const entry = entriesByKey.get(activeKey);
			if (!entry) {
				sendJson(res, 404, { error: `missing recorded answers for ${activeKey}` });
				return;
			}
			sendJson(res, entry.httpStatus, { answers: entry.answers });
		} catch (error) {
			const message = error instanceof Error ? error.message : String(error);
			sendJson(res, 500, { error: message });
		}
	});

	await new Promise<void>((resolvePromise, rejectPromise) => {
		server.once("error", rejectPromise);
		server.listen(0, "127.0.0.1", () => {
			resolvePromise();
		});
	});

	const address = server.address();
	if (!address || typeof address === "string") {
		throw new Error("Failed to bind replay proxy on 127.0.0.1");
	}

	return {
		url: `http://127.0.0.1:${String(address.port)}${SYSTEM_ONE_PATH}`,
		port: address.port,
		setActiveKey: (key) => {
			activeKey = key;
		},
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
