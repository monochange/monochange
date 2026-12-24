pub use acme_api_types::Order;

/// Return the path that serves `order`.
pub fn order_path(order: &Order) -> String {
	format!("/orders/{}", order.id)
}
