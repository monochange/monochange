---
monochange_app: feat
monochange_extension: patch
---

# Add book search and heading outlines to the book API

The book now has a `search_book` server function (`POST /api/search_book`, tag `book`). It takes `{ "query": "…" }` and returns up to 20 `BookSearchHit { chapter, section, heading, href, snippet }` values. Every term in the query has to match. Results are ranked by matches in the chapter title, then section headings, then body text, with at most four hits per chapter. `href` links to the heading anchor, and `snippet` is plain text centred on the first match. Queries shorter than two characters return nothing. Queries are capped at 100 bytes and eight terms, and the anonymous server-function rate limit applies.

`monochange_app::book` adds `BookIndex`, which holds the navigation (`navigation: Vec<ChapterLink>`) and a private search index, with `BookIndex::search(query, limit)`. Build it with `Book::read_indexed(files) -> Result<(Book, BookIndex), String>`, or use the process-wide `compiled_index()` that sits beside `compiled_book()`. `Book` and `Book::read` are unchanged.

The DTOs in `monochange_shared::book` gain fields that are additive and default when missing, so the extension, which shares the crate, needs no changes:

- `ChapterLink.depth` records how deeply a chapter is nested in `docs/src/SUMMARY.md`.
- `BookChapter.headings` lists `BookHeading { level, text, id }` for the chapter's headings, in order.

Rendered chapters now include:

- heading anchor links;
- a language label and copy button on every fenced code block;
- a `table-wrap` scroll container around tables;
- TOML highlighting, from a bundled `syntaxes/toml.sublime-syntax` grammar.

The ammonia allow-list adds `button[type]` and `aria-label` for these. `docs/src/SUMMARY.md` splits the old "User Guide" part into "Get started", "Core concepts", "Feedback", and "Advanced". Chapter order and URLs are unchanged.
