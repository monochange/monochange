//! Public website release history, rendered from generated user notes.

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::LazyRoute;
use leptos_router::lazy_route;

use crate::server_fns::releases::WebsiteRelease;
use crate::server_fns::releases::get_website_releases;

/// Changelog data, split into its own WASM chunk.
pub struct ChangelogRoute {
	releases: Resource<Result<Vec<WebsiteRelease>, server_fn::ServerFnError>>,
}

impl Clone for ChangelogRoute {
	fn clone(&self) -> Self {
		Self {
			releases: self.releases,
		}
	}
}

/// Show approved website releases and a reusable integration example.
#[lazy_route]
impl LazyRoute for ChangelogRoute {
	fn data() -> Self {
		Self {
			releases: Resource::new(|| (), |()| get_website_releases()),
		}
	}

	fn view(this: Self) -> AnyView {
		let ChangelogRoute { releases } = this;
		changelog_route_view(releases)
	}
}

fn changelog_route_view(
	releases: Resource<Result<Vec<WebsiteRelease>, server_fn::ServerFnError>>,
) -> AnyView {
	view! {
		<Title text="What's new — monochange" />
		<section class="site-width release-intro">
			<p class="eyebrow">"The website, version by version"</p>
			<h1>"What's new."</h1>
			<p>"Updates that make monochange.dev better for you. The CLI has its own "<a class="inline-link" href="https://github.com/monochange/monochange/releases">"release notes"</a>"."</p>
			<Suspense fallback=|| ()>{move || releases.get().and_then(Result::ok).map(|releases| view! { <VersionIndex releases=releases inline=true /> })}</Suspense>
		</section>
		<section class="site-width release-layout" aria-label="Website release history">
			<div class="release-history">
				<Suspense fallback=|| view! { <p role="status">"Loading release notes…"</p> }>
					{move || releases.get().map(|result| view! { <ReleaseHistory result=result /> })}
				</Suspense>
			</div>
			<aside class="release-example"><img src="/branding/mark.svg" width="64" height="64" alt="" /><h2>"Your notes. Your layout."</h2><p>"This page uses monochange's generated JSON. Use the same release notes in your own website, app, or update feed."</p><a class="text-link" href="/book/guide/website-release-notes">"Build your own changelog"</a><Suspense fallback=|| ()>{move || releases.get().and_then(Result::ok).map(|releases| view! { <VersionIndex releases=releases inline=false /> })}</Suspense></aside>
		</section>
	}
	.into_any()
}

/// Links to each release on the page: a chip row on narrow screens, a list
/// in the side card on wide ones.
#[component]
fn VersionIndex(releases: Vec<WebsiteRelease>, inline: bool) -> impl IntoView {
	view! {
		<nav class=if inline { "release-index release-index-inline" } else { "release-index" } aria-label=if inline { "Versions" } else { "All versions" }>
			{(!inline).then(|| view! { <h3>"Versions"</h3> })}
			<ul>{releases.into_iter().map(|release| view! { <li><a href=format!("#v{}", release.version)>{format!("v{}", release.version)}</a></li> }).collect_view()}</ul>
		</nav>
	}
}

#[component]
fn ReleaseHistory(result: Result<Vec<WebsiteRelease>, ServerFnError>) -> impl IntoView {
	match result {
		Err(error) => view! { <p role="alert">{error.to_string()}</p> }.into_any(),

		Ok(releases) if releases.is_empty() => {
			view! {
				<div class="release-empty">
					<h2>"Our first versioned release is on its way."</h2>
					<p>"This page fills with published website updates as they ship."</p>
				</div>
			}
			.into_any()
		}

		Ok(releases) => {
			releases
				.into_iter()
				.map(|release| {
					view! {
						<article class="release-card" id=format!("v{}", release.version)>
							<div class="release-heading">
								<p class="eyebrow">"Website release"</p>
								<h2>{format!("v{}", release.version)}</h2>
								<a class="text-link" href=format!("/releases/{}.json", release.version)>"View JSON"<span class="sr-only">{format!(" for v{}", release.version)}</span></a>
							</div>
							{release.summary.into_iter().map(|summary| view! { <p>{summary}</p> }).collect_view()}
							{release.sections.into_iter().map(|section| view! {
								<section class="release-section">
									<h3>{section.title}</h3>
									<ul>{section.entries.into_iter().map(|entry| view! {
										<li>
											<h4>{entry.summary}</h4>
											<div class="release-details" inner_html=entry.details_html />
										</li>
									}).collect_view()}</ul>
								</section>
							}).collect_view()}
						</article>
					}
				})
				.collect_view()
				.into_any()
		}
	}
}

#[cfg(test)]
#[path = "__tests__/changelog_tests.rs"]
mod tests;
