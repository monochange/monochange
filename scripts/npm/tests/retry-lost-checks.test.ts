import { expect, it, vi } from "vitest";
import { type Job, type Run, retryLostChecks } from "../../retry-lost-checks.ts";

const repository = "monochange/monochange";
const releaseBranch = "monochange/release/release";
const lostMessage =
	"The job was not acquired by Runner of type hosted even after multiple attempts";

const run: Run = {
	id: 10,
	name: "app-ci",
	head_branch: "feat/native",
	workflow_id: 1,
	run_attempt: 1,
	status: "completed",
	conclusion: "failure",
	html_url: "https://github.com/monochange/monochange/actions/runs/10",
};
const passed: Job = { id: 1, name: "check", conclusion: "success", steps: [{}] };
const broken: Job = { id: 2, name: "docker", conclusion: "failure", steps: [{}] };
const lost: Job = { id: 3, name: "mobile", conclusion: "cancelled", steps: [] };
const replaced: Job = { id: 4, name: "mobile", conclusion: "cancelled", steps: [] };

/** A repository with one commit per branch, and every run on that commit. */
function github(branch: string, runs: Run[], jobs: Job[]) {
	const post = vi.fn(async () => {});
	const get = vi.fn(async (path: string) => {
		switch (path) {
			case "git/ref/heads/main":
				return { object: { sha: "main-sha" } };
			case "pulls?state=open&per_page=100":
				return [
					{ head: { sha: "pull-sha", ref: branch, repo: { full_name: repository } } },
					{ head: { sha: "fork-sha", ref: branch, repo: { full_name: "someone/monochange" } } },
					{ head: { sha: "gone-sha", ref: branch, repo: null } },
				];
			case `actions/runs?head_sha=${branch === "main" ? "main" : "pull"}-sha&per_page=100`:
				return { workflow_runs: runs };
			case "actions/runs?head_sha=main-sha&per_page=100":
			case "actions/runs?head_sha=pull-sha&per_page=100":
				return { workflow_runs: [] };
			case "check-runs/3/annotations":
				return [{ message: null }, { message: lostMessage }];
			case "check-runs/4/annotations":
				return [{ message: "Canceling since a higher priority waiting request exists" }];
			default:
				if (/^actions\/runs\/\d+\/jobs\?per_page=100$/.test(path)) return { jobs };
				throw new Error(path);
		}
	});
	return { get, post };
}

it("runs a check again when GitHub had no runner for it", async () => {
	const api = github(run.head_branch, [{ ...run, run_attempt: 9 }], [passed, lost]);
	await expect(retryLostChecks(api, repository)).resolves.toEqual([
		`feat/native: ran app-ci again after attempt 9 (GitHub had no runner free) ${run.html_url}`,
	]);
	expect(api.post.mock.calls).toEqual([["actions/runs/10/rerun-failed-jobs"]]);
});

it.each([
	["a check really failed", run, [passed, broken]],
	["a check really failed next to a lost one", run, [broken, lost]],
	["a newer push replaced the run", run, [passed, replaced]],
	["the attempts are used up", { ...run, run_attempt: 10 }, [lost]],
	["the run is still going", { ...run, status: "in_progress", conclusion: null }, [lost]],
	["the run was cancelled as a whole", { ...run, conclusion: "cancelled" }, [lost]],
	["the run belongs to another branch", { ...run, head_branch: "other" }, [lost]],
])("leaves an ordinary pull request alone when %s", async (_, failedRun, jobs) => {
	const api = github(run.head_branch, [failedRun], jobs);
	await expect(retryLostChecks(api, repository)).resolves.toEqual([]);
	expect(api.post).not.toHaveBeenCalled();
});

it("looks past the skipped run that an edited description adds", async () => {
	const edited = { ...run, id: 11, conclusion: "skipped" };
	const api = github(run.head_branch, [edited, run], [passed, lost]);
	await expect(retryLostChecks(api, repository)).resolves.toHaveLength(1);
	expect(api.post.mock.calls).toEqual([["actions/runs/10/rerun-failed-jobs"]]);
});

it("only looks at the newest run of a workflow", async () => {
	const newer = { ...run, id: 11, conclusion: "success" };
	const api = github(run.head_branch, [run, newer, { ...run, id: 9 }], [lost]);
	await expect(retryLostChecks(api, repository)).resolves.toEqual([]);
});

it.each([
	[1, [broken], 1],
	[2, [broken], 0],
	[2, [lost], 1],
])(
	"gives the release pull request one more try after attempt %i",
	async (attempt, jobs, retries) => {
		const failed = { ...run, head_branch: releaseBranch, run_attempt: attempt };
		const api = github(releaseBranch, [failed], jobs);
		await retryLostChecks(api, repository);
		expect(api.post).toHaveBeenCalledTimes(retries);
	},
);

it.each([
	["release-pr", "main", 1, 1],
	["release-pr", "main", 3, 0],
	["release-post-merge", "main", 1, 0],
	// `publish` runs for a tag on the same commit.
	["release-pr", "v1.0.0", 1, 0],
])(
	"runs only the refresh job again on main (%s on %s, attempt %i)",
	async (name, ref, attempt, retries) => {
		const failed = { ...run, head_branch: ref, run_attempt: attempt };
		const api = github("main", [failed], [{ ...broken, name }]);
		await retryLostChecks(api, repository);
		expect(api.post).toHaveBeenCalledTimes(retries);
	},
);
