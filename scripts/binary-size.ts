#!/usr/bin/env node
/**
 * Binary size comparison and budget enforcement for the `monochange` CLI.
 *
 * Usage:
 *   node scripts/binary-size.ts compare \
 *     --main-bin /tmp/monochange-main \
 *     --pr-bin /tmp/monochange-pr \
 *     --output /tmp/size-comment.md
 *
 *   node scripts/binary-size.ts check \
 *     --bin target/dist/monochange \
 *     [--baseline scripts/cli-binary-size-baseline.json]
 *
 *   node scripts/binary-size.ts update \
 *     --bin target/dist/monochange \
 *     [--baseline scripts/cli-binary-size-baseline.json] \
 *     [--headroom-pct 5]
 */
import { readFileSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const KIB = 1024;
const MIB = KIB * 1024;
const DEFAULT_BASELINE_PATH = "scripts/cli-binary-size-baseline.json";

export interface BinarySizeBaseline {
	target: string;
	profile: string;
	baselineBytes: number;
	maxBytes: number;
}

export interface BinarySizeCheckResult {
	actualBytes: number;
	baselineBytes: number;
	maxBytes: number;
	deltaBytes: number;
	withinBudget: boolean;
}

function die(message: string): never {
	console.error(message);
	process.exit(1);
}

function parseOptions(args: string[], names: readonly string[]): Record<string, string> {
	const options: Record<string, string> = {};

	for (let index = 0; index < args.length; index += 1) {
		const key = args[index]!;

		if (!names.includes(key)) die(`unknown argument: ${key}`);
		const value = args[index + 1];

		if (value === undefined || value.startsWith("--")) die(`expected value for ${key}`);
		options[key.replace(/^--/, "").replace(/-([a-z])/g, (_, c: string) => c.toUpperCase())] = value;
		index += 1;
	}

	return options;
}

function fileSize(path: string): number {
	try {
		return statSync(path).size;
	} catch {
		die(`cannot stat ${path}`);
	}
}

export function formatBytes(bytes: number): string {
	if (bytes >= MIB) return `${(bytes / MIB).toFixed(2)} MiB`;

	if (bytes >= KIB) return `${(bytes / KIB).toFixed(2)} KiB`;
	return `${bytes} B`;
}

export function formatDelta(current: number, previous: number): string {
	const delta = current - previous;
	const sign = delta > 0 ? "+" : delta < 0 ? "-" : "";

	return `${sign}${formatBytes(Math.abs(delta))} (${sign}${((Math.abs(delta) / previous) * 100).toFixed(1)}%)`;
}

function emojiForDelta(current: number, previous: number): string {
	const delta = current - previous;

	if (delta < -KIB) return "📉";

	if (delta > KIB) return "📈";
	return "➡️";
}

export function evaluateBinarySizeBudget(
	actualBytes: number,
	baseline: BinarySizeBaseline,
): BinarySizeCheckResult {
	return {
		actualBytes,
		baselineBytes: baseline.baselineBytes,
		maxBytes: baseline.maxBytes,
		deltaBytes: actualBytes - baseline.baselineBytes,
		withinBudget: actualBytes <= baseline.maxBytes,
	};
}

export function renderComparisonMarkdown(mainSize: number, prSize: number): string {
	const lines = [
		"## Binary Size: main vs PR",
		"",
		"| Binary | Size | Delta |",
		"|---|---|---|",
		`| main | ${formatBytes(mainSize)} | — |`,
	];

	const delta = prSize - mainSize;
	const emoji = emojiForDelta(prSize, mainSize);

	if (delta > KIB) {
		lines.push(`| PR | ${formatBytes(prSize)} | ${emoji} ${formatDelta(prSize, mainSize)} |`);
		lines.push("");
		lines.push(
			`> ⚠️ **This PR increases the binary size by ${formatBytes(delta)} (${((delta / mainSize) * 100).toFixed(1)}%).** Consider whether new dependencies or features can be feature-gated or replaced with lighter alternatives.`,
		);
	} else if (delta < -KIB) {
		lines.push(`| PR | ${formatBytes(prSize)} | ${emoji} ${formatDelta(prSize, mainSize)} |`);
		lines.push("");
		lines.push(
			`> ✅ **This PR reduces the binary size by ${formatBytes(Math.abs(delta))} (${((Math.abs(delta) / mainSize) * 100).toFixed(1)}%).** Nice work!`,
		);
	} else {
		lines.push(`| PR | ${formatBytes(prSize)} | ${emoji} ${formatDelta(prSize, mainSize)} |`);
		lines.push("");
		lines.push("> No meaningful change in binary size.");
	}

	return `${lines.join("\n")}\n`;
}

function compareMode(args: string[]) {
	const o = parseOptions(args, ["--main-bin", "--main-size-bytes", "--pr-bin", "--output"]);

	if (!o.prBin || !o.output) {
		die("compare requires --pr-bin and --output");
	}

	if (!o.mainBin && !o.mainSizeBytes) {
		die("compare requires either --main-bin or --main-size-bytes");
	}

	const prSize = fileSize(o.prBin);
	const mainSize = o.mainSizeBytes ? Number(o.mainSizeBytes) : fileSize(o.mainBin!);

	writeFileSync(o.output, renderComparisonMarkdown(mainSize, prSize));
	console.log(`Binary size comparison written to ${o.output}`);
	console.log(`  main: ${formatBytes(mainSize)}`);
	console.log(`  PR:   ${formatBytes(prSize)}`);
	console.log(`  delta: ${formatDelta(prSize, mainSize)}`);
}

function checkMode(args: string[]) {
	const o = parseOptions(args, ["--bin", "--baseline"]);
	if (!o.bin) {
		die("check requires --bin");
	}

	const baselinePath = o.baseline ?? DEFAULT_BASELINE_PATH;
	const baseline = JSON.parse(readFileSync(baselinePath, "utf8")) as BinarySizeBaseline;
	const actualBytes = fileSize(o.bin);
	const result = evaluateBinarySizeBudget(actualBytes, baseline);

	console.log(`CLI binary size (${baseline.profile} / ${baseline.target}):`);
	console.log(`  baseline: ${formatBytes(result.baselineBytes)} (${result.baselineBytes} B)`);
	console.log(`  actual:   ${formatBytes(result.actualBytes)} (${result.actualBytes} B)`);
	console.log(`  budget:   ${formatBytes(result.maxBytes)} (${result.maxBytes} B)`);
	console.log(`  delta:    ${formatDelta(result.actualBytes, result.baselineBytes)}`);

	if (!result.withinBudget) {
		die(
			`CLI binary size ${formatBytes(result.actualBytes)} exceeds budget ${formatBytes(result.maxBytes)} (+${formatBytes(result.actualBytes - result.maxBytes)})`,
		);
	}
}

function updateMode(args: string[]) {
	const o = parseOptions(args, ["--bin", "--baseline", "--headroom-pct", "--target", "--profile"]);
	if (!o.bin) {
		die("update requires --bin");
	}

	const baselinePath = o.baseline ?? DEFAULT_BASELINE_PATH;
	const headroomPct = Number(o.headroomPct ?? "5");
	if (!Number.isFinite(headroomPct) || headroomPct < 0) {
		die(`invalid --headroom-pct: ${o.headroomPct}`);
	}

	const actualBytes = fileSize(o.bin);
	const baseline: BinarySizeBaseline = {
		target: o.target ?? "x86_64-unknown-linux-gnu",
		profile: o.profile ?? "dist",
		baselineBytes: actualBytes,
		maxBytes: Math.ceil(actualBytes * (1 + headroomPct / 100)),
	};
	writeFileSync(baselinePath, `${JSON.stringify(baseline, null, "\t")}\n`);
	console.log(
		`Updated ${baselinePath}: baseline=${formatBytes(baseline.baselineBytes)}, max=${formatBytes(baseline.maxBytes)}`,
	);
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
	const [mode, ...args] = process.argv.slice(2);
	try {
		if (mode === "compare") compareMode(args);
		else if (mode === "check") checkMode(args);
		else if (mode === "update") updateMode(args);
		else die(`usage: ${process.argv[1]} <compare|check|update> [args...]`);
	} catch (error) {
		console.error(error instanceof Error ? error.message : String(error));
		process.exit(1);
	}
}
