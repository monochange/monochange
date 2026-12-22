use super::MarkdownFormat;

#[test]
fn every_tool_has_a_name_and_an_icon_of_its_own() {
	let mut names = Vec::new();

	for format in MarkdownFormat::TOOLBAR {
		assert!(!format.label().is_empty());
		assert!(format.icon().starts_with("<svg") && format.icon().ends_with("</svg>"));
		names.push(format.name());
	}

	assert_eq!(MarkdownFormat::BulletList.label(), "Bulleted list");
	assert_eq!(
		names,
		[
			"bold",
			"italic",
			"code",
			"link",
			"quote",
			"bullet-list",
			"numbered-list"
		]
	);
}

#[test]
fn previews_are_sanitized_markdown() {
	let html = super::render(
		"**Bold** and [link](https://example.com)\n\n<script>alert(1)</script><img src=x onerror=alert(1)>",
	);
	assert!(html.contains("<strong>Bold</strong>"));
	assert!(html.contains("rel=\"nofollow noopener noreferrer\""));
	assert!(!html.contains("<script"));
	assert!(!html.contains("onerror"));
}
