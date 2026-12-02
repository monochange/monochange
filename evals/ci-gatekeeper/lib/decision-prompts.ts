import { createFreshFixtureWorkspace, runCiDecide, type RunCiDecideResult } from "./cli.ts";
import type {
	GraphViewKind,
	JobGraphFact,
	ScenarioGraphSnapshot,
	SystemOneNoulQuestion,
	SystemOneRequest,
} from "./decision-types.ts";
import type { CliRunnerFn } from "./matrix.ts";
import { formatDiffSupplement } from "./proxy.ts";
import { MODEL_GOVERNED_JOBS } from "./score.ts";
import { JOB_IDS, type JobId, type PromptMode, type ScenarioDefinition } from "./types.ts";

export const SMOKE_QUESTION_IDS = ["is_refund_request", "is_password_reset"] as const;

export function parseGraphFactFromReason(job: JobId, reason: string): JobGraphFact {
	const match = /graph:\s*(run|skip)\s*\((.*)\)\s*$/.exec(reason.trim());

	if (match?.[1] && match[2] !== undefined) {
		return {
			job,
			graphRun: match[1] === "run",
			graphReason: match[2],
		};
	}

	const fallbackMatch = /graph:\s*(run|skip)\s*\(([^)]*)\)/.exec(reason);
	if (fallbackMatch?.[1]) {
		return {
			job,
			graphRun: fallbackMatch[1] === "run",
			graphReason: fallbackMatch[2] ?? "",
		};
	}

	throw new Error(`Could not extract graph verdict from CLI reason for job "${job}": ${reason}`);
}

function extractGraphFromReport(
	scenarioId: string,
	rigorLabel: string,
	result: RunCiDecideResult,
): { affectedPackages: string[]; jobs: Record<JobId, JobGraphFact> } {
	if (result.exitCode !== 0 || !result.report) {
		throw new Error(
			`CLI --provider graph failed for ${scenarioId} (${rigorLabel}): exit=${result.exitCode}, err=${result.stderr.trim() || result.parseError || "no report"}`,
		);
	}

	const byJob = new Map(result.report.jobs.map((record) => [record.job, record]));
	const jobs = {} as Record<JobId, JobGraphFact>;
	const affectedSet = new Set<string>();

	for (const jobId of JOB_IDS) {
		const record = byJob.get(jobId);
		if (!record) {
			throw new Error(
				`CLI --provider graph output missing job "${jobId}" for ${scenarioId} (${rigorLabel})`,
			);
		}
		for (const pkg of record.affected_packages) {
			affectedSet.add(pkg);
		}
		jobs[jobId] = parseGraphFactFromReason(jobId, record.reason);
	}

	return {
		affectedPackages: [...affectedSet].toSorted(),
		jobs,
	};
}

export async function collectScenarioGraphSnapshots(
	cliPath: string,
	scenarios: readonly ScenarioDefinition[],
	cliRunner: CliRunnerFn = runCiDecide,
	timeoutMs?: number,
): Promise<Map<string, ScenarioGraphSnapshot>> {
	const snapshots = new Map<string, ScenarioGraphSnapshot>();

	for (const scenario of scenarios) {
		const stdWorkspace = createFreshFixtureWorkspace("strict");
		const pedWorkspace = createFreshFixtureWorkspace("pedantic");

		try {
			// Run standard (apply_ignore=true) and pedantic (apply_ignore=false) graph evaluations
			// through the real CLI binary with `--provider graph` (zero network calls).
			// oxlint-disable-next-line no-await-in-loop
			const [stdResult, pedResult] = await Promise.all([
				cliRunner({
					cliPath,
					workdir: stdWorkspace.dir,
					changedFiles: scenario.changedFiles,
					branch: `eval/${scenario.id}`,
					event: "pull_request",
					providerOverride: "graph",
					timeoutMs,
				}),
				cliRunner({
					cliPath,
					workdir: pedWorkspace.dir,
					changedFiles: scenario.changedFiles,
					branch: `eval/${scenario.id}`,
					event: "pull_request",
					providerOverride: "graph",
					timeoutMs,
				}),
			]);

			const standard = extractGraphFromReport(scenario.id, "strict", stdResult);
			const pedantic = extractGraphFromReport(scenario.id, "pedantic", pedResult);

			const affectedDiffers =
				JSON.stringify(standard.affectedPackages) !== JSON.stringify(pedantic.affectedPackages);
			const jobDiffers = MODEL_GOVERNED_JOBS.some((jobId) => {
				const s = standard.jobs[jobId];
				const p = pedantic.jobs[jobId];
				return s.graphRun !== p.graphRun || s.graphReason !== p.graphReason;
			});

			snapshots.set(scenario.id, {
				scenarioId: scenario.id,
				standardAffectedPackages: standard.affectedPackages,
				pedanticAffectedPackages: pedantic.affectedPackages,
				standardJobs: standard.jobs,
				pedanticJobs: pedantic.jobs,
				pedanticDiffersFromStandard: affectedDiffers || jobDiffers,
			});
		} finally {
			stdWorkspace.cleanup();
			pedWorkspace.cleanup();
		}
	}

	return snapshots;
}

export function buildDecisionState(
	scenario: ScenarioDefinition,
	snapshot: ScenarioGraphSnapshot,
	graphView: GraphViewKind,
	promptMode: PromptMode,
): string {
	const affectedPackages =
		graphView === "pedantic"
			? snapshot.pedanticAffectedPackages
			: snapshot.standardAffectedPackages;
	const jobFacts = graphView === "pedantic" ? snapshot.pedanticJobs : snapshot.standardJobs;

	const jobLines = MODEL_GOVERNED_JOBS.map((jobId) => {
		const fact = jobFacts[jobId];
		return `- ${jobId}: graph=${fact.graphRun ? "run" : "skip"} (${fact.graphReason})`;
	});

	const base = [
		`Changed files: ${JSON.stringify(scenario.changedFiles)}`,
		`Affected workspace packages: ${JSON.stringify(affectedPackages)}`,
		"Recent history: []",
		"Jobs with graph verdicts:",
		...jobLines,
	].join("\n");

	if (promptMode === "names-only") {
		return base;
	}

	return `${base}${formatDiffSupplement(scenario)}`;
}

export function buildDecisionQuestions(): Record<string, SystemOneNoulQuestion> {
	const questions: Record<string, SystemOneNoulQuestion> = {};

	for (const jobId of MODEL_GOVERNED_JOBS) {
		questions[jobId] = {
			type: "noul",
			instructions: `Does this change affect what ${jobId} builds or tests?`,
		};
	}

	return questions;
}

export function buildDecisionRequest(
	model: string,
	scenario: ScenarioDefinition,
	snapshot: ScenarioGraphSnapshot,
	graphView: GraphViewKind,
	promptMode: PromptMode,
): SystemOneRequest {
	return {
		model,
		state: buildDecisionState(scenario, snapshot, graphView, promptMode),
		questions: buildDecisionQuestions(),
	};
}

export function buildSmokeRequest(model: string): SystemOneRequest {
	return {
		model,
		state:
			"Order 1042 arrived with a cracked screen yesterday. Please cancel my order and issue a full refund to my original card.",
		questions: {
			is_refund_request: {
				type: "noul",
				instructions: "Does this message ask for a refund?",
			},
			is_password_reset: {
				type: "noul",
				instructions: "Does this message ask to reset a password?",
			},
		},
	};
}
