//! Browser-owned device session management and AI model key configuration.
use leptos::prelude::*;
use monochange_projects::components::model_keys::UserModelKeysSection;

#[component]
pub fn AccountPage() -> impl IntoView {
	let revoke = ServerAction::<crate::server_fns::session::RevokeClientSession>::new();
	let everywhere = ServerAction::<crate::server_fns::session::SignOutEverywhere>::new();
	let sessions = Resource::new_blocking(
		move || (revoke.version().get(), everywhere.version().get()),
		|_| crate::server_fns::session::list_client_sessions(),
	);
	view! {
		<section class="site-width dashboard-section">
			<leptos_meta::Title text="Account and devices — monochange" />
			<nav class="breadcrumbs" aria-label="Breadcrumb"><a href="/projects" target="_self">"Projects"</a><span aria-hidden="true">"/"</span><span aria-current="page">"Account and devices"</span></nav>
			<h1>"Account and devices"</h1>
			<p class="workspace-lede">
				"Manage the AI model keys your repositories use and the devices signed in to your monochange account."
			</p>
			<UserModelKeysSection />
			<section class="repository-section account-devices" id="cloud" aria-labelledby="cloud-title">
				<div class="repository-heading"><h2 id="cloud-title">"AI connections"</h2></div>
				<p>"Connect an assistant to your projects or review its access."</p>
				<a class="button button-quiet" href="/oauth/connections" target="_self">"Manage AI connections"</a>
				" "
				<a class="text-link" href="/monochange-mcp.zip" target="_self">"Download assistant plugins"</a>
			</section>
			<section class="repository-section account-devices" id="devices" aria-labelledby="account-devices-title">
			<div class="repository-heading"><h2 id="account-devices-title">"Devices"</h2></div>
			<Suspense fallback=|| view! { <p role="status">"Loading devices…"</p> }>
				{move || {
					sessions.get().map(|result| {
						match result {
							Ok(sessions) if sessions.is_empty() => {
								view! { <p class="project-empty">"No devices are connected. When you sign in from the CLI or a local agent, it appears here so you can revoke it."</p> }.into_any()
							}
							Ok(sessions) => {
								view! {
									<ul class="repository-list">
										{sessions
											.into_iter()
											.map(|session| {
												view! {
													<li>
														<p>
															{format!(
																"{} · expires {}",
																session.client, session.expires_at
															)}
														</p>
														<leptos::form::ActionForm action=revoke>
															<input
																type="hidden"
																name="id"
																value=session.id
															/>
															<button
																type="submit"
																class="button button-quiet"
															>
																"Revoke"
															</button>
														</leptos::form::ActionForm>
													</li>
												}
											})
											.collect::<Vec<_>>()}
									</ul>
								}
								.into_any()
							}
							Err(_) => {
								view! {
									<p role="alert">
										"Your devices couldn't be loaded. Sign in or reload to try again."
									</p>
									<a class="text-link" href="/login?next=%2Faccount" target="_self">"Sign in"</a>
								}
								.into_any()
							}
						}
					})
				}}
			</Suspense>
			<SessionActionFeedback revoke everywhere />
			<leptos::form::ActionForm action=everywhere attr:class="account-sign-out">
				<p>"Signs out this browser and every connected device and AI assistant."</p>
				<button type="submit" class="button button-quiet button-danger-quiet">"Sign out everywhere"</button>
			</leptos::form::ActionForm>
			</section>
		</section>
	}
}

#[component]
fn SessionActionFeedback(
	revoke: ServerAction<crate::server_fns::session::RevokeClientSession>,
	everywhere: ServerAction<crate::server_fns::session::SignOutEverywhere>,
) -> impl IntoView {
	view! {
		{move || {
			revoke.value().get().and_then(Result::err).map(|_| {
				view! { <p role="alert">"The device couldn't be revoked. Try again."</p> }
			})
		}}
		{move || {
			everywhere.value().get().map(|result| {
				match result {
					Ok(()) => {
						// patch-coverage:ignore-start -- wasm32 performs a real document navigation because /login is pure-SSR.
						#[cfg(target_arch = "wasm32")]
						{
							if let Some(window) = web_sys::window() {
								let _ = window.location().assign("/login");
							}
							view! { <p role="status">"Signed out. Redirecting to sign in…"</p> }
								.into_any()
						}
						// patch-coverage:ignore-end
						#[cfg(not(target_arch = "wasm32"))]
						view! { <leptos_router::components::Redirect path="/login" /> }.into_any()
					}
					Err(_) => {
						view! { <p role="alert">"Sign out failed. Please try again."</p> }
							.into_any()
					}
				}
			})
		}}
	}
}

#[cfg(test)]
#[path = "__tests__/account_tests.rs"]
mod tests;
