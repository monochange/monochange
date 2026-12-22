/*
 * Submits forms, filters repository lists, and loads slow notices in place on
 * the server-rendered workspace pages. Every page also works without it.
 *
 * - form[data-parts]        its answer renews the elements with these ids
 * - button[data-pending]    the label while its form is on its way
 * - [data-fresh]            renewed with every answer, by id
 * - [data-load]             replaced by the element with its id on that page
 * - form[data-filters]      narrows the lists in [data-account]
 * - [data-repositories]     one list, and how many of its rows a page shows
 * - [data-picker-filter]    narrows the choices of its fieldset
 * - details[data-new-key]   holds a copy of #new-key-form while it is open
 * - button[data-copy-from]  copies the text of the element with this id
 */
// oxlint-disable unicorn/consistent-function-scoping -- The function around a
// classic script keeps its helpers out of the global scope.
(() => {
	const all = (selector, root = document) => [...root.querySelectorAll(selector)];
	const parse = (html) => new DOMParser().parseFromString(html, "text/html");
	let announcer = null;

	// A status that arrives with its text already in it isn't always read out,
	// so one element that stays on the page repeats it.
	const announce = (text) => {
		announcer.textContent = "";
		requestAnimationFrame(() => {
			announcer.textContent = text;
		});
	};

	const showFailure = (form, message) => {
		const failure = document.createElement("p");
		failure.className = "form-error";
		failure.setAttribute("role", "alert");
		failure.dataset.failure = "";
		failure.textContent = message;
		form.append(failure);
	};

	const currentPage = (list) =>
		Number(list.dataset.page || list.querySelector("[data-page]").textContent);

	const renew = (answer, ids) => {
		const open = all("details[id][open]").map((details) => details.id);
		const pages = all("[data-repositories]").map(currentPage);
		const renewed = [];
		for (const id of ids) {
			const current = document.getElementById(id);
			const next = answer.getElementById(id);
			if (current && next) {
				current.replaceWith(next);
				renewed.push(next);
			}
		}
		if (renewed.length === 0) {
			const main = answer.getElementById("main-content");
			document.getElementById("main-content").replaceWith(main);
			renewed.push(main);
		}
		for (const current of all("[data-fresh]")) {
			const next = answer.getElementById(current.id);
			if (next) current.replaceWith(next);
		}
		for (const id of open) {
			const details = document.getElementById(id);
			if (details) details.open = true;
		}
		all("[data-repositories]").forEach((list, index) => {
			list.dataset.page = String(pages[index]);
		});
		return renewed;
	};

	const send = async (form) => {
		const button = form.querySelector("[type=submit]");
		const { pending } = button.dataset;
		const label = pending && button.firstElementChild.firstChild;
		const text = label && label.data;
		const action = form.getAttribute("action");
		for (const failure of all("[data-failure]", form)) failure.remove();
		form.dataset.busy = "";
		button.setAttribute("aria-disabled", "true");
		if (label) label.data = pending;
		try {
			const response = await fetch(form.action, {
				method: "POST",
				body: new URLSearchParams(new FormData(form)),
			});
			const html = (response.headers.get("content-type") || "").startsWith("text/html");
			const body = await response.text();
			if (response.redirected && new URL(response.url).pathname !== location.pathname) {
				location.assign(response.url);
				return;
			}
			if (!html) {
				showFailure(form, body);
				return;
			}
			const renewed = renew(parse(body), form.dataset.parts.split(" "));
			prepare();
			applyFilters();
			const find = (selector) =>
				renewed.map((part) => part.querySelector(selector)).find((element) => element);
			const next =
				find("[autofocus]") || find(`form[action="${CSS.escape(action)}"] [type=submit]`);
			if (next) next.focus();
			announce(
				renewed
					.flatMap((part) => (part.matches("[role=status]") ? [part] : all("[role=status]", part)))
					.map((status) => status.textContent.trim())
					.filter((status) => status !== "")
					.join(" "),
			);
		} catch {
			showFailure(form, "monochange couldn't be reached. Check your connection and try again.");
		} finally {
			delete form.dataset.busy;
			button.removeAttribute("aria-disabled");
			if (label) label.data = text;
		}
	};

	const filters = () => {
		const form = document.querySelector("form[data-filters]");
		const field = (name) => (form && form.elements[name] ? form.elements[name].value : "");
		return { search: field("q").trim(), account: field("org") };
	};

	const matches = (name, search) => {
		const wanted = search.toLowerCase();
		const full = name.toLowerCase();
		return (wanted.includes("/") ? full : full.slice(full.lastIndexOf("/") + 1)).includes(wanted);
	};

	const setNumber = (root, name, value) => {
		const element = root.querySelector(`[data-${name}]`);
		if (element) element.textContent = String(value);
	};

	// Shows one page of the rows that match, and returns how many match.
	const layOut = (list, search, page) => {
		const size = Number(list.dataset.repositories);
		const rows = all("[data-name]", list);
		const matching = rows.filter((row) => matches(row.dataset.name, search));
		const pages = Math.max(1, Math.ceil(matching.length / size));
		const current = Math.min(Math.max(1, page), pages);
		const shown = matching.slice((current - 1) * size, current * size);
		for (const row of rows) row.hidden = !shown.includes(row);
		const pager = list.querySelector(".pager");
		pager.hidden = pages === 1;
		setNumber(pager, "first", matching.length === 0 ? 0 : (current - 1) * size + 1);
		setNumber(pager, "last", (current - 1) * size + shown.length);
		setNumber(pager, "matches", matching.length);
		setNumber(pager, "page", current);
		setNumber(pager, "pages", pages);
		for (const step of all("[data-step]", pager)) {
			const target = current + Number(step.dataset.step);
			if (target < 1 || target > pages) {
				step.setAttribute("aria-disabled", "true");
				step.removeAttribute("href");
			} else {
				step.removeAttribute("aria-disabled");
				step.href = `?page=${target}`;
			}
		}
		list.querySelector(".repository-none").hidden = matching.length !== 0;
		list.querySelector("[data-search]").textContent = search;
		list.dataset.page = String(current);
		return matching.length;
	};

	// `reset` starts every list from its first page, as a new filter does.
	const applyFilters = (reset = false) => {
		const { search, account } = filters();
		const filtered = search !== "" || account !== "";
		let total = 0;
		for (const list of all("[data-repositories]")) {
			const card = list.closest("[data-account]");
			const page = reset ? 1 : currentPage(list);
			const included = account === "" || card.dataset.account === account;
			const count = included ? layOut(list, search, page) : 0;
			total += count;
			// A page about one account shows its list without a card.
			if (!card) continue;
			card.hidden = count === 0;
			setNumber(card, "count", count);
			if (reset && filtered) card.querySelector("details").open = true;
		}
		setNumber(document, "total", total);
		for (const text of all("[data-when]")) {
			text.hidden = (text.dataset.when === "filtered") !== filtered;
		}
		for (const none of all("[data-no-matches]")) none.hidden = total !== 0;
	};

	// Choices that don't match stay checked, and the form still sends them.
	const narrowChoices = (input) => {
		const choices = input.closest("fieldset");
		const rows = all("[data-name]", choices);
		for (const row of rows) row.hidden = !matches(row.dataset.name, input.value.trim());
		choices.querySelector(".repository-none").hidden = rows.some((row) => !row.hidden);
	};

	const narrow = () => {
		const { search, account } = filters();
		const query = new URLSearchParams();
		if (search !== "") query.set("q", search);
		if (account !== "") query.set("org", account);
		history.replaceState(null, "", query.size === 0 ? location.pathname : `?${query}`);
		applyFilters(true);
	};

	// The form a visitor opened, with the repository's id and name filled in.
	const fillNewKey = (details) => {
		const template = document.getElementById("new-key-form");
		if (!details.open || !template || details.querySelector("form")) return;
		const form = document.importNode(template.content, true);
		const fill = (text) =>
			text
				.replaceAll("{id}", details.dataset.newKey)
				.replaceAll("{name}", () => details.dataset.repository);
		for (const element of all("*", form)) {
			for (const attribute of element.attributes) attribute.value = fill(attribute.value);
			for (const node of element.childNodes) {
				if (node.nodeType === 3) node.data = fill(node.data);
			}
		}
		const summary = details.querySelector("summary");
		while (summary.nextSibling) summary.nextSibling.remove();
		details.append(form);
		prepare();
	};

	// The stylesheet hides the base URL of a provider that needs none. Turning
	// it off as well keeps a leftover value from blocking the form.
	const chooseProvider = (select) => {
		const choice = select.options[select.selectedIndex];
		const { model, base_url: baseUrl } = select.form.elements;
		model.placeholder = `e.g. ${choice.dataset.model}`;
		baseUrl.required = "baseUrl" in choice.dataset;
		baseUrl.disabled = !baseUrl.required;
	};

	const copy = async (button) => {
		const source = document.getElementById(button.dataset.copyFrom);
		try {
			await navigator.clipboard.writeText(source.textContent);
			button.textContent = button.dataset.copied;
		} catch {
			source.closest("details").open = true;
		}
	};

	// Readies markup that just arrived.
	const prepare = () => {
		for (const select of all("select[name=provider]")) chooseProvider(select);
		for (const button of all("[data-copy-from]")) button.hidden = false;
	};

	const load = async (target) => {
		try {
			const response = await fetch(target.dataset.load);
			const loaded = parse(await response.text()).getElementById(target.id);
			if (!loaded) return;
			target.replaceWith(loaded);
			prepare();
		} catch {
			// The page stays complete without the notice.
		}
	};

	document.addEventListener("submit", (event) => {
		const form = event.target;
		if (form.matches("[data-filters]")) {
			event.preventDefault();
			narrow();
		} else if (form.matches("[data-parts]")) {
			event.preventDefault();
			if (!("busy" in form.dataset)) send(form);
		}
	});

	document.addEventListener("input", (event) => {
		if (event.target.closest("[data-filters]")) narrow();
		if (event.target.closest("[data-picker-filter]")) narrowChoices(event.target);
	});

	document.addEventListener("change", (event) => {
		const select = event.target;
		if (select.matches("select[name=provider]")) chooseProvider(select);
		const link = select.closest(".repo-model-link");
		if (link) for (const old of all(".model-key-notice, .form-error", link)) old.remove();
	});

	document.addEventListener("click", (event) => {
		const step = event.target.closest("[data-step]");
		const button = event.target.closest("[data-copy-from]");
		if (step) {
			event.preventDefault();
			if (step.hasAttribute("aria-disabled")) return;
			const list = step.closest("[data-repositories]");
			layOut(list, filters().search, currentPage(list) + Number(step.dataset.step));
		}
		if (button) copy(button);
	});

	document.addEventListener(
		"toggle",
		(event) => {
			if (event.target.matches("details[data-new-key]")) fillNewKey(event.target);
		},
		true,
	);

	const start = () => {
		announcer = document.createElement("div");
		announcer.className = "sr-only";
		announcer.setAttribute("role", "status");
		document.body.append(announcer);
		prepare();
		for (const target of all("[data-load]")) load(target);
	};

	if (document.readyState === "loading") {
		document.addEventListener("DOMContentLoaded", start, { once: true });
	} else {
		start();
	}
})();
