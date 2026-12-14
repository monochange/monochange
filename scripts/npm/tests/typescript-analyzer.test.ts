import { spawn, spawnSync } from "node:child_process";
import { performance } from "node:perf_hooks";
import readline from "node:readline";
import { describe, expect, it } from "vitest";

const analyzerScript = "crates/monochange_npm/src/typescript_analyzer.mjs";

function buildMultiFileRequest(fileCount: number) {
	const filesBefore = [
		{
			path: "package.json",
			contents: JSON.stringify({
				name: "bench-pkg",
				version: "1.0.0",
				types: "./dist/index.d.ts",
			}),
		},
		{
			path: "tsconfig.json",
			contents: JSON.stringify({
				compilerOptions: {
					target: "ES2022",
					module: "NodeNext",
					moduleResolution: "NodeNext",
					strict: true,
					outDir: "dist",
					rootDir: "src",
					declaration: true,
					types: [],
				},
				include: ["src/**/*.ts"],
			}),
		},
	];
	const exportsList: string[] = [];

	for (let i = 0; i < fileCount; i += 1) {
		const dir = `src/mod${Math.floor(i / 10)}`;
		filesBefore.push({
			path: `${dir}/f${i}.ts`,
			contents: `export interface Item${i} { id: number; name: string; }\nexport function fn${i}(x: Item${i}): number { return x.id; }\n`,
		});
		exportsList.push(
			`export { fn${i}, type Item${i} } from "./mod${Math.floor(i / 10)}/f${i}.js";`,
		);
	}

	filesBefore.push({ path: "src/index.ts", contents: `${exportsList.join("\n")}\n` });
	const filesAfter = filesBefore.map((file) =>
		file.path === "src/mod0/f0.ts"
			? {
					...file,
					contents:
						"export interface Item0 { id: number; name: string; extra?: boolean; }\nexport function fn0(x: Item0): number { return x.id; }\n",
				}
			: file,
	);

	return JSON.stringify({
		repoRoot: process.cwd(),
		packageRoot: "virtual-bench-pkg",
		packageName: "bench-pkg",
		before: { label: "before", files: filesBefore },
		after: { label: "after", files: filesAfter },
	});
}

describe("typescript_analyzer.mjs worker and virtual directory performance", () => {
	it("produces identical results in single-shot and --worker modes with warm worker speedup", async () => {
		const request = buildMultiFileRequest(80);
		const single = spawnSync("node", [analyzerScript], {
			input: request,
			encoding: "utf8",
			maxBuffer: 16 * 1024 * 1024,
		});
		expect(single.status, single.stderr).toBe(0);
		const singleParsed = JSON.parse(single.stdout);
		expect(singleParsed.fallback).toBe(false);
		expect(singleParsed.changes).toHaveLength(1);
		expect(singleParsed.changes[0].itemPath).toBe(".#Item0");

		const child = spawn("node", [analyzerScript, "--worker"], {
			stdio: ["pipe", "pipe", "pipe"],
		});
		const lines = readline.createInterface({ input: child.stdout });
		const iterator = lines[Symbol.asyncIterator]();

		try {
			child.stdin.write(`${request}\n`);
			const first = await iterator.next();
			expect(first.done).toBe(false);
			expect(JSON.parse(first.value)).toEqual(singleParsed);

			const t0 = performance.now();
			child.stdin.write(`${request}\n`);
			const second = await iterator.next();
			const warmMs = performance.now() - t0;
			expect(second.done).toBe(false);
			expect(JSON.parse(second.value)).toEqual(singleParsed);
			// Generous CI budget catching O(N^2) virtual directory or lib-check regressions.
			expect(warmMs).toBeLessThan(8_000);
		} finally {
			child.stdin.end();
			await new Promise<void>((resolve) => {
				child.once("close", () => resolve());
			});
		}
	}, 30_000);
});
