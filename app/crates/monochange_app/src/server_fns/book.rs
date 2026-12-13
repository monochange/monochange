//! Book content delivered by the server to the shared website shell.

use leptos::server;
pub use monochange_shared::BookChapter;
pub use monochange_shared::BookHeading;
pub use monochange_shared::BookPage;
pub use monochange_shared::BookSearchHit;
pub use monochange_shared::ChapterLink;

/// Read a chapter from the book shipped with this app build.
// Leptos server functions require an async signature.
#[allow(clippy::unused_async)]
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "book")
)]
#[server(endpoint = "get_book_page")]
pub async fn get_book_page(chapter: String) -> Result<Option<BookPage>, server_fn::ServerFnError> {
	let book = crate::book::compiled_book().map_err(server_fn::ServerFnError::new)?;
	let index = crate::book::compiled_index().map_err(server_fn::ServerFnError::new)?;
	Ok(book.chapter(&chapter).map(|chapter| {
		BookPage {
			chapter: chapter.clone(),
			navigation: index.navigation.clone(),
		}
	}))
}

/// Search every chapter of the book shipped with this app build.
// Leptos server functions require an async signature.
#[allow(clippy::unused_async)]
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "book")
)]
#[server(endpoint = "search_book")]
pub async fn search_book(query: String) -> Result<Vec<BookSearchHit>, server_fn::ServerFnError> {
	let index = crate::book::compiled_index().map_err(server_fn::ServerFnError::new)?;
	Ok(index.search(&query, crate::book::SEARCH_LIMIT))
}
