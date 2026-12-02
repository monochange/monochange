import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
	cpSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	realpathSync,
	rmSync,
	statSync,
	unlinkSync,
	writeFileSync,
} from "node:fs";
import { homedir, tmpdir, userInfo } from "node:os";
import { basename, delimiter, dirname, isAbsolute, join, relative, resolve } from "node:path";
import process from "node:process";

import {
	EVAL_PROVIDERS,
	type CiDecideReport,
	type EvalProvider,
	type RigorLevel,
} from "./types.ts";

export const HARNESS_ROOT = resolve(import.meta.dirname, "..");
export const REPO_ROOT = resolve(HARNESS_ROOT, "..", "..");
export const FIXTURE_DIR = join(HARNESS_ROOT, "fixtures", "workspace");
export const SCENARIO_DIR = join(HARNESS_ROOT, "scenarios");
export const DEFAULT_EVAL_PROVIDER: EvalProvider = "opencode-go";
export const DEFAULT_OPENCODE_GO_MODEL = "deepseek-v4.1-flash";
export const DEFAULT_OPENCODE_GO_URL =
	"https://opencode.ai/inference/go/openai/v1/chat/completions";
export const DEFAULT_OPENROUTER_URL = "https://openrouter.ai/api/v1/chat/completions";
export const DEFAULT_OPENCODE_GO_API_KEY_ENV = "OPENCODE_API_KEY";
export const DEFAULT_OPENROUTER_API_KEY_ENV = "OPENROUTER_API_KEY";
export const DEFAULT_API_KEY_ENV = DEFAULT_OPENCODE_GO_API_KEY_ENV;
/** Matches every DeepSeek Pro model id variant case-insensitively while allowing Flash models. */
export const BANNED_MODEL_PATTERN = /deepseek.*(?:^|[^a-z])pro(?:$|[^a-z0-9])/i;

/**
 * Timeout budget for proxied CLI evaluations.
 *
 * The three limits must remain strictly ordered:
 *   DEFAULT_CLI_REQUEST_TIMEOUT_MS < DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS < DEFAULT_CLI_KILL_TIMEOUT_MS
 *
 * - `DEFAULT_CLI_REQUEST_TIMEOUT_MS` mirrors `monochange`'s internal HTTP `REQUEST_TIMEOUT` (60 s).
 * - `DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS` sits above the CLI request timeout (75 s) so the proxy can
 *   still capture late upstream responses (including late 401/402/403/429 errors) after the CLI
 *   times out.
 * - `DEFAULT_CLI_KILL_TIMEOUT_MS` sits above the proxy upstream timeout (90 s) so the harness only
 *   kills a genuinely hung CLI subprocess, never one still waiting on the proxy.
 */
export const DEFAULT_CLI_REQUEST_TIMEOUT_MS = 60_000;
export const DEFAULT_PROXY_UPSTREAM_TIMEOUT_MS = 75_000;
export const DEFAULT_CLI_KILL_TIMEOUT_MS = 90_000;

export function validateEvalProvider(raw: string): EvalProvider {
	if ((EVAL_PROVIDERS as readonly string[]).includes(raw)) {
		return raw as EvalProvider;
	}

	throw new Error(
		`Invalid --provider value "${raw}": expected one of ${EVAL_PROVIDERS.join(", ")}`,
	);
}

export function assertModelAllowed(model: string): void {
	if (BANNED_MODEL_PATTERN.test(model)) {
		throw new Error(
			`Refused banned model "${model}": DeepSeek Pro models are prohibited on every provider.`,
		);
	}
}

export function resolveProviderAndModel(
	provider: EvalProvider,
	model?: string,
): { provider: EvalProvider; model: string } {
	const trimmed = model?.trim() ?? "";

	if (provider === "openrouter") {
		if (trimmed.length === 0) {
			throw new Error("--model <id> is required when --provider is openrouter");
		}
		assertModelAllowed(trimmed);
		return { provider, model: trimmed };
	}

	const resolvedModel = trimmed.length > 0 ? trimmed : DEFAULT_OPENCODE_GO_MODEL;
	assertModelAllowed(resolvedModel);

	return { provider, model: resolvedModel };
}

export function defaultApiKeyEnvForProvider(provider: EvalProvider): string {
	return provider === "openrouter"
		? DEFAULT_OPENROUTER_API_KEY_ENV
		: DEFAULT_OPENCODE_GO_API_KEY_ENV;
}

export function cliApiKeyEnvForProvider(provider: EvalProvider): string {
	return provider === "openrouter" ? "OPENROUTER_API_KEY" : "OPENCODE_GO_API_KEY";
}

export function defaultUpstreamUrlForProvider(provider: EvalProvider): string {
	return provider === "openrouter" ? DEFAULT_OPENROUTER_URL : DEFAULT_OPENCODE_GO_URL;
}

const API_KEY_ENV_PATTERN = /^[A-Z][A-Z0-9_]*$/;

const ALLOWED_INHERITED_ENV_VARS = [
	"PATH",
	"HOME",
	"TMPDIR",
	"USER",
	"LANG",
	"LC_ALL",
	"CARGO_HOME",
	"RUSTUP_HOME",
	"SSL_CERT_FILE",
	"NIX_SSL_CERT_FILE",
] as const;

export function validateApiKeyEnvName(name: string): string {
	if (!API_KEY_ENV_PATTERN.test(name)) {
		throw new Error(
			`Invalid --api-key-env value "${name}": must match ${API_KEY_ENV_PATTERN.source}`,
		);
	}

	if ((ALLOWED_INHERITED_ENV_VARS as readonly string[]).includes(name)) {
		throw new Error(
			`Invalid --api-key-env value "${name}": cannot reuse an allowlisted runtime environment variable`,
		);
	}

	return name;
}

export function readApiKeyFromEnv(
	envName: string,
	env: NodeJS.ProcessEnv = process.env,
): string | null {
	validateApiKeyEnvName(envName);
	const raw = env[envName]?.trim();

	return raw && raw.length > 0 ? raw : null;
}

function hasExecutableOnPath(binaryName: string, pathValue: string): boolean {
	for (const entry of pathValue.split(delimiter)) {
		if (!entry) {
			continue;
		}

		const candidate = join(entry, binaryName);

		if (existsSync(candidate)) {
			try {
				if (statSync(candidate).isFile()) {
					return true;
				}
			} catch {
				// Ignore unreadable PATH entries.
			}
		}
	}

	return false;
}

export function resolveRuntimePath(): string {
	const currentPath = process.env["PATH"] ?? "";
	const entries = currentPath.split(delimiter).filter((entry) => entry.length > 0);
	const home = process.env["HOME"] ?? homedir();
	const user = process.env["USER"] ?? basename(home);

	const fallbackDirs = [
		join(home, "Library", "Application Support", "mbx", "bin"),
		join(home, ".cargo", "bin"),
		`/etc/profiles/per-user/${user}/bin`,
		"/opt/homebrew/bin",
		"/usr/local/bin",
		"/usr/bin",
		"/bin",
	];

	const addMissing = (binary: string): void => {
		if (hasExecutableOnPath(binary, entries.join(delimiter))) {
			return;
		}

		for (const dir of fallbackDirs) {
			if (existsSync(join(dir, binary)) && !entries.includes(dir)) {
				entries.push(dir);
				return;
			}
		}
	};

	addMissing("cargo");
	addMissing("git");

	return entries.join(delimiter);
}

export function resolveMonochangeCli(override = process.env["MONOCHANGE_EVAL_CLI_PATH"]): string {
	if (override !== undefined) {
		const candidate = resolve(override);

		if (!override || !existsSync(candidate) || !statSync(candidate).isFile()) {
			throw new Error(`MONOCHANGE_EVAL_CLI_PATH must point to an existing file: ${override}`);
		}

		if (basename(candidate) !== "monochange") {
			throw new Error("MONOCHANGE_EVAL_CLI_PATH must keep the executable name monochange");
		}

		return candidate;
	}

	const candidate = join(REPO_ROOT, "target", "debug", "monochange");

	if (!existsSync(candidate)) {
		throw new Error(
			`No monochange CLI found at ${candidate}. Build it with: devenv shell -- env CARGO_BUILD_JOBS=4 cargo build -p monochange`,
		);
	}

	return resolve(candidate);
}

function runGit(args: string[], cwd = REPO_ROOT): string | null {
	const result = spawnSync("git", args, {
		cwd,
		encoding: "utf8",
		env: buildAllowlistedEnv({}),
		timeout: 10_000,
	});

	if (result.status !== 0) {
		return null;
	}

	return result.stdout.trim();
}

export function currentGitSha(cwd = REPO_ROOT): string {
	return runGit(["rev-parse", "HEAD"], cwd) ?? "unknown";
}

export function resolveTaskASha(cwd = REPO_ROOT): string {
	return (
		runGit(["merge-base", "HEAD", "origin/feat/ci-rigor-defaults"], cwd) ??
		runGit(["rev-parse", "origin/feat/ci-rigor-defaults"], cwd) ??
		currentGitSha(cwd)
	);
}

export function computeFileSha256(filePath: string): string {
	return createHash("sha256").update(readFileSync(filePath)).digest("hex");
}

export interface CliPreconditionsResult {
	version: string;
	sha256: string;
}

export function verifyCliPreconditions(cliPath: string, cwd = REPO_ROOT): CliPreconditionsResult {
	const stats = statSync(cliPath);
	const versionResult = spawnSync(cliPath, ["--version"], {
		cwd,
		encoding: "utf8",
		env: buildAllowlistedEnv({}),
		timeout: 10_000,
	});

	if (versionResult.status !== 0) {
		throw new Error(
			`Precondition failed: monochange CLI at ${toRepoRelativePath(cliPath)} failed --version (exit ${String(versionResult.status)}): ${sanitizeLocalPaths(versionResult.stderr.trim())}`,
		);
	}

	const latestCrateCommitUnix = runGit(["log", "-1", "--format=%ct", "--", "crates/"], cwd);
	if (latestCrateCommitUnix) {
		const commitMs = Number.parseInt(latestCrateCommitUnix, 10) * 1000;
		if (!Number.isNaN(commitMs) && stats.mtimeMs + 1000 < commitMs) {
			throw new Error(
				`Precondition failed: CLI binary at ${toRepoRelativePath(cliPath)} (mtime ${new Date(stats.mtimeMs).toISOString()}) is older than the latest crates/ commit (${new Date(commitMs).toISOString()}). Rebuild it first with: devenv shell -- env CARGO_BUILD_JOBS=4 cargo build -p monochange`,
			);
		}
	}

	return {
		version: versionResult.stdout.trim(),
		sha256: computeFileSha256(cliPath),
	};
}

export function verifyOutputPathsWritable(paths: string[]): void {
	for (const filePath of paths) {
		const dir = dirname(filePath);
		mkdirSync(dir, { recursive: true });
		const probe = join(dir, `.mc-eval-write-probe-${process.pid}-${Date.now()}`);
		writeFileSync(probe, "ok\n", "utf8");
		unlinkSync(probe);
	}
}

export function buildAllowlistedEnv(extra: Record<string, string>): Record<string, string> {
	const env: Record<string, string> = {
		NO_COLOR: "1",
		PATH: resolveRuntimePath(),
	};

	for (const name of ALLOWED_INHERITED_ENV_VARS) {
		if (name === "PATH") {
			continue;
		}

		const value = process.env[name];

		if (value !== undefined && value.length > 0) {
			env[name] = value;
		}
	}

	for (const [key, value] of Object.entries(extra)) {
		env[key] = value;
	}

	return env;
}

export function redactSecret(text: string, secret: string | null | undefined): string {
	if (!secret || secret.length === 0) {
		return text;
	}

	return text.replaceAll(secret, "[REDACTED]");
}

function tryRealpath(target: string): string | null {
	try {
		return realpathSync(target);
	} catch {
		return null;
	}
}

function escapeRegExp(value: string): string {
	return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function collectLocalUsernames(): string[] {
	const names = new Set<string>();
	const add = (candidate: string | undefined | null): void => {
		const trimmed = candidate?.trim();
		if (trimmed && trimmed.length >= 2) {
			names.add(trimmed);
		}
	};

	try {
		add(userInfo().username);
	} catch {
		// Ignore environments without passwd entry.
	}

	add(process.env["USER"]);
	add(basename(homedir()));

	return [...names].toSorted((a, b) => b.length - a.length);
}

export function sanitizeLocalPaths(text: string): string {
	const rawPairs: Array<{ needle: string; replacement: string }> = [];
	const pushRoot = (root: string | undefined | null, replacement: string): void => {
		if (!root) {
			return;
		}
		const trimmed = root.replace(/\/+$/, "");
		if (trimmed.length <= 1) {
			return;
		}
		rawPairs.push({ needle: trimmed, replacement });
		const real = tryRealpath(trimmed)?.replace(/\/+$/, "");
		if (real && real.length > 1 && real !== trimmed) {
			rawPairs.push({ needle: real, replacement });
		}
	};

	pushRoot(REPO_ROOT, "<repo>");
	pushRoot(tmpdir(), "<tmp>");
	pushRoot(process.env["TMPDIR"], "<tmp>");
	pushRoot(homedir(), "<home>");
	pushRoot(process.env["HOME"], "<home>");

	// Replace longest prefixes first so `<repo>` takes precedence over `<home>`.
	const seen = new Set<string>();
	const sorted = rawPairs
		.filter((entry) => {
			if (seen.has(entry.needle)) {
				return false;
			}
			seen.add(entry.needle);
			return true;
		})
		.toSorted((a, b) => b.needle.length - a.needle.length);

	let result = text;
	for (const { needle, replacement } of sorted) {
		result = result.replaceAll(needle, replacement);
	}

	// Cover encoded home directory names such as `-Users-<name>-...` or `-home-<name>-...`.
	result = result.replace(/-(?:Users|home)-[A-Za-z0-9._-]+/g, "<encoded-home>");

	// Cover `/private/tmp/...`, `/tmp/...`, `/private/var/folders/...`, `/var/folders/...`.
	result = result.replace(/(?:\/private)?\/tmp(?=\/|$|[\s"'`),;:])/g, "<tmp>");
	result = result.replace(/(?:\/private)?\/var\/folders\/[^\s"'`),;:]+/g, "<tmp>");

	// Cover any remaining `/Users/<name>` or `/home/<name>` prefixes.
	result = result.replace(/\/(?:Users|home)\/[A-Za-z0-9._-]+/g, "<home>");

	// Scrub any remaining literal occurrence of the local username.
	for (const username of collectLocalUsernames()) {
		result = result.replace(new RegExp(escapeRegExp(username), "g"), "<user>");
	}

	return result;
}

export function toRepoRelativePath(filePath: string): string {
	const absolute = resolve(filePath);
	const rel = relative(REPO_ROOT, absolute);

	if (rel.length === 0) {
		return ".";
	}

	if (!rel.startsWith("..") && !isAbsolute(rel)) {
		return rel.replaceAll("\\", "/");
	}

	return `<external>/${basename(filePath)}`;
}

export interface TempWorkspace {
	dir: string;
	cleanup: () => void;
}

export function createFreshFixtureWorkspace(
	rigor?: RigorLevel,
	provider: EvalProvider = DEFAULT_EVAL_PROVIDER,
	model?: string,
): TempWorkspace {
	const resolved = resolveProviderAndModel(provider, model);
	const dir = mkdtempSync(join(tmpdir(), "monochange-ci-eval-"));
	cpSync(FIXTURE_DIR, dir, { recursive: true });

	const configPath = join(dir, "monochange.toml");
	const original = readFileSync(configPath, "utf8");
	let updated = original;

	if (rigor !== undefined) {
		const next = updated.replace(/^rigor = ".*"$/m, `rigor = "${rigor}"`);
		if (next === updated && rigor !== "balanced") {
			rmSync(dir, { recursive: true, force: true });
			throw new Error(`Failed to update rigor to ${rigor} in ${configPath}`);
		}
		updated = next;
	}

	const withProvider = updated.replace(/^provider = ".*"$/m, `provider = "${resolved.provider}"`);
	if (withProvider === updated && resolved.provider !== "opencode-go") {
		rmSync(dir, { recursive: true, force: true });
		throw new Error(`Failed to update provider to ${resolved.provider} in ${configPath}`);
	}
	updated = withProvider;

	const withModel = updated.replace(/^name = ".*"$/m, `name = "${resolved.model}"`);
	if (withModel === updated && resolved.model !== DEFAULT_OPENCODE_GO_MODEL) {
		rmSync(dir, { recursive: true, force: true });
		throw new Error(`Failed to update model to ${resolved.model} in ${configPath}`);
	}
	updated = withModel;

	if (updated !== original) {
		writeFileSync(configPath, updated, "utf8");
	}

	return {
		dir,
		cleanup: () => {
			rmSync(dir, { recursive: true, force: true });
		},
	};
}

export interface RunCiDecideOptions {
	cliPath: string;
	workdir: string;
	changedFiles: string[];
	branch: string;
	provider?: EvalProvider;
	providerOverride?: "graph";
	event?: string;
	commitMessage?: string;
	apiUrl?: string;
	apiKeyForEnv?: string;
	secretToRedact?: string;
	timeoutMs?: number;
}

export interface RunCiDecideResult {
	exitCode: number;
	stdout: string;
	stderr: string;
	durationMs: number;
	timedOut: boolean;
	report: CiDecideReport | null;
	parseError: string | null;
}

export async function runCiDecide(options: RunCiDecideOptions): Promise<RunCiDecideResult> {
	const args: string[] = [
		"ci",
		"decide",
		"--format",
		"json",
		"--event",
		options.event ?? "pull_request",
		"--branch",
		options.branch,
	];

	for (const file of options.changedFiles) {
		args.push("--changed-files", file);
	}

	if (options.providerOverride !== undefined) {
		args.push("--provider", options.providerOverride);
	}

	if (options.commitMessage !== undefined) {
		args.push("--commit-message", options.commitMessage);
	}

	if (options.apiUrl !== undefined) {
		args.push("--api-url", options.apiUrl);
	}

	const envOverrides: Record<string, string> = {};

	if (options.apiKeyForEnv !== undefined) {
		const cliEnvVar = cliApiKeyEnvForProvider(options.provider ?? DEFAULT_EVAL_PROVIDER);
		envOverrides[cliEnvVar] = options.apiKeyForEnv;
	}

	const env = buildAllowlistedEnv(envOverrides);
	const startedAt = performance.now();

	return await new Promise<RunCiDecideResult>((resolvePromise) => {
		const child = spawn(options.cliPath, args, {
			cwd: options.workdir,
			env,
			stdio: ["ignore", "pipe", "pipe"],
		});

		const stdoutChunks: Buffer[] = [];
		const stderrChunks: Buffer[] = [];
		let timedOut = false;

		const timer = setTimeout(() => {
			timedOut = true;
			child.kill("SIGKILL");
		}, options.timeoutMs ?? DEFAULT_CLI_KILL_TIMEOUT_MS);

		child.stdout.on("data", (chunk: Buffer) => {
			stdoutChunks.push(chunk);
		});
		child.stderr.on("data", (chunk: Buffer) => {
			stderrChunks.push(chunk);
		});

		child.on("close", (code) => {
			clearTimeout(timer);
			const durationMs = Math.round(performance.now() - startedAt);
			const rawStdout = Buffer.concat(stdoutChunks).toString("utf8");
			const rawStderr = Buffer.concat(stderrChunks).toString("utf8");
			const stdout = redactSecret(rawStdout, options.secretToRedact);
			const stderr = redactSecret(
				timedOut ? `${rawStderr}\nprocess timed out` : rawStderr,
				options.secretToRedact,
			);

			let report: CiDecideReport | null = null;
			let parseError: string | null = null;

			if (stdout.trim().length > 0) {
				try {
					report = JSON.parse(stdout) as CiDecideReport;
				} catch (error) {
					parseError = redactSecret(
						error instanceof Error ? error.message : String(error),
						options.secretToRedact,
					);
				}
			}

			resolvePromise({
				exitCode: code ?? (timedOut ? 124 : 1),
				stdout,
				stderr,
				durationMs,
				timedOut,
				report,
				parseError,
			});
		});

		child.on("error", (error) => {
			clearTimeout(timer);
			const durationMs = Math.round(performance.now() - startedAt);
			resolvePromise({
				exitCode: 1,
				stdout: "",
				stderr: redactSecret(error.message, options.secretToRedact),
				durationMs,
				timedOut: false,
				report: null,
				parseError: null,
			});
		});
	});
}

export function extractHttpStatusFromReason(reason: string): number | null {
	const match = /HTTP (\d{3})/.exec(reason);

	if (!match?.[1]) {
		return null;
	}

	const parsed = Number.parseInt(match[1], 10);

	return Number.isNaN(parsed) ? null : parsed;
}

export function hasRealModelVerdict(reason: string): boolean {
	return /model said (run|skip) \(/.test(reason);
}
