//! Free pricing, without paid tiers or purchase flows.

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::LazyRoute;
use leptos_router::lazy_route;

use crate::components::arrow::ArrowIcon;
use crate::links::BOOK_URL;
use crate::links::SOURCE_URL;

/// Pricing page marker, split into its own WASM chunk.
pub struct PricingRoute;

impl Clone for PricingRoute {
	fn clone(&self) -> Self {
		Self
	}
}

/// State the free product offering plainly.
#[lazy_route]
impl LazyRoute for PricingRoute {
	fn data() -> Self {
		Self
	}

	fn view(this: Self) -> AnyView {
		// The route carries no data; discard the payload explicitly.
		let _ = this;
		view! {
			<Title text="It's free — monochange" />
			<section class="free-section">
				<div class="site-width free-layout">
					<div>
						<h1>"Hey," <br /> "this is free."</h1>
						<p>"Use monochange for your release planning. No paid plan to choose. No checkout to get through."</p>
						<div class="actions"><a href="/install" class="button button-light">"Install the CLI" <ArrowIcon /></a><a href=BOOK_URL class="button button-outline">"Read the docs"</a></div>
					</div>
					<img src="/branding/mark.svg" width="256" height="256" alt="" class="free-mark" />
				</div>
			</section>
			<section class="site-width free-details pricing-closing"><h2>"Open source, too."</h2><p>"Read the code, report an issue, or contribute an improvement. The CLI and application live in the same repository."</p><a href=SOURCE_URL class="text-link">"Visit monochange on GitHub" <ArrowIcon /></a></section>
		}
		.into_any()
	}
}
