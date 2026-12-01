pub fn render_label(raw: &str) -> String {
	format!("[{}]", core::normalize_tag(raw))
}
