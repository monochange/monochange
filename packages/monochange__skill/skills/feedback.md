# Product feedback components and connected agents

<!-- {=feedbackOverview} -->

`monochange` ships a complete product-feedback system that connects in-app user feedback directly to your repository, GitHub issues, and maintainer-approved agent workflows:

| Package / surface                   | Target platform                        | What it provides                                                                                              |
| ----------------------------------- | -------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| `@monochange/feedback`              | Web (any framework or vanilla HTML)    | Accessible Shadow DOM widget (`./widget`) and headless API client (`./client`) with zero browser storage      |
| Hosted iframe                       | Website builders, CMS, static HTML     | Drop-in embed hosted by `monochange.dev` — no SDK, JavaScript, or host backend required                       |
| `@monochange/feedback-react-native` | React Native 0.76+ (React 18+)         | Native `FeedbackSheet` and `FeedbackClient` (no WebView) backed by backend-issued mobile sessions             |
| `monochange_feedback` (pub.dev)     | Flutter (Android & iOS)                | Native `FeedbackSheet`, `FeedbackClient`, and `ClientToken` with zero credentials bundled in the app          |
| `@monochange/feedback-worker`       | Node 22+ (local or self-hosted worker) | Connected planning and implementation agent that exports pinned commits and runs checks in offline containers |

Every surface supports conversations, duplicate/similar-request detection, voting, submission, replies, and live delivery status tracking.

<!-- {/feedbackOverview} -->

## Architecture and security invariants

1. **Backend-issued short-lived client tokens.** Host web and mobile apps mint short-lived session tokens from their own authenticated backend (`"web"` or `"mobile"` scope) and pass them via `getClientToken`. Never ship the host backend credential or any model API key in browser bundles or mobile apps.
2. **Account switching and cleanup.** Always call `reset()` (web) or change `identityKey` (React Native / Flutter) when the signed-in user changes, and call `destroy()` / `close()` when disposing clients.
3. **Idempotent submissions and zero browser storage.** `@monochange/feedback` uses no `localStorage`/`sessionStorage`/`cookies` and reuses idempotency keys across retries.
4. **Human-gated connected agents.** `@monochange/feedback-worker` pairs with a repository scope granted by a maintainer, exports a pinned commit with no git credentials or dirty local files, runs checks inside an offline Docker/Podman container, and returns plans for approval and implementation diffs for draft PRs. It never merges or publishes.

## Web widget, client, and iframe (`@monochange/feedback`)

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

## React Native (`@monochange/feedback-react-native`)

<!-- {=feedbackReactNativePackage} -->

Install `@monochange/feedback-react-native` with React 18+ and React Native 0.76+. It exports `FeedbackSheet` and `FeedbackClient`, providing native controls for conversations, suggestions, votes, submissions, replies, and delivery status with no WebView required.

Read the [React Native integration guide](https://monochange.dev/book/guide/feedback-widget#react-native).

`FeedbackSheet` requires a stable `client`, `visible`, `identityKey`, and `onClose`. Optional properties are `onSubmitted`, `theme`, and `labels`. Changing `identityKey` clears the prior account's draft and credentials. The component refreshes delivery status while visible and after resuming; the host owns the client's final `destroy()` call.

Use backend-issued **mobile** sessions. Never ship a backend credential or model key in the app bundle. See the [example `App.tsx`](https://github.com/monochange/monochange/blob/main/packages/monochange__feedback-react-native/examples/App.tsx) for host authentication, a custom launcher, and iOS/Android configuration.

<!-- {/feedbackReactNativePackage} -->

## Flutter (`monochange_feedback`)

<!-- {=feedbackFlutterPackage} -->

The `monochange_feedback` package provides `FeedbackClient`, `ClientToken`, and a native `FeedbackSheet` for Flutter. Users can discuss feedback, discover and upvote similar requests, submit new requests, and follow delivery updates.

Read the [Flutter integration guide](https://monochange.dev/book/guide/feedback-widget#flutter), or inspect the [Flutter example app](https://github.com/monochange/monochange/tree/main/packages/monochange__feedback_flutter/example) with Android and iOS hosts.

The host supplies `getClientToken`, returning a backend-issued mobile `ClientToken` with an expiry (`ClientToken.fromJson` accepts the session response's Unix-seconds `expires_at`). Optional `getContext` supplies a safe screen route, version, and locale. Never embed the backend credential in the Flutter app.

`FeedbackSheet` requires `client` and `identityKey`; optional `onClose`, `onSubmitted`, and `labels` integrate presentation and translations with your app. Change `identityKey` when accounts change, and dispose an owned client with `close()`. API failures expose `FeedbackException.message`, `code`, `status`, and `retryAfter`.

<!-- {/feedbackFlutterPackage} -->

## Connected feedback worker (`@monochange/feedback-worker`)

<!-- {=feedbackWorkerPackage} -->

Install `@monochange/feedback-worker` on Node 22+ to connect a local or self-hosted planning and implementation agent to a `monochange` project. Git is required; implementation checks run inside a preinstalled Docker or Podman container image with no network access.

Follow the [connected feedback agent setup and approval guide](https://monochange.dev/book/guide/feedback-connected-agents).

```sh
monochange-feedback-worker pair .monochange/local/feedback-worker.json
monochange-feedback-worker run .monochange/local/feedback-worker.json
```

The maintainer grants a repository scope during pairing. The worker exports a pinned commit without git credentials or local changes, keeps model credentials outside agent tools, restricts writes to approved paths, and runs configured checks in an offline container. It returns plans for maintainer approval and implementation results for draft PRs — it never merges or publishes.

Keep the worker config and adjacent `.pending.json` result file private (under `.monochange/local/`). Pending results are reconciled before new jobs are claimed. Run `monochange-feedback-worker run <config.json> --once` to process a single available job or pending result.

<!-- {/feedbackWorkerPackage} -->

Keep worker state under `.monochange/local/feedback-worker.json` (and its adjacent `.pending.json`) so local credentials stay gitignored while committed `.monochange/` release state remains tracked.
