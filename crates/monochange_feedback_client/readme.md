# `monochange_feedback_client`

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<br />

<!-- {=crateReadmeBadgeRow:"monochange_feedback_client"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange__feedback__client-orange?logo=rust)](https://crates.io/crates/monochange_feedback_client) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__feedback__client-1f425f?logo=docs.rs)](https://docs.rs/monochange_feedback_client/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange_feedback_client)](https://codecov.io/gh/monochange/monochange?flag=monochange_feedback_client) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<br />

<!-- {=monochangeFeedbackClientCrateDocs} -->

`monochange_feedback_client` sends product feedback from any Rust program to a `monochange` project, and reads back what became of it.

Reach for this crate when a game, a desktop app, or a wasm page draws its own feedback form and needs the same protocol the web, React Native, and Flutter SDKs speak. It has no user interface.

## Why use it?

- bring your own HTTP library: the program implements one small `Transport` trait, so nothing pulls in a second HTTP stack or an async runtime
- build the same code for the desktop and for `wasm32-unknown-unknown`
- keep tokens out of logs: `Secret` prints as `[redacted]`, and errors never quote a session
- retry without duplicates: a submission's `Idempotency-Key` comes from the draft it submits, so it stays the same after a lost connection or a restart

## Best for

- reporting a bug from inside a paused game, tied to the level or screen
- showing a player the status and discussion of a report they sent earlier
- voting for an existing request instead of filing it again

## Public entry points

- `FeedbackClient` suggests similar requests, runs the private draft conversation, submits it, and reads, replies to, and votes for items
- `Transport` is what the program supplies: `send` for HTTP, `session` for a token from its own backend, and `unix_time` for the clock
- `Context` says where the user was, and `Context::set_app` attaches up to 4 KB of the program's own data, such as a level, a tick, and a seed
- `FeedbackError` separates a refusal by the service from a request that did not complete

## Example

A program keeps one client per signed-in user. The backend credential stays on the program's server, which answers `session` with a ten-minute token.

```rust
use monochange_feedback_client::Context;
use monochange_feedback_client::FeedbackClient;
use monochange_feedback_client::FeedbackError;
use monochange_feedback_client::FeedbackKind;
use monochange_feedback_client::Transport;

async fn report<T: Transport>(
	client: &mut FeedbackClient<T>,
	message: &str,
) -> Result<String, FeedbackError> {
	let context = Context::new("/levels/3");
	let draft = client
		.start_conversation(FeedbackKind::BugReport, message, Some(&context))
		.await?;

	// Show `draft.similar` first: the player may prefer to vote.
	let receipt = client.submit(&draft.conversation).await?;

	Ok(receipt.id)
}
```

<!-- {/monochangeFeedbackClientCrateDocs} -->
