pub mod window;

pub const DESKTOP_MENUS_JSON: &str = include_str!("../../../desktop/menus.json");
pub const DESKTOP_APP_ICON_SVG: &str = include_str!("../../../desktop/icons/app.svg");

pub fn host_label() -> &'static str {
	ui::label()
}
