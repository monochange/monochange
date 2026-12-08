//! CLI installation and an honest introduction to the GitHub App workflow.

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::LazyRoute;
use leptos_router::lazy_route;

use crate::components::arrow::ArrowIcon;
use crate::links::BOOK_URL;

/// Install page marker, split into its own WASM chunk.
pub struct InstallRoute;

impl Clone for InstallRoute {
	fn clone(&self) -> Self {
		Self
	}
}

/// Give visitors a working install path and explain hosted app availability.
#[lazy_route]
impl LazyRoute for InstallRoute {
	fn data() -> Self {
		Self
	}

	fn view(this: Self) -> AnyView {
		// The route carries no data; discard the payload explicitly.
		let _ = this;
		view! {
			<Title text="Install — monochange" />
			<section class="site-width install-section">
				<div class="page-intro"><h1>"Your first release plan" <br /> "starts here."</h1><p>"Install the CLI, point it at your workspace, and preview what comes next. It's free."</p></div>
				<div class="install-layout">
					<div class="install-command"><h2>"Install the CLI."</h2><p>"The quickest route is the prebuilt npm package."</p><pre tabindex="0" role="region" aria-label="npm install commands"><code>"npm install -g @monochange/cli\nmonochange --help"</code></pre><details><summary>"Prefer Cargo or Nix?"</summary><pre tabindex="0" role="region" aria-label="Cargo and Nix install commands"><code>"cargo install monochange\n\n# Or run with Nix\nnix run github:ifiokjr/nixpkgs#monochange"</code></pre></details></div>
					<div class="install-next"><h2>"Then make a plan."</h2><p>"Generate a starter configuration, discover your packages, and walk through your first changeset in the docs."</p><a href=crate::links::FIRST_PLAN_URL class="button button-brand">"Follow the walkthrough" <ArrowIcon /></a><p class="small-note">"The first walkthrough stays local. Nothing is published."</p></div>
				</div>
				<section id="github-app" class="github-app-section"><div><h2>"A GitHub App," <br /> "when you want a bot."</h2><p>"The hosted workflow lets monochange create release commits and pull requests under its own bot identity."</p></div><div><div class="availability-note"><p>"GitHub App installation is being finalized."</p><p>"The CLI is available now; hosted bot operations aren't available yet."</p></div><p>"The docs explain repository access, GitHub Actions authentication, and the hosted release configuration for when the app is ready."</p><a href=format!("{BOOK_URL}/guide/github-app") class="text-link">"Read the GitHub App setup guide" <ArrowIcon /></a></div></section>
			</section>
		}
		.into_any()
	}
}

#[cfg(test)]
#[path = "__tests__/install_tests.rs"]
mod tests;
