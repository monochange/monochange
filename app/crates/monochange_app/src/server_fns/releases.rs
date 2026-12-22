//! Website-owned presentation of monochange's structured release notes.

use leptos::server;
pub use monochange_shared::WebsiteEntry;
pub use monochange_shared::WebsiteRelease;
pub use monochange_shared::WebsiteSection;

/// Load the release artifacts shipped with this application image. The error is
/// the message a visitor can see; the log says what went wrong.
#[cfg(not(target_arch = "wasm32"))]
pub async fn website_releases() -> Result<Vec<WebsiteRelease>, &'static str> {
	let site = std::env::var_os("LEPTOS_SITE_ROOT").map_or_else(
		|| std::path::PathBuf::from("target/site"),
		std::path::PathBuf::from,
	);
	load_releases(&site.join("releases"))
		.await
		.map_err(|error| {
			tracing::error!(%error, "website release notes could not be loaded");
			"Release notes are unavailable right now."
		})
}

/// The release artifacts shipped with this application image.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "releases")
)]
#[server(endpoint = "get_website_releases")]
pub async fn get_website_releases() -> Result<Vec<WebsiteRelease>, server_fn::ServerFnError> {
	website_releases()
		.await
		.map_err(server_fn::ServerFnError::new)
}

#[cfg(not(target_arch = "wasm32"))]
type ReleaseFingerprint = Vec<(std::ffi::OsString, u64, Option<std::time::SystemTime>)>;

#[cfg(not(target_arch = "wasm32"))]
type ReleasesCache =
	std::collections::HashMap<std::path::PathBuf, (ReleaseFingerprint, Vec<WebsiteRelease>)>;

/// Read only version-named JSON documents, newest stable version first.
///
/// Results are cached in memory per directory and invalidated automatically
/// whenever any `.json` file is added, removed, resized, or modified.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn load_releases(
	directory: &std::path::Path,
) -> Result<Vec<WebsiteRelease>, Box<dyn std::error::Error + Send + Sync>> {
	static CACHE: std::sync::OnceLock<std::sync::RwLock<ReleasesCache>> =
		std::sync::OnceLock::new();

	let mut entries = match tokio::fs::read_dir(directory).await {
		Ok(entries) => entries,

		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
		Err(error) => return Err(error.into()),
	};

	let mut files = Vec::new();
	let mut fingerprint: ReleaseFingerprint = Vec::new();

	while let Some(entry) = entries.next_entry().await? {
		let path = entry.path();

		if path.extension().and_then(|value| value.to_str()) != Some("json") {
			continue;
		}

		let metadata = entry.metadata().await?;
		fingerprint.push((entry.file_name(), metadata.len(), metadata.modified().ok()));
		files.push(path);
	}

	fingerprint.sort_by(|left, right| left.0.cmp(&right.0));
	let cache = CACHE.get_or_init(|| std::sync::RwLock::new(ReleasesCache::new()));
	if let Ok(guard) = cache.read()
		&& let Some((cached_fp, cached_releases)) = guard.get(directory)
		&& cached_fp == &fingerprint
	{
		return Ok(cached_releases.clone());
	}

	let mut releases = Vec::with_capacity(files.len());
	for path in files {
		let version = semver::Version::parse(
			path.file_stem()
				.and_then(|value| value.to_str())
				.ok_or("invalid release filename")?,
		)?;
		let text = tokio::fs::read_to_string(&path).await?;
		let notes: monochange_core::ReleaseNotesDocument<monochange_core::ReleaseNotesEntry> =
			serde_json::from_str(&text)?;

		if notes.title != version.to_string() || !version.pre.is_empty() {
			return Err("release notes must match their stable version filename".into());
		}

		if notes
			.sections
			.iter()
			.flat_map(|section| &section.entries)
			.any(|entry| entry.stream != "website")
		{
			return Err("website release notes contain another audience stream".into());
		}
		releases.push((version, present_release(notes)));
	}

	releases.sort_by(|(left, _), (right, _)| right.cmp(left));
	let result: Vec<WebsiteRelease> = releases.into_iter().map(|(_, release)| release).collect();

	if let Ok(mut guard) = cache.write() {
		guard.insert(directory.to_path_buf(), (fingerprint, result.clone()));
	}

	Ok(result)
}

#[cfg(not(target_arch = "wasm32"))]
fn present_release(
	notes: monochange_core::ReleaseNotesDocument<monochange_core::ReleaseNotesEntry>,
) -> WebsiteRelease {
	WebsiteRelease {
		version: notes.title,
		summary: notes.summary,
		sections: notes
			.sections
			.into_iter()
			.map(|section| {
				WebsiteSection {
					title: section.title,
					entries: section
						.entries
						.into_iter()
						.map(|entry| {
							let mut html = String::new();
							pulldown_cmark::html::push_html(
								&mut html,
								pulldown_cmark::Parser::new(
									entry.details_markdown.as_deref().unwrap_or_default(),
								),
							);
							WebsiteEntry {
								summary: entry.summary,
								details_html: ammonia::clean(&html),
							}
						})
						.collect(),
				}
			})
			.collect(),
	}
}

#[cfg(test)]
#[path = "__tests__/releases_tests.rs"]
mod tests;
