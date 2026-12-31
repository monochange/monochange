//! The feedback protocol over a [`Transport`].

use std::fmt;

use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_json::json;

use crate::AssistantReply;
use crate::Context;
use crate::Conversation;
use crate::ConversationReply;
use crate::FeedbackError;
use crate::FeedbackKind;
use crate::Item;
use crate::MAX_RESPONSE_BYTES;
use crate::Method;
use crate::Receipt;
use crate::Request;
use crate::Response;
use crate::Secret;
use crate::Transport;
use crate::Vote;
use crate::secret::ActiveSession;

/// One protocol call: its RPC operation, and the REST route that sites older
/// than the operations serve.
struct Call {
	operation: &'static str,
	arguments: Value,
	idempotency_key: Option<String>,
	rest: Rest,
}

struct Rest {
	method: Method,
	path: String,
	body: Option<Value>,
}

/// Sends one user's feedback to one monochange project.
///
/// Every call takes `&mut self`, so [`reset`](Self::reset) cannot run while a
/// request for the previous user is still in flight. Dropping a call's future
/// cancels it and leaves the client usable.
pub struct FeedbackClient<T> {
	transport: T,
	/// The site's RPC operations live under `{origin}/api/{operation}`.
	origin: String,
	project: u32,
	session: Option<ActiveSession>,
	/// Whether the site predates the RPC operations.
	uses_rest: bool,
}

impl<T> fmt::Debug for FeedbackClient<T> {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("FeedbackClient")
			.field("origin", &self.origin)
			.field("project", &self.project)
			.finish_non_exhaustive()
	}
}

impl<T: Transport> FeedbackClient<T> {
	/// Connect to `project`, the numeric id shown in its feedback console, on
	/// the monochange site at `endpoint`.
	///
	/// # Errors
	///
	/// Fails unless `endpoint` is an `https` origin (or `http` on this
	/// machine) without credentials, query, or fragment, and `project` is
	/// positive.
	pub fn new(endpoint: &str, project: u32, transport: T) -> Result<Self, FeedbackError> {
		if project == 0 {
			return Err(FeedbackError::Configuration("the project id is zero"));
		}

		check_endpoint(endpoint)?;

		Ok(Self {
			transport,
			origin: endpoint.trim_end_matches('/').to_owned(),
			project,
			session: None,
			uses_rest: false,
		})
	}

	/// Find existing requests like `text` without storing anything.
	///
	/// # Errors
	///
	/// See [`FeedbackError`].
	pub async fn suggest(&mut self, text: &str) -> Result<AssistantReply, FeedbackError> {
		let input = json!({ "text": text });

		self.request(Call {
			operation: "feedback_sdk_suggestions",
			arguments: json!({ "project": self.project, "input": input }),
			idempotency_key: None,
			rest: Rest::post("/suggestions".to_owned(), input),
		})
		.await
	}

	/// Start a private draft with the user's first message.
	///
	/// # Errors
	///
	/// See [`FeedbackError`].
	pub async fn start_conversation(
		&mut self,
		kind: FeedbackKind,
		message: &str,
		context: Option<&Context>,
	) -> Result<ConversationReply, FeedbackError> {
		#[derive(Serialize)]
		struct Input<'a> {
			kind: FeedbackKind,
			message: &'a str,
			#[serde(skip_serializing_if = "Option::is_none")]
			context: Option<&'a Context>,
		}

		let input = json!(Input {
			kind,
			message,
			context,
		});

		self.request(Call {
			operation: "feedback_sdk_create_conversation",
			arguments: json!({ "project": self.project, "input": input }),
			idempotency_key: None,
			rest: Rest::post("/conversations".to_owned(), input),
		})
		.await
	}

	/// Read one of the user's drafts again, for example after a `conflict`.
	///
	/// # Errors
	///
	/// See [`FeedbackError`].
	pub async fn conversation(&mut self, id: &str) -> Result<Conversation, FeedbackError> {
		#[derive(Deserialize)]
		struct Answer {
			conversation: Conversation,
		}

		let answer: Answer = self
			.request(Call {
				operation: "feedback_sdk_conversation",
				arguments: json!({ "project": self.project, "id": id }),
				idempotency_key: None,
				rest: Rest::get(format!("/conversations/{}", segment(id))),
			})
			.await?;

		Ok(answer.conversation)
	}

	/// Add the user's next message to a draft.
	///
	/// # Errors
	///
	/// See [`FeedbackError`].
	pub async fn send_message(
		&mut self,
		conversation: &Conversation,
		body: &str,
	) -> Result<ConversationReply, FeedbackError> {
		let id = &conversation.id;
		let input = json!({ "body": body, "version": conversation.version });

		self.request(Call {
			operation: "feedback_sdk_conversation_message",
			arguments: json!({ "project": self.project, "id": id, "input": input }),
			idempotency_key: None,
			rest: Rest::post(format!("/conversations/{}/messages", segment(id)), input),
		})
		.await
	}

	/// Turn a draft into a report the maintainers see.
	///
	/// Submitting the same version of a draft again returns the first receipt,
	/// so it is safe to retry after a lost connection or a restart.
	///
	/// # Errors
	///
	/// See [`FeedbackError`].
	pub async fn submit(&mut self, conversation: &Conversation) -> Result<Receipt, FeedbackError> {
		let Conversation { id, version, .. } = conversation;
		let input = json!({ "conversation": id, "version": version });

		self.request(Call {
			operation: "feedback_sdk_submit",
			arguments: json!({ "project": self.project, "input": input }),
			// The draft's version already identifies the submission. A key made
			// from it needs no random source and survives a crash.
			idempotency_key: Some(format!("{}:{version}", segment(id))),
			rest: Rest::post("/items".to_owned(), input),
		})
		.await
	}

	/// Read what became of a report.
	///
	/// # Errors
	///
	/// See [`FeedbackError`].
	pub async fn item(&mut self, id: &str) -> Result<Item, FeedbackError> {
		self.request(Call {
			operation: "feedback_sdk_item",
			arguments: json!({ "project": self.project, "id": id }),
			idempotency_key: None,
			rest: Rest::get(format!("/items/{}", segment(id))),
		})
		.await
	}

	/// Add to an item's discussion.
	///
	/// # Errors
	///
	/// See [`FeedbackError`].
	pub async fn reply(&mut self, id: &str, body: &str) -> Result<Receipt, FeedbackError> {
		let input = json!({ "body": body });

		self.request(Call {
			operation: "feedback_sdk_reply",
			arguments: json!({ "project": self.project, "id": id, "input": input }),
			idempotency_key: None,
			rest: Rest::post(format!("/items/{}/messages", segment(id)), input),
		})
		.await
	}

	/// Vote for an item, or take the vote back.
	///
	/// # Errors
	///
	/// See [`FeedbackError`].
	pub async fn vote(&mut self, id: &str, voted: bool) -> Result<Vote, FeedbackError> {
		self.request(Call {
			operation: "feedback_sdk_vote",
			arguments: json!({ "project": self.project, "id": id, "voted": voted }),
			idempotency_key: None,
			rest: Rest {
				method: if voted { Method::Put } else { Method::Delete },
				path: format!("/items/{}/vote", segment(id)),
				body: None,
			},
		})
		.await
	}

	/// Forget the current user's session. Call it on logout and account change.
	pub fn reset(&mut self) {
		self.session = None;
	}

	async fn request<R: DeserializeOwned>(&mut self, call: Call) -> Result<R, FeedbackError> {
		let mut refreshed = false;

		loop {
			let request = self.prepare(&call).await?;
			let response = self.transport.send(request).await?;

			if response.status == 401 && !refreshed {
				self.session = None;
				refreshed = true;
				continue;
			}

			if self.predates_operations(&response) {
				self.uses_rest = true;
				continue;
			}

			return read(&response);
		}
	}

	async fn prepare(&mut self, call: &Call) -> Result<Request, FeedbackError> {
		let Self {
			origin, project, ..
		} = self;

		let (method, url, body) = if self.uses_rest {
			let url = format!("{origin}/api/v1/feedback/{project}{}", call.rest.path);
			(call.rest.method, url, call.rest.body.clone())
		} else {
			let url = format!("{origin}/api/{}?project={project}", call.operation);
			(Method::Post, url, Some(call.arguments.clone()))
		};

		Ok(Request {
			method,
			url,
			authorization: self.authorize().await?,
			idempotency_key: call.idempotency_key.clone(),
			body: body.map(|body| body.to_string()),
		})
	}

	async fn authorize(&mut self) -> Result<Secret, FeedbackError> {
		if let Some(session) = &self.session
			&& session.is_fresh(self.transport.unix_time())
		{
			return Ok(session.authorization.clone());
		}

		let session = self.transport.session().await?;
		let session = session.activate(self.transport.unix_time())?;
		let authorization = session.authorization.clone();
		self.session = Some(session);

		Ok(authorization)
	}

	/// Every RPC failure carries a `code`, so a `404` without one comes from a
	/// site that does not know the operation.
	fn predates_operations(&self, response: &Response) -> bool {
		if self.uses_rest || response.status != 404 {
			return false;
		}

		serde_json::from_slice::<Value>(&response.body)
			.ok()
			.is_none_or(|answer| answer.get("code").and_then(Value::as_str).is_none())
	}
}

impl Rest {
	fn get(path: String) -> Self {
		Self {
			method: Method::Get,
			path,
			body: None,
		}
	}

	fn post(path: String, body: Value) -> Self {
		Self {
			method: Method::Post,
			path,
			body: Some(body),
		}
	}
}

fn read<R: DeserializeOwned>(response: &Response) -> Result<R, FeedbackError> {
	let status = response.status;
	let invalid = || FeedbackError::InvalidResponse { status };

	if response.body.len() > MAX_RESPONSE_BYTES {
		return Err(invalid());
	}

	if (200..300).contains(&status) {
		return serde_json::from_slice(&response.body).map_err(|_| invalid());
	}

	let answer: Value = serde_json::from_slice(&response.body).map_err(|_| invalid())?;
	let text = |name: &str, fallback: &str| {
		answer
			.get(name)
			.and_then(Value::as_str)
			.unwrap_or(fallback)
			.to_owned()
	};

	Err(FeedbackError::Refused {
		status,
		code: text("code", "request_failed"),
		message: text("message", "feedback request failed"),
		retry_after: response
			.retry_after
			.as_deref()
			.and_then(|seconds| seconds.trim().parse().ok()),
	})
}

/// Escape an id for a URL path or a header value.
fn segment(id: &str) -> String {
	urlencoding::encode(id).into_owned()
}

/// Checked by hand rather than with a URL parser, whose host-name tables would
/// be most of what this crate adds to a browser build.
fn check_endpoint(endpoint: &str) -> Result<(), FeedbackError> {
	let invalid = FeedbackError::Configuration;

	// Credentials, a query, or a fragment, and the characters that make URL
	// parsers disagree about where the host ends.
	let ambiguous = |character: char| {
		matches!(character, '@' | '?' | '#' | '\\') || !character.is_ascii_graphic()
	};

	if endpoint.contains(ambiguous) {
		return Err(invalid(
			"the endpoint must be a plain URL without credentials, query, or fragment",
		));
	}

	let host = |rest: &str| {
		rest.split('/')
			.next()
			.filter(|host| !host.is_empty())
			.map(str::to_owned)
	};

	if let Some(rest) = endpoint.strip_prefix("https://") {
		return host(rest)
			.map(drop)
			.ok_or(invalid("the endpoint names no host"));
	}

	let local = endpoint
		.strip_prefix("http://")
		.and_then(host)
		.is_some_and(|host| {
			let name = match host.rsplit_once(':') {
				Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
				_ => &host,
			};

			matches!(name, "localhost" | "127.0.0.1" | "[::1]")
		});

	if local {
		Ok(())
	} else {
		Err(invalid("the endpoint must use https"))
	}
}

#[cfg(test)]
#[path = "__tests__/client_tests.rs"]
mod tests;
