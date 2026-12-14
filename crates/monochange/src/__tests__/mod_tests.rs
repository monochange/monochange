use std::sync::LazyLock;
use std::sync::Mutex;

pub(crate) use lib_tests::cli_context_for_tests;

pub(crate) use super::cli_runtime::parse_direct_template_reference;
pub(crate) use super::cli_runtime::template_value_to_input_values;
use super::*;

pub(crate) static TEST_ENV_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

pub(crate) fn block_on_in_context<T>(future: impl std::future::Future<Output = T>) -> T {
	match tokio::runtime::Handle::try_current() {
		Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
		Err(_) => tokio::runtime::Runtime::new().unwrap().block_on(future),
	}
}

#[path = "lib_tests.rs"]
mod lib_tests;

#[path = "sync_tests.rs"]
mod sync_tests;

#[test]
fn pretty_format_compact_json_matches_serde_json_pretty_exactly() {
	let sample = serde_json::json!({
		"empty_obj": {},
		"empty_arr": [],
		"nested": {
			"text": "a:b,c \"quoted\" \\\\ [{]}\nline2",
			"items": [1, true, false, null, {"k": "v"}],
		},
		"count": 42,
	});
	let expected = serde_json::to_string_pretty(&sample)
		.unwrap_or_else(|error| panic!("serde pretty: {error}"));
	let rendered = OutputFormat::Json
		.render_json_value(&sample, "sample")
		.unwrap_or_else(|error| panic!("render pretty: {error}"));
	assert_eq!(rendered, expected);

	let min = OutputFormat::JsonMin
		.render_json_value(&sample, "sample")
		.unwrap_or_else(|error| panic!("render min: {error}"));
	assert_eq!(
		min,
		serde_json::to_string(&sample).unwrap_or_else(|error| panic!("serde min: {error}"))
	);
}
