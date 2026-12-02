import type { V2JobId, V2SplitName, V2Stratum } from "./decision-v2-scenarios.ts";
import type { Expectation, RigorLevel } from "./types.ts";

export interface V2Thresholds {
	lenient: number;
	balanced: number;
	strict: number;
	pedantic: number;
}

/** Provisional, untuned defaults shipped in PR 1 (`crates/monochange_config/src/ci.rs`). */
export const V2_PROVISIONAL_THRESHOLDS: Readonly<V2Thresholds> = {
	lenient: 0.7,
	balanced: 0.5,
	strict: 0.3,
	pedantic: 0.05,
};

export const V2_DEFAULT_MODELS: readonly string[] = ["gpt-6-luna-decision", "gemini-decision-1"];

export const V2_HARD_GATED_RIGORS: readonly RigorLevel[] = ["balanced", "strict", "pedantic"];

export const V2_DEFAULT_MAX_REQUESTS = 120;
export const V2_DEFAULT_MAX_COST_USD = 0.1;
export const V2_DEFAULT_API_KEY_ENV = "OPENCODE_GO_API_KEY";
export const V2_SYSTEM_ONE_URL = "https://opencode.ai/inference/go/systemone/v1/systemone";
export const V2_MAX_CONSECUTIVE_5XX = 3;

/** Sweep grid in basis points: 0.05 .. 0.95 step 0.05 (19 points). */
export const V2_SWEEP_GRID_BPS: readonly number[] = [
	500, 1000, 1500, 2000, 2500, 3000, 3500, 4000, 4500, 5000, 5500, 6000, 6500, 7000, 7500, 8000,
	8500, 9000, 9500,
];

export const V2_SWEEP_STEP_BPS = 500;

export function bpsToThreshold(bps: number): number {
	return Number((bps / 10_000).toFixed(2));
}

export function thresholdToBps(value: number): number {
	return Math.round(value * 10_000);
}

export function isMonotonicThresholds(thresholds: V2Thresholds): boolean {
	return (
		thresholds.pedantic <= thresholds.strict &&
		thresholds.strict <= thresholds.balanced &&
		thresholds.balanced <= thresholds.lenient
	);
}

export interface V2SystemOneQuestion {
	type: string;
	instructions: string;
}

export interface V2SystemOneRequestBody {
	model: string;
	state: string;
	questions: Record<string, V2SystemOneQuestion>;
}

export interface V2SystemOneAnswer {
	type?: string;
	noul?: number;
	[key: string]: unknown;
}

export interface V2RecordingEntry {
	scenarioId: string;
	rigor: RigorLevel;
	model: string;
	requestBody: V2SystemOneRequestBody;
	requestBodySha256: string;
	answers: Record<string, V2SystemOneAnswer>;
	httpStatus: number;
	latencyMs: number;
	effectiveCostUsd: number | null;
	deduplicatedFromCache: boolean;
}

export interface V2RecordingFile {
	version: 2;
	mode: "record" | "mock";
	split: V2SplitName;
	splitSeed: string;
	manifestSha256: string;
	models: string[];
	rigors: RigorLevel[];
	recordedAt: string;
	cliVersion: string;
	cliSha256: string;
	gitSha: string;
	partial: boolean;
	partialReason: string | null;
	upstreamRequestCount: number;
	totalEffectiveCostUsd: number;
	entries: V2RecordingEntry[];
}

export interface V2JobEvalOutcome {
	job: V2JobId;
	expected: Expectation;
	always: boolean;
	effectiveRigor: RigorLevel;
	noul: number | null;
	modelVerdict: boolean | null;
	gateRun: boolean | null;
	gateWouldRun: boolean | null;
	evaluatedValue: boolean | null;
	gateReason: string;
	modelStatus: "ok" | "false-negative" | "false-positive" | "missing" | "not-applicable";
	gateStatus: "ok" | "false-negative" | "false-positive" | "missing";
	wouldRunExpected: Expectation | null;
	wouldRunStatus: "ok" | "false-negative" | "false-positive" | "missing" | "not-applicable";
}

export interface V2ScoredRunRecord {
	scenarioId: string;
	stratum: V2Stratum;
	deterministicRunEverything: boolean;
	rule1Verified: boolean | null;
	matchedRule1Triggers: string[];
	model: string;
	rigor: RigorLevel;
	cliExitCode: number;
	cliDurationMs: number;
	ok: boolean;
	error: string | null;
	jobs: Record<V2JobId, V2JobEvalOutcome>;
}

export interface V2RigorMetrics {
	rigor: RigorLevel;
	runs: number;
	failedRuns: number;
	gateMustRun: number;
	gateMustSkip: number;
	gateEither: number;
	gateFn: number;
	gateFp: number;
	modelMustRun: number;
	modelMustSkip: number;
	modelFn: number;
	modelFp: number;
	wouldRunMustRun: number;
	wouldRunMustSkip: number;
	wouldRunFn: number;
	wouldRunFp: number;
}

export interface V2LatencySummary {
	samples: number;
	p50Ms: number | null;
	p95Ms: number | null;
}

export interface V2MissDetail {
	model: string;
	scenarioId: string;
	stratum: V2Stratum;
	rigor: RigorLevel;
	job: V2JobId;
	kind: "gate-fn" | "gate-fp";
	deterministicRunEverything: boolean;
	noul: number | null;
	gateReason: string;
}

export interface V2ModelEvalSummary {
	model: string;
	byRigor: Record<RigorLevel, V2RigorMetrics>;
	totalGateMustRun: number;
	totalGateMustSkip: number;
	totalGateFn: number;
	totalGateFp: number;
	totalModelMustRun: number;
	totalModelMustSkip: number;
	totalModelFn: number;
	totalModelFp: number;
	latency: V2LatencySummary;
	misses: V2MissDetail[];
}

export interface V2ReevaluationStamp {
	forced: boolean;
	priorEvaluatedAt: string;
	reevaluationCount: number;
}

export interface V2CaptureSummary {
	split: V2SplitName;
	mode: "record" | "mock";
	scenarioCount: number;
	models: string[];
	rigors: RigorLevel[];
	expectedEntries: number;
	recordedEntries: number;
	okRuns: number;
	failedRuns: number;
	non2xxCount: number;
	upstreamRequestCount: number;
	totalEffectiveCostUsd: number;
	overallLatency: V2LatencySummary;
	partial: boolean;
	partialReason: string | null;
}

export interface V2EvalSummary {
	split: V2SplitName;
	scenarioCount: number;
	models: string[];
	thresholds: V2Thresholds;
	perModel: Record<string, V2ModelEvalSummary>;
	overallLatency: V2LatencySummary;
	hardBarPassed: boolean;
	hardBarFailures: string[];
	reevaluation?: V2ReevaluationStamp;
}

export interface V2SweepCurvePoint {
	threshold: number;
	gateMustRun: number;
	gateMustSkip: number;
	gateFn: number;
	gateFp: number;
	modelMustRun: number;
	modelMustSkip: number;
	modelFn: number;
	modelFp: number;
	perModelGateFn: Record<string, number>;
	perModelGateFp: Record<string, number>;
}

export interface V2FrozenCandidateVector {
	version: 2;
	split: "tune";
	sourceMode: "live" | "mock";
	tuneRecordingSha256: string;
	cliSha256: string;
	splitSeed: string;
	manifestSha256: string;
	models: string[];
	marginStep: number;
	zeroFnEdges: Record<RigorLevel, number | null>;
	rawPickedBeforeMonotonic: V2Thresholds;
	thresholds: V2Thresholds;
	monotonic: boolean;
	monotonicityConflicts: string[];
	edgeAtFloorRigors: RigorLevel[];
	zeroFnOnTuneHardRigors: boolean;
	createdAt: string;
}

export interface V2HoldoutMarker {
	version: 2;
	vectorSha256: string;
	holdoutRecordingSha256: string;
	evaluatedAt: string;
	hardBarPassed: boolean;
	reevaluationCount: number;
}

export interface V2SweepResult {
	candidateVector: V2FrozenCandidateVector;
	curves: Record<RigorLevel, V2SweepCurvePoint[]>;
	verifiedTuneSummary: V2EvalSummary;
	cliInvocationsForSweep: number;
}
