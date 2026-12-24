---
monochange: minor
monochange_app: patch
---

# Add the pull request number and URL to release request JSON

Workflows can now read which pull request a release command created or updated, without looking it up through the provider's API. The existing `release_request` object in the JSON output has two new keys, `number` and `url`:

```bash
monochange run release-pr --format json --jq .release_request
```

```json
{
	"head_branch": "monochange/release/release-pr",
	"number": 7,
	"url": "https://github.com/acme/widgets/pull/7"
}
```

The example leaves out the other fields, which stay the same. The keys are there for created, updated, and unchanged pull requests, for rolling release requests, frozen cuts, and the sync pull request, and with the local and the hosted backend. They are missing in a dry run, or when the provider did not return them. Text output has not changed.
