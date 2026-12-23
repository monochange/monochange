---
monochange: patch
---

# Size-optimize the distribution build for the published CLI and CI

The `monochange` binary now builds with `opt-level = "z"` in `[profile.dist]`, reducing its size for release artifacts and the CI binary-size budget check. Build and verification commands are unchanged:

```bash
cargo build --profile dist --locked -p monochange --bin monochange
node scripts/binary-size.ts check --bin target/dist/monochange
```

No source or configuration migration is required.
