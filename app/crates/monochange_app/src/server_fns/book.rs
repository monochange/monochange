//! Search in the book that ships with this build.
//!
//! The page script of the docs calls it as the reader types.

use leptoskit_rpc as rpc;
use monochange_shared::BookSearchHit;

use super::operations;
use crate::book;

/// Every chapter and section that matches `query`, best first.
///
/// # Arguments
///
/// * `query` - The words to look for.
///
/// # Errors
///
/// `500` when the compiled book can't be read.
#[rpc::api(tag = "book")]
#[rpc::action(max_body = 16KiB)]
#[allow(clippy::unused_async)] // actions are async
pub async fn search_book(_cx: &rpc::ActionCx, query: String) -> rpc::Result<Vec<BookSearchHit>> {
	let index = book::compiled_index().map_err(rpc::Error::server)?;

	Ok(index.search(&query, book::SEARCH_LIMIT))
}

/// Whether `path` is the search.
#[must_use]
pub fn is_search_path(path: &str) -> bool {
	operations::serves(path, "search_book")
}
