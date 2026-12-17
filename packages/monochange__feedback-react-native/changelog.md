# Changelog

All notable changes to this project will be documented in this file.

This changelog is managed by [monochange](https://github.com/monochange/monochange).

## @monochange/feedback-react-native [0.2.4](https://github.com/monochange/monochange/releases/tag/@monochange/feedback-react-native/v0.2.4) (2026-12-14)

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

## @monochange/feedback-react-native [0.2.3](https://github.com/monochange/monochange/releases/tag/@monochange/feedback-react-native/v0.2.3) (2026-12-10)

### 🐛 Fixed

- **Document feedback SDK architecture, APIs, and worker setup via MDT.** Refreshes the READMEs across `@monochange/feedback`, `@monochange/feedback-react-native`, `@monochange/feedback-worker`, and `monochange_feedback` using shared `mdt` templates (`.templates/feedback.t.md`) covering client options, hosted iframe embedding, Web/React Native/Flutter integration, and Cloudflare Worker relay configuration. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #958](https://github.com/monochange/monochange/pull/958)

## @monochange/feedback-react-native [0.2.2](https://github.com/monochange/monochange/releases/tag/@monochange/feedback-react-native/v0.2.2) (2026-12-04)

### 🐛 Fixed

#### Reduce embedded feedback payload size, eliminate extra embed round-trips, and cut worker memory use

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #943](https://github.com/monochange/monochange/pull/943)

Splits the popup sign-in bundle (`hosted-auth-entry.ts` / `hosted-auth.ts`) from the iframe shell (`hosted-entry.ts` / `hosted.ts`), lazy-loads `/embed/feedback.js` only after sign-in, rewrites `startHostedFeedback` as a minification-friendly closure returning `{ dispose() }` (breaking for callers expecting the former `HostedFeedback` class instance; `startFeedbackSignIn` moves to `hosted-auth.ts` and remains re-exported from `hosted.ts`), and inlines CSS and minified boot scripts directly into `embed/feedback.html` and `embed/feedback-auth.html` via `scripts/build-feedback.ts` so both embeds load in a single HTTP request.

Also caches direct DOM references and pauses background polling while `document.hidden` in `widget.ts`, and updates `@monochange/feedback-worker`'s `collectChanges` signature to accept compact `{ sha256, size, executable }` digests instead of full git blob `Buffer`s in memory, batch filesystem writes with bounded concurrency, memoize `lstat` calls, and eliminate idle polling gaps between queued jobs.

## @monochange/feedback-react-native [0.2.1](https://github.com/monochange/monochange/releases/tag/@monochange/feedback-react-native/v0.2.1) (2026-11-25)

### Changed

- **No package-specific changes were recorded; `@monochange/feedback-react-native` was updated to 0.2.1.**

## @monochange/feedback-react-native [0.2.0](https://github.com/monochange/monochange/releases/tag/@monochange/feedback-react-native/v0.2.0) (2026-11-08)

### 💥 Breaking Change

#### Add native feedback screens to React Native apps

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #860](https://github.com/monochange/monochange/pull/860)

The first release exports `FeedbackSheet` and the shared `FeedbackClient`. The native sheet supports assistant conversations, similar requests, voting, submission, discussion, and delivery updates, with keyboard handling, accessibility labels, host translations, and light or dark themes.

```tsx
<FeedbackSheet
	client={feedbackClient}
	visible={open}
	identityKey={user.id}
	onClose={() => setOpen(false)}
/>;
```

Use a backend-issued mobile session token. Change `identityKey` on logout or account switches so the previous user's draft and credentials are cleared. No WebView is required.
