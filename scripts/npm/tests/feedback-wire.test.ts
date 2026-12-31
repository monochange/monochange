import { readFileSync } from "node:fs";
import { expect, it } from "vitest";
import {
	FeedbackClient,
	type Conversation,
	type FeedbackContext,
} from "../../../packages/monochange__feedback/src/client.ts";

interface Expected {
	method: string;
	url: string;
	body: unknown;
}

interface Wire {
	endpoint: string;
	project: number;
	token: string;
	context: FeedbackContext;
	calls: { call: string; idempotent: boolean; rpc: Expected; rest: Expected; answer: unknown }[];
}

// The Rust client's tests replay the same file, so the two clients cannot drift apart.
const wire = JSON.parse(
	readFileSync(
		new URL("../../../fixtures/tests/feedback-client/wire.json", import.meta.url),
		"utf8",
	),
) as Wire;

const conversation = (
	wire.calls.find(({ call }) => call === "conversation")?.answer as { conversation: Conversation }
).conversation;

const calls: Record<string, (client: FeedbackClient) => Promise<unknown>> = {
	suggest: (client) => client.suggest("CSV"),
	start_conversation: (client) => client.startConversation("Export CSV"),
	conversation: (client) => client.getConversation("draft/1"),
	send_message: (client) => client.sendMessage(conversation, "Monthly"),
	submit: (client) => client.submit("draft/1", 2),
	item: (client) => client.getItem("fb-1"),
	reply: (client) => client.reply("fb-1", "Thanks"),
	vote: (client) => client.vote("fb-1"),
	retract_vote: (client) => client.vote("fb-1", false),
};

it.each(["rpc", "rest"] as const)("sends the shared %s wire format", async (protocol) => {
	for (const expected of wire.calls) {
		const sent: { url: string; init: RequestInit }[] = [];
		const client = new FeedbackClient({
			endpoint: wire.endpoint,
			project: wire.project,
			getClientToken: async () => wire.token,
			getContext: () => wire.context,
			fetch: (async (url: string, init: RequestInit) => {
				sent.push({ url, init });
				return protocol === "rest" && url.includes("/api/feedback_sdk_")
					? new Response("<html>Not found</html>", { status: 404 })
					: Response.json(expected.answer);
			}) as typeof fetch,
		});

		// oxlint-disable-next-line no-await-in-loop -- Each call needs its own client.
		await expect(calls[expected.call](client)).resolves.toEqual(expected.answer);

		const { url, init } = sent.at(-1)!;
		const headers = init.headers as Record<string, string>;
		expect({
			method: init.method,
			url,
			body: init.body === undefined ? null : JSON.parse(init.body as string),
		}).toEqual(expected[protocol]);
		expect(headers.Authorization).toBe(`Bearer ${wire.token}`);
		expect("Idempotency-Key" in headers).toBe(expected.idempotent);
		client.destroy();
	}
});
