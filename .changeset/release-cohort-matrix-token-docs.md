---
"@monochange/skill": patch
monochange: patch
monochange_app: patch
---

# Show how to authenticate a release job for each cohort

The configuration guide now has a GitHub Actions matrix job to copy that sets `GITHUB_TOKEN` on the release step. Granting `pull-requests: write` was not enough: without the token, the job of a cohort with nothing to release failed, even with `backend = "hosted"`.

If your cohort matrix sets only permissions, add the token to the step that runs monochange:

```yaml
- run: monochange run release-pr --cohort "$COHORT"
  env:
    COHORT: ${{ matrix.cohort }}
    GITHUB_TOKEN: ${{ github.token }}
```

The guide also lists what the local and hosted backends each need for permissions, checkout, and git identity.
