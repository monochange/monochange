//! Navigation chrome coverage for home vs interior routes, and the signed-in
//! account controls both browser entries share.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods)]

use super::*;

fn user(avatar: Option<&str>) -> SessionUser {
	SessionUser {
		github_id: 101,
		github_login: "octo-cat".to_owned(),
		github_avatar_url: avatar.map(str::to_owned),
		plan_tier: "free".to_owned(),
	}
}

#[test]
fn escape_closes_mobile_navigation_and_the_account_menus() {
	let runtime = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.unwrap();
	runtime.block_on(async {
		Owner::new().with(|| {
			let (mobile_open, set_mobile_open) = signal(true);
			let (desktop, mobile) = (AccountMenu::new(), AccountMenu::new());
			close_menus_on_key("Enter", set_mobile_open, desktop, mobile);
			assert!(mobile_open.get());
			close_menus_on_key("Escape", set_mobile_open, desktop, mobile);
			assert!(!mobile_open.get());
		});
	});
}

#[test]
fn a_route_change_collapses_an_open_mobile_panel_without_moving_focus() {
	let runtime = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.unwrap();
	runtime.block_on(async {
		Owner::new().with(|| {
			let (mobile_open, set_mobile_open) = signal(true);
			let (desktop, mobile) = (AccountMenu::new(), AccountMenu::new());
			// The browser effect runs exactly this collapse when the route
			// changes: the panel closes and neither toggle is refocused.
			close_menus(set_mobile_open, desktop, mobile, false);
			assert!(!mobile_open.get());
		});
	});
}

#[test]
fn sections_mark_the_current_page_and_every_book_chapter() {
	assert!(section_is_current("/install", "/install"));
	assert!(!section_is_current("/install/more", "/install"));
	assert!(section_is_current("/book", BOOK_URL));
	assert!(section_is_current("/book/guide/intro", BOOK_URL));
	assert!(!section_is_current("/pricing", BOOK_URL));
}

#[tokio::test]
async fn navbar_on_home_uses_hero_chrome() {
	let html = crate::tests::render_at("/", || view! { <NavBar /> }).await;
	assert!(html.contains("bg-hero text-mist"));
	assert!(html.contains("Skip to content"));
	assert!(html.contains("aria-label=\"Main navigation\""));
}

#[tokio::test]
async fn navbar_off_home_uses_page_chrome() {
	let html = crate::tests::render_at("/install", || view! { <NavBar /> }).await;
	assert!(html.contains("border-rule bg-page"));
	assert!(html.contains("aria-current=\"page\">Install</a>"), "{html}");
}

#[tokio::test]
async fn projects_navigation_leaves_the_product_entry_for_website_links() {
	let html = crate::tests::render_at("/projects", || view! { <NavBar /> }).await;
	assert!(
		html.contains("href=\"/install\" target=\"_self\""),
		"{html}"
	);
	assert!(html.contains("href=\"/book\" target=\"_self\""), "{html}");
}

#[tokio::test]
async fn the_account_menu_holds_every_account_action_behind_one_toggle() {
	let html = crate::tests::render_at("/projects/acme", || {
		view! { <AccountControls user=user(None) sign_out=ServerAction::new() menu=AccountMenu::new() /> }
	})
	.await;

	// Inside the workspace: the projects action marks the current section.
	assert!(
		html.contains("href=\"/projects\" target=\"_self\" aria-current=\"true\""),
		"{html}"
	);
	assert!(html.contains("bg-brand-100 text-brand-800"), "{html}");
	assert!(html.contains("<details class=\"group relative"), "{html}");
	assert!(
		html.contains("<span class=\"sr-only\">Account menu, </span>Signed in as</span>"),
		"{html}"
	);
	assert!(
		html.contains("<span class=\"block truncate\">octo-cat</span>"),
		"{html}"
	);
	// Account pages belong to the website entry: document navigations.
	assert!(
		html.contains("href=\"/dashboard\" target=\"_self\""),
		"{html}"
	);
	assert!(
		html.contains("href=\"/account\" target=\"_self\""),
		"{html}"
	);
	assert!(html.contains(">Account and devices</a>"), "{html}");
	assert!(html.contains(">Sign out</button>"), "{html}");
	// Without a GitHub avatar the toggle shows the login's initial.
	assert!(html.contains(">O</span>"), "{html}");
}

#[tokio::test]
async fn the_account_menu_on_the_website_keeps_navigation_client_side() {
	let hydrated = crate::tests::render_at("/dashboard", || {
		view! { <AccountControls user=user(Some("https://avatars.example/octo.png")) sign_out=ServerAction::new() menu=AccountMenu::new() /> }
	})
	.await;

	assert!(!hydrated.contains("aria-current"), "{hydrated}");
	assert!(
		hydrated.contains("bg-brand-100 text-brand-800"),
		"{hydrated}"
	);
	assert!(
		!hydrated.contains("href=\"/dashboard\" target"),
		"{hydrated}"
	);
	assert!(!hydrated.contains("href=\"/account\" target"), "{hydrated}");
	assert!(
		hydrated.contains("href=\"/projects\" target=\"_self\""),
		"{hydrated}"
	);
	assert!(
		hydrated.contains("src=\"https://avatars.example/octo.png\""),
		"{hydrated}"
	);

	// Pure-SSR public pages cross into the hydrated website entry with a
	// document navigation so /dashboard and /account boot their WASM runtime.
	let public = crate::tests::render_at("/", || {
		view! { <AccountControls user=user(Some("https://avatars.example/octo.png")) sign_out=ServerAction::new() menu=AccountMenu::new() /> }
	})
	.await;
	assert!(public.contains("bg-brand-700 text-white"), "{public}");
	assert!(
		public.contains("href=\"/dashboard\" target=\"_self\""),
		"{public}"
	);
	assert!(
		public.contains("href=\"/account\" target=\"_self\""),
		"{public}"
	);
}

#[tokio::test]
async fn one_account_component_lays_out_for_the_wide_header_and_the_mobile_panel() {
	let html = crate::tests::render_at("/install", || {
		view! { <AccountControls user=user(None) sign_out=ServerAction::new() menu=AccountMenu::new() /> }
	})
	.await;

	// Wide screens: an avatar pill whose open menu closes on an outside click.
	assert!(
		html.contains("min-[1024px]:group-open:before:fixed"),
		"{html}"
	);
	assert!(html.contains("min-[1024px]:sr-only"), "{html}");
	// Mobile panel: the toggle names the account, rows open in place, and the
	// projects action closes the list as a full-width button.
	assert!(html.contains("max-[1023px]:pl-11"), "{html}");
	assert!(
		html.contains("max-[1023px]:mt-4 max-[1023px]:w-full max-[1023px]:order-last"),
		"{html}"
	);
}

#[tokio::test]
async fn navbar_erases_its_view_type_at_the_component_boundary() {
	let view_size = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let view_type = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
	let size_capture = view_size.clone();
	let type_capture = view_type.clone();

	let _ = crate::tests::render_at("/", move || {
		let nav = view! { <NavBar /> };
		size_capture.store(
			std::mem::size_of_val(&nav),
			std::sync::atomic::Ordering::SeqCst,
		);
		*type_capture.lock().unwrap() = std::any::type_name_of_val(&nav).to_owned();
		nav
	})
	.await;

	let actual_size = view_size.load(std::sync::atomic::Ordering::SeqCst);
	let actual_type = view_type.lock().unwrap().clone();
	assert_eq!(
		actual_size,
		std::mem::size_of::<View<AnyView>>(),
		"NavBar must erase its view tree into AnyView so debug wasm hydration stays within the 1 MiB shadow stack (got {actual_size} bytes for `{actual_type}`)",
	);
	assert!(
		actual_type.contains("AnyView"),
		"NavBar must return an erased AnyView, got `{actual_type}`",
	);
}
