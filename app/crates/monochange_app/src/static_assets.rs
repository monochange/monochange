//! In-memory static asset serving with precompressed `.br`/`.gz` negotiation,
//! strong `ETag` + `If-Modified-Since` 304 revalidation, and per-prefix
//! `Cache-Control` policies.
//!
//! Serving `site_root` files directly from `Bytes` eliminates per-request disk
//! I/O and avoids two-write streaming responses that trigger 40 ms TCP Delayed
//! ACK stalls on loopback and proxy keep-alive connections.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use axum::body::Body;
use axum::extract::Request;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::Method;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use bytes::Bytes;
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::Digest;
use sha2::Sha256;

/// Preloaded static asset with optional precompressed brotli and gzip payloads.
struct StaticAsset {
	raw: Bytes,
	br: Option<Bytes>,
	gz: Option<Bytes>,
	content_type: HeaderValue,
	cache_control: HeaderValue,
	etag_raw: HeaderValue,
	etag_br: HeaderValue,
	etag_gz: HeaderValue,
	last_modified: Option<HeaderValue>,
	modified_secs: Option<u64>,
}

/// URL prefix of versioned bundle assets: `/assets/<version>/pkg/…`.
const VERSIONED_PREFIX: &str = "/assets/";

/// A file whose URL names its content never changes, so browsers keep it for
/// a year without asking again.
const IMMUTABLE: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");

/// The content version of everything under `/pkg/`.
///
/// Documents reference the bundle through [`AssetVersion::root`], so a repeat
/// visit loads the stylesheet, JavaScript, and WASM from the browser cache
/// without a revalidation round trip. The version sits in the path rather than
/// a query string because the split loader resolves its chunks and the entry
/// module relative to its own URL: one versioned entry URL versions them all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AssetVersion(Arc<str>);

impl AssetVersion {
	/// The URL root to put in front of a `/pkg/…` path.
	#[must_use]
	pub(crate) fn root(&self) -> String {
		format!("{VERSIONED_PREFIX}{}", self.0)
	}
}

/// Immutable in-memory snapshot of `site_root` static files for one router.
#[derive(Default)]
pub struct StaticAssets {
	assets: HashMap<String, StaticAsset>,
	version: Option<AssetVersion>,
}

impl StaticAssets {
	/// Walk `site_root` and load every public file plus any precompressed
	/// `.br`/`.gz` siblings into memory, reading and hashing files in parallel.
	#[must_use]
	pub fn load(site_root: &Path) -> Self {
		if !site_root.is_dir() {
			return Self::default();
		}

		let mut candidates = Vec::new();
		collect_files(site_root, site_root, &mut candidates);

		let worker_count = std::thread::available_parallelism()
			.map_or(1, std::num::NonZeroUsize::get)
			.min(candidates.len().max(1));

		let loaded: Vec<(String, StaticAsset)> = if worker_count <= 1 {
			candidates.iter().filter_map(load_asset_file).collect()
		} else {
			let chunk_size = candidates.len().div_ceil(worker_count);
			std::thread::scope(|scope| {
				let handles: Vec<_> = candidates
					.chunks(chunk_size)
					.map(|chunk| {
						scope.spawn(move || {
							chunk.iter().filter_map(load_asset_file).collect::<Vec<_>>()
						})
					})
					.collect();

				let mut combined = Vec::with_capacity(candidates.len());
				for handle in handles {
					if let Ok(chunk_assets) = handle.join() {
						combined.extend(chunk_assets);
					}
				}
				combined
			})
		};

		let mut assets = HashMap::with_capacity(loaded.len());
		for (url_path, asset) in loaded {
			assets.insert(url_path, asset);
		}
		let version = bundle_version(&assets);
		Self { assets, version }
	}

	/// The content version of the bundle, or `None` when the site root holds no
	/// `/pkg/` files.
	#[must_use]
	pub(crate) fn version(&self) -> Option<AssetVersion> {
		self.version.clone()
	}

	/// The asset `path` names and the `Cache-Control` it is served with.
	///
	/// A versioned URL from another release still answers with this release's
	/// file, but only the current version may be cached without revalidation.
	fn resolve(&self, path: &str) -> Option<(&StaticAsset, HeaderValue)> {
		if let Some(versioned) = path.strip_prefix(VERSIONED_PREFIX) {
			let (version, _) = versioned.split_once('/')?;
			let file = &versioned[version.len()..];
			let asset = self
				.assets
				.get(file)
				.filter(|_| file.starts_with("/pkg/"))?;
			let is_current = self
				.version
				.as_ref()
				.is_some_and(|current| *current.0 == *version);
			let cache_control = if is_current {
				IMMUTABLE
			} else {
				asset.cache_control.clone()
			};

			return Some((asset, cache_control));
		}

		self.assets
			.get(path)
			.map(|asset| (asset, asset.cache_control.clone()))
	}

	/// Number of preloaded public files.
	#[must_use]
	pub fn len(&self) -> usize {
		self.assets.len()
	}

	/// Whether no static files were loaded.
	#[must_use]
	pub fn is_empty(&self) -> bool {
		self.assets.is_empty()
	}

	/// Outermost Axum middleware that answers matching `GET`/`HEAD` requests
	/// directly from memory without entering rate-limiting or session stacks.
	pub async fn middleware(
		State(assets): State<Arc<Self>>,
		request: Request,
		next: Next,
	) -> Response {
		let method = request.method();
		if *method != Method::GET && *method != Method::HEAD {
			return next.run(request).await;
		}

		let Some((asset, cache_control)) = assets.resolve(request.uri().path()) else {
			return next.run(request).await;
		};

		let headers = request.headers();
		let has_compressed = asset.br.is_some() || asset.gz.is_some();

		let (payload, encoding, etag) = if let Some(br) = asset
			.br
			.as_ref()
			.filter(|_| accepts_encoding(headers, "br"))
		{
			(br, Some("br"), &asset.etag_br)
		} else if let Some(gz) = asset
			.gz
			.as_ref()
			.filter(|_| accepts_encoding(headers, "gzip"))
		{
			(gz, Some("gzip"), &asset.etag_gz)
		} else {
			(&asset.raw, None, &asset.etag_raw)
		};

		if is_not_modified(headers, etag, asset.modified_secs) {
			let mut response = Response::new(Body::empty());
			*response.status_mut() = StatusCode::NOT_MODIFIED;
			let resp_headers = response.headers_mut();
			resp_headers.insert(header::ETAG, etag.clone());
			resp_headers.insert(header::CACHE_CONTROL, cache_control);
			if let Some(last_modified) = &asset.last_modified {
				resp_headers.insert(header::LAST_MODIFIED, last_modified.clone());
			}
			if has_compressed {
				resp_headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
			}
			return response;
		}

		let body = if *method == Method::HEAD {
			Body::empty()
		} else {
			Body::from(payload.clone())
		};
		let mut response = Response::new(body);
		let resp_headers = response.headers_mut();
		resp_headers.insert(header::CONTENT_TYPE, asset.content_type.clone());
		resp_headers.insert(header::CONTENT_LENGTH, HeaderValue::from(payload.len()));
		resp_headers.insert(header::ETAG, etag.clone());
		resp_headers.insert(header::CACHE_CONTROL, cache_control);
		if let Some(last_modified) = &asset.last_modified {
			resp_headers.insert(header::LAST_MODIFIED, last_modified.clone());
		}
		if let Some(encoding) = encoding {
			resp_headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(encoding));
		}
		if has_compressed {
			resp_headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
		}
		response
	}
}

/// Hash every `/pkg/` path with its content hash, in path order.
fn bundle_version(assets: &HashMap<String, StaticAsset>) -> Option<AssetVersion> {
	let mut bundle: Vec<_> = assets
		.iter()
		.filter(|(path, _)| path.starts_with("/pkg/"))
		.collect();

	if bundle.is_empty() {
		return None;
	}

	bundle.sort_unstable_by_key(|(path, _)| *path);

	let mut hasher = Sha256::new();
	for (path, asset) in bundle {
		hasher.update(path.as_bytes());
		hasher.update(asset.etag_raw.as_bytes());
	}

	let digest = hasher.finalize();
	Some(AssetVersion(hex::encode(&digest[..8]).into()))
}

struct AssetCandidate {
	path: PathBuf,
	url_path: String,
	modified: Option<SystemTime>,
}

fn collect_files(root: &Path, current: &Path, out: &mut Vec<AssetCandidate>) {
	let Ok(entries) = std::fs::read_dir(current) else {
		return;
	};

	for entry in entries.flatten() {
		let file_name = entry.file_name();
		let Some(name_str) = file_name.to_str() else {
			continue;
		};
		// Skip dotfiles and hidden metadata directories.
		if name_str.starts_with('.') {
			continue;
		}

		let path = entry.path();
		let Ok(file_type) = entry.file_type() else {
			continue;
		};

		if file_type.is_dir() {
			collect_files(root, &path, out);
			continue;
		}

		if !file_type.is_file() {
			continue;
		}

		let ext = path.extension().and_then(|value| value.to_str());
		if matches!(ext, Some("gz" | "br")) {
			continue;
		}

		let Ok(relative) = path.strip_prefix(root) else {
			continue;
		};
		let url_path = format!(
			"/{}",
			relative
				.components()
				.filter_map(|component| component.as_os_str().to_str())
				.collect::<Vec<_>>()
				.join("/")
		);
		let modified = entry.metadata().ok().and_then(|meta| meta.modified().ok());
		out.push(AssetCandidate {
			path,
			url_path,
			modified,
		});
	}
}

fn load_asset_file(candidate: &AssetCandidate) -> Option<(String, StaticAsset)> {
	let ext = candidate.path.extension().and_then(|value| value.to_str());
	let raw_vec = std::fs::read(&candidate.path).ok()?;
	let raw = Bytes::from(raw_vec);

	let br = read_precompressed_sibling(&candidate.path, "br", raw.len());
	let mut gz = read_precompressed_sibling(&candidate.path, "gz", raw.len());
	if gz.is_none() && raw.len() >= 256 && is_compressible_extension(ext) {
		gz = gzip_compress(&raw).filter(|compressed| compressed.len() < raw.len());
	}

	let hash = sha256_etag_prefix(&raw);
	let etag_raw = HeaderValue::from_str(&format!("\"{hash}\"")).ok()?;
	let etag_br = HeaderValue::from_str(&format!("\"{hash}-br\"")).ok()?;
	let etag_gz = HeaderValue::from_str(&format!("\"{hash}-gz\"")).ok()?;

	let modified_secs = candidate.modified.and_then(|time| {
		time.duration_since(UNIX_EPOCH)
			.ok()
			.map(|duration| duration.as_secs())
	});
	let last_modified = candidate
		.modified
		.map(httpdate::fmt_http_date)
		.and_then(|formatted| HeaderValue::from_str(&formatted).ok());

	Some((
		candidate.url_path.clone(),
		StaticAsset {
			raw,
			br,
			gz,
			content_type: HeaderValue::from_static(content_type_for_extension(ext)),
			cache_control: HeaderValue::from_static(cache_control_for_path(&candidate.url_path)),
			etag_raw,
			etag_br,
			etag_gz,
			last_modified,
			modified_secs,
		},
	))
}

fn read_precompressed_sibling(path: &Path, suffix: &str, raw_len: usize) -> Option<Bytes> {
	let mut sibling = path.as_os_str().to_os_string();
	sibling.push(".");
	sibling.push(suffix);
	let data = std::fs::read(Path::new(&sibling)).ok()?;
	(data.len() < raw_len).then(|| Bytes::from(data))
}

fn is_compressible_extension(ext: Option<&str>) -> bool {
	matches!(
		ext,
		Some(
			"wasm"
				| "js" | "mjs"
				| "css" | "svg"
				| "json" | "webmanifest"
				| "html" | "txt"
				| "xml" | "ico"
		)
	)
}

fn content_type_for_extension(ext: Option<&str>) -> &'static str {
	match ext {
		Some("wasm") => "application/wasm",
		Some("js" | "mjs") => "text/javascript; charset=utf-8",
		Some("css") => "text/css; charset=utf-8",
		Some("woff2") => "font/woff2",
		Some("woff") => "font/woff",
		Some("svg") => "image/svg+xml",
		Some("png") => "image/png",
		Some("ico") => "image/x-icon",
		Some("webp") => "image/webp",
		Some("jpg" | "jpeg") => "image/jpeg",
		Some("json") => "application/json",
		Some("zip") => "application/zip",
		Some("webmanifest") => "application/manifest+json",
		Some("html") => "text/html; charset=utf-8",
		Some("txt") => "text/plain; charset=utf-8",
		Some("xml") => "application/xml",
		_ => "application/octet-stream",
	}
}

fn cache_control_for_path(path: &str) -> &'static str {
	if path.starts_with("/pkg/") {
		"public, max-age=0, must-revalidate"
	} else if path.starts_with("/fonts/") {
		"public, max-age=31536000, immutable"
	} else if path.starts_with("/branding/")
		|| path.starts_with("/icons/")
		|| matches!(
			path,
			"/favicon.ico"
				| "/favicon.svg"
				| "/apple-touch-icon.png"
				| "/icon-192.png"
				| "/icon-512.png"
		) {
		"public, max-age=2592000, stale-while-revalidate=86400"
	} else {
		"public, max-age=300, stale-while-revalidate=3600"
	}
}

/// First 16 bytes of SHA-256 encoded as 32 lowercase hex characters.
pub(crate) fn sha256_etag_prefix(data: &[u8]) -> String {
	let digest = Sha256::digest(data);
	hex::encode(&digest[..16])
}

/// Maximum-ratio gzip compression into an immutable `Bytes` buffer.
pub(crate) fn gzip_compress(data: &[u8]) -> Option<Bytes> {
	let mut encoder = GzEncoder::new(Vec::with_capacity(data.len() / 2), Compression::best());
	encoder.write_all(data).ok()?;
	encoder.finish().ok().map(Bytes::from)
}

/// Returns `true` when `Accept-Encoding` explicitly allows `token` with `q > 0`.
pub(crate) fn accepts_encoding(headers: &HeaderMap, token: &str) -> bool {
	for header_value in headers.get_all(header::ACCEPT_ENCODING) {
		let Ok(value) = header_value.to_str() else {
			continue;
		};
		for item in value.split(',') {
			let mut parts = item.split(';');
			let Some(name) = parts.next().map(str::trim) else {
				continue;
			};
			if !name.eq_ignore_ascii_case(token) {
				continue;
			}
			let q = parts
				.find_map(|param| {
					let (key, val) = param.split_once('=')?;
					key.trim()
						.eq_ignore_ascii_case("q")
						.then(|| val.trim().parse::<f32>().ok())
						.flatten()
				})
				.unwrap_or(1.0);
			if q > 0.0 {
				return true;
			}
		}
	}
	false
}

/// RFC 9110 §13.1.2 weak comparison for `If-None-Match`.
pub(crate) fn etag_matches(headers: &HeaderMap, current_etag: &str) -> bool {
	let current = strip_weak_prefix(current_etag.trim());
	for header_value in headers.get_all(header::IF_NONE_MATCH) {
		let Ok(value) = header_value.to_str() else {
			continue;
		};
		for candidate in value.split(',') {
			let candidate = candidate.trim();
			if candidate == "*" || strip_weak_prefix(candidate) == current {
				return true;
			}
		}
	}
	false
}

fn strip_weak_prefix(etag: &str) -> &str {
	etag.strip_prefix("W/").unwrap_or(etag)
}

fn is_not_modified(headers: &HeaderMap, etag: &HeaderValue, modified_secs: Option<u64>) -> bool {
	if headers.contains_key(header::IF_NONE_MATCH) {
		return etag
			.to_str()
			.is_ok_and(|value| etag_matches(headers, value));
	}

	if let Some(mod_secs) = modified_secs
		&& let Some(ims_str) = headers
			.get(header::IF_MODIFIED_SINCE)
			.and_then(|value| value.to_str().ok())
		&& let Ok(ims_time) = httpdate::parse_http_date(ims_str)
		&& let Ok(ims_secs) = ims_time
			.duration_since(UNIX_EPOCH)
			.map(|duration| duration.as_secs())
	{
		return mod_secs <= ims_secs;
	}

	false
}

#[cfg(test)]
#[path = "__tests__/static_assets_tests.rs"]
mod tests;
