//! Shared public footer with verified destinations.
//!
//! Both browser entries render this one footer, so a page in the projects
//! workspace ends the same way as a page on the website.

use leptos::prelude::*;
use leptos_router::hooks::use_location;
use monochange_shared::routing::cross_surface_target;

use crate::components::brand_icon::BrandIcon;

/// Source repository and contribution guide.
pub const SOURCE_URL: &str = "https://github.com/monochange/monochange";

/// Site destinations in footer order.
pub(crate) const LINKS: [(&str, &str); 4] = [
	("/install", "Install"),
	("/book", "Docs"),
	("/changelog", "Changelog"),
	("/pricing", "Pricing"),
];

/// Public footer. `website_version` links the deployed website release to
/// its changelog. A project's public portal belongs to that project, so it
/// ends with one quiet credit instead of the site's footer.
#[component]
pub fn Footer(#[prop(optional)] website_version: Option<&'static str>) -> impl IntoView {
	let location = use_location();
	let portal = Memo::new(move |_| location.pathname.get().starts_with("/p/"));

	move || {
		if portal.get() {
			view! { <PortalFooter /> }.into_any()
		} else {
			view! { <SiteFooter website_version=website_version /> }.into_any()
		}
	}
}

#[component]
fn PortalFooter() -> impl IntoView {
	let location = use_location();
	let target = move |href: &str| cross_surface_target(&location.pathname.get(), href);

	view! {
		<footer class="portal-footer border-t border-rule py-8">
			<p class="mx-auto w-[min(80rem,calc(100%-6rem))] text-[0.9rem] text-mute max-[1050px]:w-[calc(100%-4rem)] max-[760px]:w-[calc(100%-2.5rem)]">
				"Feedback powered by "
				<a href="/" target=move || target("/") class="footer-link font-bold underline">"monochange"</a>
			</p>
		</footer>
	}
}

#[component]
fn SiteFooter(website_version: Option<&'static str>) -> impl IntoView {
	let location = use_location();
	let target = move |href: &str| cross_surface_target(&location.pathname.get(), href);

	view! {
		<footer class="border-t border-rule py-12">
			<div class="mx-auto grid w-[min(80rem,calc(100%-6rem))] grid-cols-[1fr_auto_1fr] items-start gap-12 max-[1050px]:w-[calc(100%-4rem)] max-[760px]:w-[calc(100%-2.5rem)] max-[760px]:grid-cols-1 max-[760px]:gap-8">
				<div>
					<a href="/" target=move || target("/") class="inline-flex items-center gap-3 text-2xl font-bold tracking-[-0.035em] no-underline" aria-label="monochange home">
						<img src="/branding/mark.svg" width="36" height="36" alt="" class="shrink-0" />
						<span class="brand-wordmark w-[154px]" aria-hidden="true" />
					</a>
					<p class="mt-2.5 text-[0.95rem] text-mute">"Release planning for monorepos."</p>
				</div>
				<nav class="grid grid-cols-2 gap-x-8" aria-label="Footer navigation">
					{LINKS.map(|(href, label)| view! {
						<a href=href target=move || target(href) class="hover:text-brand-600 dark:hover:text-brand-400">{label}</a>
					})}
					<a href=SOURCE_URL class="inline-flex items-center gap-2.5 hover:text-brand-600 dark:hover:text-brand-400">
						<BrandIcon name="github" />
						"GitHub"
					</a>
				</nav>
				<p class="text-right text-mute max-[760px]:text-left">
					"Free and open source." <br /> "Made by " <a href="https://github.com/ifiokjr" class="footer-link underline">"Ifiok Jr."</a>
					{website_version.map(|version| view! {
						<br />
						<a href="/changelog" target=move || target("/changelog") class="footer-link underline">{format!("Website v{version}")}</a>
					})}
				</p>
			</div>
		</footer>
	}
}

#[cfg(test)]
#[path = "__tests__/footer_tests.rs"]
mod tests;
