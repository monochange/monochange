---
monochange_app: breaking
---

# Render the public pages with leptoskit's web runtime

`/`, `/install`, `/pricing`, `/changelog`, `/book`, and `/login` are now HTML built with [`leptoskit_web`](https://docs.rs/leptoskit_web/0.5.1) in `monochange_app::site`, instead of Leptos components. Markup, styles, addresses, and the inline page script stay the same. Dashboard, account, sign-in callback, and workspace pages still render through Leptos.

- **New shell:** `monochange_projects::site` holds the document head, header, footer, and error page. A page is a function that returns a `Page`, and its handler answers with `page.respond(&shell, &visit)`.
- **Whole responses:** a public page is sent as one finished document with a `content-length`. The changelog's version links arrive in place instead of being streamed after the rest.
- **Sign-in aliases:** spellings such as `/./login` answer `404` without starting a GitHub sign-in. They used to answer `404` and set the sign-in cookie anyway.

**Migration for Rust code that uses the old pages:** `monochange_app::pages::{home, book, install, pricing, changelog}` and `typed_routes::is_deferred_public_path` are gone. Mount `monochange_app::site::router`, or build one page from its function:

```rust
// Before
view! { <monochange_app::pages::home::HomePage /> }

// After
monochange_app::site::home::page(&visit.account).respond(&shell, &visit)
```

Use `monochange_shared::routing::is_public_ssr_path` to tell the public pages from the ones that hydrate.
