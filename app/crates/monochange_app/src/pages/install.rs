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
					<div class="install-command"><h2>"Install the CLI"</h2><p>"The quickest route is the prebuilt npm package."</p><pre><code>"npm install -g @monochange/cli\nmonochange --help"</code></pre><details><summary>"Prefer Cargo or Nix?"</summary><pre><code>"cargo install monochange\n\n# Or run with Nix\nnix run github:ifiokjr/nixpkgs#monochange"</code></pre></details></div>
					<div class="install-next">
						<h2>"Then make a plan."</h2>
						<p>"Generate a starter configuration, discover your packages, and walk through your first changeset in the book."</p>
						<div class="install-verify">
							<p class="install-verify-title">"Verify in three commands"</p>
							<ol>
								<li>"01 "<code>"monochange init"</code></li>
								<li>"02 "<code>"monochange preview --diff"</code></li>
								<li>"03 "<code>"monochange skill"</code></li>
							</ol>
						</div>
						<a href=format!("{BOOK_URL}/guide/00-start-here") class="button button-brand">"Open the monochange book" <ArrowIcon /></a>
						<p class="small-note">"The first walkthrough stays local. Nothing is published."</p>
					</div>
				</div>
				<section id="github-app" class="github-app-section"><div><h2>"A GitHub App," <br /> "when you want a bot."</h2><p>"The hosted workflow lets monochange create release commits and pull requests under its own bot identity."</p></div><div><div class="availability-note"><p>"The monochange GitHub App isn't available yet"</p><p>"The CLI works now, and repositories you already connected keep working."</p></div><p>"The docs explain repository access, GitHub Actions authentication, and the hosted release configuration for when the app is ready."</p><a href=format!("{BOOK_URL}/guide/github-app") class="text-link">"Read the GitHub App setup guide" <ArrowIcon /></a></div></section>
			</section>
		}
		.into_any()
	}
}

#[cfg(test)]
#[path = "__tests__/install_tests.rs"]
mod tests;
