use super::*;

#[test]
fn real_book_has_all_listed_chapters_and_working_internal_links() {
	let book = compiled_book().unwrap();
	assert!(book.chapters.len() > 40);

	for chapter in &book.chapters {
		assert!(!chapter.html.contains("href=\"../"));
		assert!(!chapter.html.contains("href=\"./"));
		assert!(!chapter.html.contains("<script"));
		assert!(!chapter.html.contains("javascript:"));

		for link in chapter.html.split("href=\"").skip(1) {
			let destination = link.split('"').next().unwrap();
			let path = destination.split(['?', '#']).next().unwrap();

			if path == "/book" || path.starts_with("/book/") {
				assert!(
					book.chapters.iter().any(|target| target.href == path),
					"{} links to missing chapter {destination}",
					chapter.source
				);
			}
		}
	}

	let root = book.chapter("").unwrap();
	assert!(
		root.html
			.contains("src=\"/book-assets/branding/logo-280.png\"")
	);
	assert!(root.previous.is_none());
	assert!(root.next.is_some());
	assert!(book.chapter("missing").is_none());
	assert!(book.chapter("readme").is_none());
	assert!(book.chapter("index").is_none());
}

#[test]
fn precompiled_book_assets_lookup_serves_allowed_extensions_only() {
	let (mime, etag, bytes) = book_asset_entry("branding/logo-280.png").unwrap();
	assert_eq!(mime, "image/png");
	assert!(etag.starts_with('"') && etag.ends_with('"'));
	assert_eq!(etag.len(), 34);
	assert!(!bytes.is_empty());

	assert!(book_asset_entry("SUMMARY.md").is_none());
	assert!(book_asset_entry("missing.png").is_none());
}

#[test]
fn chapter_href_normalizes_readme_index_and_nested_paths() {
	assert_eq!(chapter_href("readme.md"), "/book");
	assert_eq!(chapter_href("index.md"), "/book");
	assert_eq!(chapter_href("guide/first.md"), "/book/guide/first");
}

#[test]
fn compiled_index_search_ranks_results_and_respects_limits() {
	let index = compiled_index().unwrap();
	assert!(index.navigation.len() > 40);

	assert!(index.search("", SEARCH_LIMIT).is_empty());
	assert!(index.search("a", SEARCH_LIMIT).is_empty());

	let hits = index.search("changeset", SEARCH_LIMIT);
	assert!(!hits.is_empty());
	assert!(hits.len() <= SEARCH_LIMIT);
	for hit in &hits {
		assert!(!hit.chapter.is_empty());
		assert!(hit.href.starts_with("/book"));
		assert!(!hit.snippet.is_empty());
	}

	let phrase_hits = index.search("release plan", 5);
	assert!(!phrase_hits.is_empty());
	assert!(phrase_hits.len() <= 5);

	// Long queries are safely truncated on UTF-8 boundaries.
	let long_query = "é".repeat(120);
	let _ = index.search(&long_query, 5);
}

#[test]
fn snippet_adds_ellipses_around_mid_text_matches() {
	let text = "introductory words before the main content ".repeat(10)
		+ "targetword "
		+ &"trailing words after the main content ".repeat(10);
	let lower = text.to_ascii_lowercase();
	let terms = search_terms("targetword");
	let result = snippet(&text, &lower, "targetword", &terms);
	assert!(result.starts_with('…'));
	assert!(result.ends_with('…'));
	assert!(result.contains("targetword"));
}

#[test]
fn deflated_book_assets_include_json_schemas_and_reject_corrupt_payloads() {
	let (mime, etag, bytes) = book_asset_entry("schemas/monochange.schema.json").unwrap();
	assert_eq!(mime, "application/json");
	assert!(etag.starts_with('"') && etag.ends_with('"'));
	assert!(bytes.starts_with(b"{"));

	assert!(decode_book(&[]).is_err());
	assert!(decode_book(b"not-deflate").is_err());
	assert!(decode_book_assets(&[]).is_err());

	let compress = |raw: &[u8]| {
		let mut encoder =
			flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
		std::io::Write::write_all(&mut encoder, raw).unwrap();
		encoder.finish().unwrap()
	};
	assert!(decode_book(&compress(&0_u32.to_le_bytes())).is_err());
	let mut reader = PayloadReader::new(&[2_u8]);
	assert!(reader.read_opt_string().is_err());
	let mut reader = PayloadReader::new(&[]);
	assert!(reader.read_u8().is_err());
	assert!(reader.read_usize().is_err());
	let mut bad_utf8 = PayloadReader::new(&[1, 0, 0, 0, 0xff]);
	assert!(bad_utf8.read_string().is_err());
}
