import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { type HTMLElement, type HTMLTextAreaElement, Window } from "happy-dom";
import { afterAll, afterEach, beforeEach, expect, test, vi } from "vitest";
import { recordCoverage } from "./script-coverage.ts";

const source = readFileSync(
	new URL("../../../app/crates/monochange_app/src/editor.js", import.meta.url),
	"utf8",
);
const everythingRan = await recordCoverage(source, "monochange-editor.js");
afterAll(everythingRan);

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

type Answer = Error | { ok: boolean; body: string };

const PORTAL = `
	<form>
		<div data-editor="/p/acme/api">
			<button type="button" data-mode="write" aria-pressed="true">Write</button>
			<button type="button" data-mode="preview" aria-pressed="false">Preview</button>
			<div role="toolbar">
				${["bold", "italic", "code", "link", "quote", "bullet-list", "numbered-list"]
					.map((format) => `<button type="button" data-format="${format}">${format}</button>`)
					.join("")}
			</div>
			<textarea name="text"></textarea>
			<div data-preview hidden></div>
		</div>
		<div data-similar></div>
		<input name="contact">
	</form>
	<button type="button" id="elsewhere">Elsewhere</button>`;

function setup(answers: Answer[] = []) {
	const window = new Window({ url: "https://monochange.dev/p/acme/api" });
	const document = window.document;
	document.body.innerHTML = PORTAL;
	const fetch = vi.fn(async (_url: string, _init: { method: string; body: URLSearchParams }) => {
		const answer = answers.shift();
		if (!answer || answer instanceof Error) throw answer ?? new Error("unexpected request");
		return { ok: answer.ok, text: async () => answer.body };
	});
	runInNewContext(
		source,
		{
			document,
			DOMParser: window.DOMParser,
			Event: window.Event,
			URLSearchParams,
			fetch,
			setTimeout,
			clearTimeout,
		},
		{ filename: "monochange-editor.js" },
	);

	const find = <T = HTMLElement>(selector: string) => {
		const element = document.querySelector(selector);
		if (!element) throw new Error(`no ${selector} in ${document.body.innerHTML}`);
		return element as unknown as T;
	};
	const textarea = find<HTMLTextAreaElement>("textarea");
	return {
		document,
		fetch,
		find,
		textarea,
		type: (text: string) => {
			textarea.value = text;
			textarea.dispatchEvent(new window.Event("input", { bubbles: true }));
		},
		input: (selector: string) =>
			find(selector).dispatchEvent(new window.Event("input", { bubbles: true })),
		/** Formats the marked part of `text`, and marks what is selected afterwards. */
		format: (name: string, text: string) => {
			const start = text.indexOf("[");
			const end = text.indexOf("]") - 1;
			textarea.value = text.replace("[", "").replace("]", "");
			textarea.setSelectionRange(start, end);
			find(`[data-format=${name}]`).click();
			const { value, selectionStart, selectionEnd } = textarea;
			return `${value.slice(0, selectionStart)}[${value.slice(selectionStart, selectionEnd)}]${value.slice(selectionEnd)}`;
		},
	};
}

/** Lets the script finish the requests it started. */
const settle = () => vi.advanceTimersByTimeAsync(0);

test.each([
	["bold", "a [word] here", "a **[word]** here"],
	["bold", "a [] here", "a **[]** here"],
	["italic", "a [word] here", "a _[word]_ here"],
	["code", "a [word] here", "a `[word]` here"],
	["link", "see [docs]", "see [docs]([https://])"],
	["link", "see []", "see [link text]([https://])"],
	["quote", "one\nt[w]o\nthree", "one\n[> two]\nthree"],
	["bullet-list", "o[ne\ntw]o", "[- one\n- two]"],
	["numbered-list", "zero\n[one\ntwo]", "zero\n[1. one\n2. two]"],
])("%s formats %j", (name, before, after) => {
	const app = setup();
	expect(app.format(name, before)).toBe(after);
	expect(app.document.activeElement).toBe(app.textarea);
});

test("the preview takes the place of the text", async () => {
	const app = setup([
		{ ok: true, body: "<p><strong>Bold</strong></p>" },
		{ ok: false, body: "Too many requests." },
	]);
	app.textarea.value = "**Bold**";
	app.find("[data-mode=preview]").click();

	const preview = app.find("[data-preview]");
	expect(preview.textContent).toBe("Rendering preview…");
	expect(preview.hidden).toBe(false);
	expect(app.textarea.hidden).toBe(true);
	expect(app.find("[role=toolbar]").hidden).toBe(true);
	expect(app.find("[data-mode=preview]").getAttribute("aria-pressed")).toBe("true");
	expect(app.find("[data-mode=write]").getAttribute("aria-pressed")).toBe("false");
	await settle();
	const [url, init] = app.fetch.mock.calls[0];
	expect(url).toBe("/p/acme/api/preview");
	expect(init.method).toBe("POST");
	expect(init.body.toString()).toBe("text=**Bold**");
	expect(preview.innerHTML).toBe("<p><strong>Bold</strong></p>");

	app.find("[data-mode=write]").click();
	expect(preview.hidden).toBe(true);
	expect(app.textarea.hidden).toBe(false);
	expect(app.find("[role=toolbar]").hidden).toBe(false);

	app.find("[data-mode=preview]").click();
	await settle();
	expect(app.find("[data-preview] .form-error").textContent).toBe("Too many requests.");
});

test("a pause in typing points at similar requests", async () => {
	const app = setup([{ ok: true, body: "<p>Dark mode</p>" }]);
	app.type("Add dark");
	await vi.advanceTimersByTimeAsync(200);
	app.type("Add dark mode");
	await vi.advanceTimersByTimeAsync(299);
	expect(app.fetch).not.toHaveBeenCalled();
	await vi.advanceTimersByTimeAsync(1);
	expect(app.fetch).toHaveBeenCalledOnce();
	expect(app.fetch.mock.calls[0][0]).toBe("/p/acme/api/similar");
	expect(app.find("[data-similar]").innerHTML).toBe("<p>Dark mode</p>");

	app.type("   Add   ");
	await vi.advanceTimersByTimeAsync(300);
	expect(app.fetch).toHaveBeenCalledOnce();
	expect(app.find("[data-similar]").innerHTML).toBe("");
});

test("an answer about an older text, or none at all, changes nothing", async () => {
	const app = setup([{ ok: true, body: "<p>Old</p>" }, new Error("offline")]);
	app.type("Add dark mode");
	vi.advanceTimersByTime(300);
	app.textarea.value = "Add light mode";
	await settle();
	expect(app.fetch).toHaveBeenCalledOnce();
	expect(app.find("[data-similar]").innerHTML).toBe("");

	app.type("Add light mode");
	await vi.advanceTimersByTimeAsync(300);
	expect(app.fetch).toHaveBeenCalledTimes(2);
	expect(app.find("[data-similar]").innerHTML).toBe("");
});

test("fields and buttons outside the editor are left alone", async () => {
	const app = setup();
	app.find("#elsewhere").click();
	app.input("[name=contact]");
	await vi.advanceTimersByTimeAsync(1000);
	expect(app.fetch).not.toHaveBeenCalled();
});
