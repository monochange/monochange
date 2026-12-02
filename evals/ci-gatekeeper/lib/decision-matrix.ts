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
	currentGitSha,
	DEFAULT_API_KEY_ENV,
	DEFAULT_CLI_KILL_TIMEOUT_MS,
	redactSecret,
	resolveMonochangeCli,
	resolveTaskASha,
	sanitizeLocalPaths,
	toRepoRelativePath,
	validateApiKeyEnvName,
	verifyCliPreconditions,
	verifyOutputPathsWritable,
	type RunCiDecideResult,
} from "./cli.ts";
import {
	assertDecisionModelsAllowed,
	DECISION_USER_AGENT,
	DEFAULT_DECISION_MAX_COST_USD,
	DEFAULT_DECISION_MAX_REQUESTS,
	DEFAULT_DECISION_MODELS,
	DEFAULT_DECISION_TIMEOUT_MS,
	DEFAULT_SYSTEMONE_URL,
	sendSystemOneRequest,
	startMockSystemOneServer,
	type MockSystemOneBehaviorResolver,
	type MockSystemOneServerHandle,
} from "./decision-client.ts";
import {
	buildThresholdedChatVerdicts,
	evaluateGateThroughCli,
	startCliGateBridgeServer,
	UNTUNED_RIGOR_THRESHOLDS,
} from "./decision-gate-bridge.ts";
import {
	buildDecisionRequest,
	buildSmokeRequest,
	collectScenarioGraphSnapshots,
	SMOKE_QUESTION_IDS,
} from "./decision-prompts.ts";
import { renderDecisionMarkdownReport } from "./decision-report.ts";
import { summarizeDecisionEval } from "./decision-score.ts";
import type {
	DecisionCallRecord,
	DecisionEvalSummary,
	DecisionRawArtifact,
	DecisionReportMetadata,
	DecisionRunClassification,
	DecisionScoredRunRecord,
	DecisionSmokeResult,
	GraphViewKind,
} from "./decision-types.ts";
import { deriveJsonlPath, MAX_CONSECUTIVE_NON_OK_RUNS, type CliRunnerFn } from "./matrix.ts";
import { classifyFatalError } from "./proxy.ts";
import {
	assertSafeArtifactFiles,
	loadBaselineArtifact,
	type BaselineComparisonData,
} from "./report.ts";
import { evaluateRunJobs, MODEL_GOVERNED_JOBS } from "./score.ts";
import {
	JOB_IDS,
	type ModelJobVerdict,
	type PromptMode,
	type RigorLevel,
	type ScenarioDefinition,
} from "./types.ts";

export interface DecisionMatrixOptions {
	mode: "mock" | "live";
	models?: readonly string[];
	skipSmoke: boolean;
	repetitions: number;
	rigors: RigorLevel[];
	promptModes: PromptMode[];
	scenarios: ScenarioDefinition[];
	outputPath: string;
	rawOutputPath: string;
	jsonlOutputPath?: string;
	compareResultsPath?: string;
	cliTimeoutMs?: number;
	upstreamTimeoutMs?: number;
	maxRequests?: number;
	maxCostUsd?: number;
	apiKeyEnvName?: string;
	realApiKey?: string;
	upstreamUrl?: string;
	mockForceStatus?: number;
	mockBehavior?: MockSystemOneBehaviorResolver;
	cliPath?: string;
	skipCliFreshnessCheck?: boolean;
	cliRunner?: CliRunnerFn;
	log?: (line: string) => void;
}

export interface DecisionMatrixResult {
	exitCode: number;
	partial: boolean;
	partialReason: string | null;
	decisionRequestCount: number;
	jsonlOutputPath: string;
	smokes: DecisionSmokeResult[];
	metadata: DecisionReportMetadata;
	summary: DecisionEvalSummary;
	calls: DecisionCallRecord[];
	runs: DecisionScoredRunRecord[];
	markdown: string;
}

function sanitizeText(text: string, secret: string | null): string {
	return sanitizeLocalPaths(redactSecret(text, secret));
}

function appendJsonlLine(jsonlPath: string, payload: unknown, secretToCheck: string | null): void {
	const line = `${JSON.stringify(payload)}\n`;

	if (secretToCheck && secretToCheck.length > 0 && line.includes(secretToCheck)) {
		throw new Error(`SECURITY VIOLATION: API key value detected before appending to ${jsonlPath}`);
	}

	appendFileSync(jsonlPath, line, "utf8");
}

function writeDecisionArtifacts(
	outputPath: string,
	rawOutputPath: string,
	jsonlPath: string,
	metadata: DecisionReportMetadata,
	summary: DecisionEvalSummary,
	calls: DecisionCallRecord[],
	runs: DecisionScoredRunRecord[],
	secretToCheck: string | null,
	baseline: BaselineComparisonData | null,
): string {
	const markdown = renderDecisionMarkdownReport(metadata, summary, runs, baseline);
	const rawArtifact: DecisionRawArtifact = {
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
			endpoint: metadata.endpoint,
			userAgent: metadata.userAgent,
			models: metadata.models,
			untunedThresholds: metadata.untunedThresholds,
			maxRequestsCap: metadata.maxRequestsCap,
			maxCostUsdCap: metadata.maxCostUsdCap,
			plannedDecisionRequests: metadata.plannedDecisionRequests,
			attemptedDecisionRequests: metadata.attemptedDecisionRequests,
			okDecisionRequests: metadata.okDecisionRequests,
			failedDecisionRequests: metadata.failedDecisionRequests,
			plannedScoredRuns: metadata.plannedScoredRuns,
			attemptedScoredRuns: metadata.attemptedScoredRuns,
			okScoredRuns: metadata.okScoredRuns,
			providerFailedScoredRuns: metadata.providerFailedScoredRuns,
			cliFailedScoredRuns: metadata.cliFailedScoredRuns,
			repetitions: metadata.repetitions,
			rigors: metadata.rigors,
			promptModes: metadata.promptModes,
			scenarioGraphViews: metadata.scenarioGraphViews,
			pedanticDiffScenarioIds: metadata.pedanticDiffScenarioIds,
			smokes: metadata.smokes,
		},
		summary,
		calls,
		runs,
	};

	mkdirSync(dirname(outputPath), { recursive: true });
	mkdirSync(dirname(rawOutputPath), { recursive: true });
	writeFileSync(outputPath, markdown, "utf8");
	writeFileSync(rawOutputPath, `${JSON.stringify(rawArtifact, null, "\t")}\n`, "utf8");

	assertSafeArtifactFiles([outputPath, rawOutputPath, jsonlPath], secretToCheck);

	return markdown;
}

export async function runDecisionSmoke(options: {
	mode: "mock" | "live";
	model: string;
	url: string;
	apiKey: string;
	gitSha: string;
	timeoutMs?: number;
	signal?: AbortSignal;
}): Promise<DecisionSmokeResult> {
	assertDecisionModelsAllowed([options.model]);
	const secretToRedact = options.mode === "live" ? options.apiKey : null;
	const requestBody = buildSmokeRequest(options.model);
	const response = await sendSystemOneRequest({
		url: options.url,
		apiKey: options.apiKey,
		body: requestBody,
		expectedQuestionIds: SMOKE_QUESTION_IDS,
		timeoutMs: options.timeoutMs,
		signal: options.signal,
	});

	const parsed = response.parsed;
	const refund = parsed?.answers["is_refund_request"];
	const passwordReset = parsed?.answers["is_password_reset"];

	let error: string | null = null;
	if (response.networkError) {
		error = response.networkError;
	} else if (response.upstreamError) {
		error = response.upstreamError;
	} else if (!parsed || parsed.parseError) {
		error = parsed?.parseError ?? "failed to parse smoke response";
	} else if (!refund?.valid || refund.noul === null) {
		error = `invalid smoke refund answer: ${refund?.invalidReason ?? "missing"}`;
	} else if (!passwordReset?.valid || passwordReset.noul === null) {
		error = `invalid smoke password-reset answer: ${passwordReset?.invalidReason ?? "missing"}`;
	} else if (refund.noul < 0.7 || passwordReset.noul > 0.3) {
		error = `unexpected smoke polarity: refund=${refund.noul} (expected >= 0.7), password_reset=${passwordReset.noul} (expected <= 0.3)`;
	}

	return {
		mode: options.mode,
		model: options.model,
		responseModel: parsed?.model ?? null,
		endpoint: options.mode === "mock" ? "<mock>/v1/systemone" : options.url,
		gitSha: options.gitSha,
		durationMs: response.latencyMs,
		ok: error === null,
		httpStatus: response.statusCode,
		effectiveCostUsd: parsed?.effectiveCostUsd ?? null,
		usage: parsed?.usage ?? null,
		error: error ? sanitizeText(error, secretToRedact) : null,
		refundNoul: refund?.valid ? refund.noul : null,
		refundConfidence: refund?.valid ? refund.confidence : null,
		passwordResetNoul: passwordReset?.valid ? passwordReset.noul : null,
		passwordResetConfidence: passwordReset?.valid ? passwordReset.confidence : null,
		extraAnswerIds: parsed?.extraAnswerIds ?? [],
	};
}

function classifyScoredRun(
	call: DecisionCallRecord,
	cliResult: RunCiDecideResult,
	cliJobMap: Map<
		string,
		{ run: boolean; wouldRun: boolean; reason: string; unconditional: boolean }
	>,
): DecisionRunClassification {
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

	if (call.status !== "ok") {
		return {
			runStatus: "provider-failed",
			failureKind: call.failureKind,
			failureDetail: call.failureDetail,
		};
	}

	return {
		runStatus: "ok",
		failureKind: null,
		failureDetail: null,
	};
}

export async function executeDecisionMatrix(
	options: DecisionMatrixOptions,
): Promise<DecisionMatrixResult> {
	const log = options.log ?? ((line: string) => console.log(line));
	const models = [...(options.models ?? DEFAULT_DECISION_MODELS)];
	assertDecisionModelsAllowed(models);

	const apiKeyEnvName = validateApiKeyEnvName(options.apiKeyEnvName ?? DEFAULT_API_KEY_ENV);
	const maxRequestsCap = options.maxRequests ?? DEFAULT_DECISION_MAX_REQUESTS;
	const maxCostUsdCap = options.maxCostUsd ?? DEFAULT_DECISION_MAX_COST_USD;
	const cliTimeoutMs = options.cliTimeoutMs ?? DEFAULT_CLI_KILL_TIMEOUT_MS;
	const upstreamTimeoutMs = options.upstreamTimeoutMs ?? DEFAULT_DECISION_TIMEOUT_MS;
	const jsonlPath = options.jsonlOutputPath ?? deriveJsonlPath(options.rawOutputPath);

	if (!Number.isInteger(maxRequestsCap) || maxRequestsCap < 1) {
		throw new Error(`Invalid --max-requests value: ${String(maxRequestsCap)}`);
	}
	if (!Number.isFinite(maxCostUsdCap) || maxCostUsdCap <= 0) {
		throw new Error(`Invalid --max-cost-usd value: ${String(maxCostUsdCap)}`);
	}

	const realApiKey = options.mode === "live" ? (options.realApiKey?.trim() ?? "") : null;
	if (options.mode === "live" && !realApiKey) {
		throw new Error(
			`Precondition failed: ${apiKeyEnvName} is missing or empty. Pass --mock for offline testing or supply ${apiKeyEnvName} for --live.`,
		);
	}

	const baseline: BaselineComparisonData | null = options.compareResultsPath
		? loadBaselineArtifact(options.compareResultsPath)
		: null;

	const secretToRedact = options.mode === "live" && realApiKey ? realApiKey : null;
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
		snapshotDir = mkdtempSync(join(tmpdir(), "monochange-ci-decision-bin-"));
		activeCliPath = join(snapshotDir, "monochange");
		copyFileSync(cliPath, activeCliPath);
	}

	let mockServer: MockSystemOneServerHandle | null = null;
	const gateBridge = await startCliGateBridgeServer();

	try {
		verifyOutputPathsWritable([options.outputPath, options.rawOutputPath, jsonlPath]);
		mkdirSync(dirname(jsonlPath), { recursive: true });
		writeFileSync(jsonlPath, "", "utf8");

		const branchSha = currentGitSha();
		const taskASha = resolveTaskASha();
		const startedAt = new Date().toISOString();

		// Collect authoritative graph verdicts from the real CLI (`--provider graph`).
		const graphSnapshots = await collectScenarioGraphSnapshots(
			activeCliPath,
			options.scenarios,
			options.cliRunner,
			cliTimeoutMs,
		);

		const includesPedantic = options.rigors.includes("pedantic");
		const nonPedanticRigors = options.rigors.filter((r) => r !== "pedantic");
		const pedanticDiffScenarioIds = options.scenarios
			.filter((s) => graphSnapshots.get(s.id)?.pedanticDiffersFromStandard)
			.map((s) => s.id);

		interface PlannedView {
			scenario: ScenarioDefinition;
			graphView: GraphViewKind;
			rigorsCovered: RigorLevel[];
		}

		const plannedViews: PlannedView[] = [];
		for (const scenario of options.scenarios) {
			const snapshot = graphSnapshots.get(scenario.id);
			if (!snapshot) {
				throw new Error(`Missing graph snapshot for scenario ${scenario.id}`);
			}

			if (includesPedantic && snapshot.pedanticDiffersFromStandard) {
				if (nonPedanticRigors.length > 0) {
					plannedViews.push({
						scenario,
						graphView: "standard",
						rigorsCovered: nonPedanticRigors,
					});
				}
				plannedViews.push({
					scenario,
					graphView: "pedantic",
					rigorsCovered: ["pedantic"],
				});
			} else {
				const graphView: GraphViewKind =
					nonPedanticRigors.length === 0 && includesPedantic ? "pedantic" : "standard";
				plannedViews.push({
					scenario,
					graphView,
					rigorsCovered: [...options.rigors],
				});
			}
		}

		const plannedDecisionRequests =
			models.length * options.promptModes.length * plannedViews.length * options.repetitions;
		const plannedScoredRuns =
			models.length *
			options.promptModes.length *
			options.scenarios.length *
			options.rigors.length *
			options.repetitions;

		let endpointUrl: string;
		let activeApiKey: string;
		if (options.mode === "mock") {
			if (options.upstreamUrl) {
				endpointUrl = options.upstreamUrl;
				activeApiKey = options.realApiKey ?? "mc-decision-mock-key";
			} else {
				mockServer = await startMockSystemOneServer({
					forceStatus: options.mockForceStatus,
					behavior: options.mockBehavior,
				});
				endpointUrl = mockServer.url;
				activeApiKey = mockServer.apiKey;
			}
		} else {
			endpointUrl = options.upstreamUrl ?? DEFAULT_SYSTEMONE_URL;
			activeApiKey = realApiKey ?? "";
		}

		const displayEndpoint = options.mode === "mock" ? "<mock>/v1/systemone" : endpointUrl;

		log(
			`Starting ${options.mode} decision-model CI gatekeeper eval: ${plannedDecisionRequests} decision requests (${plannedViews.length} views x ${options.promptModes.length} modes x ${options.repetitions} reps x ${models.length} models) -> ${plannedScoredRuns} CLI-evaluated runs (caps: ${maxRequestsCap} reqs, $${maxCostUsdCap.toFixed(2)}).`,
		);

		const smokes: DecisionSmokeResult[] = [];
		const calls: DecisionCallRecord[] = [];
		const runs: DecisionScoredRunRecord[] = [];
		let partial = false;
		let partialReason: string | null = null;
		let exitCode = 0;
		let sentRequests = 0;
		let cumulativeCostUsd = 0;
		let consecutiveNonOk = 0;
		let interruptedSignal: "SIGINT" | "SIGTERM" | null = null;
		const abortController = new AbortController();

		const handleSignal = (signal: "SIGINT" | "SIGTERM"): void => {
			if (interruptedSignal !== null) {
				return;
			}
			interruptedSignal = signal;
			log(`Received ${signal}; stopping new requests and flushing partial report...`);
			abortController.abort();
		};
		const onSigint = (): void => handleSignal("SIGINT");
		const onSigterm = (): void => handleSignal("SIGTERM");

		process.on("SIGINT", onSigint);
		process.on("SIGTERM", onSigterm);

		const checkCapsBeforeRequest = (): string | null => {
			if (sentRequests >= maxRequestsCap) {
				return `request cap reached (${sentRequests}/${maxRequestsCap} requests)`;
			}
			if (cumulativeCostUsd >= maxCostUsdCap) {
				return `cost cap reached ($${cumulativeCostUsd.toFixed(6)} >= $${maxCostUsdCap.toFixed(2)})`;
			}
			return null;
		};

		try {
			// Direct smoke check per model first in live mode (unless skipped).
			if (options.mode === "live" && !options.skipSmoke) {
				for (const model of models) {
					const capReason = checkCapsBeforeRequest();
					if (capReason !== null) {
						partial = true;
						exitCode = 2;
						partialReason = capReason;
						log(`STOPPING before smoke for ${model}: ${capReason}`);
						break;
					}

					sentRequests += 1;
					log(`Sending smoke request for ${model} (${sentRequests}/${maxRequestsCap})...`);
					// oxlint-disable-next-line no-await-in-loop
					const smoke = await runDecisionSmoke({
						mode: "live",
						model,
						url: endpointUrl,
						apiKey: activeApiKey,
						gitSha: branchSha,
						timeoutMs: upstreamTimeoutMs,
						signal: abortController.signal,
					});
					smokes.push(smoke);
					if (smoke.effectiveCostUsd !== null) {
						cumulativeCostUsd += smoke.effectiveCostUsd;
					}
					log(
						`Smoke ${model}: ${smoke.ok ? "PASS" : "FAIL"} (${smoke.durationMs}ms${smoke.httpStatus !== null ? `, HTTP ${smoke.httpStatus}` : ""})`,
					);

					if (!smoke.ok) {
						partial = true;
						exitCode = 2;
						partialReason = sanitizeText(
							`smoke failed for ${model}: ${smoke.error ?? "unknown error"}`,
							secretToRedact,
						);
						log(`STOPPING before matrix: ${partialReason}`);
						break;
					}
				}
			}

			if (!partial) {
				let callSeq = 0;

				outer: for (const model of models) {
					for (const promptMode of options.promptModes) {
						for (const view of plannedViews) {
							for (let repetition = 1; repetition <= options.repetitions; repetition += 1) {
								if (interruptedSignal !== null) {
									break outer;
								}

								const capReason = checkCapsBeforeRequest();
								if (capReason !== null) {
									partial = true;
									exitCode = 2;
									partialReason = capReason;
									log(`STOPPING before request: ${capReason}`);
									break outer;
								}

								callSeq += 1;
								sentRequests += 1;
								const callId = `call-${String(callSeq)}-${model}-${promptMode}-${view.graphView}-${view.scenario.id}-r${String(repetition)}`;
								const snapshot = graphSnapshots.get(view.scenario.id);
								if (!snapshot) {
									throw new Error(`Missing graph snapshot for ${view.scenario.id}`);
								}

								const requestBody = buildDecisionRequest(
									model,
									view.scenario,
									snapshot,
									view.graphView,
									promptMode,
								);

								// Sequential external decision request (zero retries).
								// oxlint-disable-next-line no-await-in-loop
								const response = await sendSystemOneRequest({
									url: endpointUrl,
									apiKey: activeApiKey,
									body: requestBody,
									expectedQuestionIds: MODEL_GOVERNED_JOBS,
									timeoutMs: upstreamTimeoutMs,
									signal: abortController.signal,
								});

								if (interruptedSignal !== null) {
									break outer;
								}

								const effectiveCostUsd = response.parsed?.effectiveCostUsd ?? null;
								if (effectiveCostUsd !== null) {
									cumulativeCostUsd += effectiveCostUsd;
								}

								let callStatus: "ok" | "provider-failed" = "ok";
								let failureKind: DecisionCallRecord["failureKind"] = null;
								let failureDetail: string | null = null;

								if (response.networkError) {
									callStatus = "provider-failed";
									failureKind = response.timedOut ? "upstream-timeout" : "http-error";
									failureDetail = sanitizeText(response.networkError, secretToRedact);
								} else if (response.upstreamError) {
									callStatus = "provider-failed";
									failureKind = "http-error";
									failureDetail = sanitizeText(response.upstreamError, secretToRedact);
								} else if (!response.parsed || response.parsed.parseError) {
									callStatus = "provider-failed";
									failureKind = "parse-error";
									failureDetail = sanitizeText(
										response.parsed?.parseError ?? "failed to parse System One response",
										secretToRedact,
									);
								}

								const callRecord: DecisionCallRecord = {
									callId,
									model,
									responseModel: response.parsed?.model ?? null,
									scenarioId: view.scenario.id,
									scenarioTitle: view.scenario.title,
									graphView: view.graphView,
									rigorsCovered: view.rigorsCovered,
									promptMode,
									repetition,
									status: callStatus,
									failureKind,
									failureDetail,
									httpStatusCode: response.statusCode,
									latencyMs: response.latencyMs,
									usage: response.parsed?.usage ?? null,
									effectiveCostUsd,
									answers: response.parsed?.answers ?? {},
									extraAnswerIds: response.parsed?.extraAnswerIds ?? [],
								};

								calls.push(callRecord);
								appendJsonlLine(
									jsonlPath,
									{ kind: "decision-call", record: callRecord },
									secretToRedact,
								);

								// Check fatal HTTP statuses (401/402/403/429) immediately: stop the whole run, no retry.
								const fatalKind = classifyFatalError(response.statusCode, failureDetail);
								if (fatalKind === "auth") {
									partial = true;
									exitCode = 2;
									partialReason = sanitizeText(
										`auth error (HTTP ${String(response.statusCode ?? "unknown")}): ${failureDetail ?? "unauthorized"}`,
										secretToRedact,
									);
									log(
										`STOPPING immediately on auth error at ${callSeq}/${plannedDecisionRequests}: ${partialReason}`,
									);
									break outer;
								}

								if (fatalKind === "rate_limit") {
									partial = true;
									exitCode = 2;
									const label =
										response.statusCode === 402 ? "billing/payment required" : "rate/usage limit";
									partialReason = sanitizeText(
										`${label} (HTTP ${String(response.statusCode ?? "unknown")}): ${failureDetail ?? label}`,
										secretToRedact,
									);
									log(
										`STOPPING immediately on ${label} at ${callSeq}/${plannedDecisionRequests}: ${partialReason}`,
									);
									break outer;
								}

								// Feed each applicable rigor through the REAL built `monochange` CLI
								// via our localhost mock chat bridge.
								// oxlint-disable-next-line no-await-in-loop
								const cliResults = await Promise.all(
									view.rigorsCovered.map(async (rigor) => {
										const verdicts: Record<string, ModelJobVerdict> | null =
											callStatus === "ok"
												? buildThresholdedChatVerdicts(model, rigor, callRecord.answers)
												: null;
										const slotId = `${callId}-${rigor}`;
										const cliResult = await evaluateGateThroughCli({
											cliPath: activeCliPath,
											bridge: gateBridge,
											slotId,
											scenario: view.scenario,
											rigor,
											verdicts,
											bridgeStatusCode: callStatus === "ok" ? 200 : 502,
											bridgeErrorMessage: failureDetail ?? undefined,
											cliRunner: options.cliRunner,
											timeoutMs: cliTimeoutMs,
										});
										return { rigor, verdicts, cliResult };
									}),
								);

								for (const { rigor, verdicts, cliResult } of cliResults) {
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

									const classification = classifyScoredRun(callRecord, cliResult, cliJobMap);
									const evaluatedJobs = evaluateRunJobs(view.scenario, rigor, cliJobMap, verdicts);
									for (const jobId of JOB_IDS) {
										const outcome = evaluatedJobs[jobId];
										outcome.gateReason = sanitizeText(outcome.gateReason, secretToRedact);
										if (outcome.modelReason !== null) {
											outcome.modelReason = sanitizeText(outcome.modelReason, secretToRedact);
										}
									}

									const jobProbabilities: DecisionScoredRunRecord["jobProbabilities"] = {};
									const jobConfidences: DecisionScoredRunRecord["jobConfidences"] = {};
									const invalidAnswerReasons: DecisionScoredRunRecord["invalidAnswerReasons"] = {};

									for (const jobId of MODEL_GOVERNED_JOBS) {
										const parsedJob = callRecord.answers[jobId];
										if (parsedJob?.valid && parsedJob.noul !== null) {
											jobProbabilities[jobId] = parsedJob.noul;
											jobConfidences[jobId] = parsedJob.confidence;
										} else {
											jobProbabilities[jobId] = null;
											jobConfidences[jobId] = null;
											if (parsedJob?.invalidReason) {
												invalidAnswerReasons[jobId] = parsedJob.invalidReason;
											}
										}
									}

									const inputTok = callRecord.usage?.input_tokens ?? 0;
									const outputTok = callRecord.usage?.output_tokens ?? 0;
									const runRecord: DecisionScoredRunRecord = {
										runId: `${callId}-${rigor}`,
										model,
										callId,
										graphView: view.graphView,
										scenarioId: view.scenario.id,
										scenarioTitle: view.scenario.title,
										deterministicRunEverything: Boolean(view.scenario.deterministicRunEverything),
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
										providerLatencyMs: callRecord.latencyMs,
										httpStatusCode: callRecord.httpStatusCode,
										usage:
											callRecord.usage !== null
												? {
														promptTokens: inputTok,
														completionTokens: outputTok,
														totalTokens: inputTok + outputTok,
														cost: callRecord.effectiveCostUsd ?? undefined,
													}
												: null,
										forwardedExactBytes: null,
										providerError: callRecord.failureDetail,
										effectiveCostUsd: callRecord.effectiveCostUsd,
										jobProbabilities,
										jobConfidences,
										invalidAnswerReasons,
										extraAnswerIds: callRecord.extraAnswerIds,
										jobs: evaluatedJobs,
									};

									runs.push(runRecord);
									appendJsonlLine(
										jsonlPath,
										{ kind: "scored-run", record: runRecord },
										secretToRedact,
									);
								}

								if (callStatus === "ok") {
									consecutiveNonOk = 0;
								} else {
									consecutiveNonOk += 1;
									if (consecutiveNonOk >= MAX_CONSECUTIVE_NON_OK_RUNS) {
										partial = true;
										exitCode = 2;
										partialReason = sanitizeText(
											`stopped after ${MAX_CONSECUTIVE_NON_OK_RUNS} consecutive non-ok decision calls (last: ${String(failureKind ?? "unknown")})`,
											secretToRedact,
										);
										log(`STOPPING at ${callSeq}/${plannedDecisionRequests}: ${partialReason}`);
										break outer;
									}
								}

								if (
									options.mode === "live" ||
									callSeq % 20 === 0 ||
									callSeq === plannedDecisionRequests ||
									callStatus !== "ok"
								) {
									log(
										`Progress [${callSeq}/${plannedDecisionRequests}] ${model} ${promptMode} ${view.graphView} ${view.scenario.id} rep${repetition}: ${callStatus} (${callRecord.latencyMs}ms, cumCost=$${cumulativeCostUsd.toFixed(6)})`,
									);
								}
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
		} finally {
			process.off("SIGINT", onSigint);
			process.off("SIGTERM", onSigterm);
		}

		const summary = summarizeDecisionEval(models, calls, runs);
		const metadata: DecisionReportMetadata = {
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
			endpoint: displayEndpoint,
			userAgent: DECISION_USER_AGENT,
			models,
			untunedThresholds: { ...UNTUNED_RIGOR_THRESHOLDS },
			maxRequestsCap,
			maxCostUsdCap,
			plannedDecisionRequests,
			attemptedDecisionRequests: summary.totalDecisionCalls,
			okDecisionRequests: summary.okDecisionCalls,
			failedDecisionRequests: summary.failedDecisionCalls,
			plannedScoredRuns,
			attemptedScoredRuns: summary.totalScoredRuns,
			okScoredRuns: summary.okScoredRuns,
			providerFailedScoredRuns: summary.providerFailedScoredRuns,
			cliFailedScoredRuns: summary.cliFailedScoredRuns,
			repetitions: options.repetitions,
			rigors: options.rigors,
			promptModes: options.promptModes,
			scenarioGraphViews: plannedViews.length,
			pedanticDiffScenarioIds,
			smokes,
			scenarios: options.scenarios,
		};

		const markdown = writeDecisionArtifacts(
			options.outputPath,
			options.rawOutputPath,
			jsonlPath,
			metadata,
			summary,
			calls,
			runs,
			secretToRedact,
			baseline,
		);

		return {
			exitCode,
			partial,
			partialReason,
			decisionRequestCount: sentRequests,
			jsonlOutputPath: jsonlPath,
			smokes,
			metadata,
			summary,
			calls,
			runs,
			markdown,
		};
	} finally {
		await gateBridge.close();
		if (mockServer) {
			await mockServer.close();
		}
		if (snapshotDir) {
			rmSync(snapshotDir, { recursive: true, force: true });
		}
	}
}
