---
monochange_app: feat
---

# Accept a `desktop` surface for feedback sessions

`feedback_sdk_session`, and `POST /api/v1/feedback/{project}/sessions`, issue sessions for native desktop programs:

```json
{ "user_id": "player-42", "surface": "desktop" }
```

A `desktop` session follows every rule of a `mobile` one: it needs no registered origin, and a request that carries a browser `Origin` or `Sec-Fetch-Site` header is refused with `401`. The app must be registered for the surface. An app that is already registered keeps its surfaces, so register a new one with **Desktop**, or with **Web, mobile, and desktop**.

Before you roll a self-hosted site back to an earlier release, note that it cannot read the feedback of a project that has an app registered for `desktop`.
