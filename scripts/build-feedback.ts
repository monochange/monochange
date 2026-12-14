import { build } from "tsdown";
import { copyFile, mkdir, readFile, writeFile } from "node:fs/promises";
import process from "node:process";
import { parseArgs } from "node:util";
import { gzipSync } from "node:zlib";

const TARGETS = ["feedback", "react-native", "worker"] as const;
type FeedbackTarget = (typeof TARGETS)[number];

function inlineBoot(html: string, src: string, script: string): string {
	return html
		.replace(/\r?\n/g, "")
		.replace(`<script src="${src}" defer></script>`, "")
		.replace("</body>", `<script>${script.trim()}</script></body>`);
}

const rawArgs = process.argv.slice(2);
const args = rawArgs[0] === "--" ? rawArgs.slice(1) : rawArgs;
const { values } = parseArgs({
	args,
	options: {
		only: { type: "string" },
	},
});

const selected = new Set<FeedbackTarget>();
if (values.only === undefined) {
	for (const target of TARGETS) selected.add(target);
} else {
	for (const part of values.only.split(",").map((entry) => entry.trim())) {
		if (!TARGETS.includes(part as FeedbackTarget)) {
			throw new Error(
				`unknown --only target ${JSON.stringify(part)}; expected one of: ${TARGETS.join(", ")}`,
			);
		}
		selected.add(part as FeedbackTarget);
	}
}

const primaryBuilds: Promise<unknown>[] = [];
if (selected.has("feedback")) {
	primaryBuilds.push(
		build({
			config: false,
			entry: {
				index: "packages/monochange__feedback/src/index.ts",
				client: "packages/monochange__feedback/src/client.ts",
				widget: "packages/monochange__feedback/src/widget.ts",
			},
			outDir: "packages/monochange__feedback/dist",
			target: "es2022",
			platform: "browser",
			format: "esm",
			dts: true,
			clean: true,
		}),
	);
}
if (selected.has("react-native")) {
	primaryBuilds.push(
		build({
			config: false,
			entry: { index: "packages/monochange__feedback-react-native/src/index.tsx" },
			outDir: "packages/monochange__feedback-react-native/dist",
			target: "es2022",
			platform: "neutral",
			format: "esm",
			deps: {
				neverBundle: [/^react(?:\/|$)/, /^react-native(?:\/|$)/, "@monochange/feedback/client"],
				onlyBundle: false,
			},
			dts: true,
			clean: true,
		}),
	);
}
if (selected.has("worker")) {
	primaryBuilds.push(
		build({
			config: false,
			entry: { worker: "packages/monochange__feedback-worker/src/worker.ts" },
			outDir: "packages/monochange__feedback-worker/dist",
			target: "node24",
			platform: "node",
			format: "esm",
			minify: true,
			dts: false,
			clean: true,
		}),
	);
}

await Promise.all(primaryBuilds);

if (selected.has("feedback")) {
	await Promise.all([
		build({
			config: false,
			entry: { feedback: "packages/monochange__feedback/src/index.ts" },
			outDir: "packages/monochange__feedback/dist/embed",
			target: "es2022",
			platform: "browser",
			format: "iife",
			globalName: "monochangeFeedback",
			minify: true,
			dts: false,
		}),
		build({
			config: false,
			entry: { "feedback-frame": "packages/monochange__feedback/src/hosted-entry.ts" },
			outDir: "packages/monochange__feedback/dist/hosted",
			target: "es2022",
			platform: "browser",
			format: "iife",
			minify: true,
			dts: false,
		}),
		build({
			config: false,
			entry: { "feedback-auth": "packages/monochange__feedback/src/hosted-auth-entry.ts" },
			outDir: "packages/monochange__feedback/dist/hosted",
			target: "es2022",
			platform: "browser",
			format: "iife",
			minify: true,
			dts: false,
		}),
		mkdir("app/public/embed", { recursive: true }),
	]);
	const [frameJs, authJs, frameHtml, authHtml] = await Promise.all([
		readFile("packages/monochange__feedback/dist/hosted/feedback-frame.iife.js", "utf8"),
		readFile("packages/monochange__feedback/dist/hosted/feedback-auth.iife.js", "utf8"),
		readFile("packages/monochange__feedback/embed/feedback.html", "utf8"),
		readFile("packages/monochange__feedback/embed/feedback-auth.html", "utf8"),
		copyFile(
			"packages/monochange__feedback/dist/embed/feedback.iife.js",
			"app/public/embed/feedback.js",
		),
	]);
	await Promise.all([
		writeFile("app/public/embed/feedback-frame.js", frameJs),
		writeFile("app/public/embed/feedback-auth.js", authJs),
		writeFile(
			"app/public/embed/feedback.html",
			inlineBoot(frameHtml, "/embed/feedback-frame.js", frameJs),
		),
		writeFile(
			"app/public/embed/feedback-auth.html",
			inlineBoot(authHtml, "/embed/feedback-auth.js", authJs),
		),
		copyFile(
			"packages/monochange__feedback/embed/feedback-frame.css",
			"app/public/embed/feedback-frame.css",
		),
	]);

	const browserBundleBudget = { raw: 32_000, gzip: 10_000 };
	await Promise.all(
		["feedback.js", "feedback-frame.js", "feedback-auth.js"].map(async (file) => {
			const browserBundle = await readFile(`app/public/embed/${file}`);
			if (
				browserBundle.length > browserBundleBudget.raw ||
				gzipSync(browserBundle).length > browserBundleBudget.gzip
			) {
				throw new Error(
					`The feedback browser bundle ${file} exceeds its 32 KB raw / 10 KB gzip budget`,
				);
			}
		}),
	);
}
