import assert from "node:assert/strict";

/**
 * Run checks again that failed for a reason no commit can fix.
 *
 * GitHub cancels a job that waits 15 minutes for a hosted runner, which happens
 * often to macOS jobs, and reports it as a failed check. This runs those jobs
 * again on every open pull request. The release pull request also gets one more
 * try after any failure: every merged pull request already passed the same
 * checks on its tree, so a first failure is usually a download or an API that
 * did not answer.
 *
 * Only the commits that pull requests and `main` point at now are considered.
 * Running an older commit again would cancel the checks of the current one,
 * because both share a concurrency group.
 */

const releaseBranch = "monochange/release/release";
/** The `ci.yml` job on `main` that refreshes the release pull request. */
const refreshJob = "release-pr";
const lostRunner = /not acquired by Runner/i;

/** GitHub allows 50 attempts. Ten already spread over two and a half hours. */
const maxAttempts = 10;
const maxReleaseAttempts = 2;
const maxRefreshAttempts = 3;

export interface Run {
	id: number;
	name: string;
	head_branch: string;
	workflow_id: number;
	run_attempt: number;
	status: string;
	conclusion: string | null;
	html_url: string;
}

export interface Job {
	id: number;
	name: string;
	conclusion: string | null;
	steps?: unknown[];
}

interface Pull {
	head: { sha: string; ref: string; repo: { full_name: string } | null };
}

export interface GitHub {
	get: (path: string) => Promise<unknown>;
	post: (path: string) => Promise<void>;
}

interface Head {
	sha: string;
	branch: string;
}

/** Keep the newest run of each workflow; a newer run replaces an older one. */
function newestRuns(runs: Run[]): Run[] {
	const newest = new Map<number, Run>();
	for (const run of runs) {
		const known = newest.get(run.workflow_id);
		if (!known || run.id > known.id) newest.set(run.workflow_id, run);
	}
	return [...newest.values()];
}

async function lostItsRunner(github: GitHub, job: Job): Promise<boolean> {
	if (job.steps?.length) return false;
	const annotations = (await github.get(`check-runs/${job.id}/annotations`)) as {
		message: string | null;
	}[];
	return annotations.some(({ message }) => lostRunner.test(message ?? ""));
}

/** Why `run` deserves another attempt, or `undefined` when it does not. */
async function retryReason(github: GitHub, head: Head, run: Run): Promise<string | undefined> {
	if (run.status !== "completed" || run.conclusion !== "failure") return;
	if (run.run_attempt >= maxAttempts) return;

	const { jobs } = (await github.get(`actions/runs/${run.id}/jobs?per_page=100`)) as {
		jobs: Job[];
	};
	const failed = jobs.filter(
		({ conclusion }) => conclusion === "failure" || conclusion === "cancelled",
	);

	if (head.branch === "main") {
		// Later jobs tag and publish releases. Leave those to a maintainer.
		const onlyRefresh = failed.length === 1 && failed[0]?.name === refreshJob;
		return onlyRefresh && run.run_attempt < maxRefreshAttempts
			? "the release pull request was not refreshed"
			: undefined;
	}

	if (head.branch === releaseBranch && run.run_attempt < maxReleaseAttempts) {
		return "first failure on the release pull request";
	}

	const lost = await Promise.all(failed.map((job) => lostItsRunner(github, job)));
	return failed.length > 0 && lost.every(Boolean) ? "GitHub had no runner free" : undefined;
}

/** Retry lost checks and return one line for each run that was started again. */
export async function retryLostChecks(github: GitHub, repository: string): Promise<string[]> {
	const [main, pulls] = await Promise.all([
		github.get("git/ref/heads/main") as Promise<{ object: { sha: string } }>,
		github.get("pulls?state=open&per_page=100") as Promise<Pull[]>,
	]);
	const heads: Head[] = [
		{ sha: main.object.sha, branch: "main" },
		...pulls
			.filter(({ head }) => head.repo?.full_name === repository)
			.map(({ head }) => ({ sha: head.sha, branch: head.ref })),
	];

	const retried = await Promise.all(
		heads.map(async (head) => {
			const { workflow_runs: runs } = (await github.get(
				`actions/runs?head_sha=${head.sha}&per_page=100`,
			)) as { workflow_runs: Run[] };
			// A tag shares its commit with `main`, and its runs publish a release.
			// Editing a pull request's text adds a run that skips every job, which
			// must not hide the run that did the checks.
			const own = newestRuns(
				runs.filter((run) => run.head_branch === head.branch && run.conclusion !== "skipped"),
			);

			return Promise.all(
				own.map(async (run) => {
					const reason = await retryReason(github, head, run);
					if (!reason) return [];
					await github.post(`actions/runs/${run.id}/rerun-failed-jobs`);
					return [
						`${head.branch}: ran ${run.name} again after attempt ${run.run_attempt} (${reason}) ${run.html_url}`,
					];
				}),
			);
		}),
	);

	return retried.flat(2);
}

if (import.meta.main) {
	const { GITHUB_REPOSITORY: repository, GH_TOKEN: token } = process.env;
	assert(repository && token, "GITHUB_REPOSITORY and GH_TOKEN are required.");

	const request = async (method: string, path: string): Promise<Response> => {
		const response = await fetch(`https://api.github.com/repos/${repository}/${path}`, {
			method,
			headers: { Authorization: `Bearer ${token}` },
			redirect: "error",
		});
		assert(response.ok, `GitHub returned HTTP ${response.status} for ${method} ${path}`);
		return response;
	};

	const retried = await retryLostChecks(
		{
			get: async (path) => (await request("GET", path)).json(),
			post: async (path) => {
				await request("POST", path);
			},
		},
		repository,
	);
	console.log(retried.length ? retried.join("\n") : "No lost checks to run again.");
}
