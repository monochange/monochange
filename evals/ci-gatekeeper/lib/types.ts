export type RigorLevel = "lenient" | "balanced" | "strict" | "pedantic";

export type EvalProvider = "opencode-go" | "openrouter";

export const EVAL_PROVIDERS: readonly EvalProvider[] = ["opencode-go", "openrouter"];

export type JobId = "lint" | "unit" | "ios" | "android" | "desktop" | "docs-site";

export type Expectation = "must-run" | "must-skip" | "either";

export type PromptMode = "names-only" | "names-plus-diffs";

export type RunStatus = "ok" | "provider-failed" | "cli-failed";

export type RunFailureKind =
	| "cli-timeout"
	| "upstream-timeout"
	| "http-error"
	| "parse-error"
	| "missing-capture"
	| "proxy-internal-error"
	| "provider-error-in-cli"
	| "cli-nonzero-exit"
	| "cli-timeout-kill"
	| "cli-invalid-json"
	| "cli-missing-jobs";

export const RIGOR_LEVELS: readonly RigorLevel[] = ["lenient", "balanced", "strict", "pedantic"];

export const JOB_IDS: readonly JobId[] = ["lint", "unit", "ios", "android", "desktop", "docs-site"];

export const PROMPT_MODES: readonly PromptMode[] = ["names-only", "names-plus-diffs"];

export interface DiffSnippet {
	file: string;
	diff: string;
}

export interface ScenarioDefinition {
	id: string;
	title: string;
	category: string;
	prTitle: string;
	prBody: string;
	changedFiles: string[];
	diffSnippets: DiffSnippet[];
	deterministicRunEverything?: boolean;
	notes: string;
	expectations: Record<RigorLevel, Record<JobId, Expectation>>;
}

export interface CiDecisionRecord {
	id: string;
	repo_id: string;
	job: string;
	decision: string;
	run: boolean;
	would_run: boolean;
	unconditional: boolean;
	provider: string;
	model: string;
	reason: string;
	unconditional_reasons: string[];
	matched_learned_rules: string[];
	affected_packages: string[];
	changed_files: string[];
	event?: string;
	branch?: string;
	commit?: string;
	consecutive_skips_on_main: number;
	duration_red_flag: boolean;
	observed_duration_seconds?: number;
	threshold_minutes: number;
	speed_suggestions: string[];
	timestamp: string;
}

export interface CiDecideReport {
	repo_id: string;
	decision: string;
	run: boolean;
	unconditional: boolean;
	provider: string;
	model: string;
	reason: string;
	jobs: CiDecisionRecord[];
}

export interface TokenUsage {
	promptTokens: number;
	completionTokens: number;
	totalTokens: number;
	cost?: number;
}

export interface ModelJobVerdict {
	run: boolean;
	reason: string;
}

export interface ProxyCapture {
	runId: string;
	statusCode: number;
	latencyMs: number;
	modelRequested: string | null;
	upstreamProvider: string | null;
	systemPromptHash: string | null;
	usage: TokenUsage | null;
	rawModelVerdicts: Record<string, ModelJobVerdict> | null;
	parseError: string | null;
	upstreamError: string | null;
	internalError: string | null;
	forwardedExactBytes: boolean;
	clientDisconnectedBeforeResponse: boolean;
}

export interface JobEvalOutcome {
	job: JobId;
	expected: Expectation;
	modelVerdict: boolean | null;
	modelReason: string | null;
	gateRun: boolean | null;
	gateWouldRun: boolean | null;
	gateReason: string;
	unconditional: boolean;
	modelStatus: "ok" | "false-negative" | "false-positive" | "missing";
	gateStatus: "ok" | "false-negative" | "false-positive" | "missing";
	wouldRunStatus: "ok" | "false-negative" | "false-positive" | "missing";
}

export interface SingleRunRecord {
	runId: string;
	scenarioId: string;
	scenarioTitle: string;
	deterministicRunEverything: boolean;
	rigor: RigorLevel;
	promptMode: PromptMode;
	repetition: number;
	runStatus: RunStatus;
	failureKind: RunFailureKind | null;
	failureDetail: string | null;
	cliExitCode: number;
	cliDurationMs: number;
	providerLatencyMs: number | null;
	httpStatusCode: number | null;
	upstreamProvider?: string | null;
	usage: TokenUsage | null;
	forwardedExactBytes: boolean | null;
	providerError: string | null;
	jobs: Record<JobId, JobEvalOutcome>;
}

export interface SmokeResult {
	mode: "mock" | "live";
	cliPath: string;
	cliVersion: string;
	cliSha256: string;
	gitSha: string;
	exitCode: number;
	durationMs: number;
	ok: boolean;
	httpStatus: number | null;
	error: string | null;
	jobs: Array<{
		job: string;
		run: boolean;
		wouldRun: boolean;
		provider: string;
		model: string;
		reason: string;
		hasModelVerdict: boolean;
	}>;
}
