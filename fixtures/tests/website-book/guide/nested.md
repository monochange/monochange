# Configure packages

Every package in the workspace is declared once. The declaration names the package, the ecosystem that publishes it, and the changelog it writes, so release planning can reason about the whole repository at once without guessing which manifests belong together or which registries need credentials before a release is cut.

## Package table

```toml
# Declare one package.
[package.core]
path = "crates/core"
publish = true
retries = 3
```

### Bump propagation

Dependents inherit the release severity of the packages they depend on unless a propagation rule caps it.
