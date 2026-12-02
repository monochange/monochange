import type { EvalSummary } from "./score.ts";
import type {
	Expectation,
	JobId,
	PromptMode,
	RigorLevel,
	RunFailureKind,
	RunStatus,
	ScenarioDefinition,
	SingleRunRecord,
} from "./types.ts";

export type GraphViewKind = "standard" | "pedantic";

export interface SystemOneNoulQuestion {
	type: "noul";
	instructions: string;
}

export interface SystemOneRequest<TQuestionId extends string = string> {
	model: string;
	state: string;
	questions: Record<TQuestionId, SystemOneNoulQuestion>;
}

export interface OpenCodeUsageTokens {
	input: number;
	output: number;
	reasoning?: number;
	cache_read?: number;
	cache_write_5m?: number;
	cache_write_1h?: number;
}

export interface OpenCodeUsageMeta {
	billing_source?: string;
	list_cost?: number;
	allowance?: number;
	estimated?: boolean;
	tokens?: OpenCodeUsageTokens;
}

export interface SystemOneUsage {
	input_tokens?: number | null;
	output_tokens?: number | null;
	cost?: number;
	opencode?: OpenCodeUsageMeta;
}

export interface ParsedJobNoul {
	job: string;
	valid: boolean;
	noul: number | null;
	confidence: number | null;
	invalidReason: string | null;
}

export interface ParsedSystemOneResponse {
	model: string | null;
	answers: Record<string, ParsedJobNoul>;
	extraAnswerIds: string[];
	usage: SystemOneUsage | null;
	effectiveCostUsd: number | null;
	parseError: string | null;
}

export interface JobGraphFact {
	job: JobId;
	graphRun: boolean;
	graphReason: string;
}

export interface ScenarioGraphSnapshot {
	scenarioId: string;
	standardAffectedPackages: string[];
	pedanticAffectedPackages: string[];
	standardJobs: Record<JobId, JobGraphFact>;
	pedanticJobs: Record<JobId, JobGraphFact>;
	pedanticDiffersFromStandard: boolean;
}

export interface DecisionCallRecord {
	callId: string;
	model: string;
	responseModel: string | null;
	scenarioId: string;
	scenarioTitle: string;
	graphView: GraphViewKind;
	rigorsCovered: RigorLevel[];
	promptMode: PromptMode;
	repetition: number;
	status: "ok" | "provider-failed";
	failureKind: RunFailureKind | null;
	failureDetail: string | null;
	httpStatusCode: number | null;
	latencyMs: number;
	usage: SystemOneUsage | null;
	effectiveCostUsd: number | null;
	answers: Record<string, ParsedJobNoul>;
	extraAnswerIds: string[];
}

export interface DecisionScoredRunRecord extends SingleRunRecord {
	model: string;
	callId: string;
	graphView: GraphViewKind;
	effectiveCostUsd: number | null;
	jobProbabilities: Partial<Record<JobId, number | null>>;
	jobConfidences: Partial<Record<JobId, number | null>>;
	invalidAnswerReasons: Partial<Record<JobId, string>>;
	extraAnswerIds: string[];
}

export interface DecisionSmokeResult {
	mode: "mock" | "live";
	model: string;
	responseModel: string | null;
	endpoint: string;
	gitSha: string;
	durationMs: number;
	ok: boolean;
	httpStatus: number | null;
	effectiveCostUsd: number | null;
	usage: SystemOneUsage | null;
	error: string | null;
	refundNoul: number | null;
	refundConfidence: number | null;
	passwordResetNoul: number | null;
	passwordResetConfidence: number | null;
	extraAnswerIds: string[];
}

export interface ReliabilityBinRow {
	label: string;
	lowerInclusive: number;
	upper: number;
	upperInclusive: boolean;
	count: number;
	meanPredicted: number | null;
	empiricalRunRate: number | null;
}

export interface ReliabilitySummary {
	promptMode: PromptMode;
	rigor: RigorLevel;
	labeledCount: number;
	brierScore: number | null;
	ece: number | null;
	bins: ReliabilityBinRow[];
}

export interface LabelSpreadRow {
	promptMode: PromptMode;
	rigor: RigorLevel;
	expected: Expectation;
	count: number;
	min: number | null;
	p25: number | null;
	median: number | null;
	p75: number | null;
	max: number | null;
	mean: number | null;
}

export interface ThresholdSweepRow {
	promptMode: PromptMode;
	rigor: RigorLevel;
	threshold: number;
	mustRunChecks: number;
	mustSkipChecks: number;
	falseNegatives: number;
	falseNegativeRate: number | null;
	falsePositives: number;
	falsePositiveRate: number | null;
}

export interface HardExtremeStats {
	validAnswers: number;
	exactZeroCount: number;
	exactOneCount: number;
	exactHardCount: number;
	exactHardRate: number | null;
	nearExtremeCount: number;
	nearExtremeRate: number | null;
}

export interface ProbabilityRepeatSpread {
	groupsCovered: number;
	meanSpread: number | null;
	maxSpread: number | null;
	nonZeroSpreadGroups: number;
}

export interface DecisionCostSummary {
	totalCalls: number;
	okCalls: number;
	callsWithUsage: number;
	inputTokens: number;
	outputTokens: number;
	meanInputTokens: number | null;
	reportedCostUsd: number;
	listCostUsd: number;
	effectiveCostUsd: number;
	allowanceUsd: number | null;
	billingSources: Record<string, number>;
}

export interface DecisionInvalidAnswerEntry {
	callId: string;
	model: string;
	scenarioId: string;
	graphView: GraphViewKind;
	promptMode: PromptMode;
	repetition: number;
	job: string;
	reason: string;
}

export interface DecisionModelSummary {
	model: string;
	evalSummary: EvalSummary;
	cost: DecisionCostSummary;
	hardExtremes: HardExtremeStats;
	repeatSpread: ProbabilityRepeatSpread;
	reliability: ReliabilitySummary[];
	labelSpreads: LabelSpreadRow[];
	thresholdSweep: ThresholdSweepRow[];
	invalidAnswers: DecisionInvalidAnswerEntry[];
	extraAnswerCalls: Array<{
		callId: string;
		scenarioId: string;
		promptMode: PromptMode;
		repetition: number;
		extraAnswerIds: string[];
	}>;
}

export interface DecisionEvalSummary {
	models: Record<string, DecisionModelSummary>;
	totalDecisionCalls: number;
	okDecisionCalls: number;
	failedDecisionCalls: number;
	totalScoredRuns: number;
	okScoredRuns: number;
	providerFailedScoredRuns: number;
	cliFailedScoredRuns: number;
	totalEffectiveCostUsd: number;
}

export interface DecisionReportMetadata {
	mode: "mock" | "live";
	partial: boolean;
	partialReason: string | null;
	startedAt: string;
	finishedAt: string;
	taskASha: string;
	branchSha: string;
	cliPath: string;
	cliVersion: string;
	cliSha256: string;
	apiKeyEnvName: string;
	endpoint: string;
	userAgent: string;
	models: string[];
	untunedThresholds: Record<RigorLevel, number>;
	maxRequestsCap: number;
	maxCostUsdCap: number;
	plannedDecisionRequests: number;
	attemptedDecisionRequests: number;
	okDecisionRequests: number;
	failedDecisionRequests: number;
	plannedScoredRuns: number;
	attemptedScoredRuns: number;
	okScoredRuns: number;
	providerFailedScoredRuns: number;
	cliFailedScoredRuns: number;
	repetitions: number;
	rigors: RigorLevel[];
	promptModes: PromptMode[];
	scenarioGraphViews: number;
	pedanticDiffScenarioIds: string[];
	smokes: DecisionSmokeResult[];
	scenarios: ScenarioDefinition[];
}

export interface DecisionRawArtifact {
	metadata: Omit<DecisionReportMetadata, "scenarios">;
	summary: DecisionEvalSummary;
	calls: DecisionCallRecord[];
	runs: DecisionScoredRunRecord[];
}

export interface DecisionRunClassification {
	runStatus: RunStatus;
	failureKind: RunFailureKind | null;
	failureDetail: string | null;
}
