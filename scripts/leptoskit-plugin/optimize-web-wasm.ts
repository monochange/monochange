import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";

const FEATURES = [
	"--enable-bulk-memory",
	"--enable-nontrapping-float-to-int",
	"--enable-sign-ext",
	"--enable-mutable-globals",
	"--enable-reference-types",
	"--enable-multivalue",
];
const STRIP_METADATA = ["--strip-producers", "--strip-target-features"];
const PASSES = [
	STRIP_METADATA,
	[
		"-Oz",
		"--converge",
		"--low-memory-unused",
		"--vacuum",
		"--dce",
		"--merge-similar-functions",
		"-Oz",
		...STRIP_METADATA,
	],
	[
		"--flatten",
		"--rereloop",
		"-Oz",
		"--converge",
		"--low-memory-unused",
		"--merge-similar-functions",
		"-Oz",
		...STRIP_METADATA,
	],
	["--flatten", "--rereloop", "-Oz", "--merge-similar-functions", "-Oz", ...STRIP_METADATA],
	["--flatten", "--rereloop", "-O3", ...STRIP_METADATA],
];

function brotliSize(bytes: Buffer): number {
	return brotliCompressSync(bytes, {
		params: {
			[constants.BROTLI_PARAM_QUALITY]: 11,
			[constants.BROTLI_PARAM_LGWIN]: 24,
		},
	}).length;
}

function moduleInterface(bytes: Buffer): string {
	const module = new WebAssembly.Module(new Uint8Array(bytes));

	return JSON.stringify({
		imports: WebAssembly.Module.imports(module)
			.map((entry) => JSON.stringify(entry))
			.toSorted(),
		exports: WebAssembly.Module.exports(module)
			.map((entry) => JSON.stringify(entry))
			.toSorted(),
	});
}

/** Re-optimize split modules without changing their linking contracts or increasing transfer sizes. */
export function optimizeWebWasm(pkgDir: string): { files: number; gzipSaved: number } {
	const scratch = mkdtempSync(join(tmpdir(), "monochange-wasm-"));
	let files = 0;
	let gzipSaved = 0;

	try {
		for (const name of readdirSync(pkgDir).filter((entry) => entry.endsWith(".wasm"))) {
			const input = join(pkgDir, name);
			const original = readFileSync(input);
			const contract = moduleInterface(original);
			const originalGzip = gzipSync(original).length;
			let originalGzip9: number | undefined;
			let originalBrotli: number | undefined;
			let best = original;
			let bestGzip = originalGzip;

			for (const passes of PASSES) {
				const output = join(scratch, name);
				rmSync(output, { force: true });
				const result = spawnSync(
					process.env.MONOCHANGE_WASM_OPT_BIN ?? "wasm-opt",
					[...FEATURES, ...passes, input, "-o", output],
					{ encoding: "utf8" },
				);

				if (result.error || result.status !== 0) {
					throw new Error(`wasm-opt failed for ${name}: ${result.error?.message ?? result.stderr}`);
				}

				const candidate = readFileSync(output);

				if (moduleInterface(candidate) !== contract) {
					throw new Error(`wasm-opt changed imports or exports for ${name}`);
				}

				// Raw size alone is a poor proxy for transfer size. Check fast default
				// gzip first so rejected passes never pay for gzip-9 or Brotli-11.
				const candidateGzip = gzipSync(candidate).length;
				if (candidateGzip >= bestGzip) {
					continue;
				}

				originalGzip9 ??= gzipSync(original, { level: 9 }).length;
				const candidateGzip9 = gzipSync(candidate, { level: 9 }).length;
				if (candidateGzip9 > originalGzip9) {
					continue;
				}

				originalBrotli ??= brotliSize(original);
				const candidateBrotli = brotliSize(candidate);
				if (candidateBrotli > originalBrotli) {
					continue;
				}

				best = candidate;
				bestGzip = candidateGzip;
			}

			if (best !== original) {
				writeFileSync(input, best);
				files += 1;
				gzipSaved += originalGzip - bestGzip;
			}
		}
	} finally {
		rmSync(scratch, { recursive: true, force: true });
	}

	return { files, gzipSaved };
}
