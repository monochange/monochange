// Single-request smoke check for `monochange ci decide` against opencode-go or openrouter.
//
// Usage:
//   pnpm node evals/ci-gatekeeper/smoke.ts --mock
//   pnpm node evals/ci-gatekeeper/smoke.ts --mock --provider openrouter --model deepseek/deepseek-v4.1-flash
//   monosecret run -f ~/monosecret.toml -P default --reason "ci gatekeeper evals" --include OPENCODE_API_KEY -- pnpm node <repo>/evals/ci-gatekeeper/smoke.ts --provider opencode-go --api-key-env OPENCODE_API_KEY

import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import process from "node:process";

import {
	createFreshFixtureWorkspace,
	currentGitSha,
	DEFAULT_EVAL_PROVIDER,
	defaultApiKeyEnvForProvider,
	extractHttpStatusFromReason,
	hasRealModelVerdict,
	readApiKeyFromEnv,
	redactSecret,
	resolveMonochangeCli,
	resolveProviderAndModel,
	runCiDecide,
	sanitizeLocalPaths,
	toRepoRelativePath,
	validateApiKeyEnvName,
	validateEvalProvider,
	verifyCliPreconditions,
} from "./lib/cli.ts";
import { extractValidatedSessionHeader, OPENCODE_SESSION_HEADER } from "./lib/proxy.ts";
import type { EvalProvider, SmokeResult } from "./lib/types.ts";

const DUMMY_MOCK_KEY = "mc-smoke-mock-key";

interface MockServerHandle {
	url: string;
	requestCount: () => number;
	lastModel: () => string | null;
	close: () => Promise<void>;
}

async function startSmokeMockServer(provider: EvalProvider): Promise<MockServerHandle> {
	let requests = 0;
	let lastModel: string | null = null;

	const server = createServer((req: IncomingMessage, res: ServerResponse) => {
		if (req.method !== "POST" || req.url !== "/v1/chat/completions") {
			res.writeHead(404, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: "not found" }));
			return;
		}

		if (req.headers.authorization !== `Bearer ${DUMMY_MOCK_KEY}`) {
			res.writeHead(401, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: "unauthorized" }));
			return;
		}

		if (provider === "opencode-go") {
			if (extractValidatedSessionHeader(req.headers) === null) {
				res.writeHead(400, { "content-type": "application/json" });
				res.end(
					JSON.stringify({
						error: `missing or invalid ${OPENCODE_SESSION_HEADER} UUID header`,
					}),
				);
				return;
			}
		} else if (req.headers[OPENCODE_SESSION_HEADER] !== undefined) {
			res.writeHead(400, { "content-type": "application/json" });
			res.end(
				JSON.stringify({
					error: `unexpected ${OPENCODE_SESSION_HEADER} header for ${provider}`,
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
			try {
				const parsed = JSON.parse(Buffer.concat(chunks).toString("utf8")) as {
					model?: unknown;
				};
				lastModel = typeof parsed.model === "string" ? parsed.model : null;
			} catch {
				lastModel = null;
			}

			const decisions = {
				unit: { run: true, reason: "core crate logic changed" },
				ios: { run: true, reason: "ios_host transitively depends on core" },
				android: { run: true, reason: "android_host transitively depends on core" },
				desktop: { run: true, reason: "desktop_host transitively depends on core" },
				"docs-site": { run: false, reason: "docs folder was not changed" },
			};

			res.writeHead(200, { "content-type": "application/json" });
			res.end(
				JSON.stringify({
					id: "chatcmpl-smoke-mock",
					object: "chat.completion",
					...(provider === "openrouter" ? { provider: "MockUpstream" } : {}),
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
						prompt_tokens: 180,
						completion_tokens: 95,
						total_tokens: 275,
						...(provider === "openrouter" ? { cost: 0.00012 } : {}),
					},
				}),
			);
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
		url: `http://127.0.0.1:${address.port}/v1/chat/completions`,
		requestCount: () => requests,
		lastModel: () => lastModel,
		close: async () => {
			await new Promise<void>((resolveClose) => {
				server.close(() => {
					resolveClose();
				});
			});
		},
	};
}

function parseSmokeArgs(argv: string[]): {
	isMock: boolean;
	provider: EvalProvider;
	model: string;
	apiKeyEnvName: string;
} {
	let isMock = false;
	let provider: EvalProvider = DEFAULT_EVAL_PROVIDER;
	let modelArg: string | undefined;
	let explicitApiKeyEnvName: string | undefined;

	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];

		if (arg === "--mock") {
			isMock = true;
		} else if (arg === "--provider") {
			const raw = argv[i + 1];
			i += 1;
			if (!raw) {
				throw new Error("--provider requires a provider name (opencode-go or openrouter)");
			}
			provider = validateEvalProvider(raw);
		} else if (arg === "--model") {
			const raw = argv[i + 1];
			i += 1;
			if (!raw) {
				throw new Error("--model requires a model id");
			}
			modelArg = raw;
		} else if (arg === "--api-key-env") {
			const raw = argv[i + 1];
			i += 1;
			if (!raw) {
				throw new Error("--api-key-env requires an environment variable name");
			}
			explicitApiKeyEnvName = validateApiKeyEnvName(raw);
		} else {
			throw new Error(`Unknown argument: ${String(arg)}`);
		}
	}

	const resolved = resolveProviderAndModel(provider, modelArg);
	const apiKeyEnvName = explicitApiKeyEnvName ?? defaultApiKeyEnvForProvider(resolved.provider);

	return { isMock, provider: resolved.provider, model: resolved.model, apiKeyEnvName };
}

async function main(): Promise<void> {
	const { isMock, provider, model, apiKeyEnvName } = parseSmokeArgs(process.argv.slice(2));
	const cliPath = resolveMonochangeCli();
	const cliInfo = verifyCliPreconditions(cliPath);
	const gitSha = currentGitSha();

	let apiKey: string;
	let mockServer: MockServerHandle | null = null;

	if (isMock) {
		apiKey = DUMMY_MOCK_KEY;
		mockServer = await startSmokeMockServer(provider);
	} else {
		const envKey = readApiKeyFromEnv(apiKeyEnvName);

		if (!envKey) {
			console.error(`smoke failed: ${apiKeyEnvName} is missing or empty`);
			process.exitCode = 1;
			return;
		}

		apiKey = envKey;
	}

	const workspace = createFreshFixtureWorkspace("balanced", provider, model);

	try {
		const run = await runCiDecide({
			cliPath,
			workdir: workspace.dir,
			changedFiles: ["crates/core/src/lib.rs"],
			branch: "eval/smoke",
			provider,
			event: "pull_request",
			apiUrl: mockServer?.url,
			apiKeyForEnv: apiKey,
			secretToRedact: isMock ? undefined : apiKey,
		});

		const jobs = (run.report?.jobs ?? []).map((record) => ({
			job: record.job,
			run: record.run,
			wouldRun: record.would_run,
			provider: record.provider,
			model: record.model,
			reason: sanitizeLocalPaths(redactSecret(record.reason, isMock ? undefined : apiKey)),
			hasModelVerdict: hasRealModelVerdict(record.reason),
		}));

		const evaluatedByModel = jobs.filter((job) => job.job !== "lint");
		const providerFailure = evaluatedByModel.find((job) => !job.hasModelVerdict);
		const httpStatus = providerFailure ? extractHttpStatusFromReason(providerFailure.reason) : null;

		let error: string | null = null;

		if (run.exitCode !== 0) {
			error = `CLI exited with code ${run.exitCode}: ${run.stderr.trim()}`;
		} else if (!run.report) {
			error = `CLI did not emit valid JSON report: ${run.parseError ?? "empty stdout"}`;
		} else if (evaluatedByModel.length === 0) {
			error = "CLI report contained no model-evaluated jobs";
		} else if (providerFailure) {
			error = `Provider did not return real model verdicts (example job '${providerFailure.job}'): ${providerFailure.reason}`;
		} else if (
			mockServer &&
			(mockServer.requestCount() !== 1 || mockServer.lastModel() !== model)
		) {
			error = `Mock verification failed: requests=${mockServer.requestCount()}, model=${String(mockServer.lastModel())} (expected ${model})`;
		}

		const result: SmokeResult = {
			mode: isMock ? "mock" : "live",
			cliPath: toRepoRelativePath(cliPath),
			cliVersion: cliInfo.version,
			cliSha256: cliInfo.sha256,
			gitSha,
			exitCode: run.exitCode,
			durationMs: run.durationMs,
			ok: error === null,
			httpStatus,
			error: error ? sanitizeLocalPaths(redactSecret(error, isMock ? undefined : apiKey)) : null,
			jobs,
		};

		console.log(JSON.stringify(result, null, "\t"));

		if (!result.ok) {
			process.exitCode = 1;
		}
	} finally {
		workspace.cleanup();

		if (mockServer) {
			await mockServer.close();
		}
	}
}

await main();
