#!/usr/bin/env node

import { spawnSync, type SpawnSyncReturns } from "node:child_process";

import {
	getCandidatePackages,
	prepareBinary,
	resolveBinary,
	shouldTryNextPackage,
} from "./platform.ts";

function forwardOutput(result: SpawnSyncReturns<string | Buffer>) {
	if (result.stdout) {
		process.stdout.write(result.stdout);
	}

	if (result.stderr) {
		process.stderr.write(result.stderr);
	}
}

function main() {
	const candidates = getCandidatePackages();

	if (candidates.length === 0) {
		console.error(
			`monochange does not currently publish npm binaries for ${process.platform}/${process.arch}. ` +
				"Install from GitHub releases or with `cargo install monochange` instead.",
		);
		process.exit(1);
	}

	const resolvedCandidates: { binaryPath: string; pkgName: string }[] = [];

	for (const pkgName of candidates) {
		const binaryPath = resolveBinary(pkgName, import.meta.url);

		if (binaryPath) {
			resolvedCandidates.push({ binaryPath, pkgName });
		}
	}

	const failures: string[] = [];

	for (let index = 0; index < resolvedCandidates.length; index += 1) {
		const { binaryPath, pkgName } = resolvedCandidates[index]!;
		const isLast = index === resolvedCandidates.length - 1;
		const prepared = prepareBinary(binaryPath);
		const result = spawnSync(prepared.binaryPath, process.argv.slice(2), {
			encoding: isLast ? undefined : "utf8",
			stdio: isLast ? "inherit" : ["inherit", "pipe", "pipe"],
			windowsHide: false,
		});
		prepared.cleanup();

		if (!isLast && shouldTryNextPackage(result)) {
			const stderrDetail = typeof result.stderr === "string" ? result.stderr.trim() : "";
			const detail = result.error?.message ?? (stderrDetail || "failed to launch");
			failures.push(`${pkgName}: ${detail}`);
			continue;
		}

		if (isLast && result.error) {
			failures.push(`${pkgName}: ${result.error.message}`);
			continue;
		}

		if (!isLast) {
			forwardOutput(result);
		}

		process.exit(result.status ?? 0);
	}

	console.error("Unable to find a compatible monochange binary in the installed npm packages.");
	console.error(`Tried: ${candidates.join(", ")}`);

	if (failures.length > 0) {
		console.error(failures.join("\n"));
	}

	console.error(
		"Reinstall with `npm install -g @monochange/cli`, download a binary from GitHub releases, or use `cargo install monochange`.",
	);
	process.exit(1);
}

main();
