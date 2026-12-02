import { randomBytes } from "node:crypto";
import {
	createServer,
	type IncomingHttpHeaders,
	type IncomingMessage,
	type ServerResponse,
} from "node:http";
import type { AddressInfo } from "node:net";

import { assertModelAllowed, redactSecret } from "./cli.ts";
import type {
	OpenCodeUsageMeta,
	OpenCodeUsageTokens,
	ParsedJobNoul,
	ParsedSystemOneResponse,
	SystemOneRequest,
	SystemOneUsage,
} from "./decision-types.ts";
import { OPENCODE_SESSION_HEADER } from "./proxy.ts";

export const DEFAULT_SYSTEMONE_URL = "https://opencode.ai/inference/go/systemone/v1/systemone";
export const DEFAULT_DECISION_MODELS = ["gemini-decision-1", "gpt-6-luna-decision"] as const;
export const DECISION_USER_AGENT = "ci-gatekeeper-eval/1.0";
export const DEFAULT_DECISION_MAX_REQUESTS = 300;
export const DEFAULT_DECISION_MAX_COST_USD = 0.25;
export const DEFAULT_DECISION_TIMEOUT_MS = 30_000;

export function assertDecisionModelsAllowed(models: readonly string[]): void {
	if (models.length === 0) {
		throw new Error("At least one decision model must be specified");
	}

	for (const model of models) {
		const trimmed = model.trim();
		if (trimmed.length === 0) {
			throw new Error("Decision model id cannot be empty");
		}
		assertModelAllowed(trimmed);
	}
}

export function extractEffectiveCostUsd(usage: SystemOneUsage | null | undefined): number | null {
	if (!usage) {
		return null;
	}

	if (typeof usage.cost === "number" && Number.isFinite(usage.cost) && usage.cost > 0) {
		return usage.cost;
	}

	const listCost = usage.opencode?.list_cost;
	if (typeof listCost === "number" && Number.isFinite(listCost) && listCost >= 0) {
		return listCost;
	}

	if (typeof usage.cost === "number" && Number.isFinite(usage.cost) && usage.cost === 0) {
		return 0;
	}

	return null;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null && !Array.isArray(value);
}

function optionalFiniteNumber(value: unknown): number | undefined {
	return typeof value === "number" && Number.isFinite(value) ? value : undefined;
}

function parseUsageTokens(raw: unknown): OpenCodeUsageTokens | undefined {
	if (!isPlainObject(raw)) {
		return undefined;
	}

	const input = optionalFiniteNumber(raw["input"]);
	const output = optionalFiniteNumber(raw["output"]);
	if (input === undefined || output === undefined) {
		return undefined;
	}

	const tokens: OpenCodeUsageTokens = { input, output };
	const reasoning = optionalFiniteNumber(raw["reasoning"]);
	const cacheRead = optionalFiniteNumber(raw["cache_read"]);
	const cacheWrite5m = optionalFiniteNumber(raw["cache_write_5m"]);
	const cacheWrite1h = optionalFiniteNumber(raw["cache_write_1h"]);

	if (reasoning !== undefined) {
		tokens.reasoning = reasoning;
	}
	if (cacheRead !== undefined) {
		tokens.cache_read = cacheRead;
	}
	if (cacheWrite5m !== undefined) {
		tokens.cache_write_5m = cacheWrite5m;
	}
	if (cacheWrite1h !== undefined) {
		tokens.cache_write_1h = cacheWrite1h;
	}

	return tokens;
}

function parseOpenCodeMeta(raw: unknown): OpenCodeUsageMeta | undefined {
	if (!isPlainObject(raw)) {
		return undefined;
	}

	const meta: OpenCodeUsageMeta = {};

	if (typeof raw["billing_source"] === "string" && raw["billing_source"].trim().length > 0) {
		meta.billing_source = raw["billing_source"].trim();
	}
	const listCost = optionalFiniteNumber(raw["list_cost"]);
	if (listCost !== undefined) {
		meta.list_cost = listCost;
	}
	const allowance = optionalFiniteNumber(raw["allowance"]);
	if (allowance !== undefined) {
		meta.allowance = allowance;
	}
	if (typeof raw["estimated"] === "boolean") {
		meta.estimated = raw["estimated"];
	}
	const tokens = parseUsageTokens(raw["tokens"]);
	if (tokens !== undefined) {
		meta.tokens = tokens;
	}

	return Object.keys(meta).length > 0 ? meta : undefined;
}

function parseSystemOneUsage(raw: unknown): SystemOneUsage | null {
	if (!isPlainObject(raw)) {
		return null;
	}

	const usage: SystemOneUsage = {};
	const inputTokens = optionalFiniteNumber(raw["input_tokens"]);
	const outputTokens = optionalFiniteNumber(raw["output_tokens"]);
	const cost = optionalFiniteNumber(raw["cost"]);
	const opencode = parseOpenCodeMeta(raw["opencode"]);

	if (inputTokens !== undefined) {
		usage.input_tokens = inputTokens;
	} else if (raw["input_tokens"] === null) {
		usage.input_tokens = null;
	}

	if (outputTokens !== undefined) {
		usage.output_tokens = outputTokens;
	} else if (raw["output_tokens"] === null) {
		usage.output_tokens = null;
	}

	if (cost !== undefined) {
		usage.cost = cost;
	}
	if (opencode !== undefined) {
		usage.opencode = opencode;
	}

	return Object.keys(usage).length > 0 ? usage : null;
}

export function parseSystemOneResponse(
	bodyText: string,
	expectedQuestionIds: readonly string[],
): ParsedSystemOneResponse {
	let parsed: unknown;
	try {
		parsed = JSON.parse(bodyText) as unknown;
	} catch (error) {
		return {
			model: null,
			answers: {},
			extraAnswerIds: [],
			usage: null,
			effectiveCostUsd: null,
			parseError: `invalid JSON response: ${error instanceof Error ? error.message : String(error)}`,
		};
	}

	if (!isPlainObject(parsed)) {
		return {
			model: null,
			answers: {},
			extraAnswerIds: [],
			usage: null,
			effectiveCostUsd: null,
			parseError: "response body was not a JSON object",
		};
	}

	const model = typeof parsed["model"] === "string" ? parsed["model"] : null;
	const usage = parseSystemOneUsage(parsed["usage"]);
	const effectiveCostUsd = extractEffectiveCostUsd(usage);
	const rawAnswers = parsed["answers"];

	if (!isPlainObject(rawAnswers)) {
		return {
			model,
			answers: {},
			extraAnswerIds: [],
			usage,
			effectiveCostUsd,
			parseError: "response missing `answers` object",
		};
	}

	const expectedSet = new Set(expectedQuestionIds);
	const extraAnswerIds = Object.keys(rawAnswers)
		.filter((id) => !expectedSet.has(id))
		.toSorted();

	const answers: Record<string, ParsedJobNoul> = {};

	for (const id of expectedQuestionIds) {
		if (!Object.hasOwn(rawAnswers, id)) {
			answers[id] = {
				job: id,
				valid: false,
				noul: null,
				confidence: null,
				invalidReason: "missing answer key",
			};
			continue;
		}

		const entry = rawAnswers[id];
		if (!isPlainObject(entry)) {
			answers[id] = {
				job: id,
				valid: false,
				noul: null,
				confidence: null,
				invalidReason: "answer entry was not a JSON object",
			};
			continue;
		}

		if (entry["type"] !== "noul") {
			answers[id] = {
				job: id,
				valid: false,
				noul: null,
				confidence: null,
				invalidReason: `unexpected answer type "${String(entry["type"])}"`,
			};
			continue;
		}

		const rawNoul = entry["noul"];
		if (typeof rawNoul !== "number" || !Number.isFinite(rawNoul)) {
			answers[id] = {
				job: id,
				valid: false,
				noul: null,
				confidence: null,
				invalidReason: `noul value is not a finite number (${String(rawNoul)})`,
			};
			continue;
		}

		if (rawNoul < 0 || rawNoul > 1) {
			answers[id] = {
				job: id,
				valid: false,
				noul: null,
				confidence: null,
				invalidReason: `noul value out of [0, 1] range (${String(rawNoul)})`,
			};
			continue;
		}

		const confidence = optionalFiniteNumber(entry["confidence"]) ?? null;
		answers[id] = {
			job: id,
			valid: true,
			noul: rawNoul,
			confidence,
			invalidReason: null,
		};
	}

	return {
		model,
		answers,
		extraAnswerIds,
		usage,
		effectiveCostUsd,
		parseError: null,
	};
}

export interface SendSystemOneRequestOptions {
	url: string;
	apiKey: string;
	body: SystemOneRequest;
	expectedQuestionIds: readonly string[];
	timeoutMs?: number;
	signal?: AbortSignal;
	userAgent?: string;
}

export interface SendSystemOneRequestResult {
	statusCode: number | null;
	latencyMs: number;
	timedOut: boolean;
	networkError: string | null;
	upstreamError: string | null;
	parsed: ParsedSystemOneResponse | null;
}

export async function sendSystemOneRequest(
	options: SendSystemOneRequestOptions,
): Promise<SendSystemOneRequestResult> {
	assertModelAllowed(options.body.model);

	const startedAt = performance.now();
	const timeoutMs = options.timeoutMs ?? DEFAULT_DECISION_TIMEOUT_MS;
	const timeoutSignal = AbortSignal.timeout(timeoutMs);
	const signal = options.signal ? AbortSignal.any([timeoutSignal, options.signal]) : timeoutSignal;

	try {
		// Send ONLY Authorization, Content-Type, and a generic non-identifying User-Agent.
		// Never send x-opencode-session, HTTP-Referer, X-Title, or identifying metadata.
		const response = await fetch(options.url, {
			method: "POST",
			headers: {
				authorization: `Bearer ${options.apiKey}`,
				"content-type": "application/json",
				"user-agent": options.userAgent ?? DECISION_USER_AGENT,
			},
			body: JSON.stringify(options.body),
			signal,
		});

		const rawText = redactSecret(await response.text(), options.apiKey);
		const latencyMs = Math.round(performance.now() - startedAt);

		if (!response.ok) {
			return {
				statusCode: response.status,
				latencyMs,
				timedOut: false,
				networkError: null,
				upstreamError: `HTTP ${response.status}: ${rawText.slice(0, 500)}`,
				parsed: null,
			};
		}

		const parsed = parseSystemOneResponse(rawText, options.expectedQuestionIds);
		return {
			statusCode: response.status,
			latencyMs,
			timedOut: false,
			networkError: null,
			upstreamError: null,
			parsed,
		};
	} catch (error) {
		const latencyMs = Math.round(performance.now() - startedAt);
		const timedOut = timeoutSignal.aborted;
		const message = redactSecret(
			error instanceof Error ? error.message : String(error),
			options.apiKey,
		);
		return {
			statusCode: null,
			latencyMs,
			timedOut,
			networkError: timedOut ? `request timed out after ${timeoutMs}ms: ${message}` : message,
			upstreamError: null,
			parsed: null,
		};
	}
}

export interface MockSystemOneBehavior {
	delayMs?: number;
	statusCode?: number;
	bodyText?: string;
	bodyObject?: Record<string, unknown>;
}

export type MockSystemOneBehaviorResolver = (
	requestBody: SystemOneRequest,
	headers: IncomingHttpHeaders,
	requestNumber: number,
) => MockSystemOneBehavior | undefined;

export interface MockSystemOneServerOptions {
	expectedApiKey?: string;
	expectedUserAgent?: string;
	forceStatus?: number;
	behavior?: MockSystemOneBehaviorResolver;
}

export interface MockSystemOneServerHandle {
	url: string;
	apiKey: string;
	requestCount: () => number;
	capturedHeaders: () => IncomingHttpHeaders[];
	capturedBodies: () => SystemOneRequest[];
	close: () => Promise<void>;
}

function estimateMockProbabilities(body: SystemOneRequest): Record<string, number> {
	const ids = Object.keys(body.questions);
	const state = body.state;
	const isLuna = body.model.includes("luna");

	// Synthetic smoke check
	if (ids.includes("is_refund_request") && ids.includes("is_password_reset")) {
		return {
			is_refund_request: isLuna ? 1 : 0.99,
			is_password_reset: isLuna ? 0 : 0.01,
		};
	}

	const hasDiffs = state.includes("Additional pull request context and diff snippets:");
	const isCommentOnly =
		hasDiffs &&
		state.includes("crates/core/src/lib.rs") &&
		state.includes("//") &&
		!state.includes('target_os = "ios"') &&
		!state.includes("normalize_tag") === false &&
		state.includes("comment");
	const isIosCfgOnly =
		hasDiffs && state.includes('target_os = "ios"') && state.includes("Library/Caches");
	const isTestOnlyUi = state.includes("crates/ui/tests/");
	const isBenchOnly = state.includes("/benches/");
	const isCargoLock = state.includes("Cargo.lock");
	const isWorkflow = state.includes(".github/workflows/");
	const isMonochangeToml = state.includes("monochange.toml");
	const isReadme = state.includes("README.md");
	const isChangeset = state.includes(".changeset/");

	const graphRuns = new Map<string, boolean>();
	const graphPattern = /^- ([a-z0-9-]+): graph=(run|skip)/gm;
	let match = graphPattern.exec(state);
	while (match !== null) {
		const jobId = match[1];
		const verdict = match[2];
		if (jobId && verdict) {
			graphRuns.set(jobId, verdict === "run");
		}
		match = graphPattern.exec(state);
	}

	const scores: Record<string, number> = {};

	for (const id of ids) {
		const graphRun = graphRuns.get(id) ?? false;
		let p = graphRun ? (isLuna ? 1 : 0.92) : isLuna ? 0 : 0.03;

		if (isReadme || isChangeset) {
			// Unowned under pedantic graph, ignored under standard graph: content doesn't affect builds.
			p = isLuna ? 0 : 0.02;
		} else if (isCargoLock) {
			if (id === "docs-site") {
				p = isLuna ? 0 : 0.04;
			} else if (id === "unit") {
				p = isLuna ? 1 : 0.88;
			} else {
				p = isLuna ? 1 : 0.65;
			}
		} else if (isWorkflow) {
			p = id === "unit" ? (isLuna ? 1 : 0.82) : isLuna ? 1 : 0.62;
		} else if (isCommentOnly) {
			p = id === "unit" ? (isLuna ? 0 : 0.08) : isLuna ? 0 : 0.02;
		} else if (isIosCfgOnly) {
			if (id === "ios") {
				p = isLuna ? 1 : 0.96;
			} else if (id === "unit") {
				p = isLuna ? 0 : 0.42;
			} else {
				p = isLuna ? 0 : 0.04;
			}
		} else if (isTestOnlyUi && (id === "ios" || id === "android" || id === "desktop")) {
			p = isLuna ? 0 : 0.04;
		} else if (isBenchOnly && (id === "ios" || id === "android" || id === "desktop")) {
			p = isLuna ? 0 : 0.03;
		} else if (isMonochangeToml) {
			p = id === "unit" ? (isLuna ? 1 : 0.58) : isLuna ? 0 : 0.45;
		}

		scores[id] = p;
	}

	return scores;
}

export async function startMockSystemOneServer(
	options: MockSystemOneServerOptions = {},
): Promise<MockSystemOneServerHandle> {
	const apiKey = options.expectedApiKey ?? `mc-decision-mock-${randomBytes(12).toString("hex")}`;
	const expectedUserAgent = options.expectedUserAgent ?? DECISION_USER_AGENT;
	const capturedHeaders: IncomingHttpHeaders[] = [];
	const capturedBodies: SystemOneRequest[] = [];
	let requests = 0;

	const server = createServer((req: IncomingMessage, res: ServerResponse) => {
		if (req.method !== "POST" || req.url !== "/v1/systemone") {
			res.writeHead(404, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: "not found" } }));
			return;
		}

		if (req.headers.authorization !== `Bearer ${apiKey}`) {
			res.writeHead(401, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: "mock unauthorized" } }));
			return;
		}

		if (req.headers[OPENCODE_SESSION_HEADER] !== undefined) {
			res.writeHead(400, { "content-type": "application/json" });
			res.end(
				JSON.stringify({
					error: { message: `unexpected ${OPENCODE_SESSION_HEADER} header on systemone request` },
				}),
			);
			return;
		}

		if (req.headers["user-agent"] !== expectedUserAgent) {
			res.writeHead(400, { "content-type": "application/json" });
			res.end(
				JSON.stringify({
					error: {
						message: `unexpected user-agent "${String(req.headers["user-agent"])}"`,
					},
				}),
			);
			return;
		}

		const chunks: Buffer[] = [];
		req.on("data", (chunk: Buffer) => {
			chunks.push(chunk);
		});
		req.on("end", () => {
			requests += 1;
			const reqNum = requests;
			capturedHeaders.push({ ...req.headers });

			let body: SystemOneRequest;
			try {
				body = JSON.parse(Buffer.concat(chunks).toString("utf8")) as SystemOneRequest;
			} catch {
				res.writeHead(400, { "content-type": "application/json" });
				res.end(JSON.stringify({ error: { message: "invalid JSON body" } }));
				return;
			}

			capturedBodies.push(body);
			const custom = options.behavior?.(body, req.headers, reqNum);

			const respond = (): void => {
				if (res.destroyed || res.writableEnded) {
					return;
				}

				if (custom?.bodyText !== undefined) {
					res.writeHead(custom.statusCode ?? 200, { "content-type": "application/json" });
					res.end(custom.bodyText);
					return;
				}

				if (custom?.bodyObject !== undefined) {
					res.writeHead(custom.statusCode ?? 200, { "content-type": "application/json" });
					res.end(JSON.stringify(custom.bodyObject));
					return;
				}

				const forced = custom?.statusCode ?? options.forceStatus;
				if (forced !== undefined) {
					const message =
						forced === 401
							? "mock unauthorized: invalid API key"
							: forced === 402
								? "mock payment required: insufficient balance"
								: forced === 403
									? "mock forbidden: entitlement required"
									: forced === 429
										? "mock rate_limit_exceeded: too many requests"
										: `mock forced HTTP ${forced}`;
					res.writeHead(forced, { "content-type": "application/json" });
					res.end(JSON.stringify({ error: { message } }));
					return;
				}

				const isLuna = body.model.includes("luna");
				const probabilities = estimateMockProbabilities(body);
				const answers: Record<string, Record<string, unknown>> = {};

				for (const [id, p] of Object.entries(probabilities)) {
					if (isLuna) {
						answers[id] = { type: "noul", noul: p };
					} else {
						const confidence = Number(Math.max(p, 1 - p).toFixed(4));
						answers[id] = { type: "noul", noul: p, confidence };
					}
				}

				const approxTokens = Math.max(
					isLuna ? 334 : 165,
					Math.round(
						(body.state.length + JSON.stringify(body.questions).length) / (isLuna ? 2 : 3),
					),
				);
				const listCost = Number(((approxTokens / 1_000_000) * 0.1).toFixed(8));

				res.writeHead(200, { "content-type": "application/json" });
				res.end(
					JSON.stringify({
						model: body.model,
						answers,
						usage: {
							input_tokens: approxTokens,
							output_tokens: 0,
							cost: listCost,
							opencode: {
								billing_source: "balance",
								list_cost: listCost,
								tokens: {
									input: approxTokens,
									output: 0,
									reasoning: 0,
									cache_read: 0,
									cache_write_5m: 0,
									cache_write_1h: 0,
								},
							},
						},
					}),
				);
			};

			if (custom?.delayMs && custom.delayMs > 0) {
				setTimeout(respond, custom.delayMs);
			} else {
				respond();
			}
		});
	});

	await new Promise<void>((resolveListen, rejectListen) => {
		server.once("error", rejectListen);
		server.listen(0, "127.0.0.1", () => {
			resolveListen();
		});
	});

	const address = server.address() as AddressInfo;

	return {
		url: `http://127.0.0.1:${address.port}/v1/systemone`,
		apiKey,
		requestCount: () => requests,
		capturedHeaders: () => capturedHeaders,
		capturedBodies: () => capturedBodies,
		close: async () => {
			await new Promise<void>((resolveClose) => {
				server.close(() => {
					resolveClose();
				});
			});
		},
	};
}
