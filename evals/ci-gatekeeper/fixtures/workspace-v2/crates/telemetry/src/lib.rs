pub mod exporter;

pub fn telemetry_tag() -> &'static str {
	core::version_tag()
}
