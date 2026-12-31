---
monochange_app: feat
---

# Accept app data in the feedback page context

The `context` of `feedback_sdk_create_conversation`, and of `POST /api/v1/feedback/{project}/conversations`, takes an optional `app` object for what only the app understands:

```json
{
	"route": "/levels/3",
	"app_version": "0.4.0",
	"app": { "tick": 48213, "seed": 7, "position": [12.5, 0, -3.25] }
}
```

- The object may be up to 4096 bytes of compact JSON. A larger one is refused with `400`, the code `invalid_input`, and the limit in the message.
- The service stores it without interpreting it. Instructions hidden in it quarantine the report, as they do in the description.
- The GitHub issue shows it in an **App data** section, and planning briefs include it, after the same privacy check as the report's text. The check reads every name and value by itself. It also hides a value whose name says it is a secret, such as `password` or `session_token`.

Clients that send no `app` are unaffected, and stored feedback and plan versions do not change. A site older than this release ignores `app`.
