#!/usr/bin/env node
// Benchmarks core monochange CLI commands against this repository (or another
// workspace) without requiring hyperfine, compares against an optional baseline
// binary, and enforces per-command runtime budgets from
// `scripts/cli-repo-budgets.json`.
//
// Usage:
//   node scripts/benchmark-repo-cli.ts run --bin target/release/monochange \
//     [--baseline-bin /tmp/monochange-main] [--cwd .] [--runs 5] [--warmup 1] \
//     [--budgets scripts/cli-repo-budgets.json] [--output report.md] [--json report.json]
//   node scripts/benchmark-repo-cli.ts check --bin target/release/monochange \
//     [--cwd .] [--runs 5] [--warmup 1] [--budgets scripts/cli-repo-budgets.json]
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { performance } from "node:perf_hooks";
import process from "node:process";
import { fileURLToPath, pathToFileURL } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(scriptDir, "..");
const defaultBudgetsPath = join(scriptDir, "cli-repo-budgets.json");
const preparedReleaseCacheRelPath = ".monochange/local/prepared-release-cache.json";

export type RepoCliCommand = {
	id: string;
	label: string;
	args: string[];
	cacheMode?: "none" | "clear-each" | "warm-once";
	allowExitCodes?: number[];
};

export type CommandMeasurement = {
	id: string;
	label: string;
	runsMs: number[];
	minMs: number;
	medianMs: number;
	meanMs: number;
};

export type BudgetConfig = {
	commands: Record<string, { maxMedianMs: number; baselineMedianMs?: number }>;
};

export type BudgetFailure = {
	id: string;
	label: string;
	medianMs: number;
	maxMedianMs: number;
};

export const REPO_CLI_COMMANDS: RepoCliCommand[] = [
	{
		id: "version",
		label: "monochange --version",
		args: ["--version"],
	},
	{
		id: "format-check",
		label: "monochange format --check",
		args: ["format", "--check"],
	},
	{
		id: "step-validate",
		label: "monochange step validate",
		args: ["step", "validate"],
	},
	{
		id: "step-discover",
		label: "monochange step discover --format json",
		args: ["step", "discover", "--format", "json"],
	},
	{
		id: "check",
		label: "monochange check",
		args: ["check"],
		allowExitCodes: [0, 1],
	},
	{
		id: "versions",
		label: "monochange versions --format json",
		args: ["versions", "--format", "json"],
	},
	{
		id: "change-dry-run",
		label: "monochange run change --dry-run",
		args: [
			"run",
			"change",
			"--package",
			"monochange",
			"--bump",
			"patch",
			"--reason",
			"benchmark",
			"--dry-run",
		],
	},
	{
		id: "prepare-release-uncached",
		label: "monochange step prepare-release --dry-run (uncached)",
		args: ["step", "prepare-release", "--dry-run", "--format", "json"],
		cacheMode: "clear-each",
	},
	{
		id: "prepare-release-cached",
		label: "monochange step prepare-release --dry-run (cached)",
		args: ["step", "prepare-release", "--dry-run", "--format", "json"],
		cacheMode: "warm-once",
	},
];

export function computeMedian(values: number[]): number {
	if (values.length === 0) return 0;
	const sorted = [...values].toSorted((left, right) => left - right);
	const middle = Math.floor(sorted.length / 2);
	if (sorted.length % 2 === 1) {
		return sorted[middle] ?? 0;
	}
	return ((sorted[middle - 1] ?? 0) + (sorted[middle] ?? 0)) / 2;
}

export function computeMean(values: number[]): number {
	if (values.length === 0) return 0;
	let total = 0;
	for (const value of values) {
		total += value;
	}
	return total / values.length;
}

export function evaluateBudgets(
	measurements: CommandMeasurement[],
	budgets: BudgetConfig,
): BudgetFailure[] {
	const failures: BudgetFailure[] = [];

	for (const measurement of measurements) {
		const budget = budgets.commands[measurement.id];
		if (!budget) continue;
		if (measurement.medianMs > budget.maxMedianMs) {
			failures.push({
				id: measurement.id,
				label: measurement.label,
				medianMs: measurement.medianMs,
				maxMedianMs: budget.maxMedianMs,
			});
		}
	}

	return failures;
}

export function renderMarkdownReport(
	measurements: CommandMeasurement[],
	baselineMeasurements: CommandMeasurement[] | null,
	budgets: BudgetConfig | null,
	failures: BudgetFailure[],
): string {
	const baselineById = new Map<string, CommandMeasurement>();
	for (const item of baselineMeasurements ?? []) {
		baselineById.set(item.id, item);
	}

	const header = baselineMeasurements
		? "| Command | Baseline median | Current median | Speedup | Budget | Status |"
		: "| Command | Min | Median | Mean | Budget | Status |";
	const divider = baselineMeasurements
		? "| --- | ---: | ---: | ---: | ---: | --- |"
		: "| --- | ---: | ---: | ---: | ---: | --- |";

	const lines = [header, divider];
	const failedIds = new Set(failures.map((failure) => failure.id));

	for (const measurement of measurements) {
		const budget = budgets?.commands[measurement.id];
		const budgetCell = budget ? `${budget.maxMedianMs.toFixed(0)} ms` : "—";
		const statusCell = failedIds.has(measurement.id)
			? "over budget"
			: budget
				? "within budget"
				: "unbudgeted";

		if (baselineMeasurements) {
			const baseline = baselineById.get(measurement.id);
			const baselineCell = baseline ? `${baseline.medianMs.toFixed(1)} ms` : "—";
			const speedupCell =
				baseline && measurement.medianMs > 0
					? `${(baseline.medianMs / measurement.medianMs).toFixed(2)}x`
					: "—";
			lines.push(
				`| \`${measurement.label}\` | ${baselineCell} | ${measurement.medianMs.toFixed(1)} ms | ${speedupCell} | ${budgetCell} | ${statusCell} |`,
			);
		} else {
			lines.push(
				`| \`${measurement.label}\` | ${measurement.minMs.toFixed(1)} ms | ${measurement.medianMs.toFixed(1)} ms | ${measurement.meanMs.toFixed(1)} ms | ${budgetCell} | ${statusCell} |`,
			);
		}
	}

	return `${lines.join("\n")}\n`;
}

function clearPreparedReleaseCache(cwd: string): void {
	const cachePath = join(cwd, preparedReleaseCacheRelPath);
	if (existsSync(cachePath)) {
		rmSync(cachePath, { force: true });
	}
}

function runCommandOnce(
	bin: string,
	args: string[],
	cwd: string,
	allowExitCodes: number[] = [0],
): number {
	const started = performance.now();
	const result = spawnSync(bin, args, {
		cwd,
		stdio: ["ignore", "ignore", "pipe"],
		encoding: "utf8",
		maxBuffer: 16 * 1024 * 1024,
	});
	const elapsedMs = performance.now() - started;

	if (result.error) {
		throw new Error(`failed to execute ${bin} ${args.join(" ")}: ${result.error.message}`);
	}
	if (result.status === null || !allowExitCodes.includes(result.status)) {
		const detail = (result.stderr || `exit code ${result.status}`).trim();
		throw new Error(`${bin} ${args.join(" ")} exited with ${result.status}: ${detail}`);
	}

	return elapsedMs;
}

export function benchmarkCommands(
	bin: string,
	commands: RepoCliCommand[],
	options: { cwd: string; runs: number; warmup: number },
): CommandMeasurement[] {
	const results: CommandMeasurement[] = [];
	const cachePath = join(options.cwd, preparedReleaseCacheRelPath);
	const hadCacheBefore = existsSync(cachePath);

	try {
		for (const command of commands) {
			if (command.cacheMode === "warm-once") {
				clearPreparedReleaseCache(options.cwd);
				runCommandOnce(bin, command.args, options.cwd, command.allowExitCodes);
			}

			for (let iteration = 0; iteration < options.warmup; iteration += 1) {
				if (command.cacheMode === "clear-each") {
					clearPreparedReleaseCache(options.cwd);
				}
				runCommandOnce(bin, command.args, options.cwd, command.allowExitCodes);
			}

			const runsMs: number[] = [];
			for (let iteration = 0; iteration < options.runs; iteration += 1) {
				if (command.cacheMode === "clear-each") {
					clearPreparedReleaseCache(options.cwd);
				}
				runsMs.push(runCommandOnce(bin, command.args, options.cwd, command.allowExitCodes));
			}

			results.push({
				id: command.id,
				label: command.label,
				runsMs,
				minMs: Math.min(...runsMs),
				medianMs: computeMedian(runsMs),
				meanMs: computeMean(runsMs),
			});
		}
	} finally {
		if (!hadCacheBefore) {
			clearPreparedReleaseCache(options.cwd);
		}
	}

	return results;
}

function parseOptions(args: string[], allowed: string[]): Record<string, string> {
	const parsed: Record<string, string> = {};
	for (let index = 0; index < args.length; index += 1) {
		const flag = args[index];
		if (!flag || !allowed.includes(flag)) {
			throw new Error(`unknown argument: ${flag ?? ""}`);
		}
		const value = args[index + 1];
		if (value === undefined) {
			throw new Error(`missing value for ${flag}`);
		}
		parsed[flag.slice(2).replaceAll("-", "_")] = value;
		index += 1;
	}
	return parsed;
}

function parsePositiveInt(raw: string | undefined, fallback: number, name: string): number {
	if (raw === undefined) return fallback;
	const parsed = Number.parseInt(raw, 10);
	if (!Number.isFinite(parsed) || parsed <= 0) {
		throw new Error(`${name} must be a positive integer (got ${raw})`);
	}
	return parsed;
}

function loadBudgets(path: string | undefined): BudgetConfig | null {
	const target = path ? resolve(path) : defaultBudgetsPath;
	if (!existsSync(target)) {
		if (path) {
			throw new Error(`budgets file not found: ${target}`);
		}
		return null;
	}
	return JSON.parse(readFileSync(target, "utf8")) as BudgetConfig;
}

function main(): void {
	const [subcommand, ...rest] = process.argv.slice(2);
	if (subcommand !== "run" && subcommand !== "check") {
		console.error("usage: node scripts/benchmark-repo-cli.ts <run|check> --bin <path> [options]");
		process.exit(1);
	}

	const options = parseOptions(rest, [
		"--bin",
		"--baseline-bin",
		"--cwd",
		"--runs",
		"--warmup",
		"--budgets",
		"--output",
		"--json",
		"--only",
	]);

	const bin = options.bin ? resolve(options.bin) : join(repoRoot, "target/release/monochange");
	const baselineBin = options.baseline_bin ? resolve(options.baseline_bin) : null;
	const cwd = options.cwd ? resolve(options.cwd) : repoRoot;
	const runs = parsePositiveInt(options.runs, 5, "--runs");
	const warmup = parsePositiveInt(options.warmup, 1, "--warmup");
	const budgets = loadBudgets(options.budgets);

	let commands = REPO_CLI_COMMANDS;
	if (options.only) {
		const wanted = new Set(
			options.only
				.split(",")
				.map((entry) => entry.trim())
				.filter(Boolean),
		);
		commands = REPO_CLI_COMMANDS.filter((command) => wanted.has(command.id));
		if (commands.length === 0) {
			throw new Error(`--only matched no commands: ${options.only}`);
		}
	}

	const baselineMeasurements = baselineBin
		? benchmarkCommands(baselineBin, commands, { cwd, runs, warmup })
		: null;
	const currentMeasurements = benchmarkCommands(bin, commands, { cwd, runs, warmup });
	const failures = budgets ? evaluateBudgets(currentMeasurements, budgets) : [];
	const markdown = renderMarkdownReport(
		currentMeasurements,
		baselineMeasurements,
		budgets,
		failures,
	);

	process.stdout.write(markdown);

	if (options.output) {
		writeFileSync(resolve(options.output), markdown, "utf8");
	}
	if (options.json) {
		writeFileSync(
			resolve(options.json),
			`${JSON.stringify(
				{
					current: currentMeasurements,
					baseline: baselineMeasurements,
					failures,
				},
				null,
				"\t",
			)}\n`,
			"utf8",
		);
	}

	if (subcommand === "check" && failures.length > 0) {
		for (const failure of failures) {
			console.error(
				`CLI budget exceeded for ${failure.id}: ${failure.medianMs.toFixed(1)} ms > ${failure.maxMedianMs.toFixed(1)} ms`,
			);
		}
		process.exit(1);
	}
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
	try {
		main();
	} catch (error) {
		console.error(error instanceof Error ? error.message : String(error));
		process.exit(1);
	}
}
