import { randomBytes } from "node:crypto";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";

import { createFreshFixtureWorkspace, runCiDecide, type RunCiDecideResult } from "./cli.ts";
import type { ParsedJobNoul } from "./decision-types.ts";
import type { CliRunnerFn } from "./matrix.ts";
import { extractValidatedSessionHeader, OPENCODE_SESSION_HEADER } from "./proxy.ts";
import { MODEL_GOVERNED_JOBS } from "./score.ts";
import type { ModelJobVerdict, RigorLevel, ScenarioDefinition } from "./types.ts";

/**
 * Untuned fixed probability thresholds applied uniformly to both `default = "run"`
 * and `default = "skip"` jobs (no skip margin). Rule: run when `p >= threshold`
 * (an exact tie runs). Frozen in code prior to any live run.
 */
export const UNTUNED_RIGOR_THRESHOLDS: Readonly<Record<RigorLevel, number>> = {
	lenient: 0.7,
	balanced: 0.5,
	strict: 0.3,
	pedantic: 0.05,
};

export function thresholdNoul(noul: number | null, rigor: RigorLevel): boolean | null {
	if (noul === null || typeof noul !== "number" || !Number.isFinite(noul) || noul < 0 || noul > 1) {
		return null;
	}

	return noul >= UNTUNED_RIGOR_THRESHOLDS[rigor];
}

/**
 * Turn each model-governed job's valid `noul` probability into a chat verdict
 * for the real `monochange` CLI. Any job whose `noul` is missing, non-numeric,
 * wrong type, or outside [0, 1] is deliberately omitted so the CLI applies its
 * own no-verdict fallback.
 */
export function buildThresholdedChatVerdicts(
	model: string,
	rigor: RigorLevel,
	answers: Record<string, ParsedJobNoul>,
): Record<string, ModelJobVerdict> {
	const threshold = UNTUNED_RIGOR_THRESHOLDS[rigor];
	const verdicts: Record<string, ModelJobVerdict> = {};

	for (const jobId of MODEL_GOVERNED_JOBS) {
		const entry = answers[jobId];
		if (!entry || !entry.valid) {
			continue;
		}

		const decision = thresholdNoul(entry.noul, rigor);
		if (decision === null || entry.noul === null) {
			continue;
		}

		const comparator = decision ? ">=" : "<";
		verdicts[jobId] = {
			run: decision,
			reason: `${model} noul=${entry.noul} ${comparator} untuned ${rigor} threshold ${threshold}`,
		};
	}

	return verdicts;
}

interface BridgeSlotPayload {
	statusCode: number;
	verdicts: Record<string, ModelJobVerdict> | null;
	errorMessage?: string;
}

export interface CliGateBridgeHandle {
	baseUrl: string;
	dummyApiKey: string;
	registerSlot: (slotId: string, payload: BridgeSlotPayload) => string;
	clearSlot: (slotId: string) => void;
	close: () => Promise<void>;
}

function parseBridgeSlotId(url: string | undefined): string | null {
	if (!url) {
		return null;
	}

	const match = /^\/runs\/([^/]+)\/v1\/chat\/completions$/.exec(url);
	if (!match?.[1]) {
		return null;
	}

	return decodeURIComponent(match[1]);
}

/**
 * Localhost mock chat-completions server that serves thresholded decision-model
 * verdicts (with invalid/missing jobs omitted) to the real built `monochange` CLI
 * so every gate decision comes from the CLI itself rather than a TypeScript copy.
 */
export async function startCliGateBridgeServer(): Promise<CliGateBridgeHandle> {
	const dummyApiKey = `mc-decision-bridge-${randomBytes(12).toString("hex")}`;
	const slots = new Map<string, BridgeSlotPayload>();

	const server = createServer((req: IncomingMessage, res: ServerResponse) => {
		if (req.method !== "POST") {
			res.writeHead(404, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: "not found" } }));
			return;
		}

		const slotId = parseBridgeSlotId(req.url);
		if (!slotId) {
			res.writeHead(404, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: "unknown bridge slot" } }));
			return;
		}

		if (req.headers.authorization !== `Bearer ${dummyApiKey}`) {
			res.writeHead(401, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: "invalid bridge token" } }));
			return;
		}

		if (extractValidatedSessionHeader(req.headers) === null) {
			res.writeHead(400, { "content-type": "application/json" });
			res.end(
				JSON.stringify({
					error: { message: `missing or invalid ${OPENCODE_SESSION_HEADER} UUID header` },
				}),
			);
			return;
		}

		const payload = slots.get(slotId);
		if (!payload) {
			res.writeHead(404, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: `unregistered bridge slot: ${slotId}` } }));
			return;
		}

		req.resume();
		req.on("end", () => {
			if (payload.statusCode !== 200 || payload.verdicts === null) {
				res.writeHead(payload.statusCode, { "content-type": "application/json" });
				res.end(
					JSON.stringify({
						error: { message: payload.errorMessage ?? `upstream HTTP ${payload.statusCode}` },
					}),
				);
				return;
			}

			res.writeHead(200, { "content-type": "application/json" });
			res.end(
				JSON.stringify({
					id: `chatcmpl-decision-bridge-${slotId}`,
					object: "chat.completion",
					choices: [
						{
							index: 0,
							message: {
								role: "assistant",
								content: JSON.stringify(payload.verdicts),
							},
							finish_reason: "stop",
						},
					],
				}),
			);
		});
	});

	await new Promise<void>((resolveListen, rejectListen) => {
		server.once("error", rejectListen);
		server.listen(0, "127.0.0.1", () => {
			resolveListen();
		});
	});

	const address = server.address() as AddressInfo;
	const baseUrl = `http://127.0.0.1:${address.port}`;

	return {
		baseUrl,
		dummyApiKey,
		registerSlot: (slotId: string, payload: BridgeSlotPayload): string => {
			slots.set(slotId, payload);
			return `${baseUrl}/runs/${encodeURIComponent(slotId)}/v1/chat/completions`;
		},
		clearSlot: (slotId: string): void => {
			slots.delete(slotId);
		},
		close: async () => {
			await new Promise<void>((resolveClose) => {
				server.close(() => {
					resolveClose();
				});
			});
		},
	};
}

export interface EvaluateGateThroughCliOptions {
	cliPath: string;
	bridge: CliGateBridgeHandle;
	slotId: string;
	scenario: ScenarioDefinition;
	rigor: RigorLevel;
	verdicts: Record<string, ModelJobVerdict> | null;
	bridgeStatusCode?: number;
	bridgeErrorMessage?: string;
	cliRunner?: CliRunnerFn;
	timeoutMs?: number;
}

export async function evaluateGateThroughCli(
	options: EvaluateGateThroughCliOptions,
): Promise<RunCiDecideResult> {
	const cliRunner = options.cliRunner ?? runCiDecide;
	const apiUrl = options.bridge.registerSlot(options.slotId, {
		statusCode: options.bridgeStatusCode ?? (options.verdicts === null ? 502 : 200),
		verdicts: options.verdicts,
		errorMessage: options.bridgeErrorMessage,
	});
	const workspace = createFreshFixtureWorkspace(options.rigor, "opencode-go");

	try {
		return await cliRunner({
			cliPath: options.cliPath,
			workdir: workspace.dir,
			changedFiles: options.scenario.changedFiles,
			branch: `eval/${options.scenario.id}`,
			event: "pull_request",
			provider: "opencode-go",
			apiUrl,
			apiKeyForEnv: options.bridge.dummyApiKey,
			timeoutMs: options.timeoutMs,
		});
	} finally {
		options.bridge.clearSlot(options.slotId);
		workspace.cleanup();
	}
}
