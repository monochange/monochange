#[test]
fn parses_trimmed_token() {
	assert_eq!(core::parser::parse_token(" ok "), "ok");
}
