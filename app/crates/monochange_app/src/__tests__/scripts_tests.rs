use super::minified_editor;
use super::minified_public_chrome;
use super::minified_workspace;
use super::strip_inline_script;

#[test]
fn comments_and_indentation_do_not_reach_the_page() {
	let source =
		"/* About\n * this file. */\n(function () {\n\t// Why.\n\tgo(\"//host\");\n\n})();\n";

	assert_eq!(
		strip_inline_script(source),
		"(function () {\ngo(\"//host\");\n})();"
	);
}

#[test]
fn the_page_scripts_can_be_written_into_a_document() {
	for script in [
		super::THEME_INIT,
		minified_public_chrome(),
		minified_workspace(),
		minified_editor(),
	] {
		assert!(!script.trim().is_empty());
		// It would end the script element that holds it.
		assert!(!script.contains("</script"));
	}
}
