use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;

/// Minimal subscriber that records `message` fields of WARN events so tests can
/// observe user-facing warnings without extra dependencies.
#[derive(Clone, Default)]
struct CapturedWarnings(Arc<Mutex<Vec<String>>>);

impl tracing::Subscriber for CapturedWarnings {
	fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
		metadata.level() == &tracing::Level::WARN
	}

	fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
		tracing::span::Id::from_u64(1)
	}

	fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

	fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

	fn event(&self, event: &tracing::Event<'_>) {
		let mut visitor = MessageVisitor(Vec::new());
		event.record(&mut visitor);
		let mut messages = self
			.0
			.lock()
			.unwrap_or_else(|error| panic!("lock captured warnings: {error}"));
		messages.extend(visitor.0);
	}

	fn enter(&self, _span: &tracing::span::Id) {}

	fn exit(&self, _span: &tracing::span::Id) {}
}

struct MessageVisitor(Vec<String>);

impl tracing::field::Visit for MessageVisitor {
	fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
		if field.name() == "message" {
			self.0.push(format!("{value:?}"));
		}
	}
}

#[rstest::rstest]
#[case("{\"version\":\"1.2.3\"} /* unfinished")]
#[case("{\"value\":1/* gap */2}")]
#[case("{\"value\":true/* gap */false}")]
#[case("{\"value\":/1}")]
fn rejects_malformed_jsonc_comments_and_separated_tokens(#[case] contents: &str) {
	assert!(super::parse_manifest_contents(contents).is_err());
}

#[test]
fn validates_versioned_jsonc_with_comments_and_trailing_commas() {
	let path = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/deno/jsonc-init/workspace/deno.jsonc");

	super::validate_versioned_file(&path, "deno.jsonc", None)
		.unwrap_or_else(|error| panic!("validate versioned JSONC: {error}"));
}

#[test]
fn warn_if_deprecated_emits_the_notice_when_in_use() {
	let captured = CapturedWarnings::default();
	let messages = Arc::clone(&captured.0);

	tracing::subscriber::with_default(captured, || {
		super::warn_if_deprecated(true);
	});

	let messages = messages
		.lock()
		.unwrap_or_else(|error| panic!("lock captured warnings: {error}"));
	assert_eq!(messages.len(), 1);
	assert_eq!(messages[0], super::DEPRECATION_NOTICE);
}

#[test]
fn warn_if_deprecated_emits_nothing_when_not_in_use() {
	let captured = CapturedWarnings::default();
	let messages = Arc::clone(&captured.0);

	tracing::subscriber::with_default(captured, || {
		super::warn_if_deprecated(false);
	});

	assert!(
		messages
			.lock()
			.unwrap_or_else(|error| panic!("lock captured warnings: {error}"))
			.is_empty()
	);
}

#[test]
fn deprecation_notice_is_stable() {
	insta::assert_snapshot!(super::DEPRECATION_NOTICE);
}

#[test]
fn discovery_of_deno_packages_warns_about_deprecation() {
	let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/deno/workspace");
	let captured = CapturedWarnings::default();
	let messages = Arc::clone(&captured.0);

	let discovery = tracing::subscriber::with_default(captured, || {
		super::discover_deno_packages(&root)
			.unwrap_or_else(|error| panic!("discover deno packages: {error}"))
	});

	assert_eq!(discovery.packages.len(), 2);
	let messages = messages
		.lock()
		.unwrap_or_else(|error| panic!("lock captured warnings: {error}"));
	assert_eq!(messages.len(), 1);
	assert_eq!(messages[0], super::DEPRECATION_NOTICE);
}

#[test]
fn load_configured_deno_package_warns_about_deprecation() {
	let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/deno/workspace");
	let captured = CapturedWarnings::default();
	let messages = Arc::clone(&captured.0);

	let package = tracing::subscriber::with_default(captured, || {
		super::load_configured_deno_package(&root, &root.join("packages/shared"))
			.unwrap_or_else(|error| panic!("load configured deno package: {error}"))
	});

	let package = package.unwrap_or_else(|| panic!("expected the configured package to load"));
	assert_eq!(package.name, "deno-shared");
	let messages = messages
		.lock()
		.unwrap_or_else(|error| panic!("lock captured warnings: {error}"));
	assert_eq!(messages.len(), 1);
	assert_eq!(messages[0], super::DEPRECATION_NOTICE);
}

#[test]
fn load_configured_deno_package_stays_silent_without_a_package() {
	let root =
		Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/tests/deno/unnamed-manifest");
	let captured = CapturedWarnings::default();
	let messages = Arc::clone(&captured.0);

	let package = tracing::subscriber::with_default(captured, || {
		super::load_configured_deno_package(&root, &root)
			.unwrap_or_else(|error| panic!("load unnamed deno package: {error}"))
	});

	assert!(package.is_none());
	assert!(
		messages
			.lock()
			.unwrap_or_else(|error| panic!("lock captured warnings: {error}"))
			.is_empty()
	);
}
