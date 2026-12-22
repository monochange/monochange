//! The two browser frontends and their server-side hydration contracts.
//!
//! One backend serves both browser entries. The leptos router intercepts
//! same-origin anchor clicks, so the composition dispatches each request to
//! the frontend that owns its path and renders that frontend's hydration
//! scripts, stylesheet, and route tree.
//!
//! leptos 0.9's `HydrationScripts` resolves entry file names and the split
//! manifest through process-global `OnceLock`s keyed to the first caller, so
//! one process cannot serve two output names through it. [`FrontendScripts`]
//! selects preloads and hydration timing per document. Editable pages keep
//! eager entry and lazy-route preloads; public pages wait for interaction
//! or idle and replay button clicks after their routes attach.

use std::collections::HashMap;
use std::path::PathBuf;

use leptos::WasmSplitManifest;
use leptos::prelude::*;
use leptos_router::location::RequestUrl;
use monochange_shared::routing::SPLIT_LOADER;
use monochange_shared::routing::SPLIT_MANIFEST;
use tracing::warn;

use crate::static_assets::AssetVersion;

/// One browser entry's bundle coordinates.
///
/// The pkg namespace and output name must match what the frontend's
/// `leptoskit.toml` build produces: the plugin places the client bundle in
/// `pkg/<namespace>/` and names it after the client lib crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frontend {
	/// The pkg directory, relative to the site root, holding this bundle.
	pub pkg_url: &'static str,
	/// The browser entry's file stem: the client lib crate's name.
	pub output_name: &'static str,
}

impl Frontend {
	/// The projects entry (product routes and feedback portals).
	pub const PROJECTS: Self = Self {
		pkg_url: monochange_shared::routing::PROJECTS_PKG_URL,
		output_name: monochange_shared::routing::PROJECTS_OUTPUT_NAME,
	};
	/// The website entry (landing, auth, docs, repositories dashboard).
	pub const WEBSITE: Self = Self {
		pkg_url: monochange_shared::routing::WEBSITE_PKG_URL,
		output_name: monochange_shared::routing::WEBSITE_OUTPUT_NAME,
	};

	/// The URL of this entry's hydration module.
	#[must_use]
	pub fn entry_js(&self) -> String {
		format!("/{}/{}.js", self.pkg_url, self.output_name)
	}

	/// The URL of this entry's wasm module.
	#[must_use]
	pub fn entry_wasm(&self) -> String {
		format!("/{}/{}_bg.wasm", self.pkg_url, self.output_name)
	}

	/// The stylesheet shared by both frontends.
	#[must_use]
	pub fn stylesheet(&self) -> String {
		monochange_shared::routing::WEBSITE_STYLESHEET.to_owned()
	}

	/// The site-root path of this frontend's split manifest.
	#[must_use]
	pub fn manifest_path(&self, site_root: &str) -> PathBuf {
		PathBuf::from(site_root)
			.join(self.pkg_url)
			.join(SPLIT_MANIFEST)
	}

	/// The frontend that owns the SSR request path.
	///
	/// Must run inside the leptos render owner: the request path comes from
	/// the `RequestUrl` context `leptos_axum` provides for every response,
	/// including the fallback error shell.
	#[must_use]
	pub fn current() -> Self {
		let path = request_path();

		if monochange_shared::routing::is_projects_path(&path) {
			Self::PROJECTS
		} else {
			Self::WEBSITE
		}
	}
}

/// The path of the request being rendered, or empty outside a request.
pub fn request_path() -> String {
	use_context::<RequestUrl>()
		.and_then(|request| request.parse().ok())
		.map_or_else(String::new, |url| url.path().to_owned())
}

/// The URL root in front of every `/pkg/…` path this document references.
///
/// The router provides the bundle's content version, which makes the assets
/// immutable for the browser. Without one (no built site) the plain paths
/// serve with revalidation.
fn asset_root() -> String {
	use_context::<Option<AssetVersion>>()
		.flatten()
		.map_or_else(String::new, |version| version.root())
}

/// The shared stylesheet link, first among the document's requests.
///
/// The stylesheet blocks the first paint, and the server answers one
/// connection's requests roughly in order. Behind several hundred kilobytes of
/// WASM it holds the page blank on a slow connection, so [`crate::app::shell`]
/// renders it before [`FrontendScripts`].
#[component]
pub(crate) fn FrontendStylesheet(
	/// The frontend whose stylesheet this document loads.
	frontend: Frontend,
) -> impl IntoView {
	let href = format!("{}{}", asset_root(), frontend.stylesheet());
	view! { <link id="leptos" rel="stylesheet" href=href /> }
}

/// The small loader waits for input on deferred hydrated documents and replays WASM controls.
const HYDRATION_SCRIPT: &str = include_str!("hydration.js");

/// Lightweight progressive enhancement for pure-SSR public routes (zero WASM).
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

/// Pre-minified inline hydration loader computed once per server process so
/// `hydration.js` stays readable for coverage tests while documents ship ~45%
/// fewer inline script bytes.
fn minified_hydration_loader() -> &'static str {
	static LOADER: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
		strip_inline_script(HYDRATION_SCRIPT)
			.trim_end_matches(';')
			.to_owned()
	});
	LOADER.as_str()
}

/// Pre-minified progressive enhancement script for pure-SSR public pages.
fn minified_public_chrome() -> &'static str {
	static SCRIPT: std::sync::LazyLock<String> =
		std::sync::LazyLock::new(|| strip_inline_script(PUBLIC_CHROME_SCRIPT));
	SCRIPT.as_str()
}

/// Whether `path` renders as a pure-SSR public document with zero WASM.
///
/// The public set comes from the generated file routes, so adding a page
/// updates the policy with its route instead of with a second URL list.
fn is_public_ssr(path: &str) -> bool {
	crate::typed_routes::is_deferred_public_path(path)
}

/// Whether a hydrated document waits for user interaction before fetching WASM.
///
/// Signed-out `/projects` renders its public landing page and defers
/// `monochange_projects_web` until interaction or idle.
fn defer_hydration(path: &str, signed_out: bool) -> bool {
	is_public_ssr(path) || (path == "/projects" && signed_out)
}

/// Parsed split manifests per frontend: `(pkg url prefix, preloads, loader)`.
type SplitManifest = (String, HashMap<String, Vec<String>>, String);

/// Reads one frontend's split manifest, reusing the parsed map whenever the
/// raw bytes on disk are unchanged so back-to-back same-size edits still reach
/// the very next render without paying repeated JSON parsing overhead.
fn read_manifest(frontend: &Frontend, site_root: &str) -> Option<SplitManifest> {
	static CACHE: std::sync::OnceLock<
		std::sync::RwLock<HashMap<PathBuf, (String, SplitManifest)>>,
	> = std::sync::OnceLock::new();
	let path = frontend.manifest_path(site_root);

	let raw = match std::fs::read_to_string(&path) {
		Ok(raw) => raw,
		Err(error) => {
			warn!("no split manifest at {}: {error}", path.display());
			return None;
		}
	};

	let cache = CACHE.get_or_init(|| std::sync::RwLock::new(HashMap::new()));
	if let Ok(guard) = cache.read()
		&& let Some((cached_raw, cached_manifest)) = guard.get(&path)
		&& cached_raw == &raw
	{
		return Some(cached_manifest.clone());
	}

	match serde_json::from_str::<HashMap<String, Vec<String>>>(&raw) {
		Ok(preloads) => {
			let parsed = (
				format!("/{}", frontend.pkg_url),
				preloads,
				SPLIT_LOADER.to_owned(),
			);
			if let Ok(mut guard) = cache.write() {
				guard.insert(path, (raw, parsed.clone()));
			}
			Some(parsed)
		}
		Err(error) => {
			warn!("invalid split manifest at {}: {error}", path.display());
			None
		}
	}
}

/// The hydration head for one frontend: entry preloads and the split-manifest
/// context the SSR stream reads for lazy-chunk preloads.
///
/// Public website routes (`/`, `/install`, `/pricing`, `/changelog`, `/login`,
/// `/book`, `/book/*`) ship pure SSR plus [`PUBLIC_CHROME_SCRIPT`] with zero
/// WASM preloads or hydration scripts.
///
/// Renders nothing on the client: hydration mounts the route tree over the
/// server document, and these tags belong to the server-rendered head only.
#[component]
#[allow(clippy::needless_pass_by_value)] // leptos components take props by value
pub fn FrontendScripts(
	/// The leptos options whose `site_root` holds the built site.
	options: LeptosOptions,
	/// The frontend whose bundle this document loads.
	frontend: Frontend,
) -> impl IntoView {
	let path = use_context::<RequestUrl>()
		.and_then(|request| request.parse().ok())
		.map_or_else(String::new, |url| url.path().to_owned());

	if is_public_ssr(&path) {
		let chrome = minified_public_chrome();
		return view! {
			<link rel="preload" href="/fonts/bricolage-800.woff2" r#as="font" r#type="font/woff2" crossorigin="anonymous" />
			<link rel="preload" href="/fonts/hanken-400.woff2" r#as="font" r#type="font/woff2" crossorigin="anonymous" />
			<link rel="preload" href="/fonts/hanken-700.woff2" r#as="font" r#type="font/woff2" crossorigin="anonymous" />
			<script data-public-ssr="true" inner_html=chrome></script>
		}
		.into_any();
	}

	let root = asset_root();
	let entry_js = format!("{root}{}", frontend.entry_js());
	let entry_wasm = format!("{root}{}", frontend.entry_wasm());
	let signed_out = use_context::<axum::http::request::Parts>()
		.and_then(|parts| {
			parts
				.extensions
				.get::<monochange_app_api::sessions::Principal>()
				.cloned()
		})
		.is_some_and(|principal| {
			matches!(
				principal,
				monochange_app_api::sessions::Principal::Anonymous
					| monochange_app_api::sessions::Principal::Stale
			)
		});
	let defer = defer_hydration(&path, signed_out);

	if let Some((pkg_url, preloads, split_loader)) = (!defer)
		.then(|| read_manifest(&frontend, &options.site_root))
		.flatten()
	{
		provide_context(WasmSplitManifest(
			leptos::reactive::owner::ArcStoredValue::new((
				format!("{root}{pkg_url}"),
				preloads,
				split_loader,
			)),
		));
	}

	// The server selects the policy; the loader never guesses from browser URLs.
	let loader = minified_hydration_loader();
	let script = format!(
		"{loader}({:?}, {:?}, {:?}, {:?}, {});",
		root,
		frontend.pkg_url,
		frontend.output_name,
		format!("{}_bg", frontend.output_name),
		defer,
	);

	view! {
		<link rel="preload" href="/fonts/bricolage-800.woff2" r#as="font" r#type="font/woff2" crossorigin="anonymous" />
		<link rel="preload" href="/fonts/hanken-400.woff2" r#as="font" r#type="font/woff2" crossorigin="anonymous" />
		<link rel="preload" href="/fonts/hanken-700.woff2" r#as="font" r#type="font/woff2" crossorigin="anonymous" />
		{(!defer).then(|| view! {
			<link rel="modulepreload" href=entry_js />
			<link rel="preload" href=entry_wasm r#as="fetch" r#type="application/wasm" crossorigin="anonymous" fetchpriority="low" />
		})}
		<script r#type=(!defer).then_some("module") data-deferred-hydration=defer.to_string()>{script}</script>
	}
	.into_any()
}

#[cfg(test)]
#[path = "__tests__/frontend_tests.rs"]
mod tests;
