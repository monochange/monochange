//! Error page for the projects browser entry.
//!
//! One implementation serves both browser frontends: the website re-exports
//! this component, so unknown paths on either surface render the same error
//! page they always have.

use leptos::prelude::*;
use monochange_shared::routing::cross_surface_target;

/// The pathname this error page renders at, so links can classify whether
/// they leave the browser entry that owns the page. Error pages always
/// render inside a router: route fallbacks and the book pages both mount one.
fn current_path() -> String {
	leptos_router::hooks::use_location()
		.pathname
		.get_untracked()
}

/// The message to show for a failed server action.
pub fn action_error(error: &server_fn::ServerFnError) -> String {
	match error {
		server_fn::ServerFnError::ServerError(message) => message.clone(),
		other => other.to_string(),
	}
}

/// Error page component.
#[component]
pub fn ErrorTemplate(
	#[prop(default = 500)] status: u16,
	#[prop(default = "Something went wrong.")] message: &'static str,
) -> impl IntoView {
	let title = move || {
		match status {
			404 => "Page not found",
			401 => "Not authorized",
			_ => "Server error",
		}
	};

	// The heading names the problem once; a bare "not found" message gets a
	// helpful sentence instead of repeating it.
	let detail = if message == title() || message == "Page not found" {
		match status {
			404 => {
				"That address doesn't exist or has moved. The docs and the install guide are good places to start."
			}
			401 => "Sign in with GitHub to see this page.",
			_ => "Something went wrong on our side. Try again in a moment.",
		}
	} else {
		message
	};

	view! {
		<leptos_meta::Title text=format!("{} — monochange", title()) />
		<div class="site-width status-page">
			<div class="text-center">
				<img src="/branding/mark.svg" width="64" height="64" alt="" class="mx-auto" />
				<p class="status-code">{format!("Error {status}")}</p>
				<h1>{title}</h1>
				<p>{detail}</p>
				<div class="actions">
					<a href="/" target=move || cross_surface_target(&current_path(), "/") class="button button-brand">
						"Go home"
					</a>
					<a href="/book" target=move || cross_surface_target(&current_path(), "/book") class="button button-quiet">
						"Read the docs"
					</a>
				</div>
				<p class="status-links">
					<a href="/install" target=move || cross_surface_target(&current_path(), "/install") class="text-link">"Install the CLI"</a>
					<a href="/projects" target=move || cross_surface_target(&current_path(), "/projects") class="text-link">"Open your projects"</a>
				</p>
			</div>
		</div>
	}
}

#[cfg(test)]
#[path = "__tests__/error_tests.rs"]
mod tests;
