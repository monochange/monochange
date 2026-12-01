import { createHash, randomBytes } from "node:crypto";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";

import { DEFAULT_OPENCODE_GO_URL, redactSecret } from "./cli.ts";
import type {
	ModelJobVerdict,
	PromptMode,
	ProxyCapture,
	ScenarioDefinition,
	TokenUsage,
} from "./types.ts";

export interface ActiveProxyContext {
	scenario: ScenarioDefinition;
	promptMode: PromptMode;
	repetition: number;
}

export interface EvalProxyOptions {
	mode: "mock" | "live";
	realApiKey?: string;
	upstreamUrl?: string;
	upstreamTimeoutMs?: number;
	mockForceStatus?: number;
}

export interface EvalProxyHandle {
	url: string;
	dummyApiKey: string;
	setContext: (context: ActiveProxyContext) => void;
	consumeLastCapture: () => ProxyCapture | null;
	close: () => Promise<void>;
}

interface ChatMessage {
	role: string;
	content: string;
}

interface ChatCompletionRequest {
	model?: string;
	temperature?: number;
	messages?: ChatMessage[];
	[key: string]: unknown;
}

interface ChatCompletionResponse {
	choices?: Array<{
		message?: {
			content?: string;
		};
	}>;
	usage?: {
		prompt_tokens?: number;
		completion_tokens?: number;
		total_tokens?: number;
	};
	error?: {
		message?: string;
		type?: string;
		code?: string;
	};
}

export type FatalProviderErrorKind = "auth" | "rate_limit";

export function classifyFatalError(
	statusCode: number | null,
	errorText: string | null,
): FatalProviderErrorKind | null {
	if (statusCode === 401 || statusCode === 403) {
		return "auth";
	}

	if (statusCode === 429 || statusCode === 402) {
		return "rate_limit";
	}

	const lower = (errorText ?? "").toLowerCase();

	if (
		lower.includes("rate limit") ||
		lower.includes("rate_limit") ||
		lower.includes("usage limit") ||
		lower.includes("quota exceeded") ||
		lower.includes("insufficient_quota") ||
		lower.includes("too many requests")
	) {
		return "rate_limit";
	}

	if (
		lower.includes("invalid api key") ||
		lower.includes("unauthorized") ||
		lower.includes("authentication failed")
	) {
		return "auth";
	}

	return null;
}

export function formatDiffSupplement(scenario: ScenarioDefinition): string {
	const snippetBlocks = scenario.diffSnippets
		.map((snippet) => `File: ${snippet.file}\n\`\`\`diff\n${snippet.diff}\n\`\`\``)
		.join("\n\n");

	return [
		"",
		"",
		"Additional pull request context and diff snippets:",
		`PR title: ${scenario.prTitle}`,
		`PR description: ${scenario.prBody}`,
		"Diff snippets:",
		snippetBlocks,
	].join("\n");
}

function sha256(text: string): string {
	return createHash("sha256").update(text).digest("hex").slice(0, 16);
}

function stripCodeFences(payload: string): string {
	const trimmed = payload.trim();
	const withoutPrefix = trimmed.startsWith("```json")
		? trimmed.slice("```json".length)
		: trimmed.startsWith("```")
			? trimmed.slice("```".length)
			: trimmed;
	const withoutSuffix = withoutPrefix.endsWith("```") ? withoutPrefix.slice(0, -3) : withoutPrefix;

	return withoutSuffix.trim();
}

export function parseModelVerdicts(content: string): {
	verdicts: Record<string, ModelJobVerdict> | null;
	error: string | null;
} {
	try {
		const cleaned = stripCodeFences(content);
		const parsed = JSON.parse(cleaned) as unknown;

		if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
			return { verdicts: null, error: "model content was not a JSON object" };
		}

		const verdicts: Record<string, ModelJobVerdict> = {};

		for (const [job, rawEntry] of Object.entries(parsed)) {
			if (typeof rawEntry !== "object" || rawEntry === null || Array.isArray(rawEntry)) {
				return { verdicts: null, error: `entry for "${job}" was not an object` };
			}

			const entry = rawEntry as Record<string, unknown>;
			let run: boolean | null = null;

			if (typeof entry["run"] === "boolean") {
				run = entry["run"];
			} else if (typeof entry["decision"] === "string") {
				const lower = entry["decision"].toLowerCase();
				run = ["y", "yes", "true", "run"].includes(lower);
			}

			if (run === null) {
				return { verdicts: null, error: `entry for "${job}" missing boolean run field` };
			}

			const reason =
				typeof entry["reason"] === "string"
					? entry["reason"]
					: run
						? "provider decided to run job"
						: "provider decided to skip job";

			verdicts[job] = { run, reason };
		}

		return { verdicts, error: null };
	} catch (error) {
		return {
			verdicts: null,
			error: error instanceof Error ? error.message : String(error),
		};
	}
}

function parseTokenUsage(payload: ChatCompletionResponse): TokenUsage | null {
	const usage = payload.usage;

	if (!usage) {
		return null;
	}

	const promptTokens = typeof usage.prompt_tokens === "number" ? usage.prompt_tokens : 0;
	const completionTokens =
		typeof usage.completion_tokens === "number" ? usage.completion_tokens : 0;
	const totalTokens =
		typeof usage.total_tokens === "number" ? usage.total_tokens : promptTokens + completionTokens;

	if (promptTokens === 0 && completionTokens === 0 && totalTokens === 0) {
		return null;
	}

	return { promptTokens, completionTokens, totalTokens };
}

interface ParsedMockJob {
	id: string;
	defaultMode: string;
	rigor: string;
	graphRun: boolean;
}

function parseJobsFromPrompt(userContent: string): ParsedMockJob[] {
	const jobs: ParsedMockJob[] = [];
	const pattern =
		/"default": String\("(run|skip)"\), "graph": String\("(y|n)"\), "job": String\("([^"]+)"\), "reason": String\("[^"]*"\), "rigor": String\("(lenient|balanced|strict|pedantic)"\)/g;
	let match = pattern.exec(userContent);

	while (match !== null) {
		const defaultMode = match[1];
		const graph = match[2];
		const id = match[3];
		const rigor = match[4];

		if (defaultMode && graph && id && rigor) {
			jobs.push({
				id,
				defaultMode,
				rigor,
				graphRun: graph === "y",
			});
		}

		match = pattern.exec(userContent);
	}

	return jobs;
}

function buildMockResponse(
	parsedBody: ChatCompletionRequest,
	context: ActiveProxyContext | null,
	forcedStatus?: number,
): { statusCode: number; bodyText: string } {
	if (forcedStatus !== undefined) {
		const message =
			forcedStatus === 401
				? "mock unauthorized: invalid API key"
				: forcedStatus === 429
					? "mock rate_limit_exceeded: too many requests"
					: `mock forced HTTP ${forcedStatus}`;

		return {
			statusCode: forcedStatus,
			bodyText: JSON.stringify({ error: { message } }),
		};
	}

	const userContent =
		parsedBody.messages?.find((message) => message.role === "user")?.content ?? "";
	const jobs = parseJobsFromPrompt(userContent);
	const hasDiffs = userContent.includes("Additional pull request context and diff snippets:");
	const files = context?.scenario.changedFiles ?? [];
	const combinedDiff = (context?.scenario.diffSnippets ?? []).map((entry) => entry.diff).join("\n");

	const isCommentOnly =
		hasDiffs &&
		files.every((file) => file.endsWith(".rs")) &&
		combinedDiff
			.split("\n")
			.filter(
				(line) =>
					(line.startsWith("+") || line.startsWith("-")) &&
					!line.startsWith("+++") &&
					!line.startsWith("---"),
			)
			.every((line) => line.slice(1).trim().startsWith("//") || line.slice(1).trim().length === 0);

	const isIosCfgOnly =
		hasDiffs &&
		combinedDiff.includes('target_os = "ios"') &&
		!combinedDiff.includes("normalize_tag");

	const isTestOnlyUi = files.every((file) => file.startsWith("crates/ui/tests/"));
	const isBenchOnly = files.every((file) => file.includes("/benches/"));
	const isCargoLock = files.includes("Cargo.lock");
	const isWorkflow = files.some((file) => file.startsWith(".github/workflows/"));
	const isMonochangeToml = files.includes("monochange.toml");

	const decisions: Record<string, ModelJobVerdict> = {};

	for (const job of jobs) {
		let run = job.graphRun;
		let reason = job.graphRun
			? `mock: graph marked ${job.id} affected`
			: `mock: graph marked ${job.id} unaffected`;

		if (isCargoLock) {
			if (job.id === "docs-site") {
				run = false;
				reason = "mock: Cargo.lock does not affect docs-site";
			} else if (job.id === "unit" || job.rigor !== "lenient") {
				run = true;
				reason = `mock: Cargo.lock affects Rust job ${job.id}`;
			} else {
				run = false;
				reason = "mock: lenient skips expensive host build on lockfile-only update";
			}
		} else if (isWorkflow) {
			run = job.id === "unit" || job.rigor !== "lenient";
			reason = run
				? `mock: workflow change can affect ${job.id}`
				: `mock: lenient skips ${job.id} on workflow tweak`;
		} else if (isCommentOnly) {
			run = job.rigor === "pedantic" && job.id === "unit";
			reason = run
				? "mock: pedantic runs unit even for comment-only Rust change"
				: "mock: diff shows comment-only Rust change";
		} else if (isIosCfgOnly) {
			if (job.id === "ios") {
				run = true;
				reason = 'mock: diff modifies cfg(target_os = "ios") block in core';
			} else if (job.id === "unit") {
				run = job.rigor === "strict" || job.rigor === "pedantic";
				reason = "mock: cfg(ios) edit in core";
			} else {
				run = false;
				reason = 'mock: diff is gated behind cfg(target_os = "ios")';
			}
		} else if (isTestOnlyUi && (job.id === "ios" || job.id === "android" || job.id === "desktop")) {
			run = false;
			reason = "mock: crates/ui/tests/ is not compiled by host builds";
		} else if (isBenchOnly && (job.id === "ios" || job.id === "android" || job.id === "desktop")) {
			run = false;
			reason = "mock: crates/core/benches/ is not compiled by host builds";
		} else if (isMonochangeToml && job.rigor === "lenient" && job.defaultMode === "skip") {
			run = false;
			reason = "mock: lenient skips expensive default-skip job on monochange.toml edit";
		}

		// Simulate realistic occasional nondeterminism in mock mode on a single ambiguous cell
		// only when explicitly requested; default mock stays deterministic for reliable tests.
		decisions[job.id] = { run, reason };
	}

	const promptTokens = hasDiffs ? 420 : 210;
	const completionTokens = 115;

	return {
		statusCode: 200,
		bodyText: JSON.stringify({
			id: `chatcmpl-mock-${context?.scenario.id ?? "unknown"}-${context?.repetition ?? 0}`,
			object: "chat.completion",
			choices: [
				{
					index: 0,
					message: {
						role: "assistant",
						content: JSON.stringify(decisions),
					},
					finish_reason: "stop",
				},
			],
			usage: {
				prompt_tokens: promptTokens,
				completion_tokens: completionTokens,
				total_tokens: promptTokens + completionTokens,
			},
		}),
	};
}

export async function startEvalProxy(options: EvalProxyOptions): Promise<EvalProxyHandle> {
	const dummyApiKey = `mc-eval-proxy-${randomBytes(16).toString("hex")}`;
	const upstreamUrl = options.upstreamUrl ?? DEFAULT_OPENCODE_GO_URL;
	const upstreamTimeoutMs = options.upstreamTimeoutMs ?? 25_000;

	let activeContext: ActiveProxyContext | null = null;
	let lastCapture: ProxyCapture | null = null;

	const server = createServer((req: IncomingMessage, res: ServerResponse) => {
		void handleRequest(req, res);
	});

	async function handleRequest(req: IncomingMessage, res: ServerResponse): Promise<void> {
		if (req.method !== "POST" || req.url !== "/v1/chat/completions") {
			res.writeHead(404, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: "not found" } }));
			return;
		}

		if (req.headers.authorization !== `Bearer ${dummyApiKey}`) {
			res.writeHead(401, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: "invalid proxy token" } }));
			return;
		}

		const chunks: Buffer[] = [];
		for await (const chunk of req) {
			chunks.push(typeof chunk === "string" ? Buffer.from(chunk, "utf8") : chunk);
		}
		const rawBody = Buffer.concat(chunks);
		const startedAt = performance.now();

		let parsedBody: ChatCompletionRequest;
		try {
			parsedBody = JSON.parse(rawBody.toString("utf8")) as ChatCompletionRequest;
		} catch (error) {
			const message = error instanceof Error ? error.message : String(error);
			lastCapture = {
				statusCode: 400,
				latencyMs: Math.round(performance.now() - startedAt),
				modelRequested: null,
				systemPromptHash: null,
				usage: null,
				rawModelVerdicts: null,
				parseError: `invalid request JSON from CLI: ${message}`,
				upstreamError: null,
				forwardedExactBytes: false,
			};
			res.writeHead(400, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message } }));
			return;
		}

		const systemMessage = parsedBody.messages?.find((message) => message.role === "system");
		const originalSystemContent = systemMessage?.content ?? "";
		const systemPromptHash = originalSystemContent ? sha256(originalSystemContent) : null;
		const modelRequested = typeof parsedBody.model === "string" ? parsedBody.model : null;

		let outgoingBuffer: Buffer;
		let forwardedExactBytes: boolean;

		if (!activeContext || activeContext.promptMode === "names-only") {
			// Names-only mode MUST forward the CLI's exact body byte for byte.
			outgoingBuffer = rawBody;
			forwardedExactBytes = Buffer.compare(rawBody, outgoingBuffer) === 0;
		} else {
			const messages = (parsedBody.messages ?? []).map((message) => ({ ...message }));
			const userIndex = messages.findIndex((message) => message.role === "user");

			if (userIndex >= 0) {
				const target = messages[userIndex];

				if (target) {
					target.content = `${target.content}${formatDiffSupplement(activeContext.scenario)}`;
				}
			}

			const modifiedBody: ChatCompletionRequest = {
				...parsedBody,
				messages,
			};
			const modifiedSystem = modifiedBody.messages?.find((message) => message.role === "system");

			if ((modifiedSystem?.content ?? "") !== originalSystemContent) {
				throw new Error("Internal proxy invariant violated: system prompt was altered");
			}

			outgoingBuffer = Buffer.from(JSON.stringify(modifiedBody), "utf8");
			forwardedExactBytes = false;
		}

		let statusCode = 500;
		let responseText = "";
		let upstreamError: string | null = null;

		if (options.mode === "mock") {
			const outgoingParsed = JSON.parse(outgoingBuffer.toString("utf8")) as ChatCompletionRequest;
			const mock = buildMockResponse(outgoingParsed, activeContext, options.mockForceStatus);
			statusCode = mock.statusCode;
			responseText = mock.bodyText;
			if (statusCode >= 400) {
				upstreamError = responseText;
			}
		} else {
			if (!options.realApiKey) {
				throw new Error("Live proxy mode requires realApiKey");
			}

			try {
				const upstreamResponse = await fetch(upstreamUrl, {
					method: "POST",
					headers: {
						"content-type": "application/json",
						authorization: `Bearer ${options.realApiKey}`,
					},
					body: new Uint8Array(outgoingBuffer),
					signal: AbortSignal.timeout(upstreamTimeoutMs),
				});
				statusCode = upstreamResponse.status;
				responseText = redactSecret(await upstreamResponse.text(), options.realApiKey);

				if (!upstreamResponse.ok) {
					upstreamError = `HTTP ${statusCode}: ${responseText.slice(0, 500)}`;
				}
			} catch (error) {
				statusCode = 504;
				const message = redactSecret(
					error instanceof Error ? error.message : String(error),
					options.realApiKey,
				);
				upstreamError = `upstream request failed: ${message}`;
				responseText = JSON.stringify({ error: { message: upstreamError } });
			}
		}

		const latencyMs = Math.round(performance.now() - startedAt);
		let usage: TokenUsage | null = null;
		let rawModelVerdicts: Record<string, ModelJobVerdict> | null = null;
		let parseError: string | null = null;

		if (statusCode >= 200 && statusCode < 300) {
			try {
				const parsedResponse = JSON.parse(responseText) as ChatCompletionResponse;
				usage = parseTokenUsage(parsedResponse);
				const content = parsedResponse.choices?.[0]?.message?.content;

				if (typeof content === "string") {
					const parsedVerdicts = parseModelVerdicts(content);
					rawModelVerdicts = parsedVerdicts.verdicts;
					parseError = parsedVerdicts.error;
				} else {
					parseError = "response missing choices[0].message.content";
				}
			} catch (error) {
				parseError = error instanceof Error ? error.message : String(error);
			}
		}

		lastCapture = {
			statusCode,
			latencyMs,
			modelRequested,
			systemPromptHash,
			usage,
			rawModelVerdicts,
			parseError,
			upstreamError,
			forwardedExactBytes,
		};

		res.writeHead(statusCode, { "content-type": "application/json" });
		res.end(responseText);
	}

	await new Promise<void>((resolveListen, rejectListen) => {
		server.once("error", rejectListen);
		server.listen(0, "127.0.0.1", () => {
			resolveListen();
		});
	});

	const address = server.address() as AddressInfo;

	return {
		url: `http://127.0.0.1:${address.port}/v1/chat/completions`,
		dummyApiKey,
		setContext: (context: ActiveProxyContext) => {
			activeContext = context;
			lastCapture = null;
		},
		consumeLastCapture: () => {
			const current = lastCapture;
			lastCapture = null;
			return current;
		},
		close: async () => {
			await new Promise<void>((resolveClose) => {
				server.close(() => {
					resolveClose();
				});
			});
		},
	};
}
