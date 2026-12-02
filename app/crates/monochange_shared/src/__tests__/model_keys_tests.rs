use super::DashboardModelConfig;
use super::ModelKeySummary;
use super::ModelProvider;
use super::RepositoryModelKeyScope;
use super::RepositoryModelLinkStatus;
use super::UserModelKeyLink;

#[test]
fn provider_round_trips_and_placeholders_are_configured() {
	for provider in ModelProvider::ALL {
		assert_eq!(ModelProvider::parse(provider.as_str()), Some(provider));
		assert_eq!(provider.to_string(), provider.as_str());
		assert!(!provider.display_name().is_empty());
		assert!(!provider.model_placeholder().is_empty());
	}

	assert_eq!(ModelProvider::parse("claude"), None);
	assert_eq!(ModelProvider::parse(""), None);
	assert_eq!(
		ModelProvider::OpenRouter.model_placeholder(),
		"deepseek/deepseek-v4.1-flash"
	);
	assert_eq!(
		ModelProvider::OpencodeGo.model_placeholder(),
		"deepseek-v4.1-flash"
	);
	assert!(
		ModelProvider::Ollama
			.model_placeholder()
			.contains("deepseek")
	);
	assert!(ModelProvider::OpenAiCompatible.requires_base_url());
	assert!(!ModelProvider::OpenRouter.requires_base_url());
	assert!(!ModelProvider::OpencodeGo.requires_base_url());
	assert!(!ModelProvider::Ollama.requires_base_url());
}

#[test]
fn model_key_summary_serializes_hint_only() {
	let summary = ModelKeySummary {
		id: 7,
		label: "CI key".to_owned(),
		provider: ModelProvider::OpenRouter,
		base_url: None,
		model: "deepseek/deepseek-v4.1-flash".to_owned(),
		key_hint: "9f8e".to_owned(),
		created_at: "2026-01-01T00:00:00.000Z".to_owned(),
		updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
		last_used_at: None,
	};
	let json = serde_json::to_string(&summary).unwrap();
	assert!(json.contains("\"provider\":\"openrouter\""));
	assert!(json.contains("\"key_hint\":\"9f8e\""));
	assert!(!json.contains("sealed_api_key"));
	assert!(!json.contains("api_key"));
}

#[test]
fn dashboard_model_config_looks_up_repository_status() {
	let config = DashboardModelConfig {
		keys: Vec::new(),
		repositories: vec![RepositoryModelLinkStatus {
			repository_id: 42,
			scope: RepositoryModelKeyScope::User,
			linked_model_key_id: Some(3),
			using_organization_key: false,
		}],
	};
	assert_eq!(
		config
			.repository_status(42)
			.and_then(|status| status.linked_model_key_id),
		Some(3)
	);
	assert_eq!(
		config.repository_status(42).map(|status| status.scope),
		Some(RepositoryModelKeyScope::User)
	);
	assert!(config.repository_status(99).is_none());

	// Missing scope deserializes fail-closed as Unknown, and UserModelKeyLink.inactive defaults false.
	let status: RepositoryModelLinkStatus = serde_json::from_str(
		r#"{"repository_id":7,"linked_model_key_id":null,"using_organization_key":false}"#,
	)
	.unwrap();
	assert_eq!(status.scope, RepositoryModelKeyScope::Unknown);
	let link: UserModelKeyLink = serde_json::from_str(
		r#"{"repository_id":7,"repository_full_name":"alice/app","model_key_id":1,"model_key_label":"Key","model_key_hint":"1234"}"#,
	)
	.unwrap();
	assert!(!link.inactive);
}
