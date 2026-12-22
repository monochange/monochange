---
monochange_app: breaking
monochange_extension: refactor
---

# Render the dashboard, account, connect, and sign-in pages with leptoskit's web runtime

`/dashboard`, `/account`, `/connect`, and `/auth/callback` are now HTML built with [`leptoskit_web`](https://docs.rs/leptoskit_web/0.5.1) in `monochange_app::site`, instead of Leptos components. With the public pages already converted, only the workspace pages below `/projects` still render through Leptos.

- **Forms have routes:** connecting a device, revoking one, signing out everywhere, and saving, testing, linking, or removing a model key each post to a route of their own. The answer is a whole page or a `303` redirect.
- **Page functions instead of `/api` endpoints:** the server functions that only these pages called are now plain functions that take the state and the user ID, and return `monochange_projects::server_fns::Refusal`. Their generated `/api/…` addresses are gone. Every RPC operation that the CLI, the extension, and the native apps call stays where it was.
- **One script:** `workspace.js` replaces only the parts of the page that a form changes, and filters the repository lists. The pages load no WASM.

**Migration for Rust code that uses the old pages:** `monochange_app::pages` is gone. Mount `monochange_app::site::router`. Pass the state and the user to the functions that used to read them from the request:

```rust
// Before
let devices = list_client_sessions().await?;
revoke_client_session(id).await?;

// After
let devices = list_client_sessions(&state, user_id).await?;
revoke_client_session(&state, user_id, &id).await?;
```

- `begin_sign_in` replaces `get_login_url`. `claim_sign_in` replaces `exchange_code`, and its `finish` exchanges the code.
- `installation_link` replaces `repository_connection`, and returns `None` when the GitHub App isn't set up.
- `connect_request` and `switch_connect_account` are gone. The routes of the connect page do their work.
- `UserModelKeysSection`, `RepositoryModelLinkControl`, `ModelKeysChanged`, and `focus_after_render` are gone, because their forms are part of the pages.
- `ConnectPreview`, `RepositoryConnectionStatus`, `Surface`, `surface_for_path`, and `is_public_ssr_path` are gone from `monochange_shared`. Every website page is plain HTML, so nothing has to tell them apart. The browser extension builds against the smaller crate and needs no change.
