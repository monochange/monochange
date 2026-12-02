// Standalone smoke check for OpenCode Go System One decision models.
//
// Usage:
//   pnpm node evals/ci-gatekeeper/smoke-decision.ts --mock
//   cd /tmp && monosecret run -f ~/monosecret.toml -P default --reason "ci gatekeeper decision smoke" --include OPENCODE_API_KEY -- pnpm node <repo>/evals/ci-gatekeeper/smoke-decision.ts --api-key-env OPENCODE_API_KEY

import process from "node:process";

import {
	currentGitSha,
	DEFAULT_API_KEY_ENV,
	readApiKeyFromEnv,
	validateApiKeyEnvName,
} from "./lib/cli.ts";
import {
	assertDecisionModelsAllowed,
	DEFAULT_DECISION_MODELS,
	DEFAULT_DECISION_TIMEOUT_MS,
	DEFAULT_SYSTEMONE_URL,
	startMockSystemOneServer,
	type MockSystemOneServerHandle,
} from "./lib/decision-client.ts";
import { runDecisionSmoke } from "./lib/decision-matrix.ts";
import type { DecisionSmokeResult } from "./lib/decision-types.ts";

interface SmokeArgs {
	isMock: boolean;
	models: string[];
	apiKeyEnvName: string;
	timeoutMs: number;
}

function parseSmokeArgs(argv: string[]): SmokeArgs {
	let isMock = false;
	let models: string[] = [...DEFAULT_DECISION_MODELS];
	let apiKeyEnvName = DEFAULT_API_KEY_ENV;
	let timeoutMs = DEFAULT_DECISION_TIMEOUT_MS;

	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];

		if (arg === "--mock") {
			isMock = true;
		} else if (arg === "--live") {
			isMock = false;
		} else if (arg === "--models") {
			const raw = argv[i + 1] ?? "";
			i += 1;
			models = raw
				.split(",")
				.map((item) => item.trim())
				.filter((item) => item.length > 0);
		} else if (arg === "--api-key-env") {
			const raw = argv[i + 1];
			i += 1;
			if (!raw) {
				throw new Error("--api-key-env requires an environment variable name");
			}
			apiKeyEnvName = validateApiKeyEnvName(raw);
		} else if (arg === "--timeout-ms") {
			const raw = argv[i + 1];
			i += 1;
			const parsed = Number.parseInt(raw ?? "", 10);
			if (Number.isNaN(parsed) || parsed < 1000) {
				throw new Error(`Invalid --timeout-ms value: ${String(raw)}`);
			}
			timeoutMs = parsed;
		} else {
			throw new Error(`Unknown argument: ${String(arg)}`);
		}
	}

	assertDecisionModelsAllowed(models);
	return { isMock, models, apiKeyEnvName, timeoutMs };
}

async function main(): Promise<void> {
	const { isMock, models, apiKeyEnvName, timeoutMs } = parseSmokeArgs(process.argv.slice(2));
	const gitSha = currentGitSha();

	let apiKey: string;
	let endpointUrl = DEFAULT_SYSTEMONE_URL;
	let mockServer: MockSystemOneServerHandle | null = null;

	if (isMock) {
		mockServer = await startMockSystemOneServer();
		apiKey = mockServer.apiKey;
		endpointUrl = mockServer.url;
	} else {
		const envKey = readApiKeyFromEnv(apiKeyEnvName);
		if (!envKey) {
			console.error(`decision smoke failed: ${apiKeyEnvName} is missing or empty`);
			process.exitCode = 1;
			return;
		}
		apiKey = envKey;
	}

	try {
		const results: DecisionSmokeResult[] = [];
		for (const model of models) {
			// Sequential smoke checks.
			// oxlint-disable-next-line no-await-in-loop
			const result = await runDecisionSmoke({
				mode: isMock ? "mock" : "live",
				model,
				url: endpointUrl,
				apiKey,
				gitSha,
				timeoutMs,
			});
			results.push(result);
		}

		console.log(JSON.stringify({ mode: isMock ? "mock" : "live", results }, null, "\t"));

		if (results.some((entry) => !entry.ok)) {
			process.exitCode = 1;
		}
	} finally {
		if (mockServer) {
			await mockServer.close();
		}
	}
}

await main();
