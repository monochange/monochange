pub fn render_homepage() -> String {
	velocity_core::format_release_banner(env!("CARGO_PKG_VERSION"))
}
