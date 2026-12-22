use super::super::Account;
use super::super::Shell;
use super::super::tests::visit;
use super::*;

fn document(status: StatusCode, message: Option<&str>) -> String {
	let shell = Shell {
		theme_script: "",
		page_script: "",
		workspace_script: "",
		website_version: "1.2.3",
	};

	status_page(status, message).document(&shell, &visit("/missing", Account::SignedOut))
}

#[test]
fn each_status_explains_itself_and_offers_a_way_on() {
	let missing = document(StatusCode::NOT_FOUND, None);
	assert!(missing.contains("<title>Page not found — monochange</title>"));
	assert!(missing.contains("Error 404"));
	assert!(missing.contains("has moved."));
	assert!(missing.contains("<a href=\"/\" class=\"button button-brand\">Go home</a>"));

	assert!(
		document(StatusCode::UNAUTHORIZED, None).contains("Sign in with GitHub to see this page.")
	);
	assert!(document(StatusCode::BAD_GATEWAY, None).contains("Try again in a moment."));
}

#[test]
fn a_specific_message_replaces_the_general_advice() {
	let html = document(StatusCode::NOT_FOUND, Some("Chapter not found"));
	assert!(html.contains("<p>Chapter not found</p>"));
	assert!(!html.contains("has moved."));
}
