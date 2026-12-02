// Evaluation matrix runner for OpenCode Go System One decision models
// (`gemini-decision-1` and `gpt-6-luna-decision`), evaluating every gate
// decision through the built `monochange` CLI binary.
//
// Usage:
//   pnpm node evals/ci-gatekeeper/run-decision.ts --list
//   pnpm node evals/ci-gatekeeper/run-decision.ts --mock --output /tmp/ci-eval-decision-mock-report.md --raw-output /tmp/ci-eval-decision-mock-results.json
//   pnpm node evals/ci-gatekeeper/run-decision.ts --live --api-key-env OPENCODE_API_KEY

import { join, resolve } from "node:path";
import process from "node:process";

import {
	DEFAULT_API_KEY_ENV,
	DEFAULT_CLI_KILL_TIMEOUT_MS,
	HARNESS_ROOT,
	readApiKeyFromEnv,
	validateApiKeyEnvName,
} from "./lib/cli.ts";
import {
	assertDecisionModelsAllowed,
	DEFAULT_DECISION_MAX_COST_USD,
	DEFAULT_DECISION_MAX_REQUESTS,
	DEFAULT_DECISION_MODELS,
	DEFAULT_DECISION_TIMEOUT_MS,
} from "./lib/decision-client.ts";
import { UNTUNED_RIGOR_THRESHOLDS } from "./lib/decision-gate-bridge.ts";
import { executeDecisionMatrix } from "./lib/decision-matrix.ts";
import { loadScenarios } from "./lib/scenarios.ts";
import {
	PROMPT_MODES,
	RIGOR_LEVELS,
	type PromptMode,
	type RigorLevel,
	type ScenarioDefinition,
} from "./lib/types.ts";

interface DecisionRunnerOptions {
	mode: "mock" | "live";
	models: string[];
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
	maxRequests: number;
	maxCostUsd: number;
	apiKeyEnvName: string;
	mockForceStatus?: number;
}

function parseArgs(argv: string[]): DecisionRunnerOptions {
	let mode: "mock" | "live" = "live";
	let models: string[] = [...DEFAULT_DECISION_MODELS];
	let list = false;
	let skipSmoke = false;
	let repetitions = 3;
	let rigors: RigorLevel[] = [...RIGOR_LEVELS];
	let promptModes: PromptMode[] = [...PROMPT_MODES];
	let scenarioFilter: string[] = [];
	let outputPath = join(HARNESS_ROOT, "decision-report.md");
	let rawOutputPath = join(HARNESS_ROOT, "decision-results.json");
	let compareResultsPath: string | undefined;
	let cliTimeoutMs = DEFAULT_CLI_KILL_TIMEOUT_MS;
	let upstreamTimeoutMs = DEFAULT_DECISION_TIMEOUT_MS;
	let maxRequests = DEFAULT_DECISION_MAX_REQUESTS;
	let maxCostUsd = DEFAULT_DECISION_MAX_COST_USD;
	let apiKeyEnvName = DEFAULT_API_KEY_ENV;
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
			case "--models": {
				const raw = argv[i + 1] ?? "";
				i += 1;
				models = raw
					.split(",")
					.map((item) => item.trim())
					.filter((item) => item.length > 0);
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
			case "--max-requests": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseInt(raw ?? "", 10);
				if (Number.isNaN(parsed) || parsed < 1) {
					throw new Error(`Invalid --max-requests value: ${String(raw)}`);
				}
				maxRequests = parsed;
				break;
			}
			case "--max-cost-usd": {
				const raw = argv[i + 1];
				i += 1;
				const parsed = Number.parseFloat(raw ?? "");
				if (Number.isNaN(parsed) || !Number.isFinite(parsed) || parsed <= 0) {
					throw new Error(`Invalid --max-cost-usd value: ${String(raw)}`);
				}
				maxCostUsd = parsed;
				break;
			}
			case "--api-key-env": {
				const raw = argv[i + 1];
				i += 1;
				if (!raw) {
					throw new Error("--api-key-env requires an environment variable name");
				}
				apiKeyEnvName = validateApiKeyEnvName(raw);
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

	assertDecisionModelsAllowed(models);

	return {
		mode,
		models,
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
		maxRequests,
		maxCostUsd,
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

	if (options.list) {
		console.log(`Decision models (${options.models.length}): ${options.models.join(", ")}`);
		console.log(
			`Untuned thresholds (p >= threshold runs): ${RIGOR_LEVELS.map((r) => `${r}=${UNTUNED_RIGOR_THRESHOLDS[r].toFixed(2)}`).join(", ")}`,
		);
		console.log(
			`Hard caps: maxRequests=${options.maxRequests}, maxCostUsd=$${options.maxCostUsd.toFixed(2)}`,
		);
		console.log(`Scenarios (${scenarios.length}):`);
		for (const scenario of scenarios) {
			const detTag = scenario.deterministicRunEverything ? " [deterministic run-everything]" : "";
			console.log(`  ${scenario.id.padEnd(32)} ${scenario.title}${detTag}`);
		}
		console.log(
			`\nEach (model, mode, scenario-graph view, rep) makes 1 batched 5-question System One request and scores all covered rigors through the built monochange CLI.`,
		);
		return;
	}

	const realApiKey =
		options.mode === "live" ? (readApiKeyFromEnv(options.apiKeyEnvName) ?? undefined) : undefined;

	const result = await executeDecisionMatrix({
		mode: options.mode,
		models: options.models,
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
		maxRequests: options.maxRequests,
		maxCostUsd: options.maxCostUsd,
		apiKeyEnvName: options.apiKeyEnvName,
		realApiKey,
		mockForceStatus: options.mockForceStatus,
	});

	console.log(`\nWrote markdown report: ${options.outputPath}`);
	console.log(`Wrote raw JSON artifact: ${options.rawOutputPath}`);
	console.log(`Wrote incremental JSONL log: ${result.jsonlOutputPath}`);
	console.log(
		`Decision calls: planned=${result.metadata.plannedDecisionRequests}, attempted=${result.metadata.attemptedDecisionRequests}, ok=${result.metadata.okDecisionRequests}, failed=${result.metadata.failedDecisionRequests}, effectiveCost=$${result.summary.totalEffectiveCostUsd.toFixed(6)}${result.partial ? ` (PARTIAL: ${result.partialReason})` : ""}`,
	);
	console.log(
		`CLI-evaluated scored runs: planned=${result.metadata.plannedScoredRuns}, attempted=${result.metadata.attemptedScoredRuns}, ok=${result.metadata.okScoredRuns}, provider-failed=${result.metadata.providerFailedScoredRuns}, cli-failed=${result.metadata.cliFailedScoredRuns}`,
	);

	for (const model of result.metadata.models) {
		const modelSummary = result.summary.models[model];
		if (!modelSummary) {
			continue;
		}
		const gateFnByRigor = result.metadata.rigors
			.map((rigor) => {
				const fn = modelSummary.evalSummary.cellMetrics
					.filter((c) => c.rigor === rigor)
					.reduce((acc, c) => acc + c.gateFalseNegatives, 0);
				const checks = modelSummary.evalSummary.cellMetrics
					.filter((c) => c.rigor === rigor)
					.reduce((acc, c) => acc + c.gateMustRunChecks, 0);
				return `${rigor}=${fn}/${checks}`;
			})
			.join(", ");
		console.log(`  ${model}: gate FNs by rigor: ${gateFnByRigor}`);
	}

	process.exitCode = result.exitCode;
}

await main();
