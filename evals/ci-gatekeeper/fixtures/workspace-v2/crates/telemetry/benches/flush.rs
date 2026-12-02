fn main() {
	let _ = telemetry::exporter::flush_count(&["a", "b"]);
}
