import { readFileSync } from "node:fs";
import { Session } from "node:inspector";
import { runInNewContext } from "node:vm";
import { type HTMLElement, type HTMLInputElement, Window } from "happy-dom";
import { afterAll, expect, test, vi } from "vitest";

const coverage = new Session();
coverage.connect();
await new Promise<void>((resolve, reject) =>
	coverage.post("Profiler.enable", (error) => (error ? reject(error) : resolve())),
);
await new Promise<void>((resolve, reject) =>
	coverage.post("Profiler.startPreciseCoverage", { callCount: true, detailed: true }, (error) =>
		error ? reject(error) : resolve(),
	),
);

const source = readFileSync(
	new URL("../../../app/crates/monochange_app/src/public-chrome.js", import.meta.url),
	"utf8",
);

type SetupOptions = {
	html: string;
	dark?: boolean;
	readyState?: "loading" | "complete";
	platform?: string;
	throwStorage?: boolean;
	fetchImpl?: typeof fetch;
};

function setup(options: SetupOptions) {
	const window = new Window({ url: "https://monochange.dev/" });
	const document = window.document;
	if (options.dark) document.documentElement.className = "dark";
	else document.documentElement.className = "light";
	document.body.innerHTML = options.html;
	if (options.readyState !== undefined) {
		Object.defineProperty(document, "readyState", {
			configurable: true,
			value: options.readyState,
		});
	}
	const storage = new Map<string, string>();
	const localStorage = {
		getItem: (key: string) => storage.get(key) ?? null,
		setItem: (key: string, value: string) => {
			if (options.throwStorage) throw new Error("quota");
			storage.set(key, value);
		},
	};
	const writeText = vi.fn(async () => {});
	const navigator = {
		platform: options.platform ?? "Linux x86_64",
		clipboard: { writeText },
	};
	const timers: Array<{ id: number; fn: () => void }> = [];
	let nextTimer = 1;
	const rafs: Array<() => void> = [];
	const assigned: string[] = [];
	const assignMock = (href: string) => {
		assigned.push(href);
	};
	const winProxy = new Proxy(window, {
		get(target, prop, receiver) {
			if (prop === "location") return { assign: assignMock };
			const value = Reflect.get(target, prop, receiver);
			return typeof value === "function" ? value.bind(target) : value;
		},
	});
	const fetchMock = options.fetchImpl ?? vi.fn(async () => new Response("[]", { status: 200 }));

	runInNewContext(
		source,
		{
			window: winProxy,
			document,
			Element: window.Element,
			localStorage,
			navigator,
			fetch: fetchMock,
			Uint8Array,
			setTimeout: (fn: () => void) => {
				const id = nextTimer++;
				timers.push({ id, fn });
				return id;
			},
			clearTimeout: (id: number) => {
				const idx = timers.findIndex((entry) => entry.id === id);
				if (idx !== -1) timers.splice(idx, 1);
			},
			requestAnimationFrame: (fn: () => void) => {
				rafs.push(fn);
				return rafs.length;
			},
		},
		{ filename: "monochange-public-chrome.js" },
	);

	const flushRaf = () => {
		while (rafs.length > 0) rafs.shift()?.();
	};
	const flushTimers = async () => {
		while (timers.length > 0) {
			const entry = timers.shift();
			// eslint-disable-next-line eslint/no-await-in-loop -- flush queued debounce timers in order.
			await entry?.fn();
		}
	};

	return {
		window,
		document,
		storage,
		writeText,
		assigned,
		fetchMock,
		flushRaf,
		flushTimers,
	};
}

const NAV_AND_PLAN_HTML = `
<nav aria-label="Main navigation">
	<button aria-label="Use dark theme"><svg></svg><svg class="hidden"></svg></button>
	<details id="desktop-account"><summary>Account</summary><a id="desktop-link" href="/account">Account</a></details>
	<button aria-controls="mobile-navigation" aria-expanded="false">Menu</button>
	<div id="mobile-navigation" hidden>
		<details id="mobile-account"><summary>Account</summary><a id="mobile-link" href="/dashboard">Dash</a></details>
	</div>
</nav>
<div data-plan-console="">
	<span data-plan-file="">.changeset/quiet-otters.md</span>
	<pre><span data-plan-pkg="">acme-core</span>: <span data-plan-bump="">minor</span> # <span data-plan-note="">Faster</span></pre>
	<button data-choice-pkg="acme-core" aria-pressed="true">acme-core</button>
	<button data-choice-pkg="@acme/sdk" aria-pressed="false">@acme/sdk</button>
	<button data-choice-pkg="acme_mobile" aria-pressed="false">acme_mobile</button>
	<button data-choice-bump="patch" aria-pressed="false">patch</button>
	<button data-choice-bump="minor" aria-pressed="true">minor</button>
	<button data-choice-bump="major" aria-pressed="false">major</button>
	<table><tbody>
		<tr data-plan-row="acme-core"><th><span data-plan-mobile-tag=""></span></th><td data-plan-next=""></td><td data-plan-desktop-tag=""></td></tr>
		<tr data-plan-row="acme-cli"><th><span data-plan-mobile-tag=""></span></th><td data-plan-next=""></td><td data-plan-desktop-tag=""></td></tr>
		<tr data-plan-row="@acme/sdk"><th><span data-plan-mobile-tag=""></span></th><td data-plan-next=""></td><td data-plan-desktop-tag=""></td></tr>
		<tr data-plan-row="@acme/ui"><th><span data-plan-mobile-tag=""></span></th><td data-plan-next=""></td><td data-plan-desktop-tag=""></td></tr>
		<tr data-plan-row="acme_mobile"><th><span data-plan-mobile-tag=""></span></th><td data-plan-next=""></td><td data-plan-desktop-tag=""></td></tr>
		<tr data-plan-row="acme-py"><th><span data-plan-mobile-tag=""></span></th><td data-plan-next=""></td><td data-plan-desktop-tag=""></td></tr>
	</tbody></table>
	<p data-plan-summary=""></p>
</div>
`;

test("syncs dark theme on load, toggles theme with storage fallback, and handles navbar menus", () => {
	const app = setup({
		html: NAV_AND_PLAN_HTML,
		dark: true,
		readyState: "loading",
		throwStorage: true,
	});
	app.document.dispatchEvent(new app.window.Event("DOMContentLoaded"));
	const themeBtn = app.document.querySelector('button[aria-label$="theme"]') as HTMLElement;
	expect(themeBtn.getAttribute("aria-label")).toBe("Use light theme");

	themeBtn.click();
	expect(app.document.documentElement.classList.contains("light")).toBe(true);
	expect(themeBtn.getAttribute("aria-label")).toBe("Use dark theme");

	// Toggle back with working storage.
	const app2 = setup({ html: NAV_AND_PLAN_HTML, dark: false });
	const themeBtn2 = app2.document.querySelector('button[aria-label$="theme"]') as HTMLElement;
	themeBtn2.click();
	expect(app2.storage.get("monochange-color-mode")).toBe("dark");
	themeBtn2.click();
	expect(app2.storage.get("monochange-color-mode")).toBe("light");

	// Non-element click & non-Escape keydown are ignored cleanly.
	app2.document.dispatchEvent(new app2.window.MouseEvent("click", { bubbles: true }));
	app2.document.dispatchEvent(
		new app2.window.KeyboardEvent("keydown", { key: "a", bubbles: true }),
	);
	app2.document.dispatchEvent(
		new app2.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
	);

	// Mobile menu toggle + Escape closes desktop and mobile disclosures with correct focus rules.
	const mobileBtn = app2.document.querySelector(
		'button[aria-controls="mobile-navigation"]',
	) as HTMLElement;
	const mobilePanel = app2.document.getElementById("mobile-navigation") as HTMLElement;
	mobileBtn.click();
	expect(mobileBtn.getAttribute("aria-expanded")).toBe("true");
	expect(mobilePanel.hidden).toBe(false);

	const desktopDetails = app2.document.getElementById("desktop-account") as HTMLElement;
	const desktopSummary = desktopDetails.querySelector("summary") as HTMLElement;
	const desktopFocus = vi.spyOn(desktopSummary, "focus");
	desktopDetails.setAttribute("open", "");
	const mobileDetails = app2.document.getElementById("mobile-account") as HTMLElement;
	mobileDetails.setAttribute("open", "");

	const desktopLink = app2.document.getElementById("desktop-link") as HTMLElement;
	desktopLink.dispatchEvent(
		new app2.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
	);
	expect(desktopDetails.hasAttribute("open")).toBe(false);
	expect(mobileDetails.hasAttribute("open")).toBe(false);
	expect(mobilePanel.hidden).toBe(true);
	expect(desktopFocus).toHaveBeenCalledOnce();
});

test("homepage plan console updates changeset preview, versions, and dependents across all bumps", () => {
	const app = setup({ html: NAV_AND_PLAN_HTML });
	(app.document.querySelector('[data-choice-pkg="@acme/sdk"]') as HTMLElement).click();
	(app.document.querySelector('[data-choice-bump="major"]') as HTMLElement).click();
	expect(app.document.querySelector("[data-plan-file]")?.textContent).toBe(
		".changeset/brave-lanterns.md",
	);
	expect(app.document.querySelector("[data-plan-pkg]")?.textContent).toBe("@acme/sdk");
	expect(app.document.querySelector("[data-plan-bump]")?.textContent).toBe("major");
	expect(
		app.document.querySelector('[data-plan-row="@acme/sdk"] [data-plan-next]')?.textContent,
	).toBe("4.0.0");
	expect(
		app.document.querySelector('[data-plan-row="@acme/ui"] [data-plan-next]')?.textContent,
	).toBe("1.4.3");
	expect(app.document.querySelector("[data-plan-summary]")?.textContent).toContain(
		"2 of 6 packages release",
	);

	(app.document.querySelector('[data-choice-pkg="acme_mobile"]') as HTMLElement).click();
	(app.document.querySelector('[data-choice-bump="patch"]') as HTMLElement).click();
	expect(
		app.document.querySelector('[data-plan-row="acme_mobile"] [data-plan-next]')?.textContent,
	).toBe("2.1.1");
	expect(app.document.querySelector("[data-plan-summary]")?.textContent).toContain(
		"1 of 6 packages release",
	);

	(app.document.querySelector('[data-choice-bump="minor"]') as HTMLElement).click();
	expect(
		app.document.querySelector('[data-plan-row="acme_mobile"] [data-plan-next]')?.textContent,
	).toBe("2.2.0");

	// Missing row / console edge case stays resilient.
	app.document.querySelector('[data-plan-row="acme-py"]')?.remove();
	(app.document.querySelector('[data-choice-pkg="acme-core"]') as HTMLElement).click();
	expect(
		app.document.querySelector('[data-plan-row="acme-core"] [data-plan-next]')?.textContent,
	).toBe("1.9.0");
});

const BOOK_HTML = `
<div class="book-shell">
	<button class="book-menu-button" aria-expanded="false">Menu</button>
	<div class="book-backdrop"></div>
	<aside id="book-sidebar">
		<button class="book-search-trigger">Search</button>
		<nav class="book-nav"><a href="/book" aria-current="page">Intro</a></nav>
	</aside>
	<button class="book-mobilebar-search">Search</button>
	<div class="book-prose">
		<div class="code-block">
			<button class="code-copy">Copy</button>
			<pre id="code-block-1" tabindex="0" role="region" aria-label="ex">monochange init</pre>
		</div>
		<div class="code-block">
			<button class="code-copy" id="copy-no-pre">Copy</button>
		</div>
		<h2 id="sec-a">A</h2>
		<h2 id="sec-b">B</h2>
	</div>
	<p id="book-copy-status"></p>
	<aside class="book-toc">
		<a href="#sec-a">A</a>
		<a href="#sec-b">B</a>
		<a href="#missing">Missing</a>
	</aside>
	<div class="book-search" hidden>
		<div class="book-search-backdrop"></div>
		<div class="book-search-dialog">
			<input type="search" />
			<button class="book-search-clear" hidden>×</button>
			<button class="book-search-close">Esc</button>
			<div class="book-search-body">
				<div class="book-search-idle">Idle</div>
				<ul id="book-search-results"></ul>
			</div>
		</div>
	</div>
</div>
`;

test("book drawer, copy button, scroll-spy, and search dialog work with zero WASM", async () => {
	let fetchCalls = 0;
	const fetchImpl = vi.fn(async () => {
		fetchCalls += 1;
		if (fetchCalls === 1) {
			return new Response(
				JSON.stringify([
					{
						chapter: "Setup",
						section: "Guide",
						heading: "Init workspace",
						href: "/book/setup#init",
						snippet: "Run monochange init here",
					},
					{
						chapter: "CLI",
						section: "Ref",
						heading: null,
						href: "/book/cli",
						snippet: "CLI init command",
					},
					{
						chapter: "Setup",
						section: "Guide",
						heading: "Second",
						href: "/book/setup#second",
						snippet: "Another init step",
					},
				]),
				{ status: 200 },
			);
		}
		if (fetchCalls === 2) {
			return new Response("[]", { status: 200 });
		}
		return new Response("boom", { status: 500 });
	});

	const app = setup({ html: BOOK_HTML, platform: "MacIntel", readyState: "loading", fetchImpl });

	// Mock heading rects for scroll-spy before DOMContentLoaded runs initDom.
	const secA = app.document.getElementById("sec-a") as HTMLElement;
	const secB = app.document.getElementById("sec-b") as HTMLElement;
	secA.getBoundingClientRect = () => new app.window.DOMRect(0, 40);
	secB.getBoundingClientRect = () => new app.window.DOMRect(0, 300);
	app.document.dispatchEvent(new app.window.Event("DOMContentLoaded"));
	expect(app.document.documentElement.classList.contains("is-mac")).toBe(true);
	app.flushRaf();
	expect(app.document.getElementById("code-block-1")?.hasAttribute("tabindex")).toBe(false);
	expect(
		app.document.querySelector('.book-toc a[href="#sec-a"]')?.classList.contains("is-active"),
	).toBe(true);

	// Scroll throttles duplicate scroll events until rAF runs.
	secB.getBoundingClientRect = () => new app.window.DOMRect(0, 80);
	app.window.dispatchEvent(new app.window.Event("scroll"));
	app.window.dispatchEvent(new app.window.Event("scroll"));
	app.flushRaf();
	expect(
		app.document.querySelector('.book-toc a[href="#sec-b"]')?.classList.contains("is-active"),
	).toBe(true);

	// Book drawer open/close via button, backdrop, nav link, and sidebar Escape.
	const menuBtn = app.document.querySelector(".book-menu-button") as HTMLElement;
	menuBtn.click();
	expect(menuBtn.getAttribute("aria-expanded")).toBe("true");
	(app.document.querySelector(".book-backdrop") as HTMLElement).click();
	expect(menuBtn.getAttribute("aria-expanded")).toBe("false");
	menuBtn.click();
	(app.document.querySelector(".book-nav a") as HTMLElement).click();
	expect(menuBtn.getAttribute("aria-expanded")).toBe("false");
	menuBtn.click();
	app.document
		.getElementById("book-sidebar")
		?.dispatchEvent(new app.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
	expect(menuBtn.getAttribute("aria-expanded")).toBe("false");

	// Copy code button & missing pre guard.
	const copyBtn = app.document.querySelector(".code-copy") as HTMLElement;
	copyBtn.click();
	expect(app.writeText).toHaveBeenCalledWith("monochange init");
	expect(copyBtn.textContent).toBe("Copied");
	expect(app.document.getElementById("book-copy-status")?.textContent).toBe("Copied to clipboard");
	await app.flushTimers();
	expect(copyBtn.textContent).toBe("Copy");
	(app.document.getElementById("copy-no-pre") as HTMLElement).click();

	// Search modal shortcuts, results grouping, keyboard nav, mousemove, clear, empty, and error states.
	const trigger = app.document.querySelector(".book-search-trigger") as HTMLElement;
	trigger.focus();
	const triggerFocus = vi.spyOn(trigger, "focus");
	app.document.dispatchEvent(new app.window.KeyboardEvent("keydown", { key: "/", bubbles: true }));
	const searchRoot = app.document.querySelector(".book-search") as HTMLElement;
	expect(searchRoot.hidden).toBe(false);
	app.flushRaf();

	// Escape closes search and restores focus.
	app.document.dispatchEvent(
		new app.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
	);
	expect(searchRoot.hidden).toBe(true);
	expect(triggerFocus).toHaveBeenCalledOnce();

	// Cmd+K reopens search.
	app.document.dispatchEvent(
		new app.window.KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true }),
	);
	expect(searchRoot.hidden).toBe(false);

	// Type query and get grouped + highlighted results.
	const input = searchRoot.querySelector("input") as HTMLInputElement;
	input.value = "init";
	input.dispatchEvent(new app.window.Event("input", { bubbles: true }));
	expect(app.document.querySelector("[data-search-status]")?.textContent).toBe("Searching…");
	await app.flushTimers();
	expect(app.document.querySelectorAll("#book-search-results .book-search-hit").length).toBe(3);
	expect(app.document.querySelector("#book-search-hit-0 mark")?.textContent).toBe("Init");

	// ArrowDown, ArrowUp, mousemove, and Enter navigate.
	input.dispatchEvent(new app.window.KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
	expect(app.document.getElementById("book-search-hit-1")?.getAttribute("aria-selected")).toBe(
		"true",
	);
	input.dispatchEvent(new app.window.KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true }));
	expect(app.document.getElementById("book-search-hit-0")?.getAttribute("aria-selected")).toBe(
		"true",
	);
	app.document
		.getElementById("book-search-hit-2")
		?.dispatchEvent(new app.window.MouseEvent("mousemove", { bubbles: true }));
	expect(app.document.getElementById("book-search-hit-2")?.getAttribute("aria-selected")).toBe(
		"true",
	);
	input.dispatchEvent(new app.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
	expect(app.assigned).toEqual(["/book/cli"]);

	// Reopen via button, test empty result and error result and clear button.
	(app.document.querySelector(".book-mobilebar-search") as HTMLElement).click();
	input.value = "nope";
	input.dispatchEvent(new app.window.Event("input", { bubbles: true }));
	await app.flushTimers();
	expect(app.document.querySelector("[data-search-status]")?.textContent).toContain("No results");

	input.value = "fail";
	input.dispatchEvent(new app.window.Event("input", { bubbles: true }));
	await app.flushTimers();
	expect(app.document.querySelector("[data-search-status]")?.textContent).toContain("unavailable");

	(app.document.querySelector(".book-search-clear") as HTMLElement).click();
	expect(input.value).toBe("");
	expect((app.document.querySelector(".book-search-idle") as HTMLElement).hidden).toBe(false);

	// Non-element input / mousemove and closing via button.
	app.document.dispatchEvent(new app.window.Event("input", { bubbles: true }));
	app.document.dispatchEvent(new app.window.MouseEvent("mousemove", { bubbles: true }));
	(app.document.querySelector(".book-search-close") as HTMLElement).click();
	expect(searchRoot.hidden).toBe(true);
});

test("book page without TOC and stale search responses are ignored cleanly", async () => {
	let resolveFetch!: (response: Response) => void;
	const fetchImpl = vi.fn(
		() =>
			new Promise<Response>((resolve) => {
				resolveFetch = resolve;
			}),
	);
	const app = setup({
		html: '<div class="book-shell"><div class="book-search"><input /><div class="book-search-body"><ul id="book-search-results"></ul></div></div></div>',
		platform: "",
		fetchImpl,
	});
	const input = app.document.querySelector(".book-search input") as HTMLInputElement;
	input.value = "first";
	input.dispatchEvent(new app.window.Event("input", { bubbles: true }));
	const pending = app.flushTimers();
	// Supersede before the first response resolves.
	input.value = "x";
	input.dispatchEvent(new app.window.Event("input", { bubbles: true }));
	resolveFetch(new Response("null", { status: 200 }));
	await pending;
	expect(app.document.querySelectorAll("#book-search-results .book-search-hit").length).toBe(0);

	// Also cover stale rejection path.
	let rejectFetch!: (error: Error) => void;
	const failApp = setup({
		html: '<div class="book-shell"><div class="book-search"><input /><div class="book-search-body"><ul id="book-search-results"></ul></div></div></div>',
		fetchImpl: vi.fn(
			() =>
				new Promise<Response>((_, reject) => {
					rejectFetch = reject;
				}),
		),
	});
	const failInput = failApp.document.querySelector(".book-search input") as HTMLInputElement;
	failInput.value = "first";
	failInput.dispatchEvent(new failApp.window.Event("input", { bubbles: true }));
	const failPending = failApp.flushTimers();
	failInput.value = "x";
	failInput.dispatchEvent(new failApp.window.Event("input", { bubbles: true }));
	rejectFetch(new Error("offline"));
	await failPending;
	expect(failApp.document.querySelector("[data-search-status]")).toBeNull();

	// Non-array JSON response degrades to empty list without throwing.
	const nonArrayApp = setup({
		html: '<div class="book-shell"><div class="book-search"><input /><div class="book-search-body"></div></div></div>',
		fetchImpl: vi.fn(async () => new Response("{}", { status: 200 })),
	});
	const naInput = nonArrayApp.document.querySelector(".book-search input") as HTMLInputElement;
	naInput.value = "ok";
	naInput.dispatchEvent(new nonArrayApp.window.Event("input", { bubbles: true }));
	await nonArrayApp.flushTimers();
	expect(nonArrayApp.document.querySelector("[data-search-status]")?.textContent).toContain(
		"No results",
	);

	// Missing .book-search dialog and mousemove outside hits are safe no-ops.
	const noDialogApp = setup({
		html: '<button class="book-search-trigger">Search</button><div id="other">x</div>',
	});
	(noDialogApp.document.querySelector(".book-search-trigger") as HTMLElement).click();
	noDialogApp.document
		.getElementById("other")
		?.dispatchEvent(new noDialogApp.window.MouseEvent("mousemove", { bubbles: true }));
});

afterAll(async () => {
	const result = await new Promise<import("node:inspector").Profiler.TakePreciseCoverageReturnType>(
		(resolve, reject) =>
			coverage.post("Profiler.takePreciseCoverage", (error, value) =>
				error ? reject(error) : resolve(value),
			),
	);
	coverage.disconnect();
	const scripts = result.result.filter((script) =>
		script.url.endsWith("monochange-public-chrome.js"),
	);
	const uncovered = new Set<number>();
	for (const script of scripts)
		for (const fn of script.functions)
			for (const range of fn.ranges)
				if (range.count === 0) {
					for (let offset = range.startOffset; offset < range.endOffset; offset++)
						uncovered.add(offset);
				}
	for (const offset of [...uncovered])
		if (
			scripts.some((script) => {
				const ranges = script.functions
					.flatMap((fn) => fn.ranges)
					.filter((range) => range.startOffset <= offset && range.endOffset > offset)
					.sort((a, b) => a.endOffset - a.startOffset - (b.endOffset - b.startOffset));
				return ranges[0]?.count > 0;
			})
		)
			uncovered.delete(offset);
	expect(scripts.length).toBeGreaterThan(0);
	expect([...uncovered].map((offset) => source.slice(offset, offset + 40))).toEqual([]);
	console.log("public chrome V8 executable ranges: 100% covered");
});
