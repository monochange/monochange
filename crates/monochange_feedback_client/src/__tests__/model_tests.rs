use serde_json::json;

use super::*;

#[test]
fn an_item_without_news_or_discussion_still_reads() {
	let item: Item = serde_json::from_value(json!({
		"id": "fb-1",
		"stage": "discussing",
		"title": "Request awaiting review",
		"status": "Under discussion",
		"votes": 0,
		"voted": false,
		"update": null,
	}))
	.unwrap();

	assert_eq!(item.update, None);
	assert_eq!(item.messages, []);
}

#[test]
fn values_a_newer_site_adds_do_not_break_the_client() {
	let message: Message =
		serde_json::from_value(json!({"role": "maintainer", "body": "Hi", "pinned": true}))
			.unwrap();
	assert_eq!(message.role, Role::Unknown);

	let update: ItemUpdate =
		serde_json::from_value(json!({"title": "Shipped", "summary": "Out now"})).unwrap();
	assert_eq!(update.title, "Shipped");
	assert_eq!(update.links, []);
}

#[test]
fn app_data_is_an_object_of_at_most_four_kilobytes() {
	// `{"text":""}` is 11 bytes.
	let sized = |bytes: usize| json!({"text": "x".repeat(bytes - 11)});
	let mut context = Context::new("/levels/3");

	context.set_app(&sized(MAX_APP_BYTES)).unwrap();
	let accepted = context.clone();

	let error = context.set_app(&sized(MAX_APP_BYTES + 1)).unwrap_err();
	assert_eq!(error, FeedbackError::AppTooLarge { bytes: 4_097 });
	assert_eq!(
		error.to_string(),
		"the app data is 4097 bytes of JSON; at most 4096 are allowed"
	);

	for app in [json!("tick 7"), json!([7]), json!(null)] {
		let error = context.set_app(&app).unwrap_err();
		assert_eq!(error.to_string(), "the app data must be a JSON object");
	}

	assert_eq!(context, accepted);
}

#[test]
fn app_data_is_measured_in_bytes_not_characters() {
	let mut context = Context::new("/levels/3");
	let app = json!({"text": "é".repeat(2_043)});

	assert_eq!(
		context.set_app(&app),
		Err(FeedbackError::AppTooLarge { bytes: 4_097 }),
	);
}
