#[test]
fn counts_flushed_items() {
	assert_eq!(telemetry::exporter::flush_count(&["a", "b"]), 2);
}
