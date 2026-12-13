//! Extracts the stamped website version from `projects/leptoskit.toml` at
//! compile time so the WASM bundle does not embed the full TOML file.

use std::fs;
use std::path::PathBuf;

fn main() {
	let manifest_dir = PathBuf::from(
		std::env::var_os("CARGO_MANIFEST_DIR")
			.unwrap_or_else(|| panic!("CARGO_MANIFEST_DIR must be set")),
	);
	let toml_path = manifest_dir.join("../../projects/leptoskit.toml");
	println!("cargo:rerun-if-changed={}", toml_path.display());

	let fallback = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
	let version = fs::read_to_string(&toml_path)
		.ok()
		.and_then(|contents| {
			contents.lines().find_map(|line| {
				line.strip_prefix("version = \"")?
					.strip_suffix('"')
					.map(str::to_owned)
			})
		})
		.unwrap_or(fallback);

	println!("cargo:rustc-env=MONOCHANGE_WEBSITE_VERSION={version}");
}
