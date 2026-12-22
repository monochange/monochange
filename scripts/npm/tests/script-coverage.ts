import { Session } from "node:inspector";
import type { Profiler } from "node:inspector";
import { expect } from "vitest";

/** Whether this run of a script reached `offset`, which its innermost range says. */
function reached(run: Profiler.ScriptCoverage, offset: number) {
	let innermost: Profiler.CoverageRange | undefined;
	for (const range of run.functions.flatMap((fn) => fn.ranges)) {
		if (range.startOffset > offset || range.endOffset <= offset) continue;
		if (
			!innermost ||
			range.endOffset - range.startOffset <= innermost.endOffset - innermost.startOffset
		) {
			innermost = range;
		}
	}
	return innermost !== undefined && innermost.count > 0;
}

/**
 * Records which parts of a browser script run while a test file executes it
 * under the name `filename`. The returned function ends the recording and
 * expects that every part ran.
 */
export async function recordCoverage(source: string, filename: string) {
	const session = new Session();
	session.connect();
	await new Promise<void>((resolve, reject) =>
		session.post("Profiler.enable", (error) => (error ? reject(error) : resolve())),
	);
	await new Promise<void>((resolve, reject) =>
		session.post("Profiler.startPreciseCoverage", { callCount: true, detailed: true }, (error) =>
			error ? reject(error) : resolve(),
		),
	);

	return async () => {
		const { result } = await new Promise<Profiler.TakePreciseCoverageReturnType>(
			(resolve, reject) =>
				session.post("Profiler.takePreciseCoverage", (error, value) =>
					error ? reject(error) : resolve(value),
				),
		);
		session.disconnect();
		const runs = result.filter((script) => script.url.endsWith(filename));
		const skipped = new Set<number>();
		for (const range of runs.flatMap((run) => run.functions.flatMap((fn) => fn.ranges))) {
			if (range.count > 0) continue;
			for (let offset = range.startOffset; offset < range.endOffset; offset++) skipped.add(offset);
		}
		const missed = [...skipped].filter((offset) => !runs.some((run) => reached(run, offset)));
		expect(runs.length).toBeGreaterThan(0);
		expect(missed.map((offset) => source.slice(offset, offset + 40))).toEqual([]);
	};
}
