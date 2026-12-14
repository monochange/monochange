import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import {
	getCandidatePackages,
	isExecutable,
	prepareBinary,
	resolveBinary,
	verifyExecutableBinary,
} from "./platform.ts";

export interface PostinstallOptions {
	arch?: string;
	binDir?: string;
	env?: NodeJS.ProcessEnv;
	platform?: NodeJS.Platform;
	resolveFromUrl?: string;
	targetName?: string;
}

export type PostinstallResult =
	| { status: "linked" | "copied"; binaryPath: string; targetPath: string }
	| { status: "skipped"; reason: string };

function usesNodeShimPackageManager(userAgent: string): boolean {
	return /\b(?:pnpm|yarn)\//iu.test(userAgent);
}

function hasGeneratedBinShim(binDir: string): boolean {
	const packageRoot = path.dirname(binDir);
	const candidateShims = [
		path.resolve(packageRoot, "../../.bin/monochange"),
		path.resolve(packageRoot, "../.bin/monochange"),
	];

	for (const shimPath of candidateShims) {
		try {
			const stats = fs.lstatSync(shimPath);
			if (stats.isFile() && !stats.isSymbolicLink()) {
				return true;
			}
		} catch {
			// Ignore missing .bin paths.
		}
	}

	return false;
}

/**
 * On POSIX installs that symlink `node_modules/.bin/monochange` directly to
 * `bin/monochange.js` (e.g. npm and bun), atomically replace `bin/monochange.js`
 * with the verified native binary so every invocation skips Node.js startup.
 *
 * Always leaves the JavaScript launcher intact on Windows, pnpm/yarn cmd-shim
 * installs, read-only directories, or when verification fails.
 */
export function optimizeInstalledBinary(options: PostinstallOptions = {}): PostinstallResult {
	const platform = options.platform ?? process.platform;
	const arch = options.arch ?? process.arch;
	const env = options.env ?? process.env;

	if (platform === "win32") {
		return { status: "skipped", reason: "windows uses node shims" };
	}

	if (env.MONOCHANGE_SKIP_POSTINSTALL === "1" || env.MONOCHANGE_SKIP_POSTINSTALL === "true") {
		return { status: "skipped", reason: "disabled by MONOCHANGE_SKIP_POSTINSTALL" };
	}

	if (usesNodeShimPackageManager(env.npm_config_user_agent ?? "")) {
		return { status: "skipped", reason: "package manager invokes bin scripts with node" };
	}

	const binDir = options.binDir ?? path.dirname(fileURLToPath(import.meta.url));
	const targetPath = path.join(binDir, options.targetName ?? "monochange.js");
	const resolveFromUrl = options.resolveFromUrl ?? pathToFileURL(targetPath).href;

	if (hasGeneratedBinShim(binDir)) {
		return { status: "skipped", reason: "detected non-symlink .bin shim" };
	}

	const candidates = getCandidatePackages(platform, arch);
	if (candidates.length === 0) {
		return { status: "skipped", reason: `no platform packages for ${platform}/${arch}` };
	}

	for (const pkgName of candidates) {
		const binaryPath = resolveBinary(pkgName, resolveFromUrl, platform);
		if (!binaryPath) {
			continue;
		}

		const prepared = prepareBinary(binaryPath, platform);
		let verified = false;
		try {
			verified = verifyExecutableBinary(prepared.binaryPath);
		} finally {
			prepared.cleanup();
		}

		if (!verified) {
			continue;
		}

		const tempPath = path.join(binDir, `.monochange.tmp.${process.pid}.${Date.now()}`);
		try {
			let mode: "linked" | "copied" = "linked";
			if (isExecutable(binaryPath)) {
				try {
					fs.linkSync(binaryPath, tempPath);
				} catch {
					mode = "copied";
					fs.copyFileSync(binaryPath, tempPath);
					fs.chmodSync(tempPath, 0o755);
				}
			} else {
				mode = "copied";
				fs.copyFileSync(binaryPath, tempPath);
				fs.chmodSync(tempPath, 0o755);
			}

			fs.renameSync(tempPath, targetPath);

			return { status: mode, binaryPath, targetPath };
		} catch {
			try {
				fs.rmSync(tempPath, { force: true });
			} catch {
				// Ignore temporary cleanup failures.
			}

			return { status: "skipped", reason: "failed to atomically replace launcher" };
		}
	}

	return { status: "skipped", reason: "no verified native binary found" };
}

if (
	process.argv[1] &&
	path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))
) {
	try {
		optimizeInstalledBinary();
	} catch {
		// Never fail package installation; fall back to the JS launcher.
	}
}
