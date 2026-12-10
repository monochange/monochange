---
monochange_app: fix
---

# Render GFM alerts in monochange_app book and preserve html classes on theme toggle

Updates `monochange_app`, `monochange_projects`, and the standalone mdBook theme to support richer book rendering while staying within asset budgets:

- **Book markdown pipeline (`build.rs` and `src/book.rs`)**: Enables `pulldown_cmark::Options::ENABLE_GFM`, transforms GFM alert blockquotes into `.book-callout` `<aside>` elements, converts task-list markers to styled spans, expands syntax language aliases (`ts`, `tsx`, `typescript`, `mjs`, `cjs`, `nu`, `dotenv`, `env`, `yml`), and expands `ammonia` sanitization allowlists for `<aside>`, `<kbd>`, and `aria-hidden`.
- **Book UI and stylesheets (`src/pages/book.rs`, `style/input.css`, `docs/theme/`)**: Adds per-chapter `<Meta name="description">`, collapsible `NavBranch` navigation, mobile TOC, chapter-grouped search results, and removes duplicate Tailwind `@source` and dead CSS rules while fixing `.book-mobilebar` viewport overflow.
- **Theme toggle and navigation checks**: Switches `monochange_projects::color_mode::apply_mode` to `classList` mutations so `.is-mac` survives theme toggles, replaces stray Tailwind gray/red/green utilities in `app.rs` with Ultraviolet tokens, and fixes the `.book-menu-button` selector in `scripts/verify-web-navigation.ts`.
