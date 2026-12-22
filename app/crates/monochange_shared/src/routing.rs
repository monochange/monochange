//! Which browser entry owns a path, and when a link must leave it.
//!
//! One origin serves the website's plain HTML pages (landing, auth, docs, the
//! dashboard) and the projects browser entry (`/projects`, `/p` feedback
//! portals). The leptos router intercepts same-origin anchor clicks for
//! client-side navigation, so a link that leaves the projects entry must be a
//! real document navigation — otherwise the loaded bundle would render a 404
//! fallback instead of the page.

/// The pkg directory, under the site root, holding the website entry's bundle.
///
/// The leptoskit build pipeline places each frontend's pkg output under its
/// namespace (`[[plugins]]` options in `app/leptoskit.toml` and
/// `app/projects/leptoskit.toml`); these constants mirror that layout for the
/// server-side hydration scripts and the static-file handler.
pub const WEBSITE_PKG_URL: &str = "pkg/site";
/// The pkg directory holding the projects entry's bundle.
pub const PROJECTS_PKG_URL: &str = "pkg/projects";

/// The website browser entry's file stem, matching the client lib name the
/// website `leptoskit.toml` selects.
pub const WEBSITE_OUTPUT_NAME: &str = "monochange_app";
/// The projects browser entry's file stem, matching the client lib name the
/// projects `leptoskit.toml` selects (the dedicated
/// `monochange_projects_web` entry crate).
pub const PROJECTS_OUTPUT_NAME: &str = "monochange_projects_web";

/// The website entry's stylesheet URL.
pub const WEBSITE_STYLESHEET: &str = "/pkg/site/monochange_app.css";
/// The projects entry shares the website stylesheet.
pub const PROJECTS_STYLESHEET: &str = WEBSITE_STYLESHEET;

/// The website entry's hydration module URL.
pub const WEBSITE_ENTRY_JS: &str = "/pkg/site/monochange_app.js";
/// The website entry's wasm module URL.
pub const WEBSITE_ENTRY_WASM: &str = "/pkg/site/monochange_app_bg.wasm";
/// The projects entry's hydration module URL.
pub const PROJECTS_ENTRY_JS: &str = "/pkg/projects/monochange_projects_web.js";
/// The projects entry's wasm module URL.
pub const PROJECTS_ENTRY_WASM: &str = "/pkg/projects/monochange_projects_web_bg.wasm";

/// The wasm-split loader file name. The name is fixed: leptos'
/// `HydrationScripts` and the leptoskit build pipeline both look for it.
pub const SPLIT_LOADER: &str = "__wasm_split.______________________.js";
/// The wasm-split manifest file name each frontend's pkg namespace holds.
pub const SPLIT_MANIFEST: &str = "__wasm_split_manifest.json";

/// Whether the projects browser entry owns `path`.
///
/// Both callers must pass a pathname (no origin, query allowed but ignored):
/// SSR reads it from the request, the browser from `window.location`. The
/// projects surface is prefix-based, so this must stay in sync with the
/// routes its router declares.
#[must_use]
pub fn is_projects_path(path: &str) -> bool {
	let path = path.split(['?', '#']).next().unwrap_or(path);
	path == "/projects" || path.starts_with("/projects/") || path == "/p" || path.starts_with("/p/")
}

/// The anchor `target` that forces a document navigation unless one of the
/// projects entry's pages links to another, or `None` for such a link.
///
/// Every other page is plain HTML that no client router can render.
/// `target="_self"` is the browser default, so the attribute changes nothing
/// except that the leptos router skips anchors with an explicit target. It
/// never intercepts cross-origin hrefs, so they return `None`.
#[must_use]
pub fn cross_surface_target(current: &str, href: &str) -> Option<&'static str> {
	let href = href.split(['?', '#']).next().unwrap_or(href);

	if !href.starts_with('/') {
		return None;
	}

	(!is_projects_path(current) || !is_projects_path(href)).then_some("_self")
}

/// Encode a single query-string value using WHATWG `application/x-www-form-urlencoded`
/// percent-encoding without pulling the `url`/`idna`/`icu` Unicode tables into WASM.
#[must_use]
pub fn form_urlencoded_component(input: &str) -> String {
	fn hex_digit(nibble: u8) -> char {
		if nibble < 10 {
			char::from(b'0' + nibble)
		} else {
			char::from(b'A' + (nibble - 10))
		}
	}

	let mut out = String::with_capacity(input.len());

	for byte in input.bytes() {
		match byte {
			b' ' => out.push('+'),
			b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
				out.push(char::from(byte));
			}
			other => {
				out.push('%');
				out.push(hex_digit(other >> 4));
				out.push(hex_digit(other & 0x0f));
			}
		}
	}

	out
}

#[cfg(test)]
#[path = "__tests__/routing_tests.rs"]
mod tests;
