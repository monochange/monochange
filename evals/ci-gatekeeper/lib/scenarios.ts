import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import { SCENARIO_DIR } from "./cli.ts";
import { JOB_IDS, RIGOR_LEVELS, type Expectation, type ScenarioDefinition } from "./types.ts";

const VALID_EXPECTATIONS = new Set<Expectation>(["must-run", "must-skip", "either"]);

export function loadScenarios(directory = SCENARIO_DIR): ScenarioDefinition[] {
	if (!existsSync(directory)) {
		throw new Error(`Scenario directory not found: ${directory}`);
	}

	const files = readdirSync(directory)
		.filter((name) => name.endsWith(".json"))
		.toSorted();

	if (files.length === 0) {
		throw new Error(`No scenario JSON files found in ${directory}`);
	}

	const scenarios: ScenarioDefinition[] = [];
	const seenIds = new Set<string>();

	for (const file of files) {
		const fullPath = join(directory, file);
		const parsed = JSON.parse(readFileSync(fullPath, "utf8")) as ScenarioDefinition;
		validateScenario(parsed, fullPath);

		if (seenIds.has(parsed.id)) {
			throw new Error(`Duplicate scenario id "${parsed.id}" in ${fullPath}`);
		}

		seenIds.add(parsed.id);
		scenarios.push(parsed);
	}

	return scenarios;
}

function validateScenario(scenario: ScenarioDefinition, sourcePath: string): void {
	if (!scenario.id || !scenario.title || !scenario.prTitle || !scenario.prBody) {
		throw new Error(`Scenario missing required metadata fields: ${sourcePath}`);
	}

	if (!Array.isArray(scenario.changedFiles) || scenario.changedFiles.length === 0) {
		throw new Error(`Scenario "${scenario.id}" must declare at least one changed file`);
	}

	if (!Array.isArray(scenario.diffSnippets) || scenario.diffSnippets.length === 0) {
		throw new Error(`Scenario "${scenario.id}" must declare at least one diff snippet`);
	}

	for (const rigor of RIGOR_LEVELS) {
		const rigorExpectations = scenario.expectations?.[rigor];

		if (!rigorExpectations) {
			throw new Error(`Scenario "${scenario.id}" missing expectations for rigor "${rigor}"`);
		}

		for (const job of JOB_IDS) {
			const expectation = rigorExpectations[job];

			if (!VALID_EXPECTATIONS.has(expectation)) {
				throw new Error(
					`Scenario "${scenario.id}" has invalid expectation "${String(expectation)}" for (${rigor}, ${job})`,
				);
			}
		}
	}
}
