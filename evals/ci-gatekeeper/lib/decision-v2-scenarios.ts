import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

import { HARNESS_ROOT } from "./cli.ts";
import { RIGOR_LEVELS, type DiffSnippet, type Expectation, type RigorLevel } from "./types.ts";

export type V2JobId =
	| "lint"
	| "unit"
	| "ios"
	| "android"
	| "desktop"
	| "docs-site"
	| "cli-telemetry"
	| "web"
	| "security";

export const V2_JOB_IDS: readonly V2JobId[] = [
	"lint",
	"unit",
	"ios",
	"android",
	"desktop",
	"docs-site",
	"cli-telemetry",
	"web",
	"security",
];

export type V2Stratum =
	| "docs-markdown-changesets"
	| "platform-native-assets-i18n"
	| "shared-crate-cfg-build"
	| "tests-benches-examples"
	| "manifests-features-deps"
	| "unowned-root-configs"
	| "renames-deletes-mixed"
	| "deterministic-rule-1";

export const V2_STRATA: readonly V2Stratum[] = [
	"docs-markdown-changesets",
	"platform-native-assets-i18n",
	"shared-crate-cfg-build",
	"tests-benches-examples",
	"manifests-features-deps",
	"unowned-root-configs",
	"renames-deletes-mixed",
	"deterministic-rule-1",
];

export type V2SplitName = "tune" | "holdout";

export const V2_FIXTURE_DIR = join(HARNESS_ROOT, "fixtures", "workspace-v2");
export const V2_SCENARIO_DIR = join(HARNESS_ROOT, "scenarios-decision-v2");
export const V2_SPLIT_PATH = join(V2_SCENARIO_DIR, "split.json");

export interface V2ScenarioDefinition {
	id: string;
	title: string;
	stratum: V2Stratum;
	category: string;
	prTitle: string;
	prBody: string;
	changedFiles: string[];
	diffSnippets: DiffSnippet[];
	deterministicRunEverything?: boolean;
	expectedRule1Triggers?: string[];
	notes: string;
	expectations: Record<RigorLevel, Record<V2JobId, Expectation>>;
	rationales: Record<RigorLevel, Partial<Record<V2JobId, string>>>;
	wouldRunExpectations?: Record<RigorLevel, Record<V2JobId, Expectation>>;
	wouldRunRationales?: Record<RigorLevel, Partial<Record<V2JobId, string>>>;
}

export interface V2SplitEntry {
	file: string;
	stratum: V2Stratum;
	split: V2SplitName;
	sha256: string;
}

export interface V2SplitManifest {
	version: number;
	seed: string;
	counts: {
		total: number;
		tune: number;
		holdout: number;
		fixtureFiles: number;
	};
	pairedGroups: string[][];
	strata: Record<V2Stratum, { tune: number; holdout: number }>;
	manifestSha256: string;
	scenarios: Record<string, V2SplitEntry>;
	fixtureFiles: Record<string, string>;
}

export interface LoadV2ScenariosOptions {
	directory?: string;
	splitPath?: string;
	fixtureDir?: string;
	split?: V2SplitName | "all";
	verifyFreeze?: boolean;
}

const VALID_EXPECTATIONS = new Set<Expectation>(["must-run", "must-skip", "either"]);
const VALID_STRATA = new Set<string>(V2_STRATA);
const VALID_SPLITS = new Set<string>(["tune", "holdout"]);
const SHA256_HEX_PATTERN = /^[0-9a-f]{64}$/;

export function computeScenarioFileSha256(filePath: string): string {
	return createHash("sha256").update(readFileSync(filePath)).digest("hex");
}

function collectFixtureFilesRecursive(dir: string, baseDir: string): string[] {
	const results: string[] = [];
	for (const name of readdirSync(dir).toSorted()) {
		if (name === ".monochange") {
			continue;
		}
		const fullPath = join(dir, name);
		const stat = statSync(fullPath);
		if (stat.isDirectory()) {
			results.push(...collectFixtureFilesRecursive(fullPath, baseDir));
		} else if (stat.isFile()) {
			results.push(relative(baseDir, fullPath).replaceAll("\\", "/"));
		}
	}
	return results;
}

export function computeFixtureFileHashes(fixtureDir = V2_FIXTURE_DIR): Record<string, string> {
	if (!existsSync(fixtureDir)) {
		throw new Error(`Fixture workspace directory not found: ${fixtureDir}`);
	}

	const files = collectFixtureFilesRecursive(fixtureDir, fixtureDir).toSorted();
	const hashes: Record<string, string> = {};
	for (const relPath of files) {
		hashes[relPath] = computeScenarioFileSha256(join(fixtureDir, relPath));
	}
	return hashes;
}

export function computeSplitManifestSha256(
	seed: string,
	pairedGroups: readonly (readonly string[])[],
	scenarios: Record<string, V2SplitEntry>,
	fixtureFiles: Record<string, string>,
): string {
	const canonicalPaired = pairedGroups.map((group) => [...group].toSorted().join(",")).toSorted();
	const sortedIds = Object.keys(scenarios).toSorted();
	const sortedFixtures = Object.keys(fixtureFiles).toSorted();
	const lines = [
		`seed:${seed}`,
		...canonicalPaired.map((pair) => `pair:${pair}`),
		...sortedIds.map((id) => {
			const entry = scenarios[id];
			if (!entry) {
				throw new Error(`Missing split entry for scenario "${id}"`);
			}
			return `scenario:${id}:${entry.file}:${entry.stratum}:${entry.split}:${entry.sha256}`;
		}),
		...sortedFixtures.map((relPath) => {
			const hash = fixtureFiles[relPath];
			if (!hash) {
				throw new Error(`Missing hash for fixture file "${relPath}"`);
			}
			return `fixture:${relPath}:${hash}`;
		}),
	];

	return createHash("sha256")
		.update(`${lines.join("\n")}\n`, "utf8")
		.digest("hex");
}

export function loadSplitManifest(splitPath = V2_SPLIT_PATH): V2SplitManifest {
	if (!existsSync(splitPath)) {
		throw new Error(`Split manifest not found: ${splitPath}`);
	}

	const raw = JSON.parse(readFileSync(splitPath, "utf8")) as V2SplitManifest;
	validateSplitManifestStructure(raw, splitPath);
	return raw;
}

function validateSplitManifestStructure(manifest: V2SplitManifest, sourcePath: string): void {
	if (manifest.version !== 2) {
		throw new Error(`Split manifest ${sourcePath} must have version 2`);
	}

	if (typeof manifest.seed !== "string" || manifest.seed.trim().length === 0) {
		throw new Error(`Split manifest ${sourcePath} is missing a non-empty seed`);
	}

	if (!SHA256_HEX_PATTERN.test(manifest.manifestSha256)) {
		throw new Error(`Split manifest ${sourcePath} has invalid manifestSha256`);
	}

	if (!manifest.scenarios || typeof manifest.scenarios !== "object") {
		throw new Error(`Split manifest ${sourcePath} is missing scenarios map`);
	}

	if (!manifest.fixtureFiles || typeof manifest.fixtureFiles !== "object") {
		throw new Error(`Split manifest ${sourcePath} is missing fixtureFiles map`);
	}

	if (!Array.isArray(manifest.pairedGroups)) {
		throw new Error(`Split manifest ${sourcePath} is missing pairedGroups array`);
	}

	const entries = Object.entries(manifest.scenarios);
	if (entries.length !== 40) {
		throw new Error(
			`Split manifest ${sourcePath} must list 40 scenarios, found ${String(entries.length)}`,
		);
	}

	const fixtureEntries = Object.entries(manifest.fixtureFiles);
	if (fixtureEntries.length === 0) {
		throw new Error(`Split manifest ${sourcePath} must list at least one fixture file`);
	}

	for (const [relPath, hash] of fixtureEntries) {
		if (!SHA256_HEX_PATTERN.test(hash)) {
			throw new Error(`Split manifest ${sourcePath} has invalid sha256 for fixture "${relPath}"`);
		}
	}

	const stratumCounts = new Map<V2Stratum, { tune: number; holdout: number }>();
	for (const stratum of V2_STRATA) {
		stratumCounts.set(stratum, { tune: 0, holdout: 0 });
	}

	let tuneTotal = 0;
	let holdoutTotal = 0;

	for (const [id, entry] of entries) {
		if (!entry.file || !entry.file.endsWith(".json") || entry.file === "split.json") {
			throw new Error(`Split manifest ${sourcePath} has invalid file "${entry.file}" for "${id}"`);
		}
		if (!VALID_STRATA.has(entry.stratum)) {
			throw new Error(
				`Split manifest ${sourcePath} has invalid stratum "${String(entry.stratum)}" for "${id}"`,
			);
		}
		if (!VALID_SPLITS.has(entry.split)) {
			throw new Error(
				`Split manifest ${sourcePath} has invalid split "${String(entry.split)}" for "${id}"`,
			);
		}
		if (!SHA256_HEX_PATTERN.test(entry.sha256)) {
			throw new Error(`Split manifest ${sourcePath} has invalid sha256 for "${id}"`);
		}

		const counts = stratumCounts.get(entry.stratum);
		if (!counts) {
			throw new Error(`Unexpected stratum "${entry.stratum}" for "${id}"`);
		}

		if (entry.split === "tune") {
			tuneTotal += 1;
			counts.tune += 1;
		} else {
			holdoutTotal += 1;
			counts.holdout += 1;
		}
	}

	if (tuneTotal !== 20 || holdoutTotal !== 20) {
		throw new Error(
			`Split manifest ${sourcePath} must have 20 tune and 20 holdout scenarios, found ${String(tuneTotal)}/${String(holdoutTotal)}`,
		);
	}

	if (
		manifest.counts?.total !== 40 ||
		manifest.counts?.tune !== 20 ||
		manifest.counts?.holdout !== 20 ||
		manifest.counts?.fixtureFiles !== fixtureEntries.length
	) {
		throw new Error(
			`Split manifest ${sourcePath} counts block does not match 40 (20/20) and ${String(fixtureEntries.length)} fixture files`,
		);
	}

	for (const group of manifest.pairedGroups) {
		if (!Array.isArray(group) || group.length < 2) {
			throw new Error(`Split manifest ${sourcePath} has invalid paired group`);
		}
		const splits = new Set<V2SplitName>();
		for (const id of group) {
			const entry = manifest.scenarios[id];
			if (!entry) {
				throw new Error(
					`Split manifest ${sourcePath} paired group references unknown scenario "${id}"`,
				);
			}
			splits.add(entry.split);
		}
		if (splits.size !== 1) {
			throw new Error(
				`Split manifest ${sourcePath} paired group [${group.join(", ")}] is split across tune and holdout`,
			);
		}
	}

	for (const stratum of V2_STRATA) {
		const counts = stratumCounts.get(stratum);
		if (!counts || counts.tune + counts.holdout !== 5) {
			throw new Error(`Stratum "${stratum}" must contain exactly 5 scenarios`);
		}
		if (counts.tune < 2 || counts.tune > 3 || counts.holdout < 2 || counts.holdout > 3) {
			throw new Error(
				`Stratum "${stratum}" must have 2-3 scenarios in each half, found ${String(counts.tune)}/${String(counts.holdout)}`,
			);
		}
		const declared = manifest.strata?.[stratum];
		if (!declared || declared.tune !== counts.tune || declared.holdout !== counts.holdout) {
			throw new Error(`Split manifest ${sourcePath} strata summary mismatch for "${stratum}"`);
		}
	}

	const expectedManifestHash = computeSplitManifestSha256(
		manifest.seed,
		manifest.pairedGroups,
		manifest.scenarios,
		manifest.fixtureFiles,
	);
	if (manifest.manifestSha256 !== expectedManifestHash) {
		throw new Error(
			`Split manifest ${sourcePath} manifestSha256 mismatch: expected ${expectedManifestHash}, found ${manifest.manifestSha256}`,
		);
	}
}

export function verifySplitFreeze(
	directory = V2_SCENARIO_DIR,
	splitPath = join(directory, "split.json"),
	fixtureDir = V2_FIXTURE_DIR,
): V2SplitManifest {
	if (!existsSync(directory)) {
		throw new Error(`Scenario directory not found: ${directory}`);
	}

	const manifest = loadSplitManifest(splitPath);
	const diskFiles = readdirSync(directory)
		.filter((name) => name.endsWith(".json") && name !== "split.json")
		.toSorted();

	const manifestFiles = Object.values(manifest.scenarios)
		.map((entry) => entry.file)
		.toSorted();

	if (
		diskFiles.length !== manifestFiles.length ||
		diskFiles.some((file, index) => file !== manifestFiles[index])
	) {
		const missing = manifestFiles.filter((file) => !diskFiles.includes(file));
		const extra = diskFiles.filter((file) => !manifestFiles.includes(file));
		throw new Error(
			`Frozen scenario file list mismatch in ${directory}: missing=[${missing.join(", ")}] extra=[${extra.join(", ")}]`,
		);
	}

	for (const [id, entry] of Object.entries(manifest.scenarios)) {
		const fullPath = join(directory, entry.file);
		const actualHash = computeScenarioFileSha256(fullPath);

		if (actualHash !== entry.sha256) {
			throw new Error(
				`Frozen scenario hash mismatch for "${id}" (${entry.file}): expected ${entry.sha256}, found ${actualHash}`,
			);
		}
	}

	const actualFixtures = computeFixtureFileHashes(fixtureDir);
	const actualFixturePaths = Object.keys(actualFixtures).toSorted();
	const expectedFixturePaths = Object.keys(manifest.fixtureFiles).toSorted();

	if (
		actualFixturePaths.length !== expectedFixturePaths.length ||
		actualFixturePaths.some((file, index) => file !== expectedFixturePaths[index])
	) {
		const missing = expectedFixturePaths.filter((file) => !actualFixturePaths.includes(file));
		const extra = actualFixturePaths.filter((file) => !expectedFixturePaths.includes(file));
		throw new Error(
			`Frozen fixture file list mismatch in ${fixtureDir}: missing=[${missing.join(", ")}] extra=[${extra.join(", ")}]`,
		);
	}

	for (const relPath of expectedFixturePaths) {
		const expectedHash = manifest.fixtureFiles[relPath];
		const actualHash = actualFixtures[relPath];
		if (actualHash !== expectedHash) {
			throw new Error(
				`Frozen fixture hash mismatch for "${relPath}": expected ${String(expectedHash)}, found ${String(actualHash)}`,
			);
		}
	}

	return manifest;
}

function validateLabelGrid(
	scenarioId: string,
	fieldName: string,
	expectations: Record<RigorLevel, Record<V2JobId, Expectation>> | undefined,
	rationales: Record<RigorLevel, Partial<Record<V2JobId, string>>> | undefined,
): void {
	if (!expectations) {
		throw new Error(`Scenario "${scenarioId}" is missing ${fieldName}`);
	}

	for (const rigor of RIGOR_LEVELS) {
		const rigorExpectations = expectations[rigor];
		const rigorRationales = rationales?.[rigor];

		if (!rigorExpectations) {
			throw new Error(`Scenario "${scenarioId}" missing ${fieldName} for rigor "${rigor}"`);
		}

		for (const job of V2_JOB_IDS) {
			const expectation = rigorExpectations[job];

			if (!VALID_EXPECTATIONS.has(expectation)) {
				throw new Error(
					`Scenario "${scenarioId}" has invalid ${fieldName} expectation "${String(expectation)}" for (${rigor}, ${job})`,
				);
			}

			if (expectation === "must-run" || expectation === "must-skip") {
				const rationale = rigorRationales?.[job];
				if (
					typeof rationale !== "string" ||
					rationale.trim().length === 0 ||
					rationale.includes("\n")
				) {
					throw new Error(
						`Scenario "${scenarioId}" must provide a single-line rationale in ${fieldName} for ${expectation} label (${rigor}, ${job})`,
					);
				}
			}
		}
	}
}

export function validateDiffSnippetHunks(scenario: V2ScenarioDefinition): void {
	for (const snippet of scenario.diffSnippets) {
		const lines = snippet.diff.split("\n");
		const header = lines[0] ?? "";
		const match = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(header);
		if (!match) {
			throw new Error(
				`Scenario "${scenario.id}" diffSnippet for "${snippet.file}" has invalid hunk header: ${header}`,
			);
		}
		const expectedOld = match[2] !== undefined ? Number.parseInt(match[2], 10) : 1;
		const expectedNew = match[4] !== undefined ? Number.parseInt(match[4], 10) : 1;

		let actualOld = 0;
		let actualNew = 0;
		for (let i = 1; i < lines.length; i += 1) {
			const line = lines[i] ?? "";
			if (line.startsWith("+")) {
				actualNew += 1;
			} else if (line.startsWith("-")) {
				actualOld += 1;
			} else if (line.startsWith(" ")) {
				actualOld += 1;
				actualNew += 1;
			} else {
				throw new Error(
					`Scenario "${scenario.id}" diffSnippet for "${snippet.file}" has invalid line prefix: ${line}`,
				);
			}
		}

		if (actualOld !== expectedOld || actualNew !== expectedNew) {
			throw new Error(
				`Scenario "${scenario.id}" diffSnippet hunk count mismatch for "${snippet.file}": header -${String(expectedOld)}/+${String(expectedNew)} vs body -${String(actualOld)}/+${String(actualNew)}`,
			);
		}
	}
}

export function validateV2Scenario(scenario: V2ScenarioDefinition, sourcePath: string): void {
	if (!scenario.id || !scenario.title || !scenario.prTitle || !scenario.prBody) {
		throw new Error(`Scenario missing required metadata fields: ${sourcePath}`);
	}

	if (!VALID_STRATA.has(scenario.stratum)) {
		throw new Error(
			`Scenario "${scenario.id}" has invalid stratum "${String(scenario.stratum)}" in ${sourcePath}`,
		);
	}

	if (!Array.isArray(scenario.changedFiles) || scenario.changedFiles.length === 0) {
		throw new Error(`Scenario "${scenario.id}" must declare at least one changed file`);
	}

	if (!Array.isArray(scenario.diffSnippets) || scenario.diffSnippets.length === 0) {
		throw new Error(`Scenario "${scenario.id}" must declare at least one diff snippet`);
	}

	validateDiffSnippetHunks(scenario);
	validateLabelGrid(scenario.id, "expectations", scenario.expectations, scenario.rationales);

	if (scenario.deterministicRunEverything) {
		for (const rigor of RIGOR_LEVELS) {
			for (const job of V2_JOB_IDS) {
				if (scenario.expectations[rigor][job] !== "must-run") {
					throw new Error(
						`Rule 1 scenario "${scenario.id}" must label (${rigor}, ${job}) as "must-run" in gate expectations`,
					);
				}
			}
		}

		if (
			!Array.isArray(scenario.expectedRule1Triggers) ||
			scenario.expectedRule1Triggers.length === 0
		) {
			throw new Error(
				`Rule 1 scenario "${scenario.id}" must declare at least one expectedRule1Triggers entry`,
			);
		}

		validateLabelGrid(
			scenario.id,
			"wouldRunExpectations",
			scenario.wouldRunExpectations,
			scenario.wouldRunRationales,
		);
	}
}

export function loadV2Scenarios(options: LoadV2ScenariosOptions = {}): {
	manifest: V2SplitManifest;
	scenarios: V2ScenarioDefinition[];
} {
	const directory = options.directory ?? V2_SCENARIO_DIR;
	const splitPath = options.splitPath ?? join(directory, "split.json");
	const fixtureDir = options.fixtureDir ?? V2_FIXTURE_DIR;
	const split = options.split ?? "all";
	const shouldVerifyFreeze = options.verifyFreeze ?? true;

	const manifest = shouldVerifyFreeze
		? verifySplitFreeze(directory, splitPath, fixtureDir)
		: loadSplitManifest(splitPath);

	const scenarios: V2ScenarioDefinition[] = [];
	const seenIds = new Set<string>();

	for (const id of Object.keys(manifest.scenarios).toSorted()) {
		const entry = manifest.scenarios[id];
		if (!entry) {
			continue;
		}
		if (split !== "all" && entry.split !== split) {
			continue;
		}

		const fullPath = join(directory, entry.file);
		const parsed = JSON.parse(readFileSync(fullPath, "utf8")) as V2ScenarioDefinition;
		validateV2Scenario(parsed, fullPath);

		if (parsed.id !== id) {
			throw new Error(
				`Scenario file ${entry.file} declares id "${parsed.id}" but split.json keys it as "${id}"`,
			);
		}
		if (parsed.stratum !== entry.stratum) {
			throw new Error(
				`Scenario "${id}" declares stratum "${parsed.stratum}" but split.json records "${entry.stratum}"`,
			);
		}
		if (seenIds.has(parsed.id)) {
			throw new Error(`Duplicate scenario id "${parsed.id}" in ${fullPath}`);
		}

		seenIds.add(parsed.id);
		scenarios.push(parsed);
	}

	return { manifest, scenarios };
}
