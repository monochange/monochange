//! `/changelog`

use leptoskit_router::__private::Element;

pub fn page() -> Element {
	crate::routes::_view::rendered_by_site()
}
