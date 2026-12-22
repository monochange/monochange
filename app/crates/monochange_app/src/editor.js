/*
 * The Markdown editor on a feedback portal. The form works without it.
 *
 * - [data-editor]           the editor, and the address of its portal
 * - button[data-format]     formats the selected text
 * - button[data-mode]       switches between writing and the preview
 * - [data-preview]          shows the preview
 * - [data-similar]          points at requests that the text resembles
 */
// oxlint-disable unicorn/consistent-function-scoping -- The function around a
// classic script keeps its helpers out of the global scope.
(() => {
	// Shorter texts resemble everything.
	const SIMILAR_FROM = 8;
	const TYPING_PAUSE = 300;
	const drafts = new WeakMap();
	const part = (editor, selector) => editor.querySelector(selector);

	const ask = async (editor, question) => {
		const response = await fetch(`${editor.dataset.editor}/${question}`, {
			method: "POST",
			body: new URLSearchParams({ text: part(editor, "textarea").value }),
		});
		const answer = await response.text();
		if (!response.ok) throw new Error(answer);
		return new DOMParser().parseFromString(answer, "text/html").body.childNodes;
	};

	const say = (className, text) => {
		const line = document.createElement("p");
		line.className = className;
		line.textContent = text;
		return line;
	};

	// Wraps the selection, or inserts an empty pair with the caret between.
	const around = (marker) => (selected) => {
		const from = marker.length;
		return { text: marker + selected + marker, select: [from, from + selected.length] };
	};

	// Wraps the selection as the link's text, and selects the address.
	const link = (selected) => {
		const label = selected || "link text";
		const address = "https://";
		const from = label.length + 3;
		return { text: `[${label}](${address})`, select: [from, from + address.length] };
	};

	// Starts every line that the selection touches with a mark.
	const lines = (mark) => {
		const format = (block) => {
			const text = block
				.split("\n")
				.map((line, index) => mark(index) + line)
				.join("\n");
			return { text, select: [0, text.length] };
		};
		return Object.assign(format, { wholeLines: true });
	};

	const FORMATS = {
		bold: around("**"),
		italic: around("_"),
		code: around("`"),
		link,
		quote: lines(() => "> "),
		"bullet-list": lines(() => "- "),
		"numbered-list": lines((index) => `${index + 1}. `),
	};

	const apply = (textarea, format) => {
		const text = textarea.value;
		let { selectionStart: start, selectionEnd: end } = textarea;
		if (format.wholeLines) {
			start = text.lastIndexOf("\n", start - 1) + 1;
			const next = text.indexOf("\n", end);
			end = next === -1 ? text.length : next;
		}
		const result = format(text.slice(start, end));
		textarea.focus();
		textarea.setRangeText(result.text, start, end);
		textarea.setSelectionRange(start + result.select[0], start + result.select[1]);
		textarea.dispatchEvent(new Event("input", { bubbles: true }));
	};

	const show = async (editor, mode) => {
		const preview = part(editor, "[data-preview]");
		const previewing = mode === "preview";
		for (const button of editor.querySelectorAll("[data-mode]")) {
			button.setAttribute("aria-pressed", String(button.dataset.mode === mode));
		}
		part(editor, "[role=toolbar]").hidden = previewing;
		part(editor, "textarea").hidden = previewing;
		preview.hidden = !previewing;
		if (!previewing) return;
		preview.replaceChildren(say("editor-preview", "Rendering preview…"));
		try {
			preview.replaceChildren(...(await ask(editor, "preview")));
		} catch (error) {
			preview.replaceChildren(say("form-error", error.message));
		}
	};

	const compare = async (editor) => {
		const target = editor.closest("form").querySelector("[data-similar]");
		const text = part(editor, "textarea").value;
		if (text.trim().length < SIMILAR_FROM) {
			target.replaceChildren();
			return;
		}
		try {
			const similar = await ask(editor, "similar");
			// The visitor may have typed on since.
			if (part(editor, "textarea").value === text) target.replaceChildren(...similar);
		} catch {
			// The form stays complete without the hint.
		}
	};

	document.addEventListener("click", (event) => {
		const button = event.target.closest("[data-editor] button");
		if (!button) return;
		const editor = button.closest("[data-editor]");
		if ("mode" in button.dataset) show(editor, button.dataset.mode);
		else apply(part(editor, "textarea"), FORMATS[button.dataset.format]);
	});

	document.addEventListener("input", (event) => {
		const editor = event.target.closest("[data-editor]");
		if (!editor) return;
		clearTimeout(drafts.get(editor));
		drafts.set(
			editor,
			setTimeout(() => compare(editor), TYPING_PAUSE),
		);
	});
})();
