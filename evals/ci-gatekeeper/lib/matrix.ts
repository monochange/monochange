import {
	appendFileSync,
	copyFileSync,
	mkdirSync,
	mkdtempSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import process from "node:process";

import {
	computeFileSha256,
	createFreshFixtureWorkspace,
	currentGitSha,
	DEFAULT_EVAL_PROVIDER,
	defaultApiKeyEnvForProvider,
	extractHttpStatusFromReason,
	hasRealModelVerdict,
	redactSecret,
	resolveMonochangeCli,
	resolveProviderAndModel,
	resolveTaskASha,
	runCiDecide,
	sanitizeLocalPaths,
	toRepoRelativePath,
	validateApiKeyEnvName,
	verifyCliPreconditions,
	verifyOutputPathsWritable,
	type RunCiDecideOptions,
	type RunCiDecideResult,
} from "./cli.ts";
import { classifyFatalError, startEvalProxy, type MockBehaviorResolver } from "./proxy.ts";
import {
	assertSafeArtifactFiles,
	loadBaselineArtifact,
	renderMarkdownReport,
	type BaselineComparisonData,
	type RawEvalArtifact,
	type ReportMetadata,
} from "./report.ts";
import {
	evaluateRunJobs,
	MODEL_GOVERNED_JOBS,
	summarizeEvalRuns,
	type EvalSummary,
} from "./score.ts";
import {
	JOB_IDS,
	type EvalProvider,
	type PromptMode,
	type ProxyCapture,
	type RigorLevel,
	type RunFailureKind,
	type RunStatus,
	type ScenarioDefinition,
	type SingleRunRecord,
	type SmokeResult,
} from "./types.ts";

/** Stop the matrix early after this many consecutive non-`ok` runs (circuit breaker, not a retry). */
export const MAX_CONSECUTIVE_NON_OK_RUNS = 10;

export type CliRunnerFn = (options: RunCiDecideOptions) => Promise<RunCiDecideResult>;

export type SmokeRunnerFn = (
	cliPath: string,
	gitSha: string,
	apiKey: string,
	timeoutMs: number,
	provider?: EvalProvider,
	model?: string,
) => Promise<SmokeResult>;

export interface MatrixExecutionOptions {
	mode: "mock" | "live";
	provider?: EvalProvider;
	model?: string;
	skipSmoke: boolean;
	repetitions: number;
	rigors: RigorLevel[];
	promptModes: PromptMode[];
	scenarios: ScenarioDefinition[];
	outputPath: string;
	rawOutputPath: string;
	jsonlOutputPath?: string;
	compareResultsPath?: string;
	cliTimeoutMs: number;
	upstreamTimeoutMs: number;
	apiKeyEnvName?: string;
	realApiKey?: string;
	upstreamUrl?: string;
	mockForceStatus?: number;
	mockBehavior?: MockBehaviorResolver;
	cliPath?: string;
	skipCliFreshnessCheck?: boolean;
	cliRunner?: CliRunnerFn;
	smokeRunner?: SmokeRunnerFn;
	log?: (line: string) => void;
}

export interface MatrixExecutionResult {
	exitCode: number;
	partial: boolean;
	partialReason: string | null;
	proxyRequestCount: number;
	jsonlOutputPath: string;
	smoke: SmokeResult | null;
	metadata: ReportMetadata;
	summary: EvalSummary;
	runs: SingleRunRecord[];
	markdown: string;
}

export function deriveJsonlPath(rawOutputPath: string): string {
	return rawOutputPath.endsWith(".json")
		? `${rawOutputPath.slice(0, -".json".length)}.jsonl`
		: `${rawOutputPath}.jsonl`;
}

export async function runDirectSmoke(
	cliPath: string,
	gitSha: string,
	apiKey: string,
	timeoutMs: number,
	provider: EvalProvider = DEFAULT_EVAL_PROVIDER,
	model?: string,
): Promise<SmokeResult> {
	const resolved = resolveProviderAndModel(provider, model);
	const workspace = createFreshFixtureWorkspace("balanced", resolved.provider, resolved.model);

	try {
		const run = await runCiDecide({
			cliPath,
			workdir: workspace.dir,
			changedFiles: ["crates/core/src/lib.rs"],
			branch: "eval/smoke",
			provider: resolved.provider,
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
		const missingExpectedJobs = MODEL_GOVERNED_JOBS.filter(
			(expectedJob) => !evaluated.some((job) => job.job === expectedJob),
		);
		const httpStatus = providerFailure ? extractHttpStatusFromReason(providerFailure.reason) : null;

		let error: string | null = null;
		if (run.timedOut) {
			error = `CLI timed out after ${run.durationMs}ms`;
		} else if (run.exitCode !== 0) {
			error = `CLI exited with code ${run.exitCode}: ${run.stderr.trim()}`;
		} else if (!run.report) {
			error = `CLI did not emit valid JSON report: ${run.parseError ?? "empty stdout"}`;
		} else if (missingExpectedJobs.length > 0) {
			error = `CLI report missing expected job(s): ${missingExpectedJobs.join(", ")}`;
		} else if (providerFailure) {
			error = `Direct smoke did not receive real model verdicts (${providerFailure.job}): ${providerFailure.reason}`;
		}

		return {
			mode: "live",
			cliPath: toRepoRelativePath(cliPath),
			cliVersion: "unknown",
			cliSha256: (() => {
				try {
					return computeFileSha256(cliPath);
				} catch {
					return "unknown";
				}
			})(),
			gitSha,
			exitCode: run.exitCode,
			durationMs: run.durationMs,
			ok: error === null,
			httpStatus,
			error: error ? sanitizeLocalPaths(redactSecret(error, apiKey)) : null,
			jobs: jobs.map((job) => ({
				...job,
				reason: sanitizeLocalPaths(job.reason),
			})),
		};
	} finally {
		workspace.cleanup();
	}
}

function classifyRunOutcome(
	cliResult: RunCiDecideResult,
	cliJobMap: Map<
		string,
		{ run: boolean; wouldRun: boolean; reason: string; unconditional: boolean }
	>,
	capture: ProxyCapture | null,
): {
	runStatus: RunStatus;
	failureKind: RunFailureKind | null;
	failureDetail: string | null;
} {
	if (cliResult.timedOut) {
		return {
			runStatus: "cli-failed",
			failureKind: "cli-timeout-kill",
			failureDetail: `CLI killed after timeout (${cliResult.durationMs}ms)`,
		};
	}

	if (cliResult.exitCode !== 0) {
		return {
			runStatus: "cli-failed",
			failureKind: "cli-nonzero-exit",
			failureDetail: `CLI exited with code ${cliResult.exitCode}: ${cliResult.stderr.trim().slice(0, 300)}`,
		};
	}

	if (!cliResult.report) {
		return {
			runStatus: "cli-failed",
			failureKind: "cli-invalid-json",
			failureDetail: `CLI stdout was not valid JSON: ${cliResult.parseError ?? "empty stdout"}`,
		};
	}

	const missingCliJobs = JOB_IDS.filter((job) => !cliJobMap.has(job));
	if (missingCliJobs.length > 0) {
		return {
			runStatus: "cli-failed",
			failureKind: "cli-missing-jobs",
			failureDetail: `CLI JSON report missing job record(s): ${missingCliJobs.join(", ")}`,
		};
	}

	const cliProviderFailureReason = MODEL_GOVERNED_JOBS.map(
		(job) => cliJobMap.get(job)?.reason ?? "",
	).find((reason) => reason.includes("provider failed:"));

	if (capture?.internalError) {
		return {
			runStatus: "provider-failed",
			failureKind: "proxy-internal-error",
			failureDetail: capture.internalError,
		};
	}

	if (
		capture?.clientDisconnectedBeforeResponse ||
		(cliProviderFailureReason !== undefined &&
			(cliProviderFailureReason.toLowerCase().includes("timed out") ||
				cliProviderFailureReason.toLowerCase().includes("timeout")))
	) {
		return {
			runStatus: "provider-failed",
			failureKind: "cli-timeout",
			failureDetail:
				cliProviderFailureReason ??
				`CLI disconnected before proxy finished (upstream HTTP ${String(capture?.statusCode ?? "unknown")}, ${String(capture?.latencyMs ?? 0)}ms)`,
		};
	}

	if (!capture) {
		return {
			runStatus: "provider-failed",
			failureKind: "missing-capture",
			failureDetail: cliProviderFailureReason ?? "proxy received no request for this run",
		};
	}

	if (capture.statusCode === 504 && capture.upstreamError) {
		return {
			runStatus: "provider-failed",
			failureKind: "upstream-timeout",
			failureDetail: capture.upstreamError,
		};
	}

	if (capture.statusCode < 200 || capture.statusCode >= 300) {
		return {
			runStatus: "provider-failed",
			failureKind: "http-error",
			failureDetail: capture.upstreamError ?? `HTTP ${capture.statusCode}`,
		};
	}

	if (capture.parseError !== null || capture.rawModelVerdicts === null) {
		return {
			runStatus: "provider-failed",
			failureKind: "parse-error",
			failureDetail: capture.parseError ?? "model response had no parsed verdicts",
		};
	}

	if (cliProviderFailureReason !== undefined) {
		return {
			runStatus: "provider-failed",
			failureKind: "provider-error-in-cli",
			failureDetail: cliProviderFailureReason,
		};
	}

	return {
		runStatus: "ok",
		failureKind: null,
		failureDetail: null,
	};
}

function writeReportArtifacts(
	outputPath: string,
	rawOutputPath: string,
	jsonlPath: string,
	metadata: ReportMetadata,
	summary: EvalSummary,
	runs: SingleRunRecord[],
	secretToCheck: string | null,
	baseline: BaselineComparisonData | null = null,
): string {
	const markdown = renderMarkdownReport(metadata, summary, runs, baseline);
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
			cliVersion: metadata.cliVersion,
			cliSha256: metadata.cliSha256,
			apiKeyEnvName: metadata.apiKeyEnvName,
			modelName: metadata.modelName,
			providerName: metadata.providerName,
			plannedRequests: metadata.plannedRequests,
			attemptedRequests: metadata.attemptedRequests,
			okRuns: metadata.okRuns,
			providerFailedRuns: metadata.providerFailedRuns,
			cliFailedRuns: metadata.cliFailedRuns,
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

	assertSafeArtifactFiles([outputPath, rawOutputPath, jsonlPath], secretToCheck);

	return markdown;
}

function sanitizeText(text: string, secret: string | null): string {
	return sanitizeLocalPaths(redactSecret(text, secret));
}

function sanitizeSmokeResult(
	smoke: SmokeResult,
	displayCliPath: string,
	cliVersion: string,
	cliSha256: string,
	secret: string | null,
): SmokeResult {
	return {
		...smoke,
		cliPath: displayCliPath,
		cliVersion,
		cliSha256,
		error: smoke.error ? sanitizeText(smoke.error, secret) : null,
		jobs: smoke.jobs.map((job) => ({
			...job,
			reason: sanitizeText(job.reason, secret),
		})),
	};
}

function appendRunJsonl(
	jsonlPath: string,
	record: SingleRunRecord,
	secretToCheck: string | null,
): void {
	const line = `${JSON.stringify(record)}\n`;

	if (secretToCheck && secretToCheck.length > 0 && line.includes(secretToCheck)) {
		throw new Error(`SECURITY VIOLATION: API key value detected before appending to ${jsonlPath}`);
	}

	appendFileSync(jsonlPath, line, "utf8");
}

export async function executeMatrix(
	options: MatrixExecutionOptions,
): Promise<MatrixExecutionResult> {
	const log = options.log ?? ((line: string) => console.log(line));
	const cliRunner = options.cliRunner ?? runCiDecide;
	const smokeRunner = options.smokeRunner ?? runDirectSmoke;
	const jsonlPath = options.jsonlOutputPath ?? deriveJsonlPath(options.rawOutputPath);

	const plannedRequests =
		options.scenarios.length *
		options.rigors.length *
		options.promptModes.length *
		options.repetitions;

	const { provider, model } = resolveProviderAndModel(
		options.provider ?? DEFAULT_EVAL_PROVIDER,
		options.model,
	);
	const apiKeyEnvName = validateApiKeyEnvName(
		options.apiKeyEnvName ?? defaultApiKeyEnvForProvider(provider),
	);
	const baseline: BaselineComparisonData | null = options.compareResultsPath
		? loadBaselineArtifact(options.compareResultsPath)
		: null;

	// Precondition checks BEFORE any network request so a single live secret call is never wasted.
	const realApiKey = options.mode === "live" ? (options.realApiKey?.trim() ?? "") : null;
	if (options.mode === "live" && !realApiKey) {
		throw new Error(
			`Precondition failed: ${apiKeyEnvName} is missing or empty. Pass --mock for offline testing or supply ${apiKeyEnvName} for --live.`,
		);
	}

	const secretToRedact = options.realApiKey?.trim() ? options.realApiKey.trim() : null;
	const cliPath = options.cliPath ?? resolveMonochangeCli();
	const displayCliPath = toRepoRelativePath(cliPath);
	let cliVersion = "unknown";
	let cliSha256 = "unknown";
	let activeCliPath = cliPath;
	let snapshotDir: string | null = null;

	if (!options.cliRunner && !options.skipCliFreshnessCheck) {
		const cliInfo = verifyCliPreconditions(cliPath);
		cliVersion = cliInfo.version;
		cliSha256 = cliInfo.sha256;
		log(
			`Preconditions ok: CLI ${cliVersion} at ${displayCliPath} (sha256=${cliSha256.slice(0, 12)})`,
		);
		// Snapshot the binary into a temp directory for the duration of the run so
		// concurrent mbx target cache evictions cannot remove it mid-matrix.
		snapshotDir = mkdtempSync(join(tmpdir(), "monochange-ci-eval-bin-"));
		activeCliPath = join(snapshotDir, "monochange");
		copyFileSync(cliPath, activeCliPath);
	}

	try {
		verifyOutputPathsWritable([options.outputPath, options.rawOutputPath, jsonlPath]);
		mkdirSync(dirname(jsonlPath), { recursive: true });
		writeFileSync(jsonlPath, "", "utf8");

		const branchSha = currentGitSha();
		const taskASha = resolveTaskASha();
		const startedAt = new Date().toISOString();

		log(
			`Starting ${options.mode} CI gatekeeper eval (${provider} / ${model}): ${plannedRequests} planned matrix requests (branch=${branchSha.slice(0, 9)}, taskA=${taskASha.slice(0, 9)}).`,
		);

		let smoke: SmokeResult | null = null;
		if (options.mode === "live" && !options.skipSmoke && realApiKey) {
			log("Sending direct smoke request now (preset URL, no --api-url)...");
			smoke = sanitizeSmokeResult(
				await smokeRunner(
					activeCliPath,
					branchSha,
					realApiKey,
					options.cliTimeoutMs,
					provider,
					model,
				),
				displayCliPath,
				cliVersion,
				cliSha256,
				secretToRedact,
			);
			log(
				`Direct smoke finished: ${smoke.ok ? "PASS" : "FAIL"} (${smoke.durationMs}ms${smoke.httpStatus !== null ? `, HTTP ${smoke.httpStatus}` : ""})`,
			);

			if (!smoke.ok) {
				const partialReason = sanitizeText(
					`direct smoke failed: ${smoke.error ?? "unknown error"}`,
					secretToRedact,
				);
				log(`STOPPING before matrix: ${partialReason}`);
				const summary = summarizeEvalRuns([]);
				const metadata: ReportMetadata = {
					mode: options.mode,
					partial: true,
					partialReason,
					startedAt,
					finishedAt: new Date().toISOString(),
					taskASha,
					branchSha,
					cliPath: displayCliPath,
					cliVersion,
					cliSha256,
					apiKeyEnvName,
					modelName: model,
					providerName: provider,
					plannedRequests,
					attemptedRequests: 0,
					okRuns: 0,
					providerFailedRuns: 0,
					cliFailedRuns: 0,
					repetitions: options.repetitions,
					rigors: options.rigors,
					promptModes: options.promptModes,
					smoke,
					scenarios: options.scenarios,
				};
				const markdown = writeReportArtifacts(
					options.outputPath,
					options.rawOutputPath,
					jsonlPath,
					metadata,
					summary,
					[],
					secretToRedact,
					baseline,
				);
				return {
					exitCode: 2,
					partial: true,
					partialReason,
					proxyRequestCount: 0,
					jsonlOutputPath: jsonlPath,
					smoke,
					metadata,
					summary,
					runs: [],
					markdown,
				};
			}
		}

		const proxy = await startEvalProxy({
			mode: options.mode,
			provider,
			realApiKey: realApiKey ?? undefined,
			upstreamUrl: options.upstreamUrl,
			upstreamTimeoutMs: options.upstreamTimeoutMs,
			mockForceStatus: options.mockForceStatus,
			mockBehavior: options.mockBehavior,
		});

		const runs: SingleRunRecord[] = [];
		let partial = false;
		let partialReason: string | null = null;
		let exitCode = 0;
		let runSeq = 0;
		let consecutiveNonOk = 0;
		let activeRunId: string | null = null;
		let interruptedSignal: "SIGINT" | "SIGTERM" | null = null;

		const handleSignal = (signal: "SIGINT" | "SIGTERM"): void => {
			if (interruptedSignal !== null) {
				return;
			}
			interruptedSignal = signal;
			log(`Received ${signal}; stopping new requests and settling in-flight run...`);
			proxy.abortInFlight();
		};
		const onSigint = (): void => handleSignal("SIGINT");
		const onSigterm = (): void => handleSignal("SIGTERM");

		process.on("SIGINT", onSigint);
		process.on("SIGTERM", onSigterm);

		try {
			log("Starting proxied matrix requests...");

			outer: for (const promptMode of options.promptModes) {
				for (const rigor of options.rigors) {
					for (const scenario of options.scenarios) {
						for (let repetition = 1; repetition <= options.repetitions; repetition += 1) {
							if (interruptedSignal !== null) {
								break outer;
							}

							runSeq += 1;
							const runId = `run-${String(runSeq)}-${promptMode}-${rigor}-${scenario.id}-r${String(repetition)}`;
							activeRunId = runId;
							const slot = proxy.beginRun({ runId, scenario, promptMode, repetition });
							const workspace = createFreshFixtureWorkspace(rigor, provider, model);

							let cliResult: RunCiDecideResult;
							try {
								// Sequential execution keeps each run strictly isolated and waits for any
								// late upstream response before moving on so nothing can leak across runs.
								// oxlint-disable-next-line no-await-in-loop
								cliResult = await cliRunner({
									cliPath: activeCliPath,
									workdir: workspace.dir,
									changedFiles: scenario.changedFiles,
									branch: `eval/${scenario.id}`,
									provider,
									event: "pull_request",
									apiUrl: slot.apiUrl,
									apiKeyForEnv: proxy.dummyApiKey,
									secretToRedact: secretToRedact ?? undefined,
									timeoutMs: options.cliTimeoutMs,
								});
							} finally {
								workspace.cleanup();
							}

							// Always wait for this run's in-flight proxy request to finish before inspecting
							// or starting the next run, so late responses (including late 401/429) stay bound
							// strictly to their own run.
							// oxlint-disable-next-line no-await-in-loop
							const capture = await proxy.finishRun(slot.runId);
							activeRunId = null;

							// If a signal aborted this in-flight run, do not count an aborted half-run as a
							// normal matrix result if it failed due to shutdown; still break out immediately.
							if (interruptedSignal !== null) {
								break outer;
							}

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

							if (
								promptMode === "names-only" &&
								capture &&
								!capture.internalError &&
								!capture.forwardedExactBytes
							) {
								throw new Error(
									`Invariant violation: names-only mode did not forward exact bytes for ${runId}`,
								);
							}

							const providerError =
								capture?.internalError ?? capture?.upstreamError ?? capture?.parseError ?? null;
							const classification = classifyRunOutcome(cliResult, cliJobMap, capture);
							const evaluatedJobs = evaluateRunJobs(
								scenario,
								rigor,
								cliJobMap,
								capture?.rawModelVerdicts ?? null,
							);
							for (const jobId of JOB_IDS) {
								const jobOutcome = evaluatedJobs[jobId];
								jobOutcome.gateReason = sanitizeText(jobOutcome.gateReason, secretToRedact);
								if (jobOutcome.modelReason !== null) {
									jobOutcome.modelReason = sanitizeText(jobOutcome.modelReason, secretToRedact);
								}
							}

							const runRecord: SingleRunRecord = {
								runId,
								scenarioId: scenario.id,
								scenarioTitle: scenario.title,
								deterministicRunEverything: Boolean(scenario.deterministicRunEverything),
								rigor,
								promptMode,
								repetition,
								runStatus: classification.runStatus,
								failureKind: classification.failureKind,
								failureDetail: classification.failureDetail
									? sanitizeText(classification.failureDetail, secretToRedact)
									: null,
								cliExitCode: cliResult.exitCode,
								cliDurationMs: cliResult.durationMs,
								providerLatencyMs: capture?.latencyMs ?? null,
								httpStatusCode: capture?.statusCode ?? null,
								upstreamProvider: capture?.upstreamProvider ?? null,
								usage: capture?.usage ?? null,
								forwardedExactBytes: capture?.forwardedExactBytes ?? null,
								providerError: providerError ? sanitizeText(providerError, secretToRedact) : null,
								jobs: evaluatedJobs,
							};

							runs.push(runRecord);
							appendRunJsonl(jsonlPath, runRecord, secretToRedact);

							const cliErrorExcerpt = MODEL_GOVERNED_JOBS.map(
								(job) => evaluatedJobs[job].gateReason,
							).find((reason) => reason.includes("provider failed:"));
							const fatalKind = classifyFatalError(capture?.statusCode ?? null, providerError);
							if (fatalKind === "auth") {
								partial = true;
								exitCode = 2;
								partialReason = sanitizeText(
									`auth error (HTTP ${String(capture?.statusCode ?? "unknown")}): ${cliErrorExcerpt ?? providerError ?? "unauthorized"}`,
									secretToRedact,
								);
								log(
									`STOPPING immediately on auth error at ${runSeq}/${plannedRequests}: ${partialReason}`,
								);
								break outer;
							}

							if (fatalKind === "rate_limit") {
								partial = true;
								exitCode = 2;
								const label =
									capture?.statusCode === 402 ? "billing/payment required" : "rate/usage limit";
								partialReason = sanitizeText(
									`${label} (HTTP ${String(capture?.statusCode ?? "unknown")}): ${cliErrorExcerpt ?? providerError ?? label}`,
									secretToRedact,
								);
								log(
									`STOPPING immediately on ${label} at ${runSeq}/${plannedRequests}: ${partialReason}`,
								);
								break outer;
							}

							if (classification.runStatus === "ok") {
								consecutiveNonOk = 0;
							} else {
								consecutiveNonOk += 1;
								if (consecutiveNonOk >= MAX_CONSECUTIVE_NON_OK_RUNS) {
									partial = true;
									exitCode = 2;
									partialReason = sanitizeText(
										`stopped after ${MAX_CONSECUTIVE_NON_OK_RUNS} consecutive non-ok runs (last: ${classification.runStatus}/${String(classification.failureKind ?? "unknown")})`,
										secretToRedact,
									);
									log(`STOPPING at ${runSeq}/${plannedRequests}: ${partialReason}`);
									break outer;
								}
							}

							if (
								options.mode === "live" ||
								runSeq % 20 === 0 ||
								runSeq === plannedRequests ||
								classification.runStatus !== "ok"
							) {
								log(
									`Progress [${runSeq}/${plannedRequests}] ${promptMode} ${rigor} ${scenario.id} rep${repetition}: ${classification.runStatus}${classification.failureKind ? `(${classification.failureKind})` : ""} (${String(capture?.latencyMs ?? cliResult.durationMs)}ms)`,
								);
							}
						}
					}
				}
			}

			if (interruptedSignal !== null && !partial) {
				partial = true;
				exitCode = interruptedSignal === "SIGINT" ? 130 : 143;
				partialReason = `interrupted by ${interruptedSignal}`;
			}
		} catch (error) {
			const rawMessage = error instanceof Error ? error.message : String(error);
			const safeMessage = sanitizeText(rawMessage, secretToRedact);
			partial = true;
			exitCode = 1;
			partialReason = `runner exception: ${safeMessage}`;
			log(`STOPPING on runner exception: ${safeMessage}`);
			proxy.abortInFlight();
			if (activeRunId !== null) {
				await proxy.finishRun(activeRunId);
				activeRunId = null;
			}
		} finally {
			process.off("SIGINT", onSigint);
			process.off("SIGTERM", onSigterm);
			await proxy.close();
		}

		const summary = summarizeEvalRuns(runs);
		const metadata: ReportMetadata = {
			mode: options.mode,
			partial,
			partialReason,
			startedAt,
			finishedAt: new Date().toISOString(),
			taskASha,
			branchSha,
			cliPath: displayCliPath,
			cliVersion,
			cliSha256,
			apiKeyEnvName,
			modelName: model,
			providerName: provider,
			plannedRequests,
			attemptedRequests: summary.coverage.attemptedRuns,
			okRuns: summary.coverage.okRuns,
			providerFailedRuns: summary.coverage.providerFailedRuns,
			cliFailedRuns: summary.coverage.cliFailedRuns,
			repetitions: options.repetitions,
			rigors: options.rigors,
			promptModes: options.promptModes,
			smoke,
			scenarios: options.scenarios,
		};

		const markdown = writeReportArtifacts(
			options.outputPath,
			options.rawOutputPath,
			jsonlPath,
			metadata,
			summary,
			runs,
			secretToRedact,
			baseline,
		);

		return {
			exitCode,
			partial,
			partialReason,
			proxyRequestCount: proxy.requestCount(),
			jsonlOutputPath: jsonlPath,
			smoke,
			metadata,
			summary,
			runs,
			markdown,
		};
	} finally {
		if (snapshotDir) {
			rmSync(snapshotDir, { recursive: true, force: true });
		}
	}
}
