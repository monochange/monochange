# `monochange_feedback` Flutter example

Example Flutter host application demonstrating `FeedbackClient`, `ClientToken`, and `FeedbackSheet` across Android and iOS.

## What this example demonstrates

- Requesting a backend-issued mobile feedback session token via `getClientToken` (keeping host credentials strictly on the server)
- Passing a stable `identityKey` and clearing cached session state when switching signed-in accounts
- Presenting `FeedbackSheet` from a custom launcher with screen context (`route`, app version, locale)
- Disposing the owned `FeedbackClient` with `close()` on widget teardown

## Running locally

```bash
flutter pub get
flutter run
```

See the [Flutter integration guide](https://monochange.dev/book/guide/feedback-widget#flutter) for backend session token setup and customization options.
