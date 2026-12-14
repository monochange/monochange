import { spawnSync, type SpawnSyncReturns } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";

export const PLATFORM_PACKAGES: Record<string, Record<string, readonly string[]>> = {
	darwin: {
		arm64: ["@monochange/cli-darwin-arm64"],
		x64: ["@monochange/cli-darwin-x64"],
	},
	linux: {
		arm64: ["@monochange/cli-linux-arm64-gnu", "@monochange/cli-linux-arm64-musl"],
		x64: ["@monochange/cli-linux-x64-gnu", "@monochange/cli-linux-x64-musl"],
	},
	win32: {
		arm64: ["@monochange/cli-win32-arm64-msvc"],
		x64: ["@monochange/cli-win32-x64-msvc"],
	},
};

export function getCandidatePackages(
	platform: NodeJS.Platform = process.platform,
	arch: string = process.arch,
): readonly string[] {
	return PLATFORM_PACKAGES[platform]?.[arch] ?? [];
}

export function resolveBinary(
	pkgName: string,
	fromUrl: string,
	platform: NodeJS.Platform = process.platform,
): string | null {
	const localRequire = createRequire(fromUrl);

	try {
		const packageJsonPath = localRequire.resolve(`${pkgName}/package.json`);
		const packageDir = path.dirname(packageJsonPath);
		const binaryName = platform === "win32" ? "monochange.exe" : "monochange";
		const binaryPath = path.join(packageDir, "bin", binaryName);

		if (fs.existsSync(binaryPath)) {
			return binaryPath;
		}
	} catch {
		// Ignore missing optional dependencies and continue trying candidates.
	}

	return null;
}

export function isExecutable(filePath: string): boolean {
	try {
		fs.accessSync(filePath, fs.constants.X_OK);

		return true;
	} catch {
		return false;
	}
}

export interface PreparedBinary {
	binaryPath: string;
	cleanup: () => void;
}

// A platform package whose binary lost its executable bit (as every
// @monochange/cli 0.20.0 platform package did) would otherwise fail with
// EACCES. Restore the bit in place, or run a private executable copy when the
// install directory belongs to another user.
export function prepareBinary(
	binaryPath: string,
	platform: NodeJS.Platform = process.platform,
): PreparedBinary {
	if (platform === "win32" || isExecutable(binaryPath)) {
		return { binaryPath, cleanup() {} };
	}

	try {
		fs.chmodSync(binaryPath, 0o755);

		return { binaryPath, cleanup() {} };
	} catch {
		// The install directory is read-only for this user.
	}

	const copyDir = fs.mkdtempSync(path.join(os.tmpdir(), "monochange-"));
	const copyPath = path.join(copyDir, path.basename(binaryPath));
	fs.copyFileSync(binaryPath, copyPath);
	fs.chmodSync(copyPath, 0o755);

	return {
		binaryPath: copyPath,
		cleanup() {
			fs.rmSync(copyDir, { recursive: true, force: true });
		},
	};
}

export function shouldTryNextPackage(result: SpawnSyncReturns<string | Buffer>): boolean {
	if (result.error) {
		return true;
	}

	if (result.status !== 127) {
		return false;
	}

	const stderr = typeof result.stderr === "string" ? result.stderr : "";

	return /not found|no such file or directory|exec format error/iu.test(stderr);
}

export function verifyExecutableBinary(binaryPath: string): boolean {
	const result = spawnSync(binaryPath, ["--version"], {
		stdio: "ignore",
		timeout: 5_000,
		windowsHide: true,
	});

	return !result.error && result.status === 0;
}
