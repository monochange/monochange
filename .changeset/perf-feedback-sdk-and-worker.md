---
"@monochange/feedback": major
"@monochange/feedback-react-native": patch
"@monochange/feedback-worker": major
---

# Reduce embedded feedback payload size, eliminate extra embed round-trips, and cut worker memory use

Splits the popup sign-in bundle (`hosted-auth-entry.ts` / `hosted-auth.ts`) from the iframe shell (`hosted-entry.ts` / `hosted.ts`), lazy-loads `/embed/feedback.js` only after sign-in, rewrites `startHostedFeedback` as a minification-friendly closure returning `{ dispose() }` (breaking for callers expecting the former `HostedFeedback` class instance; `startFeedbackSignIn` moves to `hosted-auth.ts` and remains re-exported from `hosted.ts`), and inlines CSS and minified boot scripts directly into `embed/feedback.html` and `embed/feedback-auth.html` via `scripts/build-feedback.ts` so both embeds load in a single HTTP request.

Also caches direct DOM references and pauses background polling while `document.hidden` in `widget.ts`, and updates `@monochange/feedback-worker`'s `collectChanges` signature to accept compact `{ sha256, size, executable }` digests instead of full git blob `Buffer`s in memory, batch filesystem writes with bounded concurrency, memoize `lstat` calls, and eliminate idle polling gaps between queued jobs.
