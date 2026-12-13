//! Projects glance using the same account as the website.
use leptoskit::prelude::*;
use monochange_shared::ClientSession;
use monochange_shared::OrganizationSummary;

use crate::session;
use crate::theme;
use crate::ui;

#[derive(Clone)]
enum State {
	Loading,
	SignedOut,
	Ready(Vec<OrganizationSummary>),
	Detail(monochange_shared::ProjectDetails),
	Failed(String),
}

/// Session state survives every native tree rebuild.
#[derive(Clone, Copy)]
pub struct HomeModel {
	credential: RwSignal<Option<ClientSession>>,
	state: RwSignal<State>,
}
impl HomeModel {
	pub fn restore() -> Self {
		let credential = RwSignal::new(None::<ClientSession>);
		let state = RwSignal::new(State::Loading);
		crate::tasks::spawn(async move {
			match session::restore().await {
				Ok(saved) => {
					credential.set(saved);
					refresh(credential, state);
				}
				Err(error) => state.set(State::Failed(error)),
			}
		});
		Self { credential, state }
	}
}

#[component]
pub fn Home(model: HomeModel) -> Element {
	let HomeModel { credential, state } = model;

	View().class(format!("p-6 {}", theme::PAGE)).child(
		View()
			.class(theme::GAP_ACTION)
			.child(ui::Title("monochange projects"))
			.children(Fragment::new().with(move || {
				credential
					.get()
					.map(|saved| ui::Quiet(format!("Signed in as {}", saved.user.github_login)))
					.unwrap_or_else(|| View())
			}))
			.child(ui::Quiet("The products you ship, together."))
			.children(Fragment::new().with(move || {
				match state.get() {
					State::Loading => ui::Loading("projects"),
					State::SignedOut => ui::Quiet("Sign in with your monochange account."),
					State::Failed(error) => ui::Problem(&error),
					State::Detail(project) => {
						ui::Panel(
							Fragment::new()
								.with(ui::Section(project.project.name))
								.with(ui::Quiet(project.project.description))
								.with(ui::Quiet(format!(
									"Manage this project at {}{}",
									crate::SERVER,
									monochange_shared::project_path(
										&project.organization,
										&project.project.slug
									)
								)))
								.with(
									project
										.repositories
										.into_iter()
										.map(|repo| ui::Quiet(repo.full_name))
										.collect::<Fragment>(),
								),
						)
					}
					State::Ready(orgs) if orgs.is_empty() => {
						ui::Quiet(
							"No organizations yet. Connect repositories on the website to get started.",
						)
					}
					State::Ready(orgs) => {
						View().children(
							orgs.into_iter()
								.map(|org| {
									ui::Panel(
										Fragment::new().with(ui::Section(org.login.clone())).with(
											org.projects
												.into_iter()
												.map(|project| {
													View()
														.child(ui::Section(project.name))
														.child(ui::Quiet(project.description))
														.child(ui::Secondary("Open project", {
															let organization = org.login.clone();
															let slug = project.slug;
															move || {
																let organization =
																	organization.clone();
																let slug = slug.clone();
																state.set(State::Loading);
																crate::tasks::spawn(async move {
																	let saved = credential.get();
																	match session::client(
																		saved.as_ref(),
																	)
																	.project(&organization, &slug)
																	.await
																	{
																		Ok(Some(project)) => {
																			state.set(
																				State::Detail(
																					project,
																				),
																			)
																		}
																		Ok(None) => {
																			state
																				.set(State::Failed(
																				"Project not found"
																					.into(),
																			))
																		}
																		Err(error) => {
																			handle_error(
																				credential, state,
																				error,
																			)
																			.await
																		}
																	}
																});
															}
														}))
												})
												.collect::<Fragment>(),
										),
									)
								})
								.collect::<Fragment>(),
						)
					}
				}
			}))
			.children(Fragment::new().with(move || {
				if credential.get().is_none() && !matches!(state.get(), State::Loading) {
					ui::Primary("Sign in", true, move || {
						state.set(State::Loading);
						crate::tasks::spawn(async move {
							match session::sign_in().await {
								Ok(saved) => {
									credential.set(Some(saved));
									refresh(credential, state);
								}
								Err(error) => state.set(State::Failed(error)),
							}
						});
					})
				} else {
					View()
				}
			}))
			.child(ui::Secondary("Manage projects on the website", move || {
				crate::tasks::spawn(async move {
					if let Err(error) = session::open_projects().await {
						state.set(State::Failed(error));
					}
				});
			}))
			.children(Fragment::new().with(move || {
				if credential.get().is_some() {
					View()
						.child(ui::Secondary("Refresh projects", move || {
							refresh(credential, state)
						}))
						.child(ui::Secondary("Sign out", move || {
							state.set(State::Loading);
							crate::tasks::spawn(async move {
								let saved = credential.get();
								let revoked = if let Some(saved) = saved.as_ref() {
									session::client(Some(saved))
										.revoke(&saved.access_token)
										.await
										.map_err(|error| error.to_string())
								} else {
									Ok(())
								};
								match session::clear().await {
									Ok(()) => {
										credential.set(None);
										state.set(match revoked {
											Ok(()) => State::SignedOut,
											Err(error) => {
												State::Failed(format!(
													"Signed out on this device; remote revocation failed: {error}"
												))
											}
										});
									}
									Err(error) => state.set(State::Failed(error)),
								}
							});
						}))
				} else {
					View()
				}
			})),
	)
}
fn refresh(credential: RwSignal<Option<ClientSession>>, state: RwSignal<State>) {
	let Some(saved) = credential.get() else {
		state.set(State::SignedOut);
		return;
	};
	state.set(State::Loading);
	crate::tasks::spawn(async move {
		match session::client(Some(&saved)).organizations().await {
			Ok(orgs) => state.set(State::Ready(orgs)),
			Err(monochange_shared::api::ApiError::Status { status: 401, .. }) => {
				match session::clear().await {
					Ok(()) => {
						credential.set(None);
						state.set(State::SignedOut);
					}
					Err(error) => state.set(State::Failed(error)),
				}
			}
			Err(error) => state.set(State::Failed(error.to_string())),
		}
	});
}

async fn handle_error(
	credential: RwSignal<Option<ClientSession>>,
	state: RwSignal<State>,
	error: monochange_shared::ApiError,
) {
	if matches!(
		error,
		monochange_shared::ApiError::Status { status: 401, .. }
	) {
		match session::clear().await {
			Ok(()) => {
				credential.set(None);
				state.set(State::SignedOut);
			}
			Err(error) => state.set(State::Failed(error)),
		}
	} else {
		state.set(State::Failed(error.to_string()));
	}
}

#[cfg(test)]
#[path = "__tests__/home_tests.rs"]
mod tests;
