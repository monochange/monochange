import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import {
	type HTMLDetailsElement,
	type HTMLElement,
	type HTMLFormElement,
	type HTMLInputElement,
	type HTMLSelectElement,
	Window,
} from "happy-dom";
import { afterAll, expect, test, vi } from "vitest";
import { recordCoverage } from "./script-coverage.ts";

const source = readFileSync(
	new URL("../../../app/crates/monochange_app/src/workspace.js", import.meta.url),
	"utf8",
);
const everythingRan = await recordCoverage(source, "monochange-workspace.js");
afterAll(everythingRan);

const PAGE = "https://monochange.dev/dashboard";

/** What the server answers, or the reason it can't be reached. */
type Answer = Error | { body: string; type?: string | null; url?: string };

function setup(html: string, options: { answers?: Answer[]; loading?: boolean } = {}) {
	const window = new Window({ url: PAGE });
	const document = window.document;
	document.body.innerHTML = `<main id="main-content">${html}</main>`;
	if (options.loading) {
		Object.defineProperty(document, "readyState", { configurable: true, value: "loading" });
	}
	const answers = [...(options.answers ?? [])];
	const fetch = vi.fn(async (_url: string, _init?: { method: string; body: URLSearchParams }) => {
		const answer = answers.shift();
		if (!answer || answer instanceof Error) throw answer ?? new Error("unexpected request");
		const type = answer.type === undefined ? "text/html; charset=utf-8" : answer.type;
		return {
			headers: new Headers(type === null ? {} : { "content-type": type }),
			redirected: answer.url !== undefined,
			url: answer.url ?? PAGE,
			text: async () => answer.body,
		};
	});
	const writeText = vi.fn(async (_text: string) => {});
	const location = { pathname: "/dashboard", assign: vi.fn() };
	const history = { replaceState: vi.fn() };

	runInNewContext(
		source,
		{
			document,
			DOMParser: window.DOMParser,
			FormData: window.FormData,
			CSS: window.CSS,
			URL,
			URLSearchParams,
			fetch,
			location,
			history,
			navigator: { clipboard: { writeText } },
			requestAnimationFrame: (run: () => void) => run(),
		},
		{ filename: "monochange-workspace.js" },
	);

	const find = <T = HTMLElement>(selector: string) => {
		const element = document.querySelector(selector);
		if (!element) throw new Error(`no ${selector} in ${document.body.innerHTML}`);
		return element as unknown as T;
	};
	return {
		document,
		fetch,
		writeText,
		location,
		history,
		find,
		text: (selector: string) => find(selector).textContent.trim(),
		fire: (selector: string, type: string) =>
			find(selector).dispatchEvent(new window.Event(type, { bubbles: true, cancelable: true })),
		/** What was read out last. */
		announced: () => document.body.lastElementChild?.textContent,
	};
}

/** Lets the script finish the requests it started. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const page = (html: string) => ({
	body: `<!DOCTYPE html><html><body><main id="main-content">${html}</main></body></html>`,
});

const keys = (list: string, extra = "") => `
	<section id="connection" data-fresh><a href="/state-${list}">Connect</a></section>
	<details id="more"><summary>More</summary></details>
	<div id="keys">
		<p role="status">${extra}</p>
		<p>${list}</p>
		<form id="save" data-parts="keys" action="/account/keys">
			<input name="label" value="Fresh key">
			<button type="submit" data-pending="Saving…"><span>Save<span> key</span></span></button>
		</form>
	</div>
	<p id="untouched">Before</p>`;

test("a form renews only its parts and keeps everything else", async () => {
	const app = setup(keys("none"), {
		answers: [page(keys("one", "Key saved.").replace("Before", "After"))],
		loading: true,
	});
	app.document.dispatchEvent(new (app.document.defaultView as Window).Event("DOMContentLoaded"));
	app.find<HTMLDetailsElement>("#more").open = true;
	expect(app.fire("#save", "submit")).toBe(false);

	const button = app.find("#save button");
	expect(button.textContent).toBe("Saving… key");
	expect(button.getAttribute("aria-disabled")).toBe("true");
	// A second submission waits for the first.
	app.fire("#save", "submit");
	await settle();

	expect(app.fetch).toHaveBeenCalledOnce();
	const [url, init] = app.fetch.mock.calls[0];
	expect(url).toBe("https://monochange.dev/account/keys");
	expect(init?.method).toBe("POST");
	expect(init?.body.toString()).toBe("label=Fresh+key");
	expect(app.text("#keys > p:nth-of-type(2)")).toBe("one");
	expect(app.text("#untouched")).toBe("Before");
	// The connection link belongs to one page load, so it's renewed as well.
	expect(app.find("#connection a").getAttribute("href")).toBe("/state-one");
	expect(app.find<HTMLDetailsElement>("#more").open).toBe(true);
	expect(app.announced()).toBe("Key saved.");
	expect(app.document.activeElement).toBe(app.find("#save button"));
	expect(app.text("#save button")).toBe("Save key");
});

test("a button without another label keeps its own while its form is sent", async () => {
	const form = (state: string) =>
		`<form id="vote" data-parts="vote" action="/vote"><button type="submit">${state}</button></form>`;
	const app = setup(form("Vote"), { answers: [page(form("Voted"))] });
	app.fire("#vote", "submit");
	expect(app.text("#vote button")).toBe("Vote");
	expect(app.find("#vote button").getAttribute("aria-disabled")).toBe("true");
	await settle();

	expect(app.text("#vote button")).toBe("Voted");
	expect(app.document.activeElement).toBe(app.find("#vote button"));
});

test("a part can be the status itself, and an answer can choose the focus", async () => {
	const status = (text: string) => `<p id="note" role="status">${text}</p>
		<div id="rows">
			<form data-parts="note rows gone" action="/rows"><button type="submit" data-pending="…"><span>Go</span></button></form>
			<select ${text && "autofocus"}></select>
		</div>`;
	const app = setup(status(""), { answers: [page(status("Added."))] });
	app.fire("form", "submit");
	await settle();

	expect(app.announced()).toBe("Added.");
	expect(app.document.activeElement).toBe(app.find("select"));
});

test("an answer without the parts replaces the page", async () => {
	const app = setup(keys("none"), { answers: [page("<h1>Repositories couldn't be loaded</h1>")] });
	app.fire("#save", "submit");
	await settle();

	expect(app.text("#main-content")).toBe("Repositories couldn't be loaded");
});

test("an answer from another page opens it", async () => {
	const app = setup(keys("none"), {
		answers: [{ ...page(""), url: "https://monochange.dev/login?next=%2Faccount" }],
	});
	app.fire("#save", "submit");
	await settle();

	expect(app.location.assign).toHaveBeenCalledWith("https://monochange.dev/login?next=%2Faccount");
	expect(app.text("#keys > p:nth-of-type(2)")).toBe("none");
});

test("a form says why it wasn't saved, and works again", async () => {
	const app = setup(keys("none"), {
		answers: [
			{ body: "Too many requests.", type: "text/plain" },
			{ body: "No type.", type: null },
			new Error("offline"),
			{ ...page(keys("one")), url: `${PAGE}?saved=1` },
		],
	});
	for (const reason of [
		"Too many requests.",
		"No type.",
		"monochange couldn't be reached. Check your connection and try again.",
	]) {
		app.fire("#save", "submit");
		await settle();
		expect(app.document.querySelectorAll("[role=alert]")).toHaveLength(1);
		expect(app.text("[role=alert]")).toBe(reason);
		expect(app.text("#save button")).toBe("Save key");
		expect(app.find("#save button").hasAttribute("aria-disabled")).toBe(false);
	}
	app.fire("#save", "submit");
	await settle();
	expect(app.document.querySelector("[role=alert]")).toBeNull();
	expect(app.text("#keys > p:nth-of-type(2)")).toBe("one");
});

const row = (name: string) => `<li data-name="${name}">${name}</li>`;

const card = (account: string, names: string[], page = 1) => `
	<li data-account="${account}">
		<span data-when="all">${names.length} repositories</span>
		<span data-when="filtered" hidden><span data-count></span> match</span>
		<details><summary>Repositories</summary>
			<div data-repositories="2">
				<ul>${names.map((name) => row(`${account}/${name}`)).join("")}</ul>
				<p class="repository-none" hidden>No match for <span data-search></span></p>
				<nav class="pager">
					<span data-first></span>–<span data-last></span> of <span data-matches></span>
					<a data-step="-1" aria-disabled="true">Previous</a>
					<span data-page>${page}</span>/<span data-pages></span>
					<a data-step="1" href="?page=2">Next</a>
				</nav>
			</div>
		</details>
	</li>`;

const lists = `
	<form data-filters><input name="q" value=""><select name="org"><option value=""></option><option>acme</option><option>zeta</option></select></form>
	<p><span data-when="all">All</span><span data-when="filtered" hidden><span data-total></span> match</span></p>
	<div id="results">
		<ul>${card("acme", ["api", "web", "web-admin", "docs", "cli"])}${card("zeta", ["web"])}</ul>
		<div data-no-matches hidden>Nothing</div>
	</div>
	<form id="save" data-parts="results" action="/save"><button type="submit" data-pending="…"><span>Save</span></button></form>`;

const shown = (app: ReturnType<typeof setup>, account: string) =>
	[...app.document.querySelectorAll(`[data-account=${account}] [data-name]`)]
		.filter((element) => !(element as unknown as HTMLElement).hidden)
		.map((element) => element.textContent);

test("the filters narrow every list and the address", () => {
	const app = setup(lists);
	const search = app.find<HTMLInputElement>("[name=q]");
	search.value = " WEB ";
	app.fire("[name=q]", "input");

	expect(shown(app, "acme")).toEqual(["acme/web", "acme/web-admin"]);
	expect(shown(app, "zeta")).toEqual(["zeta/web"]);
	expect(app.text("[data-total]")).toBe("3");
	expect(app.text("[data-account=acme] [data-count]")).toBe("2");
	expect(app.find("[data-when=all]").hidden).toBe(true);
	expect(app.find("[data-when=filtered]").hidden).toBe(false);
	expect(app.find<HTMLDetailsElement>("[data-account=zeta] details").open).toBe(true);
	expect(app.find("[data-account=acme] .pager").hidden).toBe(true);
	expect(app.history.replaceState).toHaveBeenLastCalledWith(null, "", "?q=WEB");

	app.find<HTMLSelectElement>("[name=org]").value = "zeta";
	expect(app.fire("[data-filters]", "submit")).toBe(false);
	expect(app.find("[data-account=acme]").hidden).toBe(true);
	expect(app.text("[data-total]")).toBe("1");
	expect(app.history.replaceState).toHaveBeenLastCalledWith(null, "", "?q=WEB&org=zeta");

	search.value = "acme/web";
	app.fire("[name=q]", "input");
	expect(app.find("[data-no-matches]").hidden).toBe(false);
	expect(app.find("[data-account=zeta] .repository-none").hidden).toBe(false);
	expect(app.text("[data-account=zeta] [data-search]")).toBe("acme/web");
	expect(app.text("[data-account=zeta] [data-first]")).toBe("0");

	search.value = "";
	app.find<HTMLSelectElement>("[name=org]").value = "";
	app.fire("[name=q]", "input");
	expect(shown(app, "acme")).toEqual(["acme/api", "acme/web"]);
	expect(app.find("[data-when=all]").hidden).toBe(false);
	expect(app.history.replaceState).toHaveBeenLastCalledWith(null, "", "/dashboard");
});

test("a list turns its pages and stays on one when it's renewed", async () => {
	const app = setup(lists, { answers: [page(lists)] });
	const step = (by: number) => app.find(`[data-account=acme] [data-step="${by}"]`);
	step(-1).click();
	expect(app.find("[data-account=acme] [data-repositories]").dataset.page).toBeUndefined();

	step(1).click();
	step(1).click();
	expect(shown(app, "acme")).toEqual(["acme/cli"]);
	expect(app.text("[data-account=acme] [data-first]")).toBe("5");
	expect(app.text("[data-account=acme] [data-pages]")).toBe("3");
	expect(step(1).hasAttribute("href")).toBe(false);
	expect(step(1).getAttribute("aria-disabled")).toBe("true");
	expect(step(-1).getAttribute("href")).toBe("?page=2");

	app.fire("#save", "submit");
	await settle();
	expect(shown(app, "acme")).toEqual(["acme/cli"]);
});

test("a page about one account narrows its list without a card", () => {
	const app = setup(`
		<form data-filters><input name="q" value="web"></form>
		<div data-repositories="2">
			<ul>${row("acme/api")}${row("acme/web")}</ul>
			<p class="repository-none" hidden>No match for <span data-search></span></p>
			<nav class="pager"><span data-page>1</span></nav>
		</div>
		<p><span data-total></span></p>`);
	app.fire("[name=q]", "input");

	expect(app.find("[data-name='acme/api']").hidden).toBe(true);
	expect(app.find("[data-name='acme/web']").hidden).toBe(false);
	expect(app.text("[data-total]")).toBe("1");
});

test("a filter hides choices without changing them", () => {
	const choice = (name: string) =>
		`<label data-name="${name}"><input type="checkbox" name="repositories" value="${name}" checked>${name}</label>`;
	const app = setup(`
		<fieldset>
			<label data-picker-filter><input type="search"></label>
			${choice("acme/api")}${choice("acme/web")}
			<p class="repository-none" hidden>No match</p>
		</fieldset>`);
	const search = app.find<HTMLInputElement>("[type=search]");
	search.value = " API ";
	app.fire("[type=search]", "input");
	expect(app.find("[data-name='acme/api']").hidden).toBe(false);
	expect(app.find("[data-name='acme/web']").hidden).toBe(true);
	expect(app.find<HTMLInputElement>("[value='acme/web']").checked).toBe(true);
	expect(app.find(".repository-none").hidden).toBe(true);

	search.value = "nothing";
	app.fire("[type=search]", "input");
	expect(app.find(".repository-none").hidden).toBe(false);
});

const PROVIDERS = `
	<input name="model">
	<select name="provider">
		<option value="openrouter" data-model="vendor/model">OpenRouter</option>
		<option value="openai-compatible" data-model="gpt" data-base-url>Compatible</option>
	</select>
	<input name="base_url">`;

const NEW_KEY = `
	<details data-new-key="7" data-repository="acme/$&amp;">
		<summary>Add key</summary><p>Open the form</p>
	</details>
	<details id="other"><summary>Other</summary></details>`;

test("a row opens its own copy of the form for a new key", () => {
	const template = `<template id="new-key-form"><form action="/repositories/{id}/keys"><p>New key for {name}</p>${PROVIDERS}</form></template>`;
	const app = setup(NEW_KEY + template);
	const row = app.find<HTMLDetailsElement>("[data-new-key]");
	const toggle = (selector: string) => app.fire(selector, "toggle");
	toggle("[data-new-key]");
	expect(app.text("[data-new-key] p")).toBe("Open the form");

	row.open = true;
	toggle("[data-new-key]");
	const form = app.find<HTMLFormElement>("[data-new-key] form");
	expect(form.getAttribute("action")).toBe("/repositories/7/keys");
	expect(app.text("[data-new-key] p")).toBe("New key for acme/$&");
	expect(row.textContent).not.toContain("Open the form");
	expect(app.find("[data-new-key] [name=model]").getAttribute("placeholder")).toBe(
		"e.g. vendor/model",
	);

	toggle("[data-new-key]");
	expect(app.find("[data-new-key] form")).toBe(form);
	toggle("#other");
	expect(app.document.querySelector("#other form")).toBeNull();
});

test("a page without the form keeps the link to it", () => {
	const app = setup(NEW_KEY);
	app.find<HTMLDetailsElement>("[data-new-key]").open = true;
	app.fire("[data-new-key]", "toggle");

	expect(app.text("[data-new-key] p")).toBe("Open the form");
});

test("only a provider with its own address asks for one", () => {
	const app = setup(`<form>${PROVIDERS}</form>`);
	const baseUrl = app.find<HTMLInputElement>("[name=base_url]");
	expect(baseUrl.disabled).toBe(true);

	app.find<HTMLSelectElement>("[name=provider]").value = "openai-compatible";
	app.fire("[name=provider]", "change");
	expect(baseUrl.disabled).toBe(false);
	expect(baseUrl.required).toBe(true);
	expect(app.find<HTMLInputElement>("[name=model]").placeholder).toBe("e.g. gpt");
});

test("choosing another key clears what the last one did", () => {
	const app = setup(`
		<div class="repo-model-link">
			<select id="key"><option></option></select>
			<p class="model-key-notice">Saved</p><p class="form-error">Failed</p>
		</div>
		<p class="model-key-notice">Elsewhere</p>`);
	app.fire("#key", "change");

	expect(app.document.querySelector(".form-error")).toBeNull();
	expect(app.text(".model-key-notice")).toBe("Elsewhere");
});

test("notices load after the page, and copy their prompt", async () => {
	const app = setup(
		`<div id="cuts" data-load="/repositories/release-cuts"></div>
		<div id="same" data-load="/repositories/same">Same</div>
		<div id="failed" data-load="/repositories/failed">Failed</div>`,
		{
			answers: [
				page(`<div id="cuts">
					<details><summary>Prompt</summary><code id="prompt">Switch it</code></details>
					<button hidden data-copy-from="prompt" data-copied="Copied">Copy</button></div>`),
				page("<p>Sign in</p>"),
				new Error("offline"),
			],
		},
	);
	await settle();
	expect(app.fetch.mock.calls.map(([url]) => url)).toEqual([
		"/repositories/release-cuts",
		"/repositories/same",
		"/repositories/failed",
	]);
	expect(app.text("#same")).toBe("Same");
	expect(app.text("#failed")).toBe("Failed");
	const copy = app.find("[data-copy-from]");
	expect(copy.hidden).toBe(false);

	app.writeText.mockRejectedValueOnce(new Error("denied"));
	copy.click();
	await settle();
	expect(copy.textContent).toBe("Copy");
	expect(app.find<HTMLDetailsElement>("details").open).toBe(true);

	copy.click();
	await settle();
	expect(app.writeText).toHaveBeenLastCalledWith("Switch it");
	expect(copy.textContent).toBe("Copied");
});
