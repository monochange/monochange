import { createHash } from "node:crypto";
import { copyFile, mkdtemp, mkdir, readFile, rm, stat, symlink } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { describe, expect, it, vi } from "vitest";
import {
	allowedPath,
	collectChanges,
	safePath,
	runOnce,
	exportRepository,
	exportRepositoryDigests,
	readAgentFiles,
	writeAgentFiles,
	validateConfig,
} from "../../../packages/monochange__feedback-worker/src/worker.ts";

describe("connected worker boundaries", () => {
	it.each([
		"../secret",
		"/etc/passwd",
		"src/../../secret",
		".env",
		".git/config",
		".github/workflows/ci.yml",
		"C:\\secret",
		"src/private.pem",
	])("rejects %s", (path) => {
		expect(safePath(path)).toBe(false);
	});
	it("directory scopes require a path boundary", () => {
		expect(allowedPath("src/main.js", ["src/**"])).toBe(true);
		expect(allowedPath("src-other/main.js", ["src/**"])).toBe(false);
	});
	it("collects only approved regular text changes and rejects symlinks", async () => {
		const root = await mkdtemp(join(tmpdir(), "monochange-worker-test-"));
		const fixtures = resolve("fixtures/tests/feedback-widget/worker");
		try {
			await mkdir(join(root, "src"));
			const original = await readFile(join(fixtures, "before/main.js"));
			await copyFile(join(fixtures, "after/main.js"), join(root, "src/main.js"));
			const changes = await collectChanges(
				root,
				new Map([["src/main.js", { content: original, executable: false }]]),
				["src/**"],
			);
			expect(changes).toEqual([
				{
					path: "src/main.js",
					executable: false,
					content: await readFile(join(fixtures, "after/main.js"), "utf8"),
				},
			]);
			await symlink(join(fixtures, "before/main.js"), join(root, "src/link.js"));
			await expect(collectChanges(root, new Map(), ["src/**"])).rejects.toThrow("symlink");
		} finally {
			await rm(root, { recursive: true, force: true });
		}
	});
	it("does not accept remote repositories or arbitrary command strings", () => {
		expect(() =>
			validateConfig({
				endpoint: "https://feedback.example",
				project: 1,
				repositories: { "acme/web": "https://example.com/repo" },
				model: {
					endpoint: "https://model.example/completions",
					name: "test",
					keyEnvironment: "MODEL_KEY",
				},
				container: { engine: "docker", image: "local-test", checks: [["node", "--test"]] },
			}),
		).toThrow("absolute paths");
	});
});

it("exports pinned Git blobs without credentials or secret files and preserves executable metadata", async () => {
	const repository = await mkdtemp(join(tmpdir(), "monochange-worker-git-"));
	const destination = await mkdtemp(join(tmpdir(), "monochange-worker-export-"));
	const content = await readFile(resolve("fixtures/tests/feedback-widget/worker/before/main.js"));
	const git = (args: string[], input?: Buffer | string) =>
		execFileSync("git", ["-C", repository, ...args], { input, encoding: "utf8" }).trim();
	try {
		git(["init", "--quiet"]);
		const blob = git(["hash-object", "-w", "--stdin"], content);
		// A tree is enough to exercise the export protocol; this fixture creates no commits.
		const tree = git(["mktree"], `100755 blob ${blob}\tmain.js\n100644 blob ${blob}\t.env\n`);
		const baseline = await exportRepository(repository, tree, destination);
		expect([...baseline.keys()]).toEqual(["main.js"]);
		expect(baseline.get("main.js")).toEqual({ content, executable: true });
		expect(await readAgentFiles(destination, ["main.js"])).toEqual([
			{ path: "main.js", content: content.toString("utf8") },
		]);
		const next = await readFile(
			resolve("fixtures/tests/feedback-widget/worker/after/main.js"),
			"utf8",
		);
		await writeAgentFiles(destination, ["main.js"], [{ path: "main.js", content: next }]);
		expect((await collectChanges(destination, baseline, ["main.js"]))[0].executable).toBe(true);
		await expect(
			writeAgentFiles(destination, ["main.js"], [{ path: "other.js", content: next }]),
		).rejects.toThrow("approved plan");
	} finally {
		await rm(repository, { recursive: true, force: true });
		await rm(destination, { recursive: true, force: true });
	}
});

it("streams multi-chunk and empty Git blobs into digests without buffering the full repository", async () => {
	const repository = await mkdtemp(join(tmpdir(), "monochange-worker-stream-git-"));
	const destination = await mkdtemp(join(tmpdir(), "monochange-worker-stream-export-"));
	const git = (args: string[], input?: Buffer | string) =>
		execFileSync("git", ["-C", repository, ...args], { input, encoding: "utf8" }).trim();
	try {
		git(["init", "--quiet"]);
		const emptyBlob = git(["hash-object", "-w", "--stdin"], Buffer.alloc(0));
		const largeContent = Buffer.alloc(192 * 1024, "x");
		const largeBlob = git(["hash-object", "-w", "--stdin"], largeContent);
		const smallContent = Buffer.from("export const ok = true;\n");
		const smallBlob = git(["hash-object", "-w", "--stdin"], smallContent);

		const nestedTreeEntries: string[] = [];
		for (let i = 0; i < 60; i += 1) {
			nestedTreeEntries.push(`100644 blob ${smallBlob}\tfile-${i}.ts`);
		}
		const subTree = git(["mktree"], `${nestedTreeEntries.join("\n")}\n`);
		const rootTree = git(
			["mktree"],
			[
				`100644 blob ${emptyBlob}\tempty.txt`,
				`100755 blob ${largeBlob}\tlarge.bin`,
				`040000 tree ${subTree}\tsrc`,
			].join("\n") + "\n",
		);

		const digests = await exportRepositoryDigests(repository, rootTree, destination);
		expect(digests.size).toBe(62);
		expect(digests.get("empty.txt")).toEqual({
			sha256: createHash("sha256").update(Buffer.alloc(0)).digest("hex"),
			size: 0,
			executable: false,
		});
		expect(digests.get("large.bin")).toEqual({
			sha256: createHash("sha256").update(largeContent).digest("hex"),
			size: largeContent.length,
			executable: true,
		});
		expect((await readFile(join(destination, "large.bin"))).equals(largeContent)).toBe(true);
		expect((await readFile(join(destination, "empty.txt"))).length).toBe(0);
		expect((await readFile(join(destination, "src/file-59.ts"))).equals(smallContent)).toBe(true);
		if (process.platform !== "win32") {
			expect((await stat(join(destination, "large.bin"))).mode & 0o111).toBe(0o111);
		}
	} finally {
		await rm(repository, { recursive: true, force: true });
		await rm(destination, { recursive: true, force: true });
	}
});

it("reconciles a saved result before claiming work and preserves it when acknowledgement fails", async () => {
	const root = await mkdtemp(join(tmpdir(), "monochange-worker-reconnect-"));
	const spool = join(root, "pending.json");
	const config = {
		endpoint: "https://feedback.example",
		project: 1,
		workerToken: "test-only-worker",
	};
	try {
		await copyFile(resolve("fixtures/tests/feedback-widget/worker/pending.json"), spool);
		const original = await readFile(spool, "utf8");
		const fetcher = vi.fn(async (_url: string) => new Response("unavailable", { status: 503 }));
		vi.stubGlobal("fetch", fetcher);
		await expect(runOnce(config as any, spool)).rejects.toThrow("503");
		expect(await readFile(spool, "utf8")).toBe(original);
		fetcher.mockImplementation(async () => Response.json({ ok: true }));
		expect(await runOnce(config as any, spool)).toBe(true);
		expect(fetcher).toHaveBeenCalledTimes(2);
		expect(
			fetcher.mock.calls.every(
				([url]) => url === "https://feedback.example/api/feedback_worker_result?project=1",
			),
		).toBe(true);
		const [, init] = fetcher.mock.calls[1] as unknown as [string, RequestInit];
		expect(JSON.parse(init.body as string)).toMatchObject({
			project: 1,
			id: "job-1",
			input: JSON.parse(original).result,
		});
		await expect(readFile(spool)).rejects.toThrow();
	} finally {
		vi.unstubAllGlobals();
		await rm(root, { recursive: true, force: true });
	}
});

it("claims over RPC and keeps an RPC failure that carries a code", async () => {
	const config = {
		endpoint: "https://rpc.feedback.example",
		project: 2,
		workerToken: "test-only-worker",
	};
	const fetcher = vi.fn(async (_url: string, _init: RequestInit) => Response.json({ job: null }));
	vi.stubGlobal("fetch", fetcher);
	try {
		expect(await runOnce(config as any)).toBe(false);
		expect(fetcher.mock.calls[0][0]).toBe(
			"https://rpc.feedback.example/api/feedback_worker_claim?project=2",
		);
		expect(JSON.parse(fetcher.mock.calls[0][1].body as string)).toEqual({ project: 2 });

		fetcher.mockImplementation(async () =>
			Response.json({ status: 404, code: "not_found", message: "No project" }, { status: 404 }),
		);
		await expect(runOnce(config as any)).rejects.toThrow("404");
		expect(fetcher).toHaveBeenCalledTimes(2);
	} finally {
		vi.unstubAllGlobals();
	}
});

it("falls back to the REST routes on a site that predates the RPC operations", async () => {
	const config = {
		endpoint: "https://legacy.feedback.example/",
		project: 3,
		workerToken: "test-only-worker",
	};
	const fetcher = vi.fn(async (url: string, _init: RequestInit) =>
		url.includes("/api/feedback_worker_")
			? new Response("<html>Not found</html>", { status: 404 })
			: Response.json({ job: null }),
	);
	vi.stubGlobal("fetch", fetcher);
	try {
		expect(await runOnce(config as any)).toBe(false);
		expect(await runOnce(config as any)).toBe(false);
		expect(fetcher.mock.calls.map(([url]) => url)).toEqual([
			"https://legacy.feedback.example/api/feedback_worker_claim?project=3",
			"https://legacy.feedback.example/api/v1/feedback/3/workers/claim",
			"https://legacy.feedback.example/api/v1/feedback/3/workers/claim",
		]);
		expect(JSON.parse(fetcher.mock.calls[1][1].body as string)).toEqual({});

		fetcher.mockImplementation(async () => Response.json({ error: "missing" }, { status: 404 }));
		const other = { ...config, endpoint: "https://json404.feedback.example" };
		await expect(runOnce(other as any)).rejects.toThrow("404");
		expect(fetcher.mock.calls.at(-1)![0]).toBe(
			"https://json404.feedback.example/api/v1/feedback/3/workers/claim",
		);
	} finally {
		vi.unstubAllGlobals();
	}
});
