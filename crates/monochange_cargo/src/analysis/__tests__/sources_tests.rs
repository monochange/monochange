use super::*;

fn source(path: &str, contents: &str) -> PackageSnapshotFile {
	PackageSnapshotFile {
		path: path.into(),
		contents: contents.into(),
	}
}

fn references(contents: &str) -> Arc<SourceReferences> {
	SourceCache::default()
		.references(&source("src/lib.rs", contents))
		.unwrap_or_else(|| panic!("source should parse"))
}

#[test]
fn symbols_are_parsed_once_per_path_and_contents() {
	let cache = SourceCache::default();
	let file = source("src/api.rs", "pub fn open() {}");
	let first = cache
		.symbols(&file)
		.unwrap_or_else(|error| panic!("source should parse: {error}"));
	let second = cache
		.symbols(&file)
		.unwrap_or_else(|error| panic!("source should parse: {error}"));

	assert!(
		first
			.iter()
			.zip(&second)
			.all(|(left, right)| Arc::ptr_eq(left, right))
	);
	assert_eq!(first.len(), 1);
}

#[test]
fn edited_and_moved_files_do_not_share_cached_symbols() {
	let cache = SourceCache::default();
	let item_paths = |path, contents| {
		cache
			.symbols(&source(path, contents))
			.unwrap_or_else(|error| panic!("source should parse: {error}"))
			.iter()
			.map(|symbol| symbol.item_path.clone())
			.collect::<Vec<_>>()
	};

	assert_eq!(item_paths("src/api.rs", "pub fn open() {}"), ["api::open"]);
	assert_eq!(
		item_paths("src/api.rs", "pub fn close() {}"),
		["api::close"]
	);
	assert_eq!(item_paths("src/web.rs", "pub fn open() {}"), ["web::open"]);
}

#[test]
fn unparsable_files_report_the_same_error_every_time() {
	let cache = SourceCache::default();
	let file = source("src/api.rs", "pub fn");
	let error = cache.symbols(&file).expect_err("source should not parse");

	assert!(error.starts_with("failed to parse src/api.rs: "), "{error}");
	assert_eq!(cache.symbols(&file), Err(error));
	assert!(cache.references(&file).is_none());
}

#[test]
fn only_private_out_of_line_modules_are_listed_apart() {
	let references = references(
		"mod hidden; #[cfg(unix)] mod unix; pub mod open; mod inline {} #[path = \"x.rs\"] mod moved;",
	);
	let names = references
		.private_modules
		.iter()
		.map(|module| module.name.as_str())
		.collect::<Vec<_>>();

	assert_eq!(names, ["hidden", "unix"]);
	assert!(!references.mentions.contain("hidden"));
	assert!(references.mention("hidden"));
	assert!(references.mentions.contain("open"));
	assert!(references.mentions.contain("inline"));
	assert!(references.mentions.contain("x"));
}

#[test]
fn function_bodies_do_not_expose_a_module_but_item_macros_can() {
	let body = references("fn run() { hidden::call(); }");
	let item_macro = references("export_modules!();");

	assert!(!body.mention("hidden"));
	assert!(item_macro.mention("hidden"));
}
