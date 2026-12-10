# @monochange/feedback

<!-- {=feedbackWebPackage} -->

Install `@monochange/feedback` for an accessible Shadow DOM widget (`@monochange/feedback/widget`) or a framework-independent headless API client (`@monochange/feedback/client`). It supports conversations, similar requests, voting, submission, replies, and delivery status.

Read the [website feedback installation guide](https://monochange.dev/book/guide/feedback-widget) for project registration, authenticated backend token issuance, custom launchers, themes, translations, and script-tag installation.

For a website builder or CMS that only accepts HTML, paste the hosted iframe from the installation guide. Visitors sign in through `monochange`; the host needs no SDK, JavaScript, or backend. See [`examples/iframe.html`](https://github.com/monochange/monochange/blob/main/packages/monochange__feedback/examples/iframe.html) for a complete page.

For a headless integration:

```ts
import { FeedbackClient } from "@monochange/feedback/client";

const feedback = new FeedbackClient({
	endpoint: "https://monochange.dev",
	project: 123,
	getClientToken: () => authenticatedHostApi.feedbackSession("web"),
});
const matches = await feedback.suggest("Export invoices to CSV");
// Ask the user before voting for a match or submitting a new request.
```

Keep the host backend credential exclusively on your server. Call `reset()` on account changes and `destroy()` when disposing the client. Session errors expose `code`, `status`, and `retryAfter`; interrupted submissions reuse their original idempotency key. No browser storage is used.

<!-- {/feedbackWebPackage} -->
