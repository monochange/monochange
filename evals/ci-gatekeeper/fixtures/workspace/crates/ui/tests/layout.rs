#[test]
fn renders_normalized_label() {
	assert_eq!(ui::render_label(" Hello "), "[hello]");
}
