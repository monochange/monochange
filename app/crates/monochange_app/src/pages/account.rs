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
			<CloudConnections revoke />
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

#[component]
fn CloudConnections(
	revoke: ServerAction<crate::server_fns::session::RevokeClientSession>,
) -> impl IntoView {
	let create = ServerAction::<crate::server_fns::session::CreateCloudToken>::new();
	let scope = RwSignal::new("cloud:read".to_owned());
	let connections = Resource::new_blocking(
		move || (create.version().get(), revoke.version().get()),
		|_| crate::server_fns::session::list_cloud_grants(),
	);
	view! {
		<section class="repository-section account-devices" id="cloud" aria-labelledby="cloud-title">
			<div class="repository-heading"><h2 id="cloud-title">"AI connections"</h2></div>
			<p>"Add " <code>"https://monochange.dev/mcp"</code> " to your assistant and approve access in your browser. " <a href="/monochange-mcp.zip" target="_self" class="text-link">"Download assistant plugins"</a> ". For clients that require a bearer token, create one below."</p>
			<p>"Read access covers all your projects, votes and plans. Management also allows project deletion, public replies, decisions, issue creation and starting implementation. Connections expire after 30 days."</p>
			<div>
				<label>"Access "
					<select on:change=move |event| scope.set(event_target_value(&event))>
						<option value="cloud:read">"Read only"</option>
						<option value="cloud:manage">"Manage projects and improvements"</option>
					</select>
				</label>
				<button
					type="button"
					class="button button-brand"
					disabled=move || create.pending().get()
					on:click=move |_| {
						create.value().set(None);
						create.dispatch(crate::server_fns::session::CreateCloudToken { scope: scope.get_untracked() });
					}
				>"Create token"</button>
				<noscript>"Enable JavaScript to generate a token."</noscript>
			</div>
			{move || create.value().get().map(|result| match result {
				Ok(token) => view! {
					<p role="status">"Copy this token to your client's secret store. You won't see it again."</p>
					<code>{token}</code>
					<button class="button button-quiet" on:click=move |_| create.value().set(None)>"Hide token"</button>
				}.into_any(),
				Err(_) => view! { <p role="alert">"Unable to create a token. Sign in and try again."</p> }.into_any()
			})}

			<Suspense fallback=|| view!{ <p>"Loading connections…"</p> }>
				{move || connections.get().map(|result| match result {
					Ok(grants) if grants.is_empty() => view!{ <p class="project-empty">"No active AI connections."</p> }.into_any(),
					Ok(grants) => view! {
						<ul class="repository-list">{grants.into_iter().map(|(id,level,expires)| view!{
							<li>
								<p>{format!("{level} · expires {expires}")}</p>
								<leptos::form::ActionForm action=revoke>
									<input type="hidden" name="id" value=id/>
									<button type="submit" class="button button-quiet">"Revoke connection"</button>
								</leptos::form::ActionForm>
							</li>
						}).collect_view()}</ul>
					}.into_any(),
					Err(_) => view! { <p role="alert">"Sign in to manage your connections."</p> }.into_any()
				})}

			</Suspense>
		</section>
	}
}

#[cfg(test)]
#[path = "__tests__/account_tests.rs"]
mod tests;
