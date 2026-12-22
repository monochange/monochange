---
monochange_app: fix
---

# Serve bundle assets from immutable versioned URLs

Documents now reference the stylesheet, JavaScript and WASM as `/assets/<version>/pkg/…`, where the version is a hash of every built `/pkg` file. The current version is served with `Cache-Control: public, max-age=31536000, immutable`. Plain `/pkg/…` paths and URLs from another release still answer with `max-age=0, must-revalidate`, so existing links keep working and no proxy change is needed.

- **Stylesheet order.** The shell links the stylesheet ahead of the WASM preload, and the preload carries `fetchpriority="low"`.
- **Page cache.** `SsrCache` skips only requests that carry `__Host-monochange_session` or `Authorization`. Other cookies, such as the pending sign-in cookie that `/login` sets, no longer bypass it.
- **Book images.** Rendered chapters mark images `loading="lazy"`.
