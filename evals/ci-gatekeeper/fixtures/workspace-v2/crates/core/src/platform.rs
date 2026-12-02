pub fn platform_label() -> &'static str {
	#[cfg(target_os = "macos")]
	{
		return "macos";
	}
	#[cfg(not(target_os = "macos"))]
	{
		"other"
	}
}
