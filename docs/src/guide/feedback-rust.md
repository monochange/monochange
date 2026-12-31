# Send feedback from a Rust program

`monochange_feedback_client` lets a game, a desktop app, or a wasm page written in Rust send feedback to a monochange project and show what became of it. It is headless: your program draws the form, and the crate speaks the protocol.

The crate is not on crates.io yet. Until it is, depend on the repository:

```toml
[dependencies]
monochange_feedback_client = { git = "https://github.com/monochange/monochange" }
```

## Issue sessions from your backend

[Register the app](feedback-widget.md#register-the-app) in the project's feedback console, then add the [backend token endpoint](feedback-widget.md#issue-client-tokens-through-your-backend). The backend credential stays on your server. Never ship it in a game or a wasm file.

Ask for the surface the build runs on:

| Build                             | `surface`   | Requests                                        |
| --------------------------------- | ----------- | ----------------------------------------------- |
| Windows, macOS, or Linux program  | `"desktop"` | Must not carry a browser `Origin` header        |
| Page in a browser, including wasm | `"web"`     | Must come from an origin registered for the app |
| Android or iOS program            | `"mobile"`  | Must not carry a browser `Origin` header        |

The service treats `desktop` exactly as it treats `mobile`. A game with a desktop build and a browser build registers **Web, mobile, and desktop** once, so a player has one identity and one vote in both. A site older than the `desktop` surface refuses it; use `mobile` there.

## Supply a transport

Implement `Transport` once, with the HTTP library your program already has. This one uses `reqwest`:

```rust
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use monochange_feedback_client::REQUEST_TIMEOUT;
use monochange_feedback_client::Request;
use monochange_feedback_client::Response;
use monochange_feedback_client::Session;
use monochange_feedback_client::Transport;
use monochange_feedback_client::TransportError;

struct Http {
	client: reqwest::Client,
	/// Your backend's endpoint for the signed-in player.
	session_url: String,
}

impl Http {
	fn new(session_url: String) -> reqwest::Result<Self> {
		let client = reqwest::Client::builder()
			.timeout(REQUEST_TIMEOUT)
			// The token must only reach the feedback endpoint.
			.redirect(reqwest::redirect::Policy::none())
			.build()?;

		Ok(Self {
			client,
			session_url,
		})
	}
}

impl Transport for Http {
	async fn send(&self, request: Request) -> Result<Response, TransportError> {
		let method = reqwest::Method::from_bytes(request.method.as_str().as_bytes())
			.map_err(TransportError::new)?;
		let mut call = self
			.client
			.request(method, &request.url)
			.header("Authorization", request.authorization.expose())
			.header("Content-Type", "application/json")
			.body(request.body.unwrap_or_default());

		if let Some(key) = &request.idempotency_key {
			call = call.header("Idempotency-Key", key);
		}

		let answer = call.send().await.map_err(TransportError::new)?;
		let retry_after = answer.headers().get("Retry-After");

		Ok(Response {
			status: answer.status().as_u16(),
			retry_after: retry_after
				.and_then(|seconds| seconds.to_str().ok())
				.map(str::to_owned),
			body: answer.bytes().await.map_err(TransportError::new)?.to_vec(),
		})
	}

	async fn session(&self) -> Result<Session, TransportError> {
		// Add your own player authentication here.
		let answer = self
			.client
			.get(&self.session_url)
			.send()
			.await
			.and_then(reqwest::Response::error_for_status)
			.map_err(TransportError::new)?;

		Session::from_json(&answer.bytes().await.map_err(TransportError::new)?)
	}

	fn unix_time(&self) -> u64 {
		SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.map_or(0, |elapsed| elapsed.as_secs())
	}
}
```

In a browser, use `fetch` with `credentials: "omit"` and `redirect: "error"`, and take the time from `Date.now()`, because `SystemTime::now()` panics on `wasm32-unknown-unknown`. The browser adds the `Origin` header itself.

## Report an exact moment

Pause the game, copy what a maintainer needs to return to that moment, and send it with the player's words:

```rust
use monochange_feedback_client::Context;
use monochange_feedback_client::ConversationReply;
use monochange_feedback_client::FeedbackClient;
use monochange_feedback_client::FeedbackError;
use monochange_feedback_client::FeedbackKind;
use monochange_feedback_client::Transport;

#[derive(serde::Serialize)]
struct Moment {
	tick: u64,
	seed: u32,
	position: [f32; 3],
}

/// Open a private draft. Nothing reaches the maintainers yet.
async fn describe<T: Transport>(
	client: &mut FeedbackClient<T>,
	words: &str,
	moment: &Moment,
) -> Result<ConversationReply, FeedbackError> {
	let mut context = Context::new("/levels/3");
	context.app_version = Some("0.4.0".to_owned());
	context.set_app(moment)?;

	client
		.start_conversation(FeedbackKind::BugReport, words, Some(&context))
		.await
}

/// Send the draft, and return the id to keep in the player's save.
async fn send<T: Transport>(
	client: &mut FeedbackClient<T>,
	draft: &ConversationReply,
) -> Result<String, FeedbackError> {
	Ok(client.submit(&draft.conversation).await?.id)
}

/// Say what became of it.
async fn follow<T: Transport>(
	client: &mut FeedbackClient<T>,
	id: &str,
) -> Result<String, FeedbackError> {
	let item = client.item(id).await?;

	Ok(format!("{}: {}", item.title, item.status))
}
```

`draft.similar` lists requests that already exist. Show them before you submit, and call `vote` when the player picks one. The assistant's question, when it has one, is the last of `draft.conversation.messages`; answer it with `send_message`.

The client needs no async runtime of its own. In a game loop, run a report as one task on your engine's task pool, or on a thread, and send the result back through a channel. Dropping the future cancels the request.

## Know what the app data may hold

`set_app` takes any value that serializes to a JSON object of at most 4096 bytes. A larger one fails at once with `the app data is 5120 bytes of JSON; at most 4096 are allowed`, and the server enforces the same limit. A save file does not fit: send the seed and the tick, not the world.

The service does not interpret the data. The project's maintainers see it as sent. The GitHub issue shows it in an **App data** section, after the check that hides secrets, e-mail addresses, and internal addresses. That check also hides every value whose name says it is a secret, such as `password` or `token`, so give a game piece another name. The check is a safety net: leave out player names, chat, and file paths.

## Handle failures

| Error                                             | What to do                                                                                      |
| ------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `Transport`                                       | Try again. `submit` repeats its idempotency key, so a report is stored once, even after a crash |
| `Refused` with the code `conflict`                | Read the draft again with `conversation`, then continue from its new version                    |
| `Refused` with the code `rate_limited`            | Wait `retry_after` seconds                                                                      |
| `Session`, or `Refused` with status `401`         | Ask the player to sign in again                                                                 |
| `InvalidResponse`                                 | Check the endpoint, then try again later; a proxy or a sign-in page may have answered           |
| `AppTooLarge`, `AppNotObject`, or `Configuration` | Fix the program or its configuration; trying again does not help                                |

Call `reset` when the player signs out or changes account. `Secret`, `Session`, and `Request` print the token as `[redacted]`, so a debug log of them is safe. `Secret::expose` returns the real text: pass it to the HTTP library and to nothing else.
