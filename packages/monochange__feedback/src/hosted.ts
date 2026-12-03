/** Hosted iframe shell; lazily loads /embed/feedback.js only after sign-in so initial loads stay tiny. */
import type { ClientToken } from "./client.ts";
import { projectLinks, startFeedbackSignIn } from "./hosted-auth.ts";
import type { FeedbackWidget, WidgetOptions } from "./widget.ts";

export { startFeedbackSignIn };

type MountFeedback = (options: WidgetOptions) => FeedbackWidget;

interface HostedSession extends ClientToken {
	project: number;
	identity: string;
}

interface FeedbackGlobal {
	monochangeFeedback?: { mountFeedback?: MountFeedback };
}

/** Mounts the hosted form after an explicit first-party sign-in, without third-party cookies. */
export function startHostedFeedback(win: Window, mount?: MountFeedback) {
	const doc = win.document;
	const q = <T extends Element>(selector: string) => doc.querySelector<T>(selector)!;
	const status = q<HTMLElement>("[data-status]");
	const signIn = q<HTMLButtonElement>("[data-sign-in]");
	const disconnect = q<HTMLButtonElement>("[data-disconnect]");
	const target = q<HTMLElement>("[data-feedback]");
	const portal = q<HTMLAnchorElement>("[data-portal]");

	let widget: FeedbackWidget | undefined;
	let session: HostedSession | undefined;
	let popup: Window | null = null;
	let channel = "";
	let query = "";
	let mountLoader: Promise<MountFeedback> | undefined;
	let disposed = false;

	const getClientToken = async () => {
		if (!session || session.expires_at <= Date.now() / 1000 + 30) {
			status.textContent = "Sign in again to continue. Your draft is kept while you reconnect.";
			throw new Error("Select Sign in to continue.");
		}

		return session;
	};

	const mountWidget = (mountFn: MountFeedback, project: number) => {
		if (disposed || !session) return;
		widget ??= mountFn({
			endpoint: win.location.origin,
			project,
			target,
			presentation: "inline",
			getClientToken,
		});
	};

	const loadMount = (): Promise<MountFeedback> => {
		const existing = (win as Window & FeedbackGlobal).monochangeFeedback?.mountFeedback;
		if (existing) return Promise.resolve(existing);

		return new Promise((resolve, reject) => {
			const script = doc.createElement("script");
			script.src = "/embed/feedback.js";
			script.async = true;
			script.addEventListener("load", () => {
				const loaded = (win as Window & FeedbackGlobal).monochangeFeedback?.mountFeedback;
				if (loaded) resolve(loaded);
				else reject(new Error("Feedback widget failed to initialize."));
			});
			script.addEventListener("error", () => reject(new Error("Could not load feedback widget.")));
			doc.head.append(script);
		});
	};

	const launch = () => {
		popup?.close();
		channel = win.crypto.randomUUID();
		popup = win.open(
			`/embed/feedback-auth.html?${query}#${channel}`,
			"_blank",
			"popup,width=540,height=720",
		);
		status.textContent = popup
			? "Complete sign-in in the window that opened."
			: "Your browser blocked sign-in. Allow popups or open the feedback portal.";
	};

	const clear = () => {
		popup?.close();
		popup = null;
		session = undefined;
		widget?.destroy();
		widget = undefined;
		disconnect.hidden = true;
		status.textContent = "Disconnected. Sign in to share feedback.";
	};

	const receive = (event: MessageEvent) => {
		if (
			!popup ||
			event.source !== popup ||
			event.origin !== win.location.origin ||
			event.data?.type !== "monochange:feedback-session" ||
			event.data.channel !== channel
		)
			return;
		const value = event.data.session as HostedSession | undefined;
		if (
			!value ||
			typeof value.token !== "string" ||
			!value.token.startsWith(`mcfs.${value.project}.`) ||
			!Number.isSafeInteger(value.project) ||
			value.project <= 0 ||
			typeof value.identity !== "string" ||
			!value.identity ||
			!Number.isFinite(value.expires_at) ||
			value.expires_at <= Date.now() / 1000
		)
			return;

		if (session?.identity !== value.identity) {
			widget?.destroy();
			widget = undefined;
		}

		session = value;
		popup.close();
		popup = null;
		disconnect.hidden = false;
		status.textContent = "Signed in. You can share feedback below.";

		if (mount) {
			mountWidget(mount, value.project);
			return;
		}

		if (widget) return;
		mountLoader ??= loadMount();
		void mountLoader.then(
			(mountFn) => mountWidget(mountFn, value.project),
			(error: unknown) => {
				mountLoader = undefined;
				if (!disposed) {
					status.textContent =
						error instanceof Error ? error.message : "Could not load feedback widget.";
				}
			},
		);
	};

	const dispose = () => {
		disposed = true;
		clear();
		win.removeEventListener("message", receive);
		win.removeEventListener("pagehide", dispose);
		signIn.removeEventListener("click", launch);
		disconnect.removeEventListener("click", clear);
	};

	try {
		const links = projectLinks(win);
		query = links.query;
		portal.href = `/p/${links.organization}/${links.project}`;
		status.textContent = "Sign in to share feedback, vote, and follow progress.";
		signIn.addEventListener("click", launch);
	} catch (error) {
		status.textContent = (error as Error).message;
		signIn.disabled = true;
		portal.hidden = true;
	}

	disconnect.addEventListener("click", clear);
	win.addEventListener("message", receive);
	win.addEventListener("pagehide", dispose);

	return dispose;
}
