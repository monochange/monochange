---
monochange_feedback_client: major
---

# Send feedback from any Rust program

`monochange_feedback_client` is a headless feedback client for Rust programs, on the desktop and on `wasm32-unknown-unknown`. It speaks the protocol of `FeedbackClient` in `@monochange/feedback/client`: similar requests, the private draft conversation, submission with an `Idempotency-Key`, status, replies, and votes, with the REST fallback for sites older than the RPC operations.

The program supplies HTTP, sessions, and the clock through one trait, so the crate brings no HTTP library or async runtime:

```rust
impl Transport for Game {
	async fn send(&self, request: Request) -> Result<Response, TransportError> { /* your HTTP library */ }
	async fn session(&self) -> Result<Session, TransportError> { /* your backend's token endpoint */ }
	fn unix_time(&self) -> u64 { /* the current time */ }
}

let mut client = FeedbackClient::new("https://monochange.dev", 123, game)?;
let draft = client
	.start_conversation(FeedbackKind::BugReport, "I fell through the floor", Some(&Context::new("/levels/3")))
	.await?;
let receipt = client.submit(&draft.conversation).await?;
let item = client.item(&receipt.id).await?;
```

- Tokens are held in `Secret`, which has no `Display` or `Serialize` and prints as `[redacted]`. `Session::from_json` never quotes the body it refuses.
- Calls take `&mut self`, so `reset()` on logout cannot run while the previous user's request is in flight.
- The idempotency key comes from the draft's id and version. A retry repeats it, including after the program restarts.
- `Context::set_app` attaches up to 4096 bytes of the program's own JSON to a report. A larger object is refused before anything is sent: `the app data is 4097 bytes of JSON; at most 4096 are allowed`.
