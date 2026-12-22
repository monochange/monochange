import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
	chmodSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	readdirSync,
	rmSync,
	symlinkSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, test } from "vitest";

const pluginDir = join(dirname(fileURLToPath(import.meta.url)), "../../leptoskit-plugin");
const pluginPath = join(pluginDir, "web-assets-plugin.ts");
const PLUGIN = "leptoskit-plugin-monochange-web-assets";
const FONTS = ["bricolage-800", "hanken-400", "hanken-700"];
const OPTIONS = { tailwind_input: "style/input.css", font_source: "public/fonts" };

/** A project with a stylesheet and fonts, what `leptoskit build` left in its
 * output directory, and stand-ins for the tools the plugin runs. */
type Project = { root: string; outDir: string; tailwind: string; subsetter: string };

function script(path: string, lines: string[]): string {
	writeFileSync(path, ["#!/usr/bin/env node", ...lines].join("\n"));
	chmodSync(path, 0o755);

	return path;
}

function buildProject(tag: string): Project {
	const root = mkdtempSync(join(tmpdir(), `leptoskit-plugin-${tag}-`));
	const outDir = join(root, "out");

	mkdirSync(join(root, "style"));
	writeFileSync(join(root, "style/input.css"), '@import "tailwindcss";\n');

	// leptoskit copies the public files, the font sources included, before the
	// plugin runs.
	for (const directory of [join(root, "public/fonts"), join(outDir, "fonts")]) {
		mkdirSync(directory, { recursive: true });

		for (const name of FONTS) writeFileSync(join(directory, `${name}.ttf`), "fixture font");
	}
	writeFileSync(join(outDir, "favicon.svg"), "<svg/>");

	const tailwind = script(join(root, "tailwindcss-fake.mjs"), [
		'import { writeFileSync } from "node:fs";',
		"const args = process.argv.slice(2);",
		'const input = args[args.indexOf("-i") + 1];',
		'const output = args[args.indexOf("-o") + 1];',
		'writeFileSync(output, `/* tailwind ${input.split("/").at(-1)} */.mc{color:teal}`);',
		'console.log("fake tailwind progress line");',
	]);
	const subsetter = script(join(root, "font-subset-fake.mjs"), [
		'import { writeFileSync } from "node:fs";',
		'const output = process.argv.find((arg) => arg.startsWith("--output-file="));',
		'writeFileSync(output.slice("--output-file=".length), "fixture woff2");',
	]);

	return { root, outDir, tailwind, subsetter };
}

function envelope(hook: string, context: Record<string, unknown> = {}): string {
	return `${JSON.stringify({ protocol: 1, plugin: "monochange-web-assets", hook, context })}\n`;
}

function run(project: Project, input: string, env: Record<string, string> = {}) {
	return spawnSync(process.execPath, [pluginPath], {
		input,
		encoding: "utf8",
		cwd: project.root,
		env: {
			...process.env,
			MONOCHANGE_TAILWIND_BIN: project.tailwind,
			MONOCHANGE_FONT_SUBSET_BIN: project.subsetter,
			...env,
		},
	});
}

/** The `after_build` hook of a web build, with `context` on top. */
function afterBuild(project: Project, context: Record<string, unknown> = {}): string {
	return envelope("after_build", {
		platform: "web",
		output_dir: project.outDir,
		options: OPTIONS,
		...context,
	});
}

describe(PLUGIN, () => {
	const roots: string[] = [];

	afterEach(() => {
		for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
	});

	function project(tag: string): Project {
		const created = buildProject(tag);
		roots.push(created.root);

		return created;
	}

	test("after_build adds the stylesheet and replaces the font sources", () => {
		const site = project("site");
		const result = run(site, afterBuild(site));
		assert.equal(result.status, 0, result.stderr);

		// stdout is only the JSON reply: plugin and tool logs stay on stderr.
		assert.deepEqual(JSON.parse(result.stdout), { ok: true, protocol: 1 });
		assert.equal(
			readFileSync(join(site.outDir, "pkg/site/monochange_app.css"), "utf8"),
			"/* tailwind input.css */.mc{color:teal}",
		);
		assert.deepEqual(
			readdirSync(join(site.outDir, "fonts")).toSorted(),
			FONTS.flatMap((name) => [`${name}-ext.woff2`, `${name}.woff2`]),
		);
		assert.ok(existsSync(join(site.outDir, "favicon.svg")));
		// The sources stay where they are.
		assert.ok(existsSync(join(site.root, "public/fonts/hanken-400.ttf")));
	});

	test("a relative output directory resolves against the project", () => {
		const site = project("relative");
		const result = run(site, afterBuild(site, { output_dir: "out" }));

		assert.equal(result.status, 0, result.stderr);
		assert.ok(existsSync(join(site.outDir, "pkg/site/monochange_app.css")));
	});

	test("describes itself, and leaves every other hook and platform alone", () => {
		const site = project("noop");

		// Empty platforms: the plugin resolves for every platform and only acts
		// on web builds.
		const described = run(site, envelope("describe"));
		assert.deepEqual(JSON.parse(described.stdout), {
			ok: true,
			protocol: 1,
			platforms: [],
			commands: [],
		});

		for (const input of [
			envelope("generate"),
			envelope("before_build"),
			envelope("before_serve"),
			afterBuild(site, { platform: "android" }),
		]) {
			const result = run(site, input);

			assert.equal(result.status, 0, result.stderr);
			assert.deepEqual(JSON.parse(result.stdout), { ok: true, protocol: 1 });
		}

		assert.ok(!existsSync(join(site.outDir, "pkg")));
	});

	test.each([
		["an output directory", { output_dir: undefined }, "output directory"],
		["the stylesheet option", { options: { font_source: "public/fonts" } }, "tailwind_input"],
		["the fonts option", { options: { tailwind_input: "style/input.css" } }, "font_source"],
		[
			"the stylesheet",
			{ options: { ...OPTIONS, tailwind_input: "style/missing.css" } },
			"missing.css",
		],
	])("after_build fails without %s", (_name, context, message) => {
		const site = project("missing");
		const result = run(site, afterBuild(site, context));

		assert.equal(result.status, 1);
		assert.equal(result.stdout, "");
		assert.ok(result.stderr.includes(message), result.stderr);
	});

	test("after_build fails when a tool is missing or writes nothing", () => {
		const site = project("tools");
		const missing = join(site.root, "no-such-tool");
		const silent = script(join(site.root, "silent.mjs"), []);
		const failing = script(join(site.root, "failing.mjs"), [
			'console.error("broken input");',
			"process.exit(3);",
		]);

		for (const [env, message] of [
			[{ MONOCHANGE_TAILWIND_BIN: missing }, "MONOCHANGE_TAILWIND_BIN does not exist"],
			[{ MONOCHANGE_TAILWIND_BIN: silent }, "Tailwind produced no CSS"],
			[{ MONOCHANGE_TAILWIND_BIN: failing }, "broken input"],
			[{ MONOCHANGE_FONT_SUBSET_BIN: missing }, "could not subset"],
			[{ MONOCHANGE_FONT_SUBSET_BIN: failing }, "broken input"],
		] as const) {
			const result = run(site, afterBuild(site), env);

			assert.equal(result.status, 1, message);
			assert.ok(result.stderr.includes(message), result.stderr);
		}

		// A font from an earlier build never stands in for one that failed.
		writeFileSync(join(site.outDir, "fonts/hanken-400.woff2"), "stale");
		const result = run(site, afterBuild(site), { MONOCHANGE_FONT_SUBSET_BIN: silent });
		assert.equal(result.status, 1);
		assert.ok(result.stderr.includes("no output"), result.stderr);
	});

	test("the PATH shim resolves the plugin through symlinks from any cwd", () => {
		const site = project("shim");
		const bin = join(site.root, "bin");
		mkdirSync(bin);
		symlinkSync(join(pluginDir, PLUGIN), join(bin, PLUGIN));
		const result = spawnSync(PLUGIN, [], {
			input: afterBuild(site),
			encoding: "utf8",
			cwd: site.root,
			env: {
				...process.env,
				PATH: `${bin}:${process.env.PATH ?? ""}`,
				MONOCHANGE_TAILWIND_BIN: site.tailwind,
				MONOCHANGE_FONT_SUBSET_BIN: site.subsetter,
			},
		});

		assert.equal(result.status, 0, result.stderr);
		assert.ok(existsSync(join(site.outDir, "pkg/site/monochange_app.css")));
	});

	test.each([
		["protocol", { protocol: 99, plugin: "monochange-web-assets", hook: "describe" }],
		["not other", { protocol: 1, plugin: "other", hook: "describe" }],
		["hook name", { protocol: 1, plugin: "monochange-web-assets" }],
		["no commands", { protocol: 1, plugin: "monochange-web-assets", hook: "command" }],
		["unknown hook", { protocol: 1, plugin: "monochange-web-assets", hook: "other" }],
	])("rejects an envelope it doesn't understand: %s", (message, input) => {
		const site = project("envelope");
		const result = run(site, JSON.stringify(input));

		assert.equal(result.status, 1);
		assert.ok(result.stderr.includes(message), result.stderr);
	});
});
