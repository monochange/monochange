---
monochange_app: patch
"@monochange/skill": fix
---

# Document strict publish readiness checks for operators and agents

The `PublishReadiness` reference, trusted-publishing guide, bundled skill, and README automation table now explain the opt-in `--require-published` and `--require-trusted-publisher` checks. They cover the dedicated scoped `CARGO_REGISTRY_TOKEN` (a privileged `trusted_publishing` endpoint scope, not a read-only scope), the fixed crates.io endpoint without redirects, one-request-per-second pacing, configured publisher/workflow identity and workflow-file validation instead of pull-request-runner OIDC, exact `crate` record matching, and the nonzero exit with retained report and artifact. They also document a required release pull request gate for trusted same-repository release PRs in a protected environment and warn that readiness dry runs can execute package build scripts from the selected release tree—never expose credentials to untrusted pull request code.

The documented trusted-runner example runs the strict gate on a trusted release pull request inside a protected environment:

```yaml
env:
  CARGO_REGISTRY_TOKEN: ${{ secrets.CRATES_IO_TRUSTED_PUBLISHING_TOKEN }}
run: |
  monochange publish readiness --from HEAD \
    --require-published --require-trusted-publisher \
    --format json --output .monochange/local/readiness.json
```

The default readiness command and report are unchanged.
