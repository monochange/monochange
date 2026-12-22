//! The inline scripts that the pages in `site` add to their documents.
//!
//! Each is a readable source file next to this module. Comments and
//! indentation are removed once per server process.

/// Restores a saved colour theme.
///
/// It runs before CSS paints, so a saved dark preference does not flash the
/// server's light theme. A fixed script can be allowed by its SHA-256 CSP hash.
pub(crate) const THEME_INIT: &str = include_str!("theme-init.js");

/// Lightweight progressive enhancement for every page.
const PUBLIC_CHROME_SCRIPT: &str = include_str!("public-chrome.js");

fn strip_inline_script(source: &str) -> String {
	let mut source = source;
	if let Some(rest) = source.trim_start().strip_prefix("/*")
		&& let Some((_, after)) = rest.split_once("*/")
	{
		source = after;
	}
	source
		.lines()
		.map(str::trim)
		.filter(|line| !line.is_empty() && !line.starts_with("//"))
		.collect::<Vec<_>>()
		.join("\n")
}

/// [`PUBLIC_CHROME_SCRIPT`], minified once.
pub(crate) fn minified_public_chrome() -> &'static str {
	static SCRIPT: std::sync::LazyLock<String> =
		std::sync::LazyLock::new(|| strip_inline_script(PUBLIC_CHROME_SCRIPT));
	SCRIPT.as_str()
}

/// Submits forms and filters lists in place on the workspace pages in `site`.
const WORKSPACE_SCRIPT: &str = include_str!("workspace.js");

/// [`WORKSPACE_SCRIPT`], minified once.
pub(crate) fn minified_workspace() -> &'static str {
	static SCRIPT: std::sync::LazyLock<String> =
		std::sync::LazyLock::new(|| strip_inline_script(WORKSPACE_SCRIPT));
	SCRIPT.as_str()
}

/// Formats and previews a draft on a feedback portal.
const EDITOR_SCRIPT: &str = include_str!("editor.js");

/// [`EDITOR_SCRIPT`], minified once.
pub(crate) fn minified_editor() -> &'static str {
	static SCRIPT: std::sync::LazyLock<String> =
		std::sync::LazyLock::new(|| strip_inline_script(EDITOR_SCRIPT));
	SCRIPT.as_str()
}

#[cfg(test)]
#[path = "__tests__/scripts_tests.rs"]
mod tests;
