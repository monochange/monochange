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
