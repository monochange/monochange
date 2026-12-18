import { describe, expect, it, vi } from "vitest";
import { checkReview } from "../../breaking-review.ts";

const head = "a".repeat(40);
const base = "b".repeat(40);
const target = { number: 42, head, base };
const pull = { state: "open", user: { id: 1 }, head: { sha: head }, base: { ref: "main" } };
const entry = {
	package_id: "core",
	status: "understated",
	declared_bump: "patch",
	finding_ids: ["removed:old_api"],
};
const report = { head_commit: head, base_commit: base, skipped: false, breaking_changes: [entry] };
const user = { id: 2, login: "reviewer", type: "User" };
const approval = {
	user,
	state: "APPROVED",
	commit_id: head,
	body: "Breaking-change justification: core: Only unreleased clients ever used this API.",
};

function github(reviews: unknown[], permission = "write") {
	return vi.fn(async (path: string) => {
		switch (path) {
			case "pulls/42":
				return pull;
			case "pulls/42/reviews?per_page=100&page=1":
				return reviews;
			case "collaborators/reviewer/permission":
				return { permission, user };
			default:
				throw new Error(path);
		}
	});
}

describe("breaking review", () => {
	it.each([
		[],
		[
			{ ...entry, status: "matched" },
			{ ...entry, status: "review" },
		],
	])("needs no reviews for advisory findings %#", async (...entries) => {
		const get = github([]);
		await checkReview({ ...report, breaking_changes: entries }, target, get);
		expect(get.mock.calls).toEqual([["pulls/42"]]);
	});

	it.each([
		null,
		{},
		{ head_commit: head, base_commit: base, skipped: false },
		{ ...report, skipped: true },
		{ ...report, head_commit: base },
		{ ...report, base_commit: head },
		{ ...report, breaking_changes: null },
		...[
			null,
			{ ...entry, package_id: " " },
			{ ...entry, declared_bump: 0 },
			{ ...entry, finding_ids: [1] },
			{ ...entry, status: "unknown" },
		].map((bad) => ({ ...report, breaking_changes: [entry, bad] })),
	])("fails closed on invalid classification %#", async (input) => {
		await expect(checkReview(input, target, github([approval]))).rejects.toThrow(/classification/);
	});

	it.each([
		{ ...pull, head: { sha: base } },
		{ ...pull, base: { ref: "parent" } },
		{ ...pull, state: "closed" },
	])("rejects an outdated PR event %#", async (current) => {
		const get = github([approval]).mockResolvedValueOnce(current);
		await expect(checkReview(report, target, get)).rejects.toThrow(/pull request/);
	});

	it.each([
		[],
		[{ ...approval, commit_id: base }],
		[{ ...approval, user: { ...user, id: 1 } }],
		[{ ...approval, user: { ...user, type: "Bot" } }],
		[{ ...approval, user: null }],
		[{ ...approval, state: "COMMENTED" }],
		[{ ...approval, body: "LGTM" }],
		[{ ...approval, body: "Breaking-change justification: core: ok" }],
		[{ ...approval, body: "> " + approval.body }],
		[{ ...approval, body: approval.body.replace("core:", "core_utils:") }],
		[approval, { ...approval, state: "DISMISSED" }],
		[approval, { ...approval, state: "CHANGES_REQUESTED" }],
		[approval, { ...approval, body: "" }],
	])("rejects invalid or overridden approvals %#", async (...reviews) => {
		await expect(checkReview(report, target, github(reviews))).rejects.toThrow(/waiting.*core/i);
	});

	it.each(["read", "triage", "none"])("denies %s access", async (permission) => {
		await expect(checkReview(report, target, github([approval], permission))).rejects.toThrow(
			/waiting/i,
		);
	});

	it.each(["write", "admin"])("accepts an independent %s review", async (permission) => {
		await checkReview(
			report,
			target,
			github([approval, { ...approval, state: "COMMENTED" }], permission),
		);
	});

	it("requires a separate reason for each package", async () => {
		const both = {
			...report,
			breaking_changes: [
				entry,
				{ ...entry, package_id: "cli", status: "missing", declared_bump: null },
			],
		};
		await expect(checkReview(both, target, github([approval]))).rejects.toThrow(/waiting.*cli/i);
		const body =
			approval.body + "\r\nBreaking-change justification: cli: The old flag was never shipped.";
		await checkReview(both, target, github([{ ...approval, body }]));
	});

	it("reads later pages before trusting an approval", async () => {
		const first = Array.from({ length: 100 }, () => approval);
		const get = github(first).mockImplementation(async (path) => {
			if (path.endsWith("page=2")) return [{ ...approval, state: "CHANGES_REQUESTED" }];
			return github(first)(path);
		});
		await expect(checkReview(report, target, get)).rejects.toThrow(/waiting/i);
	});

	it("matches permissions to the immutable reviewer ID even if a login changes hands", async () => {
		const get = github([approval])
			.mockResolvedValueOnce(pull)
			.mockResolvedValueOnce([approval])
			.mockResolvedValueOnce({ permission: "write", user: { ...user, id: 3 } });
		await expect(checkReview(report, target, get)).rejects.toThrow(/permission/);
	});

	it("reads reviews again on rerun, even if the PR has a release label", async () => {
		const labeled = { ...pull, labels: [{ name: "release" }], body: approval.body };
		const get = github([approval])
			.mockResolvedValueOnce(labeled)
			.mockResolvedValueOnce([])
			.mockResolvedValueOnce(labeled);
		await expect(checkReview(report, target, get)).rejects.toThrow(/waiting/i);
		await checkReview(report, target, get);
	});

	it("propagates permission lookup failures", async () => {
		const get = github([approval])
			.mockResolvedValueOnce(pull)
			.mockResolvedValueOnce([approval])
			.mockRejectedValueOnce(new Error("403"));
		await expect(checkReview(report, target, get)).rejects.toThrow("403");
	});
});
