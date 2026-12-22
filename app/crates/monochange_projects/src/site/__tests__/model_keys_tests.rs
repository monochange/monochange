use rstest::rstest;

use super::*;

fn key() -> ModelKeySummary {
	ModelKeySummary {
		id: 7,
		label: "Release notes".to_owned(),
		provider: ModelProvider::OpenRouter,
		base_url: None,
		model: "deepseek/deepseek-v4.1-flash".to_owned(),
		key_hint: "9f8e".to_owned(),
		created_at: "2026-01-01T00:00:00.000Z".to_owned(),
		updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
		last_used_at: None,
	}
}

#[test]
fn a_key_shows_its_model_and_ending() {
	let html = meta(&key()).to_html_string();

	assert!(
		html.contains("<p>OpenRouter · <code>deepseek/deepseek-v4.1-flash</code> · "),
		"{html}"
	);
	assert!(html.contains("key ending in "), "{html}");
	assert!(html.contains("••••</span>9f8e"), "{html}");
	assert!(html.contains("Not used yet"), "{html}");
}

#[test]
fn a_used_key_shows_when_and_where() {
	let html = meta(&ModelKeySummary {
		base_url: Some("https://api.example.com/v1".to_owned()),
		last_used_at: Some("2026-06-01T12:00:00.000Z".to_owned()),
		..key()
	})
	.to_html_string();
	assert!(
		html.contains(
			"Last used <time datetime=\"2026-06-01T12:00:00.000Z\" \
			 title=\"2026-06-01T12:00:00.000Z\">1 June 2026, 12:00 UTC</time>"
		),
		"{html}"
	);
	assert!(
		html.contains("<p><code>https://api.example.com/v1</code></p>"),
		"{html}"
	);

	let odd = meta(&ModelKeySummary {
		last_used_at: Some("yesterday".to_owned()),
		..key()
	})
	.to_html_string();
	assert!(odd.contains(">yesterday</time>"), "{odd}");
}

#[test]
fn a_test_reports_whether_the_key_worked() {
	let render = |outcome: Option<Outcome>| {
		test(&key(), "/keys/7/test".to_owned(), "keys", outcome.as_ref()).to_html_string()
	};

	let untested = render(None);
	assert!(untested.contains("action=\"/keys/7/test\""), "{untested}");
	assert!(
		untested.contains("Test<span class=\"sr-only\"> Release notes ending in 9f8e</span>"),
		"{untested}"
	);
	assert!(!untested.contains("role=\"alert\""), "{untested}");
	assert!(render(Some(Ok("It works.".to_owned()))).contains(">It works.</p></div>"));
	let failed = render(Some(Err("Rejected.".to_owned())));
	assert!(failed.contains("role=\"alert\">Rejected.</p>"), "{failed}");
}

#[test]
fn a_new_form_offers_every_provider() {
	let html = fields(
		"key",
		&ModelKeyInput::default(),
		html::button().text("Save"),
	)
	.to_html_string();

	for provider in ModelProvider::ALL {
		assert!(
			html.contains(&format!(
				"<option value=\"{}\" data-model=\"{}\"",
				provider.as_str(),
				provider.model_placeholder()
			)),
			"{html}"
		);
	}

	assert!(
		html.contains("placeholder=\"e.g. deepseek/deepseek-v4.1-flash\""),
		"{html}"
	);
	assert_eq!(html.matches(" data-base-url").count(), 1, "{html}");
	assert!(html.contains("for=\"key-api-key\""), "{html}");
	assert!(html.ends_with("<button>Save</button>"), "{html}");
}

#[test]
fn a_refused_form_keeps_everything_but_the_secret() {
	let draft = ModelKeyInput {
		label: "Fresh <key>".to_owned(),
		provider: "openai-compatible".to_owned(),
		base_url: "https://api.example.com/v1".to_owned(),
		model: "vendor/model".to_owned(),
		api_key: "test-only-secret".to_owned(),
	};
	let html = fields("key", &draft, html::button()).to_html_string();

	assert!(html.contains("value=\"Fresh &lt;key&gt;\""), "{html}");
	assert!(
		html.contains("value=\"https://api.example.com/v1\""),
		"{html}"
	);
	assert!(html.contains("value=\"vendor/model\""), "{html}");
	assert!(html.contains(" data-base-url selected"), "{html}");
	assert!(!html.contains("test-only-secret"), "{html}");
}

#[rstest]
#[case("Release notes", "Release notes (OpenRouter, ends 9f8e)")]
#[case("My openrouter key", "My openrouter key (ends 9f8e)")]
fn a_choice_names_the_provider_once(#[case] label: &str, #[case] expected: &str) {
	let key = ModelKeySummary {
		label: label.to_owned(),
		..key()
	};

	assert_eq!(option_label(&key), expected);
}
