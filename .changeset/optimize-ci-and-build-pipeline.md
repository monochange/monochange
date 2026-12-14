---
"@monochange/cli": patch
"@monochange/feedback": patch
"@monochange/feedback-react-native": patch
"@monochange/feedback-worker": patch
---

# Scope npm package prepack scripts and parallelize web/CI build pipelines

- Scope `@monochange/cli`'s `build` and `prepack` scripts to `pnpm --dir ../.. exec tsdown` and remove the duplicate `prepublishOnly` build script so publishing `@monochange/cli` builds its wrapper once (~50 ms) instead of running the full workspace build twice.
- Add `--only feedback|react-native|worker` support to `scripts/build-feedback.ts` and scope each feedback package's `build` and `prepack` scripts to its own target so per-package packing no longer rebuilds sibling packages.
- Reuse BuildKit GHA layer and cargo mount caches in `.github/workflows/app.yml` (matching `app-ci.yml`) and guard Flutter SDK installation in `.github/workflows/publish.yml` so it runs only when `publish-readiness.json` contains a Dart/`pub_dev` package.
- Parallelize `scripts/leptoskit-plugin/optimize-web-wasm.ts` (LPT-scheduled async `wasm-opt` pool with `BINARYEN_CORES=1` and async gzip-9/Brotli-11 checks), `scripts/leptoskit-plugin/web-assets-plugin.ts` (concurrent Tailwind CSS + 6 `pyftsubset` jobs), and `scripts/leptoskit-plugin/publish-web-site.ts` (`precompressTreeAsync` / `publishSiteAsync` in CLI mode) while preserving byte-for-byte identical outputs.
