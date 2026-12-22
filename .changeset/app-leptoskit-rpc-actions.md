---
monochange_app: breaking
---

# Serve the CLI, sign-in, and feedback operations with leptoskit's RPC server

`hosted_release_commit`, `hosted_release_request`, `hosted_workflow_dispatch`, `hosted_ci_decide`, `client_session_token`, `client_session_revoke`, `feedback_sdk_*`, `feedback_worker_*`, and `feedback_iframe_session` are now [leptoskit RPC actions](https://github.com/leptoskit/leptoskit/blob/main/docs/src/guide/sharing-the-rpc/queries-and-mutations.md) (`#[rpc::action]`) instead of Leptos server functions. Their addresses (`POST /api/<name>`), arguments, results, credentials, body limits, and JSON error bodies stay as they are, so released CLIs, SDKs, and apps keep working.

What callers can notice:

- **Rate limits:** a `429` from the per-address limit now carries the operation's own JSON error body, such as `{"status": 429, "code": "rate_limited", "message": "..."}` for the feedback clients. It was Leptos's plain `ServerError|...` text before.
- **Content type:** a body sent with a content type other than JSON is refused with `400`. An empty body counts as no arguments, so `client_session_revoke` accepts one.
- **Wrong method:** a `GET` to `hosted_ci_decide`, or an `OPTIONS` to any hosted operation, answers `405` instead of `401`.

`leptoskit.toml` sets `[rpc].path` to `/api`, so exported specs and generated clients name the addresses the server answers on.

**Migration for Rust code that calls these functions:** an operation now takes a request context and returns `leptoskit_rpc::Result`, so call it through a database handle that carries the application state and the caller.

```rust
// Before
let response = hosted_release_commit(request).await?;

// After
let db = state.db.with_context(caller.with(Arc::clone(&state)));
let response = rpc::call(&db, HostedReleaseCommit { request }).await?;
```

Match on `rpc::Error::Refused { status, code, message, .. }` where you matched `HostedRpcError`, `HostedCiDecideError`, `HandoffRpcError`, or `FeedbackRpcError`. `machine_gate`, `handoff_gate`, and `hosted_ci_decide_path` are gone; the RPC server checks callers itself.
