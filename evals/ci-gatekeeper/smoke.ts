// Single-request smoke check for `monochange ci decide` against opencode-go.
//
// Usage:
//   pnpm node evals/ci-gatekeeper/smoke.ts --mock
//   monosecret -f ~/monosecret.toml --reason "ci gatekeeper evals" run --include OPENCODE_API_KEY -- pnpm node evals/ci-gatekeeper/smoke.ts

import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import process from "node:process";

import {
	createFreshFixtureWorkspace,
	currentGitSha,
	DEFAULT_OPENCODE_GO_MODEL,
	extractHttpStatusFromReason,
	hasRealModelVerdict,
	redactSecret,
	resolveMonochangeCli,
	runCiDecide,
	sanitizeLocalPaths,
	toRepoRelativePath,
} from "./lib/cli.ts";
import type { SmokeResult } from "./lib/types.ts";

const DUMMY_MOCK_KEY = "mc-smoke-mock-key";

interface MockServerHandle {
	url: string;
	requestCount: () => number;
	lastModel: () => string | null;
	close: () => Promise<void>;
}

async function startSmokeMockServer(): Promise<MockServerHandle> {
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

async function main(): Promise<void> {
	const args = new Set(process.argv.slice(2));
	const isMock = args.has("--mock");
	const cliPath = resolveMonochangeCli();
	const gitSha = currentGitSha();

	let apiKey: string;
	let mockServer: MockServerHandle | null = null;

	if (isMock) {
		apiKey = DUMMY_MOCK_KEY;
		mockServer = await startSmokeMockServer();
	} else {
		const envKey = process.env["OPENCODE_API_KEY"]?.trim();

		if (!envKey) {
			console.error("smoke failed: OPENCODE_API_KEY is missing or empty");
			process.exitCode = 1;
			return;
		}

		apiKey = envKey;
	}

	const workspace = createFreshFixtureWorkspace("balanced");

	try {
		const run = await runCiDecide({
			cliPath,
			workdir: workspace.dir,
			changedFiles: ["crates/core/src/lib.rs"],
			branch: "eval/smoke",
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
			(mockServer.requestCount() !== 1 || mockServer.lastModel() !== DEFAULT_OPENCODE_GO_MODEL)
		) {
			error = `Mock verification failed: requests=${mockServer.requestCount()}, model=${String(mockServer.lastModel())}`;
		}

		const result: SmokeResult = {
			mode: isMock ? "mock" : "live",
			cliPath: toRepoRelativePath(cliPath),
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
