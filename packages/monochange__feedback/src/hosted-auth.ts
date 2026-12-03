/** First-party popup sign-in flow; kept separate from the iframe shell and widget bundle. */

const SLUG = /^[\w.-]{1,100}$/;

/** Builds links from escaped project slugs, never from a caller-supplied return URL. */
export function projectLinks(win: Window) {
	const params = new URL(win.location.href).searchParams;
	const organization = params.get("organization") ?? "";
	const project = params.get("project") ?? "";

	if (!SLUG.test(organization) || !SLUG.test(project)) {
		throw new Error("Choose a project in the iframe URL.");
	}

	return {
		organization,
		project,
		query: `organization=${organization}&project=${project}`,
	};
}

/** Exchanges the monochange login cookie only inside a first-party window. */
export function startFeedbackSignIn(win: Window, fetcher = win.fetch.bind(win)) {
	const doc = win.document;
	const status = doc.querySelector<HTMLElement>("[data-status]")!;
	const button = doc.querySelector<HTMLButtonElement>("[data-continue]")!;

	try {
		const links = projectLinks(win);
		const channel = win.location.hash.slice(1);

		if (!/^[\w-]{36}$/.test(channel) || !win.opener || win.parent !== win) {
			throw new Error("Open sign-in from the feedback widget.");
		}

		status.textContent = `Continue to feedback for ${links.organization}/${links.project}. This shares only a feedback session with the widget.`;
		button.addEventListener("click", async () => {
			button.disabled = true;

			try {
				const response = await fetcher("/api/feedback_iframe_session", {
					method: "POST",
					credentials: "same-origin",
					redirect: "error",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify({
						input: { organization: links.organization, project: links.project },
					}),
				});

				if (response.status === 401) {
					win.location.replace(
						`/login?next=${encodeURIComponent(`/embed/feedback-auth.html?${links.query}#${channel}`)}`,
					);
					return;
				}

				if (!response.ok)
					throw new Error("Feedback sign-in is unavailable. Please try again later.");
				win.opener.postMessage(
					{ type: "monochange:feedback-session", channel, session: await response.json() },
					win.location.origin,
				);
				status.textContent = "Connected. You can close this window.";
			} catch (error) {
				status.textContent = (error as Error).message;
			} finally {
				button.disabled = false;
			}
		});
	} catch (error) {
		status.textContent = (error as Error).message;
		button.disabled = true;
	}
}
