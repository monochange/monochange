pub fn normalize_tag(input: &str) -> String {
	input.trim().to_ascii_lowercase()
}

#[cfg(target_os = "ios")]
pub fn platform_storage_dir() -> &'static str {
	"Library/Application Support"
}

#[cfg(not(target_os = "ios"))]
pub fn platform_storage_dir() -> &'static str {
	".local/share"
}
