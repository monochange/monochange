//! Wire types for user- and organization-managed AI model keys for CI.
//!
//! Secret API keys are write-only and never appear in any shared DTO. Every
//! read model exposes only the trailing four characters (`key_hint`).

use serde::Deserialize;
use serde::Serialize;

/// Supported OpenAI-compatible AI model providers for CI job decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ModelProvider {
	#[serde(rename = "openrouter")]
	OpenRouter,
	#[serde(rename = "opencode-go")]
	OpencodeGo,
	#[serde(rename = "ollama")]
	Ollama,
	#[serde(rename = "openai-compatible")]
	OpenAiCompatible,
}

impl ModelProvider {
	/// All supported providers in UI display order.
	pub const ALL: [Self; 4] = [
		Self::OpenRouter,
		Self::OpencodeGo,
		Self::Ollama,
		Self::OpenAiCompatible,
	];

	/// Stable wire and database identifier.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::OpenRouter => "openrouter",
			Self::OpencodeGo => "opencode-go",
			Self::Ollama => "ollama",
			Self::OpenAiCompatible => "openai-compatible",
		}
	}

	/// Parse a provider from its stable wire/database string.
	#[must_use]
	pub fn parse(value: &str) -> Option<Self> {
		match value.trim() {
			"openrouter" => Some(Self::OpenRouter),
			"opencode-go" => Some(Self::OpencodeGo),
			"ollama" => Some(Self::Ollama),
			"openai-compatible" => Some(Self::OpenAiCompatible),
			_ => None,
		}
	}

	/// Human-readable label shown in forms and key lists.
	#[must_use]
	pub const fn display_name(self) -> &'static str {
		match self {
			Self::OpenRouter => "OpenRouter",
			Self::OpencodeGo => "OpenCode Go",
			Self::Ollama => "Ollama Cloud",
			Self::OpenAiCompatible => "OpenAI-compatible",
		}
	}

	/// Placeholder model identifier shown in the add-key form for this provider.
	#[must_use]
	pub const fn model_placeholder(self) -> &'static str {
		match self {
			Self::OpenRouter => "deepseek/deepseek-v4.1-flash",
			Self::OpencodeGo | Self::OpenAiCompatible => "deepseek-v4.1-flash",
			Self::Ollama => "deepseek-v3.1:671b-cloud",
		}
	}

	/// Whether this provider requires a custom HTTPS base URL.
	#[must_use]
	pub const fn requires_base_url(self) -> bool {
		matches!(self, Self::OpenAiCompatible)
	}
}

impl std::fmt::Display for ModelProvider {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter.write_str(self.as_str())
	}
}

/// Public metadata for one stored model key. Never contains the secret API key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModelKeySummary {
	pub id: i32,
	pub label: String,
	pub provider: ModelProvider,
	pub base_url: Option<String>,
	pub model: String,
	/// Last four characters of the stored key, rendered as `••••{key_hint}`.
	pub key_hint: String,
	pub created_at: String,
	pub updated_at: String,
	pub last_used_at: Option<String>,
}

/// Outcome of sending one tiny probe request through the server proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModelKeyTestResult {
	pub ok: bool,
	pub status_code: Option<u16>,
	pub error_code: Option<String>,
	pub message: String,
}

/// How AI model keys are scoped for a repository based on its verified GitHub
/// account type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RepositoryModelKeyScope {
	/// Owned by a personal GitHub user account; may link one of the owner's
	/// personal model keys.
	User,
	/// Owned by a GitHub organization; uses only the organization's model key.
	Organization,
	/// Account type could not be verified; personal keys cannot be linked or
	/// resolved.
	#[default]
	Unknown,
}

/// Per-repository model key link status shown on the dashboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RepositoryModelLinkStatus {
	pub repository_id: i32,
	/// Account scope governing which kind of model key applies to this
	/// repository.
	#[serde(default)]
	pub scope: RepositoryModelKeyScope,
	/// Linked personal model key id for [`RepositoryModelKeyScope::User`]
	/// repositories.
	pub linked_model_key_id: Option<i32>,
	/// True when a [`RepositoryModelKeyScope::Organization`] repository's
	/// organization currently has an active organization key.
	pub using_organization_key: bool,
}

/// One repository currently linked to a personal model key owned by the
/// signed-in user.
///
/// Intentionally exposes only the stored repository full name, the caller's
/// own key metadata, and whether the link is inactive (for example, a legacy
/// personal link on an organization repository) so repositories the user can
/// no longer view leak nothing beyond the name they originally linked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UserModelKeyLink {
	pub repository_id: i32,
	pub repository_full_name: String,
	pub model_key_id: i32,
	pub model_key_label: String,
	pub model_key_hint: String,
	/// True when the link is ignored at CI decision time (for example, because
	/// the repository belongs to an organization or an unverified account type).
	#[serde(default)]
	pub inactive: bool,
}

/// Dashboard model configuration for the signed-in user.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DashboardModelConfig {
	pub keys: Vec<ModelKeySummary>,
	pub repositories: Vec<RepositoryModelLinkStatus>,
}

impl DashboardModelConfig {
	/// Look up the link status for one repository id.
	#[must_use]
	pub fn repository_status(&self, repository_id: i32) -> Option<&RepositoryModelLinkStatus> {
		self.repositories
			.iter()
			.find(|entry| entry.repository_id == repository_id)
	}
}

#[cfg(test)]
#[path = "__tests__/model_keys_tests.rs"]
mod tests;
