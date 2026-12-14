/* eslint-disable unicorn/consistent-function-scoping -- classic inline script uses one IIFE so helper functions stay out of the global scope. */
(() => {
	const TONES = {
		patch: {
			row: "bg-mint/10",
			lead: "border-l-2 border-mint",
			text: "text-mint",
			next: "font-bold text-mint",
			tag: "border border-mint text-mint",
			pressed: "bg-mint text-hero",
		},
		minor: {
			row: "bg-signal/10",
			lead: "border-l-2 border-signal",
			text: "text-signal",
			next: "font-bold text-signal",
			tag: "border border-signal text-signal",
			pressed: "bg-signal text-hero",
		},
		major: {
			row: "bg-flare/10",
			lead: "border-l-2 border-flare",
			text: "text-flare",
			next: "font-bold text-flare",
			tag: "border border-flare text-flare",
			pressed: "bg-flare text-hero",
		},
	};
	const PACKAGES = [
		{ id: "acme-core", slug: "quiet-otters", note: "Faster dependency resolution", v: [1, 8, 1] },
		{ id: "acme-cli", v: [2, 0, 4], dep: "acme-core" },
		{ id: "@acme/sdk", slug: "brave-lanterns", note: "Typed release events", v: [3, 2, 0] },
		{ id: "@acme/ui", v: [1, 4, 2], dep: "@acme/sdk" },
		{ id: "acme_mobile", slug: "tidy-comets", note: "Offline release notes", v: [2, 1, 0] },
		{ id: "acme-py", v: [0, 9, 3] },
	];
	const PILL_BASE =
		"inline-flex min-h-11 items-center justify-center rounded-full border px-3.5 font-mono text-[0.8rem] transition-colors ";
	const PILL_OFF =
		"border-[color-mix(in_srgb,var(--mc-hero-fg)_15%,transparent)] text-hero-muted hover:bg-[color-mix(in_srgb,var(--mc-hero-fg)_10%,transparent)] hover:text-mist";
	const PKG_ON = "border-transparent bg-brand-300 text-brand-950";
	const ROW_BASE =
		"border-b border-[color-mix(in_srgb,var(--mc-hero-fg)_10%,transparent)] last:border-0 ";
	const HEAD_BASE = "py-2 pl-3 pr-3 text-left font-normal ";
	const NEXT_BASE = "whitespace-nowrap py-2 pr-3 font-mono text-[0.8rem] ";
	const TAG_BASE = "inline-flex items-center rounded-full px-2 py-0.5 font-mono text-[0.8rem] ";
	const NEXT_ANIM =
		"inline-block animate-[version-roll_0.45s_cubic-bezier(0.16,1,0.3,1)] motion-reduce:animate-none";

	let selectedPkg = "acme-core";
	let selectedBump = "minor";
	let prevSearchFocus = null;
	let searchTimer = 0;
	let searchGen = 0;
	let searchHits = [];
	let searchActive = 0;

	const syncTheme = (dark) => {
		const root = document.documentElement;
		root.classList.toggle("dark", dark);
		root.classList.toggle("light", !dark);
		const button = document.querySelector('button[aria-label$="theme"]');
		if (!button) return;
		button.setAttribute("aria-label", dark ? "Use light theme" : "Use dark theme");
		const icons = button.querySelectorAll("svg");
		if (icons[0]) icons[0].classList.toggle("hidden", dark);
		if (icons[1]) icons[1].classList.toggle("hidden", !dark);
	};

	const setMobileNav = (open) => {
		const toggle = document.querySelector('button[aria-controls="mobile-navigation"]');
		const panel = document.getElementById("mobile-navigation");
		if (toggle) toggle.setAttribute("aria-expanded", String(open));
		if (panel) panel.hidden = !open;
	};

	const setBookDrawer = (open) => {
		const button = document.querySelector(".book-menu-button");
		const sidebar = document.getElementById("book-sidebar");
		const backdrop = document.querySelector(".book-backdrop");
		if (button) button.setAttribute("aria-expanded", String(open));
		if (sidebar) sidebar.classList.toggle("is-open", open);
		if (backdrop) backdrop.classList.toggle("is-open", open);
		if (document.body) document.body.classList.toggle("book-drawer-open", open);
	};

	const bumpVer = ([maj, min, pat], kind) =>
		kind === "major"
			? `${maj + 1}.0.0`
			: kind === "minor"
				? `${maj}.${min + 1}.0`
				: `${maj}.${min}.${pat + 1}`;

	const makeTag = (label, cls) => {
		const span = document.createElement("span");
		span.className = TAG_BASE + cls;
		span.textContent = label;
		return span;
	};

	const renderPlan = (root) => {
		const meta = PACKAGES.find((entry) => entry.id === selectedPkg);
		const tone = TONES[selectedBump];
		const file = root.querySelector("[data-plan-file]");
		const pkgEl = root.querySelector("[data-plan-pkg]");
		const bumpEl = root.querySelector("[data-plan-bump]");
		const noteEl = root.querySelector("[data-plan-note]");
		if (file) file.textContent = `.changeset/${meta.slug}.md`;
		if (pkgEl) pkgEl.textContent = meta.id;
		if (bumpEl) {
			bumpEl.className = tone.text;
			bumpEl.textContent = selectedBump;
		}
		if (noteEl) noteEl.textContent = meta.note;
		for (const btn of root.querySelectorAll("[data-choice-pkg]")) {
			const on = btn.getAttribute("data-choice-pkg") === selectedPkg;
			btn.setAttribute("aria-pressed", String(on));
			btn.className = PILL_BASE + (on ? PKG_ON : PILL_OFF);
		}
		for (const btn of root.querySelectorAll("[data-choice-bump]")) {
			const kind = btn.getAttribute("data-choice-bump");
			const on = kind === selectedBump;
			btn.setAttribute("aria-pressed", String(on));
			btn.className = PILL_BASE + (on ? `border-transparent ${TONES[kind].pressed}` : PILL_OFF);
		}
		let released = 0;
		for (const pkg of PACKAGES) {
			const row = root.querySelector(`[data-plan-row="${pkg.id}"]`);
			if (!row) continue;
			const isChanged = pkg.id === selectedPkg;
			const isDep = pkg.dep === selectedPkg;
			if (isChanged || isDep) released += 1;
			const rowCls = isChanged ? tone.row : isDep ? "bg-brand-400/5" : "";
			const leadCls = isChanged ? tone.lead : isDep ? "border-l-2 border-brand-500/60" : "";
			const nextCls = isChanged ? tone.next : isDep ? "text-brand-300" : "text-hero-muted";
			const tagLabel = isChanged ? selectedBump : isDep ? "dependency" : null;
			const tagCls = isChanged ? tone.tag : "border border-brand-300/40 text-brand-300";
			row.className = ROW_BASE + rowCls;
			const th = row.querySelector("th");
			if (th) th.className = HEAD_BASE + leadCls;
			const nextCell = row.querySelector("[data-plan-next]");
			if (nextCell) {
				nextCell.className = NEXT_BASE + nextCls;
				const span = document.createElement("span");
				span.className = isChanged || isDep ? NEXT_ANIM : "inline-block";
				if (isChanged || isDep) {
					span.textContent = bumpVer(pkg.v, isChanged ? selectedBump : "patch");
				} else {
					const dash = document.createElement("span");
					dash.setAttribute("aria-hidden", "true");
					dash.textContent = "—";
					const sr = document.createElement("span");
					sr.className = "sr-only";
					sr.textContent = "No release";
					span.append(dash, sr);
				}
				nextCell.replaceChildren(span);
			}
			const mob = row.querySelector("[data-plan-mobile-tag]");
			if (mob) {
				mob.className = tagLabel ? "mt-1.5 hidden max-[1099px]:block" : "hidden";
				mob.replaceChildren(...(tagLabel ? [makeTag(tagLabel, tagCls)] : []));
			}
			const desk = row.querySelector("[data-plan-desktop-tag]");
			if (desk) desk.replaceChildren(...(tagLabel ? [makeTag(tagLabel, tagCls)] : []));
		}
		const summary = root.querySelector("[data-plan-summary]");
		if (summary)
			summary.textContent = `${released} of ${PACKAGES.length} packages release · nothing published yet`;
	};

	const groupHits = (hits) => {
		const order = [];
		const buckets = new Map();
		for (const hit of hits) {
			let list = buckets.get(hit.chapter);
			if (!list) {
				list = [];
				buckets.set(hit.chapter, list);
				order.push(list);
			}
			list.push(hit);
		}
		return order.flat();
	};

	const appendHighlighted = (parent, text, query) => {
		const lower = text.toLowerCase();
		const terms = query.toLowerCase().split(/\s+/u).filter(Boolean);
		const marked = new Uint8Array(text.length);
		for (const term of terms) {
			let from = 0;
			for (;;) {
				const found = lower.indexOf(term, from);
				if (found === -1) break;
				marked.fill(1, found, found + term.length);
				from = found + term.length;
			}
		}
		let start = 0;
		while (start < text.length) {
			const flag = marked[start];
			let end = start + 1;
			while (end < text.length && marked[end] === flag) end += 1;
			const slice = text.slice(start, end);
			if (flag) {
				const mark = document.createElement("mark");
				mark.textContent = slice;
				parent.append(mark);
			} else {
				parent.append(document.createTextNode(slice));
			}
			start = end;
		}
	};

	const setSearchStatus = (root, message, role) => {
		const body = root.querySelector(".book-search-body");
		const idle = root.querySelector(".book-search-idle");
		let status = root.querySelector("[data-search-status]");
		if (idle) idle.hidden = message !== null || searchHits.length > 0;
		if (message === null) {
			if (status) status.remove();
			return;
		}
		if (!status && body) {
			status = document.createElement("p");
			status.className = "book-search-empty";
			status.setAttribute("data-search-status", "");
			body.prepend(status);
		}
		if (status) {
			status.setAttribute("role", role);
			status.textContent = message;
		}
	};

	const updateSearchActive = (root, next) => {
		searchActive = next;
		const input = root.querySelector("input");
		for (const link of root.querySelectorAll("#book-search-results .book-search-hit")) {
			const idx = Number(link.id.slice("book-search-hit-".length));
			link.setAttribute("aria-selected", String(idx === searchActive));
		}
		if (input) {
			if (searchHits.length > 0)
				input.setAttribute("aria-activedescendant", `book-search-hit-${searchActive}`);
			else input.removeAttribute("aria-activedescendant");
		}
		const activeEl = document.getElementById(`book-search-hit-${searchActive}`);
		if (activeEl && activeEl.scrollIntoView) activeEl.scrollIntoView({ block: "nearest" });
	};

	const renderSearchHits = (root, query) => {
		const list = root.querySelector("#book-search-results");
		const input = root.querySelector("input");
		if (input) input.setAttribute("aria-expanded", String(searchHits.length > 0));
		if (!list) return;
		list.replaceChildren();
		let prevChapter = "";
		searchHits.forEach((hit, index) => {
			if (hit.chapter !== prevChapter) {
				const group = document.createElement("li");
				group.className = "book-search-group";
				group.setAttribute("role", "presentation");
				const sec = document.createElement("span");
				sec.textContent = hit.section;
				group.append(sec, document.createTextNode(hit.chapter));
				list.append(group);
				prevChapter = hit.chapter;
			}
			const item = document.createElement("li");
			item.setAttribute("role", "presentation");
			const link = document.createElement("a");
			link.id = `book-search-hit-${index}`;
			link.href = hit.href;
			link.className = "book-search-hit";
			link.setAttribute("role", "option");
			link.setAttribute("aria-selected", String(index === 0));
			const title = document.createElement("span");
			title.className = "book-search-hit-title";
			appendHighlighted(title, hit.heading || hit.chapter, query);
			const snippet = document.createElement("span");
			snippet.className = "book-search-hit-snippet";
			appendHighlighted(snippet, hit.snippet, query);
			link.append(title, snippet);
			item.append(link);
			list.append(item);
		});
		updateSearchActive(root, 0);
	};

	const setBookSearchOpen = (open) => {
		const root = document.querySelector(".book-search");
		if (!root) return;
		const wasOpen = root.classList.contains("is-open");
		root.classList.toggle("is-open", open);
		root.hidden = !open;
		if (document.body) document.body.classList.toggle("book-search-open", open);
		if (open) {
			setBookDrawer(false);
			if (!wasOpen) prevSearchFocus = document.activeElement;
			const input = root.querySelector("input");
			requestAnimationFrame(() => {
				if (input) {
					input.focus();
					input.select();
				}
			});
		} else if (wasOpen && prevSearchFocus && typeof prevSearchFocus.focus === "function") {
			const target = prevSearchFocus;
			prevSearchFocus = null;
			target.focus();
		}
	};

	const runBookSearch = (root, value) => {
		const clearBtn = root.querySelector(".book-search-clear");
		if (clearBtn) clearBtn.hidden = value.length === 0;
		clearTimeout(searchTimer);
		searchGen += 1;
		const current = searchGen;
		const text = value.trim();
		if (text.length < 2) {
			searchHits = [];
			renderSearchHits(root, "");
			setSearchStatus(root, null, "status");
			return;
		}
		if (searchHits.length === 0) setSearchStatus(root, "Searching…", "status");
		searchTimer = setTimeout(async () => {
			try {
				const response = await fetch("/api/search_book", {
					method: "POST",
					headers: {
						"content-type": "application/x-www-form-urlencoded",
						accept: "application/json",
					},
					body: `query=${encodeURIComponent(text)}`,
				});
				if (!response.ok) throw new Error(String(response.status));
				const hits = await response.json();
				if (searchGen !== current) return;
				searchHits = groupHits(Array.isArray(hits) ? hits : []);
				renderSearchHits(root, text);
				setSearchStatus(
					root,
					searchHits.length === 0 ? `No results for “${text}”.` : null,
					"status",
				);
			} catch {
				if (searchGen !== current) return;
				searchHits = [];
				renderSearchHits(root, "");
				setSearchStatus(root, "Search is unavailable right now. Please try again.", "alert");
			}
		}, 180);
	};

	document.addEventListener("click", (event) => {
		if (!(event.target instanceof Element)) return;
		const themeBtn = event.target.closest('button[aria-label$="theme"]');
		if (themeBtn) {
			const nextDark = !document.documentElement.classList.contains("dark");
			syncTheme(nextDark);
			try {
				localStorage.setItem("monochange-color-mode", nextDark ? "dark" : "light");
			} catch {
				// Storage can be unavailable.
			}
			return;
		}
		const mobileBtn = event.target.closest('button[aria-controls="mobile-navigation"]');
		if (mobileBtn) {
			setMobileNav(mobileBtn.getAttribute("aria-expanded") !== "true");
			return;
		}
		const pkgBtn = event.target.closest("[data-choice-pkg]");
		if (pkgBtn) {
			selectedPkg = pkgBtn.getAttribute("data-choice-pkg");
			const consoleRoot = pkgBtn.closest("[data-plan-console]");
			if (consoleRoot) renderPlan(consoleRoot);
			return;
		}
		const bumpBtn = event.target.closest("[data-choice-bump]");
		if (bumpBtn) {
			selectedBump = bumpBtn.getAttribute("data-choice-bump");
			const consoleRoot = bumpBtn.closest("[data-plan-console]");
			if (consoleRoot) renderPlan(consoleRoot);
			return;
		}
		const bookMenuBtn = event.target.closest(".book-menu-button");
		if (bookMenuBtn) {
			setBookDrawer(bookMenuBtn.getAttribute("aria-expanded") !== "true");
			return;
		}
		if (event.target.closest(".book-backdrop") || event.target.closest(".book-nav a")) {
			setBookDrawer(false);
			return;
		}
		if (
			event.target.closest(".book-search-trigger") ||
			event.target.closest(".book-mobilebar-search")
		) {
			setBookSearchOpen(true);
			return;
		}
		if (
			event.target.closest(".book-search-close") ||
			event.target.closest(".book-search-backdrop") ||
			event.target.closest(".book-search-hit")
		) {
			setBookSearchOpen(false);
			return;
		}
		const clearBtn = event.target.closest(".book-search-clear");
		if (clearBtn) {
			const root = clearBtn.closest(".book-search");
			const input = root?.querySelector("input");
			if (input) {
				input.value = "";
				input.focus();
			}
			if (root) runBookSearch(root, "");
			return;
		}
		const copyBtn = event.target.closest(".book-prose .code-copy");
		if (copyBtn) {
			const code = copyBtn.closest(".code-block")?.querySelector("pre")?.textContent;
			if (code == null) return;
			void navigator.clipboard?.writeText(code);
			const status = document.getElementById("book-copy-status");
			if (status) status.textContent = "Copied to clipboard";
			copyBtn.textContent = "Copied";
			copyBtn.classList.add("is-copied");
			setTimeout(() => {
				if (status) status.textContent = "";
				copyBtn.textContent = "Copy";
				copyBtn.classList.remove("is-copied");
			}, 2000);
		}
	});

	document.addEventListener("input", (event) => {
		if (!(event.target instanceof Element)) return;
		const root = event.target.closest(".book-search");
		if (root && event.target.tagName === "INPUT") runBookSearch(root, event.target.value);
	});

	document.addEventListener("mousemove", (event) => {
		if (!(event.target instanceof Element)) return;
		const link = event.target.closest("#book-search-results .book-search-hit");
		if (!link) return;
		const root = link.closest(".book-search");
		const idx = Number(link.id.slice("book-search-hit-".length));
		if (root && idx !== searchActive) updateSearchActive(root, idx);
	});

	document.addEventListener("keydown", (event) => {
		const target = event.target instanceof Element ? event.target : null;
		const searchRoot = document.querySelector(".book-search");
		if (searchRoot && searchRoot.classList.contains("is-open")) {
			if (event.key === "Escape") {
				setBookSearchOpen(false);
				return;
			}
			const count = searchHits.length;
			if (count > 0 && event.key === "ArrowDown") {
				event.preventDefault();
				updateSearchActive(searchRoot, (searchActive + 1) % count);
				return;
			}
			if (count > 0 && event.key === "ArrowUp") {
				event.preventDefault();
				updateSearchActive(searchRoot, (searchActive + count - 1) % count);
				return;
			}
			if (count > 0 && event.key === "Enter") {
				event.preventDefault();
				const hit = searchHits[searchActive];
				setBookSearchOpen(false);
				window.location.assign(hit.href);
				return;
			}
		}
		if (searchRoot) {
			const editing =
				target !== null &&
				(["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName) ||
					target.closest("[contenteditable=true]") !== null);
			const cmd = event.metaKey || event.ctrlKey;
			if ((cmd && event.key.toLowerCase() === "k") || (!cmd && !editing && event.key === "/")) {
				event.preventDefault();
				setBookSearchOpen(true);
				return;
			}
		}
		if (event.key !== "Escape") return;
		if (target && target.closest("#book-sidebar")) {
			setBookDrawer(false);
			return;
		}
		const nav = target ? target.closest('nav[aria-label="Main navigation"]') : null;
		if (!nav) return;
		setMobileNav(false);
		const mobile = document.getElementById("mobile-navigation");
		for (const details of nav.querySelectorAll("details[open]")) {
			details.removeAttribute("open");
			if (!mobile || !mobile.contains(details)) {
				const summary = details.querySelector("summary");
				if (summary) summary.focus();
			}
		}
	});

	const initDom = () => {
		syncTheme(document.documentElement.classList.contains("dark"));
		if (!document.querySelector(".book-shell")) return;
		const mac = (navigator.platform || "").toLowerCase().includes("mac");
		document.documentElement.classList.toggle("is-mac", mac);
		requestAnimationFrame(() => {
			const sidebar = document.getElementById("book-sidebar");
			const activeLink = document.querySelector(".book-nav a[aria-current=page]");
			if (sidebar && activeLink) {
				sidebar.scrollTop = Math.max(0, activeLink.offsetTop - sidebar.clientHeight / 2);
			}
			for (let idx = 1; ; idx += 1) {
				const block = document.getElementById(`code-block-${idx}`);
				if (!block) break;
				if (block.scrollWidth <= block.clientWidth) {
					for (const attr of ["tabindex", "role", "aria-label"]) block.removeAttribute(attr);
				}
			}
		});
		const tocLinks = [...document.querySelectorAll('.book-toc a[href^="#"]')];
		if (tocLinks.length === 0) return;
		const updateToc = () => {
			let current = tocLinks[0].getAttribute("href").slice(1);
			for (const link of tocLinks) {
				const id = link.getAttribute("href").slice(1);
				const el = document.getElementById(id);
				if (!el) continue;
				if (el.getBoundingClientRect().top <= 140) current = id;
				else break;
			}
			for (const link of tocLinks) {
				const active = link.getAttribute("href").slice(1) === current;
				link.classList.toggle("is-active", active);
			}
		};
		updateToc();
		let scheduled = false;
		window.addEventListener(
			"scroll",
			() => {
				if (scheduled) return;
				scheduled = true;
				requestAnimationFrame(() => {
					scheduled = false;
					updateToc();
				});
			},
			{ passive: true },
		);
	};

	if (document.readyState === "loading") {
		document.addEventListener("DOMContentLoaded", initDom, { once: true });
	} else {
		initDom();
	}
})();
