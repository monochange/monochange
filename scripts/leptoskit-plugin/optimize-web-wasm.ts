import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { availableParallelism, tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { brotliCompress, constants, gzip, gzipSync } from "node:zlib";

const gzipAsync = promisify(gzip);
const brotliCompressAsync = promisify(brotliCompress);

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

async function brotliSizeAsync(bytes: Buffer): Promise<number> {
	const compressed = await brotliCompressAsync(bytes, {
		params: {
			[constants.BROTLI_PARAM_QUALITY]: 11,
			[constants.BROTLI_PARAM_LGWIN]: 24,
		},
	});

	return compressed.length;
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

function runWasmOpt(bin: string, args: string[], name: string, singleCore: boolean): Promise<void> {
	return new Promise((resolvePromise, reject) => {
		const env =
			singleCore && process.env.BINARYEN_CORES === undefined
				? { ...process.env, BINARYEN_CORES: "1" }
				: process.env;
		const child = spawn(bin, args, { stdio: ["ignore", "ignore", "pipe"], env });
		let stderr = "";
		child.stderr.setEncoding("utf8");
		child.stderr.on("data", (chunk: string) => {
			stderr += chunk;
		});
		child.on("error", (error) => {
			reject(new Error(`wasm-opt failed for ${name}: ${error.message}`));
		});
		child.on("close", (code, signal) => {
			if (code === 0) {
				resolvePromise();
				return;
			}
			const detail = stderr || (signal ? `signal ${signal}` : `exit code ${String(code)}`);
			reject(new Error(`wasm-opt failed for ${name}: ${detail}`));
		});
	});
}

async function runPool<T>(
	items: readonly T[],
	concurrency: number,
	worker: (item: T) => Promise<void>,
): Promise<void> {
	if (items.length === 0) return;
	let nextIndex = 0;
	let firstError: unknown;
	const workerCount = Math.min(Math.max(1, concurrency), items.length);

	const runWorker = async (): Promise<void> => {
		for (;;) {
			if (firstError !== undefined) return;
			const index = nextIndex;
			nextIndex += 1;
			if (index >= items.length) return;
			try {
				// eslint-disable-next-line eslint/no-await-in-loop -- bounded worker pool intentionally pulls the next queued job after finishing the current one.
				await worker(items[index]);
			} catch (error) {
				firstError ??= error;
				return;
			}
		}
	};

	await Promise.all(Array.from({ length: workerCount }, () => runWorker()));
	if (firstError !== undefined) throw firstError;
}

type WasmCandidate = {
	bytes: Buffer;
	gzipBytes: number;
};

type WasmFileState = {
	index: number;
	name: string;
	input: string;
	original: Buffer;
	contract: string;
	originalGzip: number;
	candidates: (WasmCandidate | undefined)[];
};

/** Re-optimize split modules without changing their linking contracts or increasing transfer sizes. */
export async function optimizeWebWasm(
	pkgDir: string,
	options?: { concurrency?: number },
): Promise<{ files: number; gzipSaved: number }> {
	const scratch = mkdtempSync(join(tmpdir(), "monochange-wasm-"));
	const wasmOptBin = process.env.MONOCHANGE_WASM_OPT_BIN ?? "wasm-opt";
	const concurrency = Math.max(1, options?.concurrency ?? availableParallelism());
	let files = 0;
	let gzipSaved = 0;

	try {
		// Schedule the largest WASM modules first (LPT) so slow passes never sit
		// at the tail of the worker pool after smaller split chunks finish.
		const entries: WasmFileState[] = readdirSync(pkgDir)
			.filter((entry) => entry.endsWith(".wasm"))
			.toSorted()
			.map((name, index) => {
				const input = join(pkgDir, name);
				const original = readFileSync(input);
				return {
					index,
					name,
					input,
					original,
					contract: moduleInterface(original),
					originalGzip: gzipSync(original).length,
					candidates: Array.from<WasmCandidate | undefined>({ length: PASSES.length }),
				};
			})
			.toSorted((left, right) => right.original.byteLength - left.original.byteLength);

		const jobs: { file: WasmFileState; passIndex: number }[] = [];
		for (const file of entries) {
			for (let passIndex = 0; passIndex < PASSES.length; passIndex += 1) {
				jobs.push({ file, passIndex });
			}
		}

		await runPool(jobs, concurrency, async ({ file, passIndex }) => {
			const output = join(scratch, `${file.index}-${passIndex}.wasm`);
			await runWasmOpt(
				wasmOptBin,
				[...FEATURES, ...PASSES[passIndex], file.input, "-o", output],
				file.name,
				concurrency > 1,
			);
			const candidate = readFileSync(output);
			rmSync(output, { force: true });

			if (moduleInterface(candidate) !== file.contract) {
				throw new Error(`wasm-opt changed imports or exports for ${file.name}`);
			}

			// Raw size alone is a poor proxy for transfer size. Check fast default
			// gzip first so rejected passes never pay for gzip-9 or Brotli-11.
			const candidateGzip = gzipSync(candidate).length;
			if (candidateGzip < file.originalGzip) {
				file.candidates[passIndex] = { bytes: candidate, gzipBytes: candidateGzip };
			}
		});

		const winners: { input: string; bytes: Buffer; saved: number }[] = [];
		await runPool(entries, concurrency, async (file) => {
			let originalGzip9: number | undefined;
			let originalBrotli: number | undefined;
			let best = file.original;
			let bestGzip = file.originalGzip;

			for (const candidate of file.candidates) {
				if (candidate === undefined || candidate.gzipBytes >= bestGzip) {
					continue;
				}

				// eslint-disable-next-line eslint/no-await-in-loop -- candidates are evaluated in deterministic PASSES order and lazily compute gzip-9/Brotli-11 only for strictly smaller gzip winners.
				const [origGz9, candGz9] = await Promise.all([
					originalGzip9 ?? gzipAsync(file.original, { level: 9 }).then((buf) => buf.length),
					gzipAsync(candidate.bytes, { level: 9 }).then((buf) => buf.length),
				]);
				originalGzip9 = origGz9;
				if (candGz9 > originalGzip9) {
					continue;
				}

				// eslint-disable-next-line eslint/no-await-in-loop -- Brotli-11 only runs after gzip-9 passes, preserving deterministic PASSES selection order.
				const [origBr, candBr] = await Promise.all([
					originalBrotli ?? brotliSizeAsync(file.original),
					brotliSizeAsync(candidate.bytes),
				]);
				originalBrotli = origBr;
				if (candBr > originalBrotli) {
					continue;
				}

				best = candidate.bytes;
				bestGzip = candidate.gzipBytes;
			}

			if (best !== file.original) {
				winners.push({ input: file.input, bytes: best, saved: file.originalGzip - bestGzip });
			}
		});

		for (const winner of winners) {
			writeFileSync(winner.input, winner.bytes);
			files += 1;
			gzipSaved += winner.saved;
		}
	} finally {
		rmSync(scratch, { recursive: true, force: true });
	}

	return { files, gzipSaved };
}
