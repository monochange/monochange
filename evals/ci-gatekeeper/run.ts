// Evaluation matrix runner for `monochange ci decide` with DeepSeek V4.1 Flash.
//
// Usage:
//   pnpm node evals/ci-gatekeeper/run.ts --list
//   pnpm node evals/ci-gatekeeper/run.ts --mock --output /tmp/mock-report.md --raw-output /tmp/mock-results.json
//   pnpm node evals/ci-gatekeeper/run.ts --live

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import process from "node:process";

import {
	createFreshFixtureWorkspace,
	currentGitSha,
	DEFAULT_OPENCODE_GO_MODEL,
	extractHttpStatusFromReason,
	HARNESS_ROOT,
	hasRealModelVerdict,
	redactSecret,
	resolveMonochangeCli,
	resolveTaskASha,
	runCiDecide,
} from "./lib/cli.ts";
import { classifyFatalError, startEvalProxy } from "./lib/proxy.ts";
import {
	assertNoSecretInFiles,
	renderMarkdownReport,
	type RawEvalArtifact,
	type ReportMetadata,
} from "./lib/report.ts";
import { loadScenarios } from "./lib/scenarios.ts";
import { evaluateRunJobs, summarizeEvalRuns } from "./lib/score.ts";
import {
	PROMPT_MODES,
	RIGOR_LEVELS,
	type PromptMode,
	type RigorLevel,
	type ScenarioDefinition,
	type SingleRunRecord,
	type SmokeResult,
} from "./lib/types.ts";

interface RunnerOptions {
	mode: "mock" | "live";
	list: boolean;
	skipSmoke: boolean;
	repetitions: number;
	rigors: RigorLevel[];
	promptModes: PromptMode[];
	scenarioFilter: string[];
	outputPath: string;
	rawOutputPath: string;
	cliTimeoutMs: number;
	upstreamTimeoutMs: number;
	mockForceStatus?: number;
}

function parseArgs(argv: string[]): RunnerOptions {
	let mode: "mock" | "live" = "live";
	let list = false;
	let skipSmoke = false;
	let repetitions = 3;
	let rigors: RigorLevel[] = [...RIGOR_LEVELS];
	let promptModes: PromptMode[] = [...PROMPT_MODES];
	let scenarioFilter: string[] = [];
	let outputPath = join(HARNESS_ROOT, "report.md");
	let rawOutputPath = join(HARNESS_ROOT, "results.json");
	let cliTimeoutMs = 45_000;
	let upstreamTimeoutMs = 25_000;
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

	return {
		mode,
		list,
		skipSmoke,
		repetitions,
		rigors,
		promptModes,
		scenarioFilter,
		outputPath,
		rawOutputPath,
		cliTimeoutMs,
		upstreamTimeoutMs,
		mockForceStatus,
	};
}

async function runDirectSmoke(
	cliPath: string,
	gitSha: string,
	apiKey: string,
	timeoutMs: number,
): Promise<SmokeResult> {
	const workspace = createFreshFixtureWorkspace("balanced");

	try {
		const run = await runCiDecide({
			cliPath,
			workdir: workspace.dir,
			changedFiles: ["crates/core/src/lib.rs"],
			branch: "eval/smoke",
			event: "pull_request",
			apiKeyForEnv: apiKey,
			secretToRedact: apiKey,
			timeoutMs,
		});

		const jobs = (run.report?.jobs ?? []).map((record) => ({
			job: record.job,
			run: record.run,
			wouldRun: record.would_run,
			provider: record.provider,
			model: record.model,
			reason: redactSecret(record.reason, apiKey),
			hasModelVerdict: hasRealModelVerdict(record.reason),
		}));

		const evaluated = jobs.filter((job) => job.job !== "lint");
		const providerFailure = evaluated.find((job) => !job.hasModelVerdict);
		const httpStatus = providerFailure ? extractHttpStatusFromReason(providerFailure.reason) : null;

		let error: string | null = null;
		if (run.exitCode !== 0) {
			error = `CLI exited with code ${run.exitCode}: ${run.stderr.trim()}`;
		} else if (!run.report) {
			error = `CLI did not emit valid JSON report: ${run.parseError ?? "empty stdout"}`;
		} else if (evaluated.length === 0) {
			error = "CLI report contained no model-evaluated jobs";
		} else if (providerFailure) {
			error = `Direct smoke did not receive real model verdicts (${providerFailure.job}): ${providerFailure.reason}`;
		}

		return {
			mode: "live",
			cliPath,
			gitSha,
			exitCode: run.exitCode,
			durationMs: run.durationMs,
			ok: error === null,
			httpStatus,
			error: error ? redactSecret(error, apiKey) : null,
			jobs,
		};
	} finally {
		workspace.cleanup();
	}
}

function writeReports(
	outputPath: string,
	rawOutputPath: string,
	metadata: ReportMetadata,
	runs: SingleRunRecord[],
	secretToCheck: string | null,
): void {
	const summary = summarizeEvalRuns(runs);
	const markdown = renderMarkdownReport(metadata, summary, runs);
	const rawArtifact: RawEvalArtifact = {
		metadata: {
			mode: metadata.mode,
			partial: metadata.partial,
			partialReason: metadata.partialReason,
			startedAt: metadata.startedAt,
			finishedAt: metadata.finishedAt,
			taskASha: metadata.taskASha,
			branchSha: metadata.branchSha,
			cliPath: metadata.cliPath,
			modelName: metadata.modelName,
			providerName: metadata.providerName,
			plannedRequests: metadata.plannedRequests,
			completedRequests: metadata.completedRequests,
			repetitions: metadata.repetitions,
			rigors: metadata.rigors,
			promptModes: metadata.promptModes,
			smoke: metadata.smoke,
		},
		summary,
		runs,
	};

	mkdirSync(dirname(outputPath), { recursive: true });
	mkdirSync(dirname(rawOutputPath), { recursive: true });
	writeFileSync(outputPath, markdown, "utf8");
	writeFileSync(rawOutputPath, `${JSON.stringify(rawArtifact, null, "\t")}\n`, "utf8");

	assertNoSecretInFiles([outputPath, rawOutputPath], secretToCheck);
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

	const cliPath = resolveMonochangeCli();
	const branchSha = currentGitSha();
	const taskASha = resolveTaskASha();
	const startedAt = new Date().toISOString();

	let realApiKey: string | null = null;
	if (options.mode === "live") {
		const keyFromEnv = process.env["OPENCODE_API_KEY"]?.trim();
		if (!keyFromEnv) {
			throw new Error(
				"OPENCODE_API_KEY is missing or empty. Pass --mock for offline testing or run with OPENCODE_API_KEY in the environment.",
			);
		}
		realApiKey = keyFromEnv;
	}

	let smoke: SmokeResult | null = null;
	if (options.mode === "live" && !options.skipSmoke && realApiKey) {
		console.log("Running direct live smoke check (preset URL, no --api-url)...");
		smoke = await runDirectSmoke(cliPath, branchSha, realApiKey, options.cliTimeoutMs);
		console.log(
			`Smoke result: ${smoke.ok ? "PASS" : "FAIL"} (${smoke.durationMs}ms${smoke.httpStatus !== null ? `, HTTP ${smoke.httpStatus}` : ""})`,
		);
		if (!smoke.ok) {
			console.error(`Smoke failed: ${smoke.error ?? "unknown error"}`);
			const partialMeta: ReportMetadata = {
				mode: options.mode,
				partial: true,
				partialReason: `direct smoke failed: ${smoke.error ?? "unknown error"}`,
				startedAt,
				finishedAt: new Date().toISOString(),
				taskASha,
				branchSha,
				cliPath,
				modelName: DEFAULT_OPENCODE_GO_MODEL,
				providerName: "opencode-go",
				plannedRequests,
				completedRequests: 0,
				repetitions: options.repetitions,
				rigors: options.rigors,
				promptModes: options.promptModes,
				smoke,
				scenarios,
			};
			writeReports(options.outputPath, options.rawOutputPath, partialMeta, [], realApiKey);
			process.exitCode = 1;
			return;
		}
	}

	const proxy = await startEvalProxy({
		mode: options.mode,
		realApiKey: realApiKey ?? undefined,
		upstreamTimeoutMs: options.upstreamTimeoutMs,
		mockForceStatus: options.mockForceStatus,
	});

	const runs: SingleRunRecord[] = [];
	let partial = false;
	let partialReason: string | null = null;

	try {
		let completed = 0;

		outer: for (const promptMode of options.promptModes) {
			for (const rigor of options.rigors) {
				for (const scenario of scenarios) {
					for (let repetition = 1; repetition <= options.repetitions; repetition += 1) {
						proxy.setContext({ scenario, promptMode, repetition });
						const workspace = createFreshFixtureWorkspace(rigor);

						let cliResult;
						try {
							// Sequential execution keeps each localhost proxy capture bound to one
							// scenario cell and avoids burst contention against rate limits.
							// oxlint-disable-next-line no-await-in-loop
							cliResult = await runCiDecide({
								cliPath,
								workdir: workspace.dir,
								changedFiles: scenario.changedFiles,
								branch: `eval/${scenario.id}`,
								event: "pull_request",
								apiUrl: proxy.url,
								apiKeyForEnv: proxy.dummyApiKey,
								secretToRedact: realApiKey ?? undefined,
								timeoutMs: options.cliTimeoutMs,
							});
						} finally {
							workspace.cleanup();
						}

						const capture = proxy.consumeLastCapture();
						const cliJobMap = new Map<
							string,
							{ run: boolean; wouldRun: boolean; reason: string; unconditional: boolean }
						>();

						for (const record of cliResult.report?.jobs ?? []) {
							cliJobMap.set(record.job, {
								run: record.run,
								wouldRun: record.would_run,
								reason: record.reason,
								unconditional: record.unconditional,
							});
						}

						if (promptMode === "names-only" && capture && !capture.forwardedExactBytes) {
							throw new Error(
								`Invariant violation: names-only mode did not forward exact bytes for ${scenario.id}`,
							);
						}

						const providerError = capture?.upstreamError ?? capture?.parseError ?? null;
						const fatalKind = classifyFatalError(capture?.statusCode ?? null, providerError);

						if (fatalKind === "auth") {
							partial = true;
							partialReason = `auth error (HTTP ${String(capture?.statusCode ?? "unknown")}): ${providerError ?? "unauthorized"}`;
							console.error(`STOPPING immediately on auth error: ${partialReason}`);
							break outer;
						}

						if (fatalKind === "rate_limit") {
							partial = true;
							partialReason = `rate/usage limit (HTTP ${String(capture?.statusCode ?? "unknown")}): ${providerError ?? "rate limited"}`;
							console.error(`STOPPING immediately on rate/usage limit: ${partialReason}`);
							break outer;
						}

						const evaluatedJobs = evaluateRunJobs(
							scenario,
							rigor,
							cliJobMap,
							capture?.rawModelVerdicts ?? null,
						);

						runs.push({
							scenarioId: scenario.id,
							scenarioTitle: scenario.title,
							deterministicRunEverything: Boolean(scenario.deterministicRunEverything),
							rigor,
							promptMode,
							repetition,
							cliExitCode: cliResult.exitCode,
							cliDurationMs: cliResult.durationMs,
							providerLatencyMs: capture?.latencyMs ?? null,
							httpStatusCode: capture?.statusCode ?? null,
							usage: capture?.usage ?? null,
							forwardedExactBytes: capture?.forwardedExactBytes ?? null,
							providerError,
							jobs: evaluatedJobs,
						});

						completed += 1;
						if (completed % 20 === 0 || completed === plannedRequests) {
							console.log(
								`Progress: ${completed}/${plannedRequests} (${promptMode}, ${rigor}, ${scenario.id}, rep ${repetition})`,
							);
						}
					}
				}
			}
		}
	} finally {
		await proxy.close();
	}

	const metadata: ReportMetadata = {
		mode: options.mode,
		partial,
		partialReason,
		startedAt,
		finishedAt: new Date().toISOString(),
		taskASha,
		branchSha,
		cliPath,
		modelName: DEFAULT_OPENCODE_GO_MODEL,
		providerName: "opencode-go",
		plannedRequests,
		completedRequests: runs.length,
		repetitions: options.repetitions,
		rigors: options.rigors,
		promptModes: options.promptModes,
		smoke,
		scenarios,
	};

	writeReports(options.outputPath, options.rawOutputPath, metadata, runs, realApiKey);

	const summary = summarizeEvalRuns(runs);
	console.log(`\nWrote markdown report: ${options.outputPath}`);
	console.log(`Wrote raw JSON artifact: ${options.rawOutputPath}`);
	console.log(
		`Summary: ${summary.totalRuns}/${plannedRequests} runs, model FNs=${summary.modelFalseNegatives.length}, gate FNs=${summary.gateFalseNegatives.length}${partial ? ` (PARTIAL: ${partialReason})` : ""}`,
	);

	if (partial) {
		process.exitCode = 2;
	}
}

await main();
