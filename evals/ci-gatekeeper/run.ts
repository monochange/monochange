// Evaluation matrix runner for `monochange ci decide` across configured providers.
//
// Usage:
//   pnpm node evals/ci-gatekeeper/run.ts --list
//   pnpm node evals/ci-gatekeeper/run.ts --mock --provider opencode-go --output /tmp/mock-report.md --raw-output /tmp/mock-results.json
//   pnpm node evals/ci-gatekeeper/run.ts --mock --provider openrouter --model deepseek/deepseek-v4.1-flash --output /tmp/or-report.md --raw-output /tmp/or-results.json
//   pnpm node evals/ci-gatekeeper/run.ts --live --provider opencode-go --api-key-env OPENCODE_API_KEY

import { join, resolve } from "node:path";
import process from "node:process";

import {
	DEFAULT_CLI_KILL_TIMEOUT_MS,
	DEFAULT_EVAL_PROVIDER,
	DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS,
	defaultApiKeyEnvForProvider,
	HARNESS_ROOT,
	readApiKeyFromEnv,
	resolveProviderAndModel,
	validateApiKeyEnvName,
	validateEvalProvider,
} from "./lib/cli.ts";
import { executeMatrix } from "./lib/matrix.ts";
import { loadScenarios } from "./lib/scenarios.ts";
import {
	PROMPT_MODES,
	RIGOR_LEVELS,
	type EvalProvider,
	type PromptMode,
	type RigorLevel,
	type ScenarioDefinition,
} from "./lib/types.ts";

interface RunnerOptions {
	mode: "mock" | "live";
	provider: EvalProvider;
	model: string;
	list: boolean;
	skipSmoke: boolean;
	repetitions: number;
	rigors: RigorLevel[];
	promptModes: PromptMode[];
	scenarioFilter: string[];
	outputPath: string;
	rawOutputPath: string;
	compareResultsPath?: string;
	cliTimeoutMs: number;
	upstreamTimeoutMs: number;
	apiKeyEnvName: string;
	mockForceStatus?: number;
}

function parseArgs(argv: string[]): RunnerOptions {
	let mode: "mock" | "live" = "live";
	let provider: EvalProvider = DEFAULT_EVAL_PROVIDER;
	let modelArg: string | undefined;
	let list = false;
	let skipSmoke = false;
	let repetitions = 3;
	let rigors: RigorLevel[] = [...RIGOR_LEVELS];
	let promptModes: PromptMode[] = [...PROMPT_MODES];
	let scenarioFilter: string[] = [];
	let outputPath = join(HARNESS_ROOT, "report.md");
	let rawOutputPath = join(HARNESS_ROOT, "results.json");
	let compareResultsPath: string | undefined;
	let cliTimeoutMs = DEFAULT_CLI_KILL_TIMEOUT_MS;
	let upstreamTimeoutMs = DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS;
	let explicitApiKeyEnvName: string | undefined;
	let mockForceStatus: number | undefined;

	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];

		switch (arg) {
			case "--mock":
				mode = "mock";
				break;
			case "--live":
				mode = "live";
				break;
			case "--provider": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--provider requires a provider name (opencode-go or openrouter)");
				}
				provider = validateEvalProvider(raw);
				break;
			}
			case "--model": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--model requires a model id");
				}
				modelArg = raw;
				break;
			}
			case "--list":
				list = true;
				break;
			case "--skip-smoke":
				skipSmoke = true;
				break;
			case "--repetitions": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseInt(raw ?? "", 10);
				if (Number.isNaN(parsed) || parsed < 1) {
					throw new Error(`Invalid --repetitions value: ${String(raw)}`);
				}
				repetitions = parsed;
				break;
			}
			case "--rigors": {
				const raw = argv[i + 1] ?? "";
				i += 1;
				const values = raw
					.split(",")
					.map((item) => item.trim())
					.filter((item) => item.length > 0);
				for (const value of values) {
					if (!RIGOR_LEVELS.includes(value as RigorLevel)) {
						throw new Error(`Invalid rigor "${value}"; expected one of ${RIGOR_LEVELS.join(", ")}`);
					}
				}
				rigors = values as RigorLevel[];
				break;
			}
			case "--modes": {
				const raw = argv[i + 1] ?? "";
				i += 1;
				const values = raw
					.split(",")
					.map((item) => item.trim())
					.filter((item) => item.length > 0);
				for (const value of values) {
					if (!PROMPT_MODES.includes(value as PromptMode)) {
						throw new Error(
							`Invalid prompt mode "${value}"; expected one of ${PROMPT_MODES.join(", ")}`,
						);
					}
				}
				promptModes = values as PromptMode[];
				break;
			}
			case "--scenarios": {
				const raw = argv[i + 1] ?? "";
				i += 1;
				scenarioFilter = raw
					.split(",")
					.map((item) => item.trim())
					.filter((item) => item.length > 0);
				break;
			}
			case "--output": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--output requires a path");
				}
				outputPath = resolve(raw);
				break;
			}
			case "--raw-output": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--raw-output requires a path");
				}
				rawOutputPath = resolve(raw);
				break;
			}
			case "--compare-results": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--compare-results requires a path to a baseline results.json");
				}
				compareResultsPath = resolve(raw);
				break;
			}
			case "--timeout-ms": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseInt(raw ?? "", 10);
				if (Number.isNaN(parsed) || parsed < 1000) {
					throw new Error(`Invalid --timeout-ms value: ${String(raw)}`);
				}
				cliTimeoutMs = parsed;
				break;
			}
			case "--upstream-timeout-ms": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseInt(raw ?? "", 10);
				if (Number.isNaN(parsed) || parsed < 1000) {
					throw new Error(`Invalid --upstream-timeout-ms value: ${String(raw)}`);
				}
				upstreamTimeoutMs = parsed;
				break;
			}
			case "--api-key-env": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--api-key-env requires an environment variable name");
				}
				explicitApiKeyEnvName = validateApiKeyEnvName(raw);
				break;
			}
			case "--mock-status": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseInt(raw ?? "", 10);
				if (Number.isNaN(parsed) || parsed < 100 || parsed > 599) {
					throw new Error(`Invalid --mock-status value: ${String(raw)}`);
				}
				mockForceStatus = parsed;
				break;
			}
			default:
				throw new Error(`Unknown argument: ${String(arg)}`);
		}
	}

	const resolved = resolveProviderAndModel(provider, modelArg);
	const apiKeyEnvName = explicitApiKeyEnvName ?? defaultApiKeyEnvForProvider(resolved.provider);

	return {
		mode,
		provider: resolved.provider,
		model: resolved.model,
		list,
		skipSmoke,
		repetitions,
		rigors,
		promptModes,
		scenarioFilter,
		outputPath,
		rawOutputPath,
		compareResultsPath,
		cliTimeoutMs,
		upstreamTimeoutMs,
		apiKeyEnvName,
		mockForceStatus,
	};
}

function selectScenarios(all: ScenarioDefinition[], filter: string[]): ScenarioDefinition[] {
	if (filter.length === 0) {
		return all;
	}

	const filterSet = new Set(filter);
	const selected = all.filter((scenario) => filterSet.has(scenario.id));

	if (selected.length !== filterSet.size) {
		const found = new Set(selected.map((scenario) => scenario.id));
		const missing = [...filterSet].filter((id) => !found.has(id));
		throw new Error(`Unknown scenario id(s): ${missing.join(", ")}`);
	}

	return selected;
}

async function main(): Promise<void> {
	const options = parseArgs(process.argv.slice(2));
	const allScenarios = loadScenarios();
	const scenarios = selectScenarios(allScenarios, options.scenarioFilter);
	const plannedRequests =
		scenarios.length * options.rigors.length * options.promptModes.length * options.repetitions;

	if (options.list) {
		console.log(`Scenarios (${scenarios.length}):`);
		for (const scenario of scenarios) {
			const detTag = scenario.deterministicRunEverything ? " [deterministic run-everything]" : "";
			console.log(`  ${scenario.id.padEnd(32)} ${scenario.title}${detTag}`);
		}
		console.log(
			`\nMatrix plan: ${scenarios.length} scenarios x ${options.rigors.length} rigors x ${options.promptModes.length} modes x ${options.repetitions} reps = ${plannedRequests} requests (+1 direct smoke in live mode).`,
		);
		return;
	}

	const realApiKey =
		options.mode === "live" ? (readApiKeyFromEnv(options.apiKeyEnvName) ?? undefined) : undefined;

	const result = await executeMatrix({
		mode: options.mode,
		provider: options.provider,
		model: options.model,
		skipSmoke: options.skipSmoke,
		repetitions: options.repetitions,
		rigors: options.rigors,
		promptModes: options.promptModes,
		scenarios,
		outputPath: options.outputPath,
		rawOutputPath: options.rawOutputPath,
		compareResultsPath: options.compareResultsPath,
		cliTimeoutMs: options.cliTimeoutMs,
		upstreamTimeoutMs: options.upstreamTimeoutMs,
		apiKeyEnvName: options.apiKeyEnvName,
		realApiKey,
		mockForceStatus: options.mockForceStatus,
	});

	console.log(`\nWrote markdown report: ${options.outputPath}`);
	console.log(`Wrote raw JSON artifact: ${options.rawOutputPath}`);
	console.log(`Wrote incremental JSONL log: ${result.jsonlOutputPath}`);
	console.log(
		`Coverage: planned=${result.metadata.plannedRequests}, attempted=${result.metadata.attemptedRequests}, ok=${result.metadata.okRuns}, provider-failed=${result.metadata.providerFailedRuns}, cli-failed=${result.metadata.cliFailedRuns}; model FNs=${result.summary.modelFalseNegatives.length}, gate FNs=${result.summary.gateFalseNegatives.length}${result.partial ? ` (PARTIAL: ${result.partialReason})` : ""}`,
	);

	process.exitCode = result.exitCode;
}

await main();
