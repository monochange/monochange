# Changelog

All notable changes to this project will be documented in this file.

This changelog is managed by [monochange](https://github.com/monochange/monochange).

## @monochange/feedback [0.4.2](https://github.com/monochange/monochange/releases/tag/@monochange/feedback/v0.4.2) (2026-12-14)

### 🐛 Fixed

#### Scope npm package prepack scripts and parallelize web/CI build pipelines

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #973](https://github.com/monochange/monochange/pull/973)

- Scope `@monochange/cli`'s `build` and `prepack` scripts to `pnpm --dir ../.. exec tsdown` and remove the duplicate `prepublishOnly` build script so publishing `@monochange/cli` builds its wrapper once (~50 ms) instead of running the full workspace build twice.
- Add `--only feedback|react-native|worker` support to `scripts/build-feedback.ts` and scope each feedback package's `build` and `prepack` scripts to its own target so per-package packing no longer rebuilds sibling packages.
- Reuse BuildKit GHA layer and cargo mount caches in `.github/workflows/app.yml` (matching `app-ci.yml`) and guard Flutter SDK installation in `.github/workflows/publish.yml` so it runs only when `publish-readiness.json` contains a Dart/`pub_dev` package.
- Parallelize `scripts/leptoskit-plugin/optimize-web-wasm.ts` (LPT-scheduled async `wasm-opt` pool with `BINARYEN_CORES=1` and async gzip-9/Brotli-11 checks), `scripts/leptoskit-plugin/web-assets-plugin.ts` (concurrent Tailwind CSS + 6 `pyftsubset` jobs), and `scripts/leptoskit-plugin/publish-web-site.ts` (`precompressTreeAsync` / `publishSiteAsync` in CLI mode) while preserving byte-for-byte identical outputs.

#### Optimize JS/TS and Flutter packages and build scripts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #964](https://github.com/monochange/monochange/pull/964)

Reduce runtime overhead and published package/bundle sizes across the JavaScript, TypeScript, and Flutter packages and workspace build tooling:

- `@monochange/cli`: streamline CLI launcher execution and enable minification in `tsdown.config.json`.
- `@monochange/feedback`, `@monochange/feedback-react-native`, `@monochange/feedback-worker`, `monochange_feedback`, and `monochange_app` embedded `feedback.js`: trim package exports/files, optimize widget/worker runtime paths, and reuse HTTP clients in the Flutter feedback client.
- Workspace build scripts (`scripts/build-feedback.ts`, `scripts/check-rust-cfg-test.ts`, `scripts/leptoskit-plugin/optimize-web-wasm.ts`, `scripts/leptoskit-plugin/web-assets-plugin.ts`, `scripts/website-size.ts`): skip redundant gzip-9/brotli-11 compression work when fast default gzip shows no improvement, and reduce filesystem/stat overhead.

## @monochange/feedback [0.4.1](https://github.com/monochange/monochange/releases/tag/@monochange/feedback/v0.4.1) (2026-12-10)

### 🐛 Fixed

- **Document feedback SDK architecture, APIs, and worker setup via MDT.** Refreshes the READMEs across `@monochange/feedback`, `@monochange/feedback-react-native`, `@monochange/feedback-worker`, and `monochange_feedback` using shared `mdt` templates (`.templates/feedback.t.md`) covering client options, hosted iframe embedding, Web/React Native/Flutter integration, and Cloudflare Worker relay configuration. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #958](https://github.com/monochange/monochange/pull/958)

## @monochange/feedback [0.4.0](https://github.com/monochange/monochange/releases/tag/@monochange/feedback/v0.4.0) (2026-12-04)

### 💥 Breaking Change

#### Reduce embedded feedback payload size, eliminate extra embed round-trips, and cut worker memory use

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #943](https://github.com/monochange/monochange/pull/943)

Splits the popup sign-in bundle (`hosted-auth-entry.ts` / `hosted-auth.ts`) from the iframe shell (`hosted-entry.ts` / `hosted.ts`), lazy-loads `/embed/feedback.js` only after sign-in, rewrites `startHostedFeedback` as a minification-friendly closure returning `{ dispose() }` (breaking for callers expecting the former `HostedFeedback` class instance; `startFeedbackSignIn` moves to `hosted-auth.ts` and remains re-exported from `hosted.ts`), and inlines CSS and minified boot scripts directly into `embed/feedback.html` and `embed/feedback-auth.html` via `scripts/build-feedback.ts` so both embeds load in a single HTTP request.

Also caches direct DOM references and pauses background polling while `document.hidden` in `widget.ts`, and updates `@monochange/feedback-worker`'s `collectChanges` signature to accept compact `{ sha256, size, executable }` digests instead of full git blob `Buffer`s in memory, batch filesystem writes with bounded concurrency, memoize `lstat` calls, and eliminate idle polling gaps between queued jobs.

## @monochange/feedback [0.3.0](https://github.com/monochange/monochange/releases/tag/@monochange/feedback/v0.3.0) (2026-11-25)

### 💥 Breaking Change

#### Call the feedback protocol's leptoskit RPC operations

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #903](https://github.com/monochange/monochange/pull/903)

`FeedbackClient` (npm and Flutter) and the connected worker now call the feedback protocol's RPC operations, `POST {endpoint}/api/<operation>?project={project}` with named JSON arguments, instead of the REST routes under `/api/v1/feedback/{project}`:

| Call                                  | Operation                                                                                              |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `suggest`                             | `feedback_sdk_suggestions` with `{project, input: {text}}`                                             |
| `startConversation`                   | `feedback_sdk_create_conversation` with `{project, input: {message, kind, context}}`                   |
| `getConversation`                     | `feedback_sdk_conversation` with `{project, id}`                                                       |
| `sendMessage`                         | `feedback_sdk_conversation_message` with `{project, id, input: {body, version}}`                       |
| `submit`                              | `feedback_sdk_submit` with `{project, input: {conversation, version}}` and the same key                |
| `getItem`                             | `feedback_sdk_item` with `{project, id}`                                                               |
| `reply`                               | `feedback_sdk_reply` with `{project, id, input: {body}}`                                               |
| `vote`                                | `feedback_sdk_vote` with `{project, id, voted}`                                                        |
| worker pair, claim, heartbeat, result | `feedback_worker_pair`, `feedback_worker_claim`, `feedback_worker_heartbeat`, `feedback_worker_result` |

```text
# before: the REST route an older site serves
POST {endpoint}/api/v1/feedback/42/suggestions
{"text": "Dark mode"}

# now: the leptoskit RPC operation
POST {endpoint}/api/feedback_sdk_suggestions?project=42
{"project": 42, "input": {"text": "Dark mode"}}
```

Errors keep their `code`, `status`, and `Retry-After`. When a site answers an operation with a `404` that carries no `code`, it predates the RPC operations, so the client switches to the REST routes for the rest of its life, and the worker for the rest of its process. No host code changes are needed. The hosted sign-in page now calls `feedback_iframe_session`, and the host-backend example issues sessions with `feedback_sdk_session` (`{project, input: {user_id, surface}}`); the REST `POST /api/v1/feedback/{project}/sessions` keeps working.

`FeedbackClient` (npm) gains a public `origin` field beside `base`; its method signatures are unchanged. The API classifier treats any change to an exported class as modified, so `@monochange/feedback` takes a major bump.

## @monochange/feedback [0.2.0](https://github.com/monochange/monochange/releases/tag/@monochange/feedback/v0.2.0) (2026-11-08)

### 💥 Breaking Change

#### Install feedback on any website

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #860](https://github.com/monochange/monochange/pull/860)

The first release provides `FeedbackClient` for headless integrations and `mountFeedback` for an accessible Shadow DOM widget. Users can discuss a request, find similar requests, upvote, submit, and follow delivery updates without a GitHub account.

```ts
import { mountFeedback } from "@monochange/feedback";

const feedback = mountFeedback({
	endpoint: "https://monochange.dev",
	project: 123,
	getClientToken: async () => (await fetch("/api/feedback-session")).json(),
	getContext: () => ({ route: location.pathname }),
});
```

Issue short-lived feedback sessions through your authenticated backend. Call `feedback.reset()` on logout or account changes. Backend credentials must never be embedded in client code. Submission retries keep the same idempotency key.

For a feedback page embedded inside an iframe, use `presentation: "inline"`. The form fills its container, omits the floating launcher and close button, and appears without a modal backdrop or automatic focus. Explicit `open()`, `close()`, and account-reset behavior remain available.
