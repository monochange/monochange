//! The feedback protocol's messages.

use serde::Deserialize;
use serde::Serialize;
use serde::Serializer;

/// What the user is reporting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackKind {
	#[default]
	FeatureRequest,
	BugReport,
}

/// Where in the program the user was when they wrote the feedback.
///
/// The issue a maintainer creates from the report shows this, so leave out
/// account data and anything else the user would not expect to share.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Context {
	/// The screen, level, or page, such as `/levels/3`. Anything from the first
	/// `?` or `#` is not sent, because queries carry private values.
	#[serde(serialize_with = "without_query")]
	pub route: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub app_version: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub locale: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub element: Option<Element>,
}

impl Context {
	/// A context that names only the screen.
	pub fn new(route: impl Into<String>) -> Self {
		Self {
			route: route.into(),
			..Self::default()
		}
	}
}

fn without_query<S: Serializer>(route: &str, serializer: S) -> Result<S::Ok, S::Error> {
	let end = route.find(['?', '#']).unwrap_or(route.len());

	serializer.serialize_str(route.get(..end).unwrap_or(route))
}

/// The control or object the user pointed at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Element {
	/// An identifier the program can resolve, such as `door/north`.
	pub selector: String,
	/// The name the user sees, such as `North door`.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub label: Option<String>,
}

/// An existing request the user could vote for instead.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Suggestion {
	pub id: String,
	pub title: String,
	pub status: String,
	pub votes: u32,
	pub voted: bool,
}

/// The assistant's answer to a draft that has not been stored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AssistantReply {
	pub reply: String,
	pub similar: Vec<Suggestion>,
	pub mode: String,
}

/// Who wrote a [`Message`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Role {
	User,
	Assistant,
	/// A role newer than this client.
	#[serde(other)]
	Unknown,
}

/// One message of a private draft.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Message {
	pub role: Role,
	pub body: String,
}

/// A private draft. Only [`submit`](crate::FeedbackClient::submit) turns it
/// into a report the maintainers see.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Conversation {
	pub id: String,
	/// Goes up with every message. A call made against an older version is
	/// refused with the code `conflict`.
	pub version: u32,
	pub kind: FeedbackKind,
	pub messages: Vec<Message>,
	/// The submitted item, once there is one.
	pub item: Option<String>,
}

/// A draft after the assistant answered it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ConversationReply {
	pub conversation: Conversation,
	pub similar: Vec<Suggestion>,
	pub mode: String,
}

/// Proof that the service stored a report. Keep `id` to follow it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Receipt {
	pub id: String,
	pub stage: String,
}

/// What became of a report.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Item {
	pub id: String,
	pub stage: String,
	pub title: String,
	/// The stage in words for the user.
	pub status: String,
	pub votes: u32,
	pub voted: bool,
	#[serde(default)]
	pub messages: Vec<ItemMessage>,
	/// The latest news about the item.
	pub update: Option<ItemUpdate>,
}

/// One message of an item's public discussion.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ItemMessage {
	/// `submitter`, `community`, `maintainer`, or `assistant`.
	pub author: String,
	pub body: String,
}

/// News about an item, written for users.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ItemUpdate {
	pub title: String,
	pub body: String,
	pub links: Vec<ItemLink>,
	pub technical_detail: Option<String>,
}

/// A link the project shares with users.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ItemLink {
	/// `issue`, `pull_request`, or `release_notes`.
	#[serde(rename = "type")]
	pub kind: String,
	pub url: String,
}

/// An item's votes after the user's own changed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Vote {
	pub id: String,
	pub votes: u32,
	pub voted: bool,
}

#[cfg(test)]
#[path = "__tests__/model_tests.rs"]
mod tests;
