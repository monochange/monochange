pub mod theme;

pub fn label() -> &'static str {
	#[cfg(feature = "high-contrast")]
	{
		return "v2-hc";
	}
	#[cfg(not(feature = "high-contrast"))]
	{
		core::version_tag()
	}
}
