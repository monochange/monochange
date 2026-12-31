// The tokio test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;

use serde_json::Value;
use serde_json::json;

use super::*;
use crate::Element;
use crate::Role;
use crate::Session;
use crate::TransportError;

const ENDPOINT: &str = "https://monochange.example";
const NOW: u64 = 1_000;

/// Answers from a script, records what it was sent, and loses the connection
/// when the script runs out.
struct Fake {
	answers: Mutex<VecDeque<Response>>,
	sent: Mutex<Vec<Request>>,
	sessions: Mutex<VecDeque<Session>>,
	issued: Mutex<usize>,
	now: Mutex<u64>,
}

impl Fake {
	fn new(answers: impl IntoIterator<Item = Response>) -> Self {
		Self {
			answers: Mutex::new(answers.into_iter().collect()),
			sent: Mutex::default(),
			sessions: Mutex::default(),
			issued: Mutex::default(),
			now: Mutex::new(NOW),
		}
	}

	fn sessions(self, sessions: impl IntoIterator<Item = Session>) -> Self {
		*self.sessions.lock().unwrap() = sessions.into_iter().collect();
		self
	}
}

impl Transport for &Fake {
	async fn send(&self, request: Request) -> Result<Response, TransportError> {
		self.sent.lock().unwrap().push(request);
		self.answers
			.lock()
			.unwrap()
			.pop_front()
			.ok_or_else(|| TransportError::new("connection lost"))
	}

	async fn session(&self) -> Result<Session, TransportError> {
		*self.issued.lock().unwrap() += 1;
		let next = self.sessions.lock().unwrap().pop_front();

		Ok(next.unwrap_or_else(|| Session::new("session-token", NOW + 600)))
	}

	fn unix_time(&self) -> u64 {
		*self.now.lock().unwrap()
	}
}

fn answer(status: u16, body: &Value) -> Response {
	Response {
		status,
		retry_after: None,
		body: body.to_string().into_bytes(),
	}
}

fn page(status: u16, body: &str) -> Response {
	Response {
		status,
		retry_after: None,
		body: body.as_bytes().to_vec(),
	}
}

fn suggestions() -> Response {
	answer(
		200,
		&json!({"reply": "Vote?", "similar": [], "mode": "basic"}),
	)
}

fn client(fake: &Fake) -> FeedbackClient<&Fake> {
	FeedbackClient::new(ENDPOINT, 7, fake).unwrap()
}

fn fixture(name: &str) -> Value {
	let path = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/feedback-client")
		.join(name);

	serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn draft() -> Conversation {
	Conversation {
		id: "draft/1".to_owned(),
		version: 2,
		kind: FeedbackKind::FeatureRequest,
		messages: Vec::new(),
		item: None,
	}
}

fn settings() -> Context {
	let mut context = Context::new("/settings?tab=billing#export");
	context.app_version = Some("1.4.0".to_owned());
	context.locale = Some("en-GB".to_owned());
	context.element = Some(Element {
		selector: "#export".to_owned(),
		label: Some("Export".to_owned()),
	});

	context
}

/// Make the fixture's call named `call` with the values it expects.
async fn make(client: &mut FeedbackClient<&Fake>, call: &str) -> Result<(), FeedbackError> {
	match call {
		"suggest" => client.suggest("CSV").await.map(drop),
		"start_conversation" => {
			client
				.start_conversation(FeedbackKind::default(), "Export CSV", Some(&settings()))
				.await
				.map(drop)
		}
		"conversation" => client.conversation("draft/1").await.map(drop),
		"send_message" => client.send_message(&draft(), "Monthly").await.map(drop),
		"submit" => client.submit(&draft()).await.map(drop),
		"item" => client.item("fb-1").await.map(drop),
		"reply" => client.reply("fb-1", "Thanks").await.map(drop),
		"vote" => client.vote("fb-1", true).await.map(drop),
		"retract_vote" => client.vote("fb-1", false).await.map(drop),
		other => panic!("the wire fixture has an unknown call: {other}"),
	}
}

/// The TypeScript client's test replays the same file.
#[tokio::test]
async fn both_protocols_match_the_wire_format_shared_with_the_typescript_client() {
	let wire = fixture("wire.json");

	for expected in wire["calls"].as_array().unwrap() {
		for protocol in ["rpc", "rest"] {
			let mut answers = vec![answer(200, &expected["answer"])];

			if protocol == "rest" {
				answers.insert(0, page(404, "<html>Not found</html>"));
			}

			let fake = Fake::new(answers);
			make(&mut client(&fake), expected["call"].as_str().unwrap())
				.await
				.unwrap();

			let sent = fake.sent.lock().unwrap();
			let request = sent.last().unwrap();
			let body = request
				.body
				.as_deref()
				.map_or(Value::Null, |body| serde_json::from_str(body).unwrap());

			assert_eq!(
				json!({
					"method": request.method.as_str(),
					"url": request.url,
					"body": body,
				}),
				expected[protocol],
			);
			assert_eq!(request.authorization.expose(), "Bearer session-token");
			assert_eq!(
				request.idempotency_key.is_some(),
				expected["idempotent"].as_bool().unwrap(),
			);
		}
	}
}

#[tokio::test]
async fn an_older_site_is_probed_once_and_then_called_over_rest() {
	let fake = Fake::new([
		answer(404, &json!({"error": "missing"})),
		suggestions(),
		suggestions(),
	]);
	let mut client = client(&fake);

	client.suggest("CSV").await.unwrap();
	client.suggest("CSV").await.unwrap();

	let sent = fake.sent.lock().unwrap();
	let urls: Vec<&str> = sent.iter().map(|request| &*request.url).collect();
	assert_eq!(
		urls,
		[
			"https://monochange.example/api/feedback_sdk_suggestions?project=7",
			"https://monochange.example/api/v1/feedback/7/suggestions",
			"https://monochange.example/api/v1/feedback/7/suggestions",
		]
	);
}

#[tokio::test]
async fn a_refusal_keeps_its_code_status_message_and_wait() {
	let fake = Fake::new([
		answer(
			404,
			&json!({"code": "not_found", "message": "No such request"}),
		),
		Response {
			status: 429,
			retry_after: Some("60".to_owned()),
			body: br#"{"code": "rate_limited", "message": "Try again later"}"#.to_vec(),
		},
		answer(500, &json!({})),
	]);
	let mut client = client(&fake);
	let refused = |status, code: &str, message: &str, retry_after| {
		FeedbackError::Refused {
			status,
			code: code.to_owned(),
			message: message.to_owned(),
			retry_after,
		}
	};

	assert_eq!(
		client.item("fb-9").await.unwrap_err(),
		refused(404, "not_found", "No such request", None),
	);
	assert_eq!(
		client.item("fb-9").await.unwrap_err(),
		refused(429, "rate_limited", "Try again later", Some(60)),
	);

	let unexplained = client.item("fb-9").await.unwrap_err();
	assert_eq!(
		unexplained,
		refused(500, "request_failed", "feedback request failed", None),
	);
	assert_eq!(unexplained.to_string(), "feedback request failed");
}

#[tokio::test]
async fn answers_that_are_not_the_protocol_are_refused_without_quoting_them() {
	let fake = Fake::new([
		page(502, "<html>secret stack trace</html>"),
		page(200, "<html>"),
		page(200, &" ".repeat(MAX_RESPONSE_BYTES + 1)),
	]);
	let mut client = client(&fake);

	for status in [502, 200, 200] {
		let error = client.suggest("CSV").await.unwrap_err();
		assert_eq!(error, FeedbackError::InvalidResponse { status });
		assert_eq!(
			error.to_string(),
			format!("feedback returned an invalid response (status {status})"),
		);
	}
}

#[tokio::test]
async fn a_rejected_session_is_replaced_once() {
	let expired = || answer(401, &json!({"code": "unauthorized", "message": "expired"}));
	let fake = Fake::new([expired(), suggestions(), expired(), expired()]).sessions([
		Session::new("old", NOW + 600),
		Session::new("new", NOW + 600),
		Session::new("newer", NOW + 600),
	]);
	let mut client = client(&fake);

	client.suggest("CSV").await.unwrap();
	let tokens: Vec<String> = fake
		.sent
		.lock()
		.unwrap()
		.iter()
		.map(|request| request.authorization.expose().to_owned())
		.collect();
	assert_eq!(tokens, ["Bearer old", "Bearer new"]);

	assert!(matches!(
		client.suggest("CSV").await,
		Err(FeedbackError::Refused { status: 401, .. })
	));
	assert_eq!(*fake.issued.lock().unwrap(), 3);
}

#[tokio::test]
async fn a_session_is_reused_until_shortly_before_it_expires() {
	let fake = Fake::new([suggestions(), suggestions(), suggestions()]);
	let mut client = client(&fake);

	client.suggest("CSV").await.unwrap();
	*fake.now.lock().unwrap() = NOW + 569;
	client.suggest("CSV").await.unwrap();
	assert_eq!(*fake.issued.lock().unwrap(), 1);

	*fake.now.lock().unwrap() = NOW + 570;
	client.suggest("CSV").await.unwrap();
	assert_eq!(*fake.issued.lock().unwrap(), 2);
}

#[tokio::test]
async fn reset_asks_for_the_next_users_session() {
	let fake = Fake::new([suggestions(), suggestions()]);
	let mut client = client(&fake);

	client.suggest("CSV").await.unwrap();
	client.reset();
	client.suggest("CSV").await.unwrap();

	assert_eq!(*fake.issued.lock().unwrap(), 2);
}

#[tokio::test]
async fn an_unusable_session_stops_before_anything_is_sent() {
	let fake = Fake::new([]).sessions([Session::new("late", NOW), Session::new("", NOW + 600)]);
	let mut client = client(&fake);

	for _ in 0..2 {
		assert_eq!(
			client.suggest("CSV").await.unwrap_err(),
			FeedbackError::Session
		);
	}
	assert!(fake.sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn retrying_a_submission_repeats_its_key_even_from_a_new_client() {
	let receipt = || answer(200, &json!({"id": "fb-1", "stage": "discussing"}));
	let fake = Fake::new([]);

	let error = client(&fake).submit(&draft()).await.unwrap_err();
	assert_eq!(
		error.to_string(),
		"the feedback request did not complete: connection lost"
	);

	fake.answers.lock().unwrap().extend([receipt(), receipt()]);
	assert_eq!(client(&fake).submit(&draft()).await.unwrap().id, "fb-1");

	let answered = Conversation {
		version: 3,
		..draft()
	};
	client(&fake).submit(&answered).await.unwrap();

	let sent = fake.sent.lock().unwrap();
	let keys: Vec<Option<&str>> = sent
		.iter()
		.map(|request| request.idempotency_key.as_deref())
		.collect();
	assert_eq!(
		keys,
		[
			Some("draft%2F1:2"),
			Some("draft%2F1:2"),
			Some("draft%2F1:3")
		]
	);
}

#[tokio::test]
async fn a_draft_without_context_sends_none() {
	let fake = Fake::new([answer(200, &fixture("wire.json")["calls"][1]["answer"])]);
	let reply = client(&fake)
		.start_conversation(FeedbackKind::BugReport, "The door sticks", None)
		.await
		.unwrap();

	assert_eq!(reply.conversation.messages[0].role, Role::User);
	assert_eq!(
		serde_json::from_str::<Value>(fake.sent.lock().unwrap()[0].body.as_deref().unwrap())
			.unwrap(),
		json!({"project": 7, "input": {"kind": "bug_report", "message": "The door sticks"}}),
	);
}

/// The server's test posts the same file.
#[tokio::test]
async fn a_draft_carries_app_data_as_the_program_wrote_it() {
	let draft = fixture("draft-with-app.json");
	let mut context = Context::new("/levels/3");
	context.app_version = Some("0.4.0".to_owned());
	context.set_app(&draft["context"]["app"]).unwrap();

	let fake = Fake::new([answer(200, &fixture("wire.json")["calls"][1]["answer"])]);
	client(&fake)
		.start_conversation(
			FeedbackKind::BugReport,
			"I fell through the floor by the north door",
			Some(&context),
		)
		.await
		.unwrap();

	assert_eq!(
		serde_json::from_str::<Value>(fake.sent.lock().unwrap()[0].body.as_deref().unwrap())
			.unwrap(),
		json!({"project": 7, "input": draft}),
	);
}

#[test]
fn only_secure_or_local_endpoints_are_accepted() {
	let fake = Fake::new([]);
	let connect = |endpoint: &str, project| FeedbackClient::new(endpoint, project, &fake);

	for endpoint in [
		"https://monochange.example",
		"https://monochange.example:8443/",
		"https://monochange.example/tools",
		"http://localhost:3000",
		"http://127.0.0.1",
		"http://[::1]",
		"http://[::1]:3000",
	] {
		assert!(connect(endpoint, 1).is_ok(), "{endpoint}");
	}

	for endpoint in [
		"",
		"monochange.example",
		"https://",
		"https:///path",
		"http://monochange.example",
		"http://localhost.evil.example",
		"http://localhost:3000@evil.example",
		"http://evil.example\\@localhost",
		"https://user:pass@monochange.example",
		"https://monochange.example?token=1",
		"https://monochange.example#top",
		"https://monochange.example\r\nx: y",
		"ftp://monochange.example",
	] {
		assert!(
			matches!(connect(endpoint, 1), Err(FeedbackError::Configuration(_))),
			"{endpoint}"
		);
	}

	assert!(connect(ENDPOINT, 0).is_err());
}

#[tokio::test]
async fn no_debug_output_shows_the_token() {
	let fake = Fake::new([suggestions()]);
	let mut client = client(&fake);
	client.suggest("CSV").await.unwrap();

	let request = fake.sent.lock().unwrap()[0].clone();
	assert!(request.authorization.expose().contains("session-token"));

	for printed in [format!("{client:?}"), format!("{request:#?}")] {
		assert!(!printed.contains("session-token"), "{printed}");
	}
	assert_eq!(
		format!("{client:?}"),
		"FeedbackClient { origin: \"https://monochange.example\", project: 7, .. }"
	);
}

/// A game engine's task pool only takes `Send` futures.
#[test]
fn futures_are_send_when_the_transport_is() {
	fn assert_send(_: &impl Send) {}

	let fake = Fake::new([]);
	let mut client = client(&fake);

	assert_send(&client.suggest("CSV"));
	assert_send(&client.start_conversation(FeedbackKind::BugReport, "Stuck", None));
	assert_send(&client.item("fb-1"));
}
