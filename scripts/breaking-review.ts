import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

interface Target {
	number: number;
	head: string;
	base: string;
}

type Get = (path: string) => Promise<unknown>;

function record(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null && !Array.isArray(value);
}

function nonempty(value: unknown): value is string {
	return typeof value === "string" && value.trim().length > 0;
}

function unmatchedPackages(report: unknown, target: Target): Set<string> {
	assert(
		record(report) &&
			report.skipped === false &&
			report.head_commit === target.head &&
			report.base_commit === target.base &&
			Array.isArray(report.breaking_changes),
		"Missing, skipped or stale classification. Check the CLI version and comparison commits.",
	);

	const packages = new Set<string>();
	for (const entry of report.breaking_changes) {
		assert(
			record(entry) &&
				nonempty(entry.package_id) &&
				/^[\w@./:+-]+$/.test(entry.package_id) &&
				(entry.declared_bump === null || nonempty(entry.declared_bump)) &&
				Array.isArray(entry.finding_ids) &&
				entry.finding_ids.every(nonempty) &&
				(entry.status === "matched" ||
					entry.status === "review" ||
					entry.status === "missing" ||
					entry.status === "understated"),
			"Invalid classification breaking_changes entry.",
		);
		if (entry.status === "missing" || entry.status === "understated") {
			packages.add(entry.package_id);
		}
	}
	return packages;
}

async function latestApprovals(get: Get, path: string, author: number, head: string) {
	const approvals = new Map<number, { login: string; body: string }>();
	// GitHub lists reviews chronologically. A later decision can replace an approval across pages.
	for (let page = 1; ; page++) {
		// oxlint-disable-next-line no-await-in-loop -- the response determines whether another page exists.
		const reviews = await get(`${path}/reviews?per_page=100&page=${page}`);
		assert(Array.isArray(reviews), "Invalid review page.");
		for (const review of reviews) {
			assert(record(review), "Invalid review.");
			const { user, state, commit_id, body } = review;
			if (state === "COMMENTED" || state === "PENDING" || user === null) continue;
			assert(record(user) && typeof user.id === "number", "Invalid reviewer.");
			approvals.delete(user.id);
			if (
				state === "APPROVED" &&
				commit_id === head &&
				nonempty(body) &&
				user.id !== author &&
				user.type === "User" &&
				nonempty(user.login)
			) {
				approvals.set(user.id, { login: user.login, body });
			}
		}
		if (reviews.length < 100) return approvals;
	}
}

function justifies(body: string, id: string): boolean {
	const prefix = `Breaking-change justification: ${id}: `;
	return body.split(/\r?\n/).some((line) => {
		if (!line.startsWith(prefix)) return false;
		const words = line.slice(prefix.length).match(/[\p{L}\p{N}]+/gu) ?? [];
		return words.length >= 4 && words.join("").length >= 16;
	});
}

export async function checkReview(report: unknown, target: Target, get: Get): Promise<void> {
	const pending = unmatchedPackages(report, target);
	const path = `pulls/${target.number}`;
	const pull = await get(path);
	assert(
		record(pull) &&
			pull.state === "open" &&
			record(pull.head) &&
			pull.head.sha === target.head &&
			record(pull.base) &&
			pull.base.ref === "main" &&
			record(pull.user) &&
			typeof pull.user.id === "number",
		"Stale pull request event. Check the latest run for this head and base.",
	);
	if (!pending.size) return;

	const approvals = await latestApprovals(get, path, pull.user.id, target.head);
	for (const [id, { login, body }] of approvals) {
		const covered = [...pending].filter((pkg) => justifies(body, pkg));
		if (!covered.length) continue;
		// oxlint-disable-next-line no-await-in-loop -- stop making permission requests once all packages are covered.
		const result = await get(`collaborators/${encodeURIComponent(login)}/permission`);
		assert(
			record(result) && record(result.user) && result.user.id === id,
			"Invalid permission response.",
		);
		if (result.permission !== "write" && result.permission !== "admin") continue;
		for (const pkg of covered) pending.delete(pkg);
		if (!pending.size) return;
	}
	throw new Error(
		`Waiting for authorization for ${[...pending].join(", ")} at ${target.head}. ` +
			"Update the breaking changeset or obtain a non-author writer's approving review with " +
			"'Breaking-change justification: <package_id>: <reason>' per package, then rerun coverage. " +
			"See docs/agents/breaking-review.md.",
	);
}

if (import.meta.main) {
	const { GITHUB_REPOSITORY, GH_TOKEN, PR_NUMBER, HEAD_SHA, BASE_SHA } = process.env;
	assert(GITHUB_REPOSITORY && GH_TOKEN && PR_NUMBER && HEAD_SHA && BASE_SHA);
	const report: unknown = JSON.parse(readFileSync(0, "utf8"));
	await checkReview(
		report,
		{ number: Number(PR_NUMBER), head: HEAD_SHA, base: BASE_SHA },
		async (path) => {
			const response = await fetch(`https://api.github.com/repos/${GITHUB_REPOSITORY}/${path}`, {
				headers: { Authorization: `Bearer ${GH_TOKEN}` },
				redirect: "error",
			});
			assert(response.ok, `GitHub returned HTTP ${response.status} for ${path}`);
			return response.json();
		},
	);
}
