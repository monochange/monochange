//! The book inside the public website, with shared navigation and theme.

use leptos::prelude::*;
use leptos_meta::Meta;
use leptos_meta::Title;
use leptos_router::LazyRoute;
use leptos_router::hooks::use_params_map;
use leptos_router::lazy_route;

use crate::error::ErrorTemplate;
use crate::server_fns::book::BookHeading;
use crate::server_fns::book::BookPage;
use crate::server_fns::book::BookSearchHit;
use crate::server_fns::book::ChapterLink;
use crate::server_fns::book::get_book_page;

const QUICK_JUMPS: &[(&str, &str, &str)] = &[
	("Start here", "Guide", "/book/guide/00-start-here"),
	("Workspace setup", "Guide", "/book/guide/02-setup"),
	("Configuration", "Guide", "/book/guide/04-configuration"),
	("Ecosystems", "Guide", "/book/guide/ecosystems"),
	(
		"AI assistant & MCP",
		"Guide",
		"/book/guide/09-assistant-setup",
	),
	("CI gatekeeper", "Guide", "/book/guide/17-ci-gatekeeper"),
	(
		"Frozen release cuts",
		"Guide",
		"/book/guide/16-frozen-release-cuts",
	),
];

/// Book page data, split into its own WASM chunk.
pub struct BookRoute {
	chapter: Resource<Result<Option<BookPage>, server_fn::ServerFnError>>,
}

impl Clone for BookRoute {
	fn clone(&self) -> Self {
		Self {
			chapter: self.chapter,
		}
	}
}

/// Read a chapter without leaving monochange.dev.
#[lazy_route]
impl LazyRoute for BookRoute {
	fn data() -> Self {
		let params = use_params_map();
		let chapter = Resource::new(
			move || params.get().get("chapter").unwrap_or_default(),
			get_book_page,
		);
		Self { chapter }
	}

	fn view(this: Self) -> AnyView {
		let BookRoute { chapter } = this;
		book_route_view(chapter)
	}
}

/// Opens the search dialog from anywhere inside the book.
#[derive(Clone, Copy)]
struct BookSearchOpen(RwSignal<bool>);

fn book_route_view(
	chapter: Resource<Result<Option<BookPage>, server_fn::ServerFnError>>,
) -> AnyView {
	let search_open = RwSignal::new(false);
	provide_context(BookSearchOpen(search_open));
	let (pending, set_pending) = signal(false);

	// patch-coverage:ignore-start -- keyboard shortcuts only run in the browser; `is_search_shortcut` is covered by the unit tests.
	#[cfg(target_arch = "wasm32")]
	{
		let handle = window_event_listener(leptos::ev::keydown, move |event| {
			let editing = event
				.target()
				.and_then(|target| wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(target).ok())
				.is_some_and(|element| {
					matches!(element.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
						|| element
							.closest("[contenteditable=true]")
							.ok()
							.flatten()
							.is_some()
				});
			if is_search_shortcut(&event.key(), event.meta_key() || event.ctrl_key(), editing) {
				event.prevent_default();
				search_open.set(true);
			}
		});
		on_cleanup(move || handle.remove());
	}
	// patch-coverage:ignore-end

	view! {
		<div class="book-shell" class:is-pending=move || pending.get()>
			<div class="book-progress" aria-hidden="true"></div>
			<Transition fallback=|| view! { <BookSkeleton /> } set_pending=set_pending>
				{move || chapter.get().map(|result| view! { <BookPageView result=result /> })}
			</Transition>
			<BookSearch open=search_open />
		</div>
	}
	.into_any()
}

/// Cmd/Ctrl+K anywhere, or `/` outside text fields, opens search.
pub fn is_search_shortcut(key: &str, command: bool, editing: bool) -> bool {
	(command && key.eq_ignore_ascii_case("k")) || (!command && !editing && key == "/")
}

#[component]
fn BookSkeleton() -> impl IntoView {
	view! {
		<div class="book-layout">
			<aside class="book-sidebar" aria-hidden="true">
				<div class="book-skeleton-line is-wide"></div>
				<div class="book-skeleton-line"></div>
				<div class="book-skeleton-line"></div>
				<div class="book-skeleton-line"></div>
			</aside>
			<article class="book-article">
				<p class="sr-only" role="status">"Loading the docs…"</p>
				<div class="book-skeleton-title"></div>
				<div class="book-skeleton-line is-wide"></div>
				<div class="book-skeleton-line is-wide"></div>
				<div class="book-skeleton-line"></div>
			</article>
		</div>
	}
}

/// Consecutive table-of-contents entries that share a section.
pub(crate) fn group_navigation(navigation: Vec<ChapterLink>) -> Vec<(String, Vec<ChapterLink>)> {
	let mut groups: Vec<(String, Vec<ChapterLink>)> = Vec::new();
	for link in navigation {
		match groups.last_mut() {
			Some((section, links)) if *section == link.section => links.push(link),
			_ => groups.push((link.section.clone(), vec![link])),
		}
	}
	groups
}

/// A top-level sidebar chapter and any nested child chapters underneath it.
#[derive(Clone, Debug)]
pub(crate) struct NavBranch {
	pub(crate) item: ChapterLink,
	pub(crate) children: Vec<ChapterLink>,
}

/// Nest depth-1 chapters under their preceding depth-0 chapter.
pub(crate) fn nest_navigation(links: Vec<ChapterLink>) -> Vec<NavBranch> {
	let mut branches: Vec<NavBranch> = Vec::new();
	for link in links {
		if link.depth > 0
			&& let Some(parent) = branches.last_mut()
		{
			parent.children.push(link);
		} else {
			branches.push(NavBranch {
				item: link,
				children: Vec::new(),
			});
		}
	}
	branches
}

/// Group hits from the same chapter together while preserving the rank order of
/// each chapter's first appearance.
pub(crate) fn group_search_hits(hits: Vec<BookSearchHit>) -> Vec<BookSearchHit> {
	let mut chapters: Vec<String> = Vec::new();
	let mut buckets: Vec<Vec<BookSearchHit>> = Vec::new();
	for hit in hits {
		if let Some(index) = chapters.iter().position(|chapter| *chapter == hit.chapter) {
			if let Some(bucket) = buckets.get_mut(index) {
				bucket.push(hit);
			}
		} else {
			chapters.push(hit.chapter.clone());
			buckets.push(vec![hit]);
		}
	}
	buckets.into_iter().flatten().collect()
}

/// The second- and third-level headings shown in "On this page".
pub(crate) fn outline(headings: &[BookHeading]) -> Vec<BookHeading> {
	headings
		.iter()
		.filter(|heading| (2..=3).contains(&heading.level))
		.cloned()
		.collect()
}

#[component]
fn BookPageView(result: Result<Option<BookPage>, ServerFnError>) -> impl IntoView {
	match result {
		Err(_) => {
			view! {
				<div class="book-message site-width">
					<p role="alert">"The docs are unavailable right now. Please try again."</p>
				</div>
			}
			.into_any()
		}
		Ok(None) => {
			#[cfg(not(target_arch = "wasm32"))]
			if let Some(response) = use_context::<leptos_axum::ResponseOptions>() {
				response.set_status(axum::http::StatusCode::NOT_FOUND);
			}

			view! { <ErrorTemplate status=404 message="Chapter not found" /> }.into_any()
		}
		Ok(Some(page)) => book_chapter_view(page).into_any(),
	}
}

fn book_chapter_view(page: BookPage) -> impl IntoView {
	let BookPage {
		chapter,
		navigation,
	} = page;
	let current = chapter.href.clone();
	let toc = outline(&chapter.headings);
	let mobile_toc = toc.clone();
	let toc_ids = toc
		.iter()
		.map(|heading| heading.id.clone())
		.collect::<Vec<_>>();
	let (menu_open, set_menu_open) = signal(false);
	let active_heading = RwSignal::new(String::new());
	let search_open = use_context::<BookSearchOpen>().map(|open| open.0);
	let open_search = move |_| {
		set_menu_open.set(false);
		if let Some(open) = search_open {
			open.set(true);
		}
	};
	let section = chapter.section.clone();
	let crumb_section = chapter.section.clone();
	let crumb_title = chapter.title.clone();
	let leaf_title = chapter.title.clone();

	// patch-coverage:ignore-start -- scroll position, focus, and clipboard only exist in the browser after hydration.
	#[cfg(target_arch = "wasm32")]
	browser::chapter_effects(toc_ids, active_heading, menu_open);
	#[cfg(not(target_arch = "wasm32"))]
	let _ = toc_ids;
	// patch-coverage:ignore-end

	let groups = group_navigation(navigation);
	let description = chapter_description(&chapter.html);

	view! {
		<Title text=format!("{} — monochange docs", chapter.title) />
		<Meta name="description" content=description.clone() />
		<Meta property="og:description" content=description />
		<div class="book-layout">
			<div class="book-mobilebar">
				<button
					type="button"
					class="book-menu-button"
					aria-expanded=move || menu_open.get().to_string()
					aria-controls="book-sidebar"
					on:click=move |_| set_menu_open.update(|open| *open = !*open)
				>
					<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h10" /></svg>
					<span>"Menu"</span>
				</button>
				<p class="book-mobilebar-crumb">
					<span>{crumb_section}</span>
					<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="m9 6 6 6-6 6" /></svg>
					<span class="is-current">{crumb_title}</span>
				</p>
				<button type="button" class="book-mobilebar-search" aria-label="Search the docs" on:click=open_search>
					<SearchIcon />
				</button>
			</div>
			<div class="book-backdrop" class:is-open=move || menu_open.get() on:click=move |_| set_menu_open.set(false)></div>
			<aside
				id="book-sidebar"
				class="book-sidebar"
				class:is-open=move || menu_open.get()
				on:keydown=move |event| {
					if event.key() == "Escape" {
						set_menu_open.set(false);
					}
				}
			>
				<div class="book-sidebar-top">
					<button type="button" class="book-search-trigger" on:click=open_search>
						<SearchIcon />
						<span>"Search the docs"</span>
						<kbd class="book-search-kbd">
							<span class="book-kbd-mac">"⌘"</span>
							<span class="book-kbd-other">"Ctrl "</span>
							"K"
						</kbd>
					</button>
				</div>
				<nav class="book-nav" aria-label="Book chapters">
					{groups.into_iter().map(|(section, links)| {
						let heading_id = (section != "Overview").then(|| format!("book-nav-{}", section.to_ascii_lowercase().replace(' ', "-")));
						let heading = heading_id.clone().map(|id| view! { <p class="book-nav-heading" id=id>{section}</p> });
						let branches = nest_navigation(links);
						view! {
							<div class="book-nav-group">
								{heading}
								<ul aria-labelledby=heading_id>
									{branches.into_iter().map(|branch| {
										let active = current == branch.item.href;
										if branch.children.is_empty() {
											view! {
												<li>
													<a
														href=branch.item.href
														class="book-nav-link"
														data-depth=branch.item.depth.to_string()
														aria-current=active.then_some("page")
														on:click=move |_| set_menu_open.set(false)
													>
														{branch.item.title}
													</a>
												</li>
											}.into_any()
										} else {
											let child_active = branch
												.children
												.iter()
												.any(|child| current == child.href);
											let open_branch = active || child_active;
											view! {
												<li>
													<details class="book-nav-branch" open=open_branch>
														<summary class="book-nav-branch-head">
															<a
																href=branch.item.href
																class="book-nav-link"
																data-depth=branch.item.depth.to_string()
																aria-current=active.then_some("page")
																on:click=move |_| set_menu_open.set(false)
															>
																{branch.item.title}
															</a>
															<span class="book-nav-caret" aria-hidden="true">
																<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m9 6 6 6-6 6" /></svg>
															</span>
														</summary>
														<ul class="book-nav-children">
															{branch.children.into_iter().map(|child| {
																let child_is_active = current == child.href;
																view! {
																	<li>
																		<a
																			href=child.href
																			class="book-nav-link"
																			data-depth=child.depth.to_string()
																			aria-current=child_is_active.then_some("page")
																			on:click=move |_| set_menu_open.set(false)
																		>
																			{child.title}
																		</a>
																	</li>
																}
															}).collect_view()}
														</ul>
													</details>
												</li>
											}.into_any()
										}
									}).collect_view()}
								</ul>
							</div>
						}
					}).collect_view()}
				</nav>
				<a class="book-home" href="/">
					<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M19 12H5m6-6-6 6 6 6" /></svg>
					"Back to monochange.dev"
				</a>
			</aside>
			<article class="book-article">
				<nav class="book-breadcrumbs" aria-label="Breadcrumb">
					<a href="/book">"Docs"</a>
					<span aria-hidden="true">"/"</span>
					{(section != "Overview").then(|| view! { <span>{section}</span><span aria-hidden="true">"/"</span> })}
					<span aria-current="page">{leaf_title}</span>
				</nav>
				{(!mobile_toc.is_empty()).then(|| view! {
					<details class="book-mobile-toc">
						<summary>
							<span>"On this page"</span>
							<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="m9 6 6 6-6 6" /></svg>
						</summary>
						<ul>
							{mobile_toc.into_iter().map(|heading| {
								view! {
									<li>
										<a href=format!("#{}", heading.id) data-level=heading.level.to_string()>
											{heading.text}
										</a>
									</li>
								}
							}).collect_view()}
						</ul>
					</details>
				})}
				<div class="book-prose" inner_html=chapter.html on:click=copy_code />
				<p id="book-copy-status" class="sr-only" role="status"></p>
				<footer class="book-article-footer">
					<a class="book-edit" href=format!("https://github.com/monochange/monochange/blob/main/docs/src/{}", chapter.source)>
						<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9" /><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" /></svg>
						"Edit this chapter on GitHub"
					</a>
				</footer>
				<nav class="book-pagination" aria-label="Adjacent chapters">
					{chapter.previous.map(|link| view! {
						<a href=link.href rel="prev" class="book-page-card is-previous">
							<span class="book-page-card-label">"← Previous"</span>
							<span class="book-page-card-title">{link.title}</span>
						</a>
					})}
					{chapter.next.map(|link| view! {
						<a href=link.href rel="next" class="book-page-card is-next">
							<span class="book-page-card-label">"Next →"</span>
							<span class="book-page-card-title">{link.title}</span>
						</a>
					})}
				</nav>
			</article>
			{(!toc.is_empty()).then(|| view! {
				<aside class="book-toc">
					<nav aria-labelledby="book-toc-title">
						<p id="book-toc-title" class="book-toc-title">"On this page"</p>
						<ul>
							{toc.into_iter().map(|heading| {
								let id = heading.id.clone();
								view! {
									<li>
										<a
											href=format!("#{}", heading.id)
											data-level=heading.level.to_string()
											class:is-active=move || active_heading.with(|active| *active == id)
										>
											{heading.text}
										</a>
									</li>
								}
							}).collect_view()}
						</ul>
					</nav>
				</aside>
			})}
		</div>
	}
}

/// Copy a code block's text when its copy button is clicked.
#[allow(clippy::needless_pass_by_value)]
fn copy_code(event: leptos::ev::MouseEvent) {
	// patch-coverage:ignore-start -- the clipboard and DOM only exist in the browser.
	#[cfg(target_arch = "wasm32")]
	browser::copy_code(&event);
	#[cfg(not(target_arch = "wasm32"))]
	let _ = event;
	// patch-coverage:ignore-end
}

#[component]
fn SearchIcon() -> impl IntoView {
	view! {
		<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
	}
}

/// Where a search request stands.
///
/// The server render only ever shows [`SearchState::Idle`]; the browser moves
/// through the other states as the reader types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchState {
	/// No query long enough to search yet.
	Idle,
	/// A request is in flight and no earlier results are on screen.
	Loading,
	/// The latest request finished with these hits.
	Done(Vec<BookSearchHit>),
	/// The latest request failed.
	Failed,
}

/// Split `text` into plain and highlighted runs for every query term.
pub(crate) fn highlight(text: &str, query: &str) -> Vec<(String, bool)> {
	let lower = text.to_ascii_lowercase();
	let terms = query
		.split_whitespace()
		.map(str::to_ascii_lowercase)
		.filter(|term| !term.is_empty())
		.collect::<Vec<_>>();
	let mut marked = vec![false; text.len()];
	for term in &terms {
		let mut from = 0;
		while let Some(found) = lower[from..].find(term.as_str()) {
			let start = from + found;
			let end = start + term.len();
			marked[start..end].iter_mut().for_each(|byte| *byte = true);
			from = end;
		}
	}

	let mut runs: Vec<(String, bool)> = Vec::new();
	for (index, character) in text.char_indices() {
		let highlighted = marked[index];
		match runs.last_mut() {
			Some((run, state)) if *state == highlighted => run.push(character),
			_ => runs.push((character.to_string(), highlighted)),
		}
	}
	runs
}

fn highlighted_view(text: &str, query: &str) -> impl IntoView + use<> {
	highlight(text, query)
		.into_iter()
		.map(|(run, highlighted)| {
			if highlighted {
				view! { <mark>{run}</mark> }.into_any()
			} else {
				run.into_any()
			}
		})
		.collect_view()
}

#[component]
fn BookSearch(open: RwSignal<bool>) -> impl IntoView {
	let query = RwSignal::new(String::new());
	let state = RwSignal::new(SearchState::Idle);
	let active = RwSignal::new(0_usize);
	let input = NodeRef::<leptos::html::Input>::new();
	let navigate = leptos_router::hooks::use_navigate();

	// patch-coverage:ignore-start -- requests, focus, and scrolling only run in the browser after hydration.
	#[cfg(target_arch = "wasm32")]
	browser::search_effects(open, query, state, active, input);
	// patch-coverage:ignore-end

	let hits = move || {
		match state.get() {
			SearchState::Done(hits) => group_search_hits(hits),
			_ => Vec::new(),
		}
	};
	let select = move |index: usize| {
		let href = match state.get_untracked() {
			SearchState::Done(hits) => {
				group_search_hits(hits)
					.get(index)
					.map(|hit| hit.href.clone())
			}
			_ => None,
		};
		if let Some(href) = href {
			open.set(false);
			navigate(&href, leptos_router::NavigateOptions::default());
		}
	};
	let clear_query = move |_| {
		query.set(String::new());
		state.set(SearchState::Idle);
		#[cfg(target_arch = "wasm32")]
		if let Some(field) = input.get_untracked() {
			field.set_value("");
			let _ = field.focus();
		}
	};
	let on_keydown = move |event: leptos::ev::KeyboardEvent| {
		let count = match state.get_untracked() {
			SearchState::Done(hits) => hits.len(),
			_ => 0,
		};
		match event.key().as_str() {
			"Escape" => open.set(false),
			"ArrowDown" if count > 0 => {
				event.prevent_default();
				active.update(|index| *index = (*index + 1) % count);
			}
			"ArrowUp" if count > 0 => {
				event.prevent_default();
				active.update(|index| *index = (*index + count - 1) % count);
			}
			"Enter" if count > 0 => {
				event.prevent_default();
				select(active.get_untracked());
			}
			_ => {}
		}
	};

	view! {
		<div class="book-search" class:is-open=move || open.get() hidden=move || !open.get()>
			<div class="book-search-backdrop" on:click=move |_| open.set(false)></div>
			<div class="book-search-dialog" role="dialog" aria-modal="true" aria-label="Search the docs">
				<div class="book-search-field">
					<SearchIcon />
					<input
						node_ref=input
						type="search"
						placeholder="Search the docs"
						aria-label="Search the docs"
						autocomplete="off"
						spellcheck="false"
						role="combobox"
						aria-expanded=move || matches!(state.get(), SearchState::Done(ref hits) if !hits.is_empty()).to_string()
						aria-controls="book-search-results"
						aria-autocomplete="list"
						aria-activedescendant=move || {
							matches!(state.get(), SearchState::Done(ref hits) if !hits.is_empty())
								.then(|| format!("book-search-hit-{}", active.get()))
						}
						on:input=move |event| query.set(event_target_value(&event))
						on:keydown=on_keydown
					/>
					<button
						type="button"
						class="book-search-clear"
						aria-label="Clear search"
						hidden=move || query.with(String::is_empty)
						on:click=clear_query
					>
						"×"
					</button>
					<button type="button" class="book-search-close" on:click=move |_| open.set(false)>
						<kbd>"Esc"</kbd>
						<span class="sr-only">"Close search"</span>
					</button>
				</div>
				<div class="book-search-body">
					{move || {
						let text = query.get();
						match state.get() {
							SearchState::Idle => view! {
								<div class="book-search-idle">
									<p class="book-search-empty">"Search every chapter: commands, configuration keys, and guides."</p>
									<p class="book-search-quick-title">"Popular chapters"</p>
									<ul class="book-search-quick">
										{QUICK_JUMPS.iter().map(|&(title, section, href)| {
											view! {
												<li>
													<a href=href class="book-search-hit" on:click=move |_| open.set(false)>
														<span class="book-search-hit-title">{title}</span>
														<span class="book-search-hit-snippet">{section}</span>
													</a>
												</li>
											}
										}).collect_view()}
									</ul>
								</div>
							}.into_any(),
							SearchState::Loading if hits().is_empty() => view! {
								<p class="book-search-empty" role="status">"Searching…"</p>
							}.into_any(),
							SearchState::Failed => view! {
								<p class="book-search-empty" role="alert">"Search is unavailable right now. Please try again."</p>
							}.into_any(),
							SearchState::Done(hits) if hits.is_empty() => view! {
								<p class="book-search-empty" role="status">"No results for “"{text}"”."</p>
							}.into_any(),
							_ => ().into_any(),
						}
					}}
					<ul id="book-search-results" class="book-search-results" role="listbox" aria-label="Search results">
						{move || {
							let text = query.get_untracked();
							let mut previous_chapter = String::new();
							hits()
								.into_iter()
								.enumerate()
								.map(|(index, hit)| {
									let group = (hit.chapter != previous_chapter).then(|| {
										view! {
											<li class="book-search-group" role="presentation">
												<span>{hit.section.clone()}</span>
												{hit.chapter.clone()}
											</li>
										}
									});
									previous_chapter.clone_from(&hit.chapter);
									let title = hit.heading.clone().unwrap_or_else(|| hit.chapter.clone());
									view! {
										{group}
										<li role="presentation">
											<a
												id=format!("book-search-hit-{index}")
												href=hit.href
												class="book-search-hit"
												role="option"
												aria-selected=move || (active.get() == index).to_string()
												on:mousemove=move |_| active.set(index)
												on:click=move |_| open.set(false)
											>
												<span class="book-search-hit-title">{highlighted_view(&title, &text)}</span>
												<span class="book-search-hit-snippet">{highlighted_view(&hit.snippet, &text)}</span>
											</a>
										</li>
									}
								})
								.collect_view()
						}}
					</ul>
				</div>
				<div class="book-search-footer" aria-hidden="true">
					<span><kbd>"↑"</kbd><kbd>"↓"</kbd>" to navigate"</span>
					<span><kbd>"↵"</kbd>" to open"</span>
					<span><kbd>"Esc"</kbd>" to close"</span>
				</div>
			</div>
		</div>
	}
}

/// Browser-only behaviour: scroll tracking, focus, clipboard, and search requests.
#[cfg(target_arch = "wasm32")]
mod browser {
	use std::time::Duration;

	use leptos::prelude::*;
	use wasm_bindgen::JsCast;

	use super::SearchState;
	use crate::server_fns::book::search_book;

	/// How long typing must pause before a search request is sent.
	const SEARCH_DEBOUNCE: Duration = Duration::from_millis(180);
	/// Distance below the viewport top at which a heading becomes current.
	const HEADING_OFFSET: f64 = 140.0;

	pub(super) fn chapter_effects(
		toc_ids: Vec<String>,
		active_heading: RwSignal<String>,
		menu_open: ReadSignal<bool>,
	) {
		// Reveal the current chapter in the sidebar and honour the URL hash once content exists.
		Effect::new(move || {
			let _ = request_animation_frame(|| {
				let document = document();
				if let (Some(sidebar), Some(link)) = (
					document.get_element_by_id("book-sidebar"),
					document
						.query_selector(".book-nav a[aria-current=page]")
						.ok()
						.flatten()
						.and_then(|link| link.dyn_into::<web_sys::HtmlElement>().ok()),
				) {
					let top =
						f64::from(link.offset_top()) - f64::from(sidebar.client_height()) / 2.0;
					sidebar.set_scroll_top(top.max(0.0) as i32);
				}
				// Code that fits its box needs no scroll stop or landmark.
				let mut index = 1;
				while let Some(block) = document.get_element_by_id(&format!("code-block-{index}")) {
					if block.scroll_width() <= block.client_width() {
						for attribute in ["tabindex", "role", "aria-label"] {
							let _ = block.remove_attribute(attribute);
						}
					}
					index += 1;
				}
				if let Ok(hash) = window().location().hash()
					&& let Some(target) = hash
						.strip_prefix('#')
						.filter(|id| !id.is_empty())
						.and_then(|id| document.get_element_by_id(id))
				{
					target.scroll_into_view();
				}
			});
		});

		// Lock page scrolling behind the open chapter drawer.
		Effect::new(move || {
			let open = menu_open.get();
			if let Some(body) = document().body() {
				let _ = body
					.class_list()
					.toggle_with_force("book-drawer-open", open);
			}
		});
		on_cleanup(|| {
			if let Some(body) = document().body() {
				let _ = body.class_list().remove_1("book-drawer-open");
			}
		});

		if toc_ids.is_empty() {
			return;
		}

		// Keep the active outline item visible inside long "On this page" rails.
		Effect::new(move || {
			let id = active_heading.get();
			if id.is_empty() {
				return;
			}
			if let Some(link) = document()
				.query_selector(".book-toc a.is-active")
				.ok()
				.flatten()
			{
				let options = web_sys::ScrollIntoViewOptions::new();
				options.set_block(web_sys::ScrollLogicalPosition::Nearest);
				link.scroll_into_view_with_scroll_into_view_options(&options);
			}
		});

		let update = move || {
			let document = document();
			let mut current = toc_ids.first().cloned().unwrap_or_default();
			for id in &toc_ids {
				match document.get_element_by_id(id) {
					Some(element) if element.get_bounding_client_rect().top() <= HEADING_OFFSET => {
						current.clone_from(id);
					}
					Some(_) => break,
					None => {}
				}
			}
			if active_heading.get_untracked() != current {
				active_heading.set(current);
			}
		};
		update();
		let scheduled = StoredValue::new(false);
		let handle = window_event_listener(leptos::ev::scroll, move |_| {
			if scheduled.get_value() {
				return;
			}
			scheduled.set_value(true);
			let update = update.clone();
			let _ = request_animation_frame(move || {
				scheduled.set_value(false);
				update();
			});
		});
		on_cleanup(move || handle.remove());
	}

	pub(super) fn copy_code(event: &leptos::ev::MouseEvent) {
		let Some(button) = event
			.target()
			.and_then(|target| target.dyn_into::<web_sys::Element>().ok())
			.and_then(|element| element.closest(".code-copy").ok().flatten())
		else {
			return;
		};
		let Some(code) = button
			.closest(".code-block")
			.ok()
			.flatten()
			.and_then(|block| block.query_selector("pre").ok().flatten())
			.and_then(|pre| pre.text_content())
		else {
			return;
		};
		let _ = window().navigator().clipboard().write_text(&code);
		// The button's static label hides its text change, so a status
		// region announces the copy.
		if let Some(status) = document().get_element_by_id("book-copy-status") {
			status.set_text_content(Some("Copied to clipboard"));
		}
		button.set_text_content(Some("Copied"));
		let _ = button.class_list().add_1("is-copied");
		let _ = set_timeout(
			move || {
				if let Some(status) = document().get_element_by_id("book-copy-status") {
					status.set_text_content(Some(""));
				}
				button.set_text_content(Some("Copy"));
				let _ = button.class_list().remove_1("is-copied");
			},
			Duration::from_secs(2),
		);
	}

	pub(super) fn search_effects(
		open: RwSignal<bool>,
		query: RwSignal<String>,
		state: RwSignal<SearchState>,
		active: RwSignal<usize>,
		input: NodeRef<leptos::html::Input>,
	) {
		// Show the shortcut for the reader's platform.
		let mac = window()
			.navigator()
			.platform()
			.is_ok_and(|platform| platform.to_ascii_lowercase().contains("mac"));
		if let Some(root) = document().document_element() {
			let _ = root.class_list().toggle_with_force("is-mac", mac);
		}

		// Focus the field on open, restore previous focus on close, and lock page scroll.
		let previous_focus = StoredValue::new_local(None::<web_sys::HtmlElement>);
		Effect::new(move |was_open: Option<bool>| {
			let is_open = open.get();
			if let Some(body) = document().body() {
				let _ = body
					.class_list()
					.toggle_with_force("book-search-open", is_open);
			}
			if is_open {
				if was_open != Some(true) {
					let active_el = document()
						.active_element()
						.and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
					previous_focus.set_value(active_el);
				}
				let _ = request_animation_frame(move || {
					if let Some(field) = input.get_untracked() {
						let _ = field.focus();
						field.select();
					}
				});
			} else if was_open == Some(true)
				&& let Some(target) = previous_focus.get_value()
			{
				previous_focus.set_value(None);
				let _ = target.focus();
			}
			is_open
		});
		on_cleanup(|| {
			if let Some(body) = document().body() {
				let _ = body.class_list().remove_1("book-search-open");
			}
		});

		// Debounce typing, then discard responses that a newer query superseded.
		let pending = StoredValue::new(None::<TimeoutHandle>);
		let generation = StoredValue::new(0_u64);
		Effect::new(move || {
			let text = query.get().trim().to_owned();
			if let Some(handle) = pending.get_value() {
				handle.clear();
			}
			generation.update_value(|value| *value += 1);
			let current = generation.get_value();
			if text.len() < 2 {
				state.set(SearchState::Idle);
				return;
			}
			if !matches!(state.get_untracked(), SearchState::Done(_)) {
				state.set(SearchState::Loading);
			}
			let handle = set_timeout(
				move || {
					leptos::task::spawn_local(async move {
						let result = search_book(text).await;
						if generation.get_value() != current {
							return;
						}
						active.set(0);
						state.set(match result {
							Ok(hits) => SearchState::Done(hits),
							Err(_) => SearchState::Failed,
						});
					});
				},
				SEARCH_DEBOUNCE,
			);
			pending.set_value(handle.ok());
		});

		// Keep the highlighted result visible while moving through the list.
		Effect::new(move || {
			let index = active.get();
			if let Some(hit) = document().get_element_by_id(&format!("book-search-hit-{index}")) {
				let options = web_sys::ScrollIntoViewOptions::new();
				options.set_block(web_sys::ScrollLogicalPosition::Nearest);
				hit.scroll_into_view_with_scroll_into_view_options(&options);
			}
		});
	}
}

/// The description a shared chapter link shows: the first paragraph that
/// stands on its own, as plain text cut at a word near 155 characters. A
/// paragraph that only introduces a list or example (ending in a colon)
/// keeps its earlier sentences, or is skipped when it has none.
pub(crate) fn chapter_description(html: &str) -> String {
	const FALLBACK: &str = "The monochange docs: plan releases across Cargo, npm, Dart, Python, Go, and more, from changesets to published packages.";
	const LIMIT: usize = 155;
	// Only the chapter's introduction describes the whole chapter.
	let introduction = html.split("<h2").next().unwrap_or(html);
	let text = introduction.split("<p>").skip(1).find_map(|rest| {
		let paragraph = rest.split("</p>").next().unwrap_or(rest);
		standalone_text(&plain_text(paragraph))
	});
	let Some(text) = text else {
		return FALLBACK.to_owned();
	};
	if text.chars().count() <= LIMIT {
		return text;
	}
	let cut: String = text.chars().take(LIMIT).collect();
	let mut cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
	// Never end inside a parenthesis the reader can't see closed.
	if cut.matches('(').count() > cut.matches(')').count() {
		cut = cut.rsplit_once(" (").map_or(cut, |(head, _)| head);
	}
	format!("{}…", cut.trim_end_matches([',', ';', ':', '.']))
}

/// `html` without tags, entities decoded and whitespace collapsed.
fn plain_text(html: &str) -> String {
	let mut text = String::with_capacity(html.len());
	let mut in_tag = false;
	for character in html.chars() {
		match character {
			'<' => in_tag = true,
			'>' => in_tag = false,
			_ if !in_tag => text.push(character),
			_ => {}
		}
	}
	let text = text
		.replace("&amp;", "&")
		.replace("&quot;", "\"")
		.replace("&#39;", "'")
		.replace("&lt;", "<")
		.replace("&gt;", ">");
	text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The part of a paragraph that reads on its own, or `None` for a lead-in
/// or a fragment too short to describe a page.
fn standalone_text(text: &str) -> Option<String> {
	// A lead-in into a list reads as a sentence once it ends in a full stop;
	// with earlier sentences, those stand on their own instead.
	let text = if let Some(lead) = text.strip_suffix(':') {
		match lead.rsplit_once(". ") {
			Some((head, _)) => format!("{head}."),
			None => format!("{lead}."),
		}
	} else {
		text.to_owned()
	};
	(text.split_whitespace().count() >= 4).then_some(text)
}

#[cfg(test)]
#[path = "__tests__/book_tests.rs"]
mod tests;
