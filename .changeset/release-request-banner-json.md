---
monochange: patch
---

# Print JSON when a banner update finds no open cut

Scripts that parse the output of a banner update no longer fail when there is nothing to update. Without an open cut, or for a cohort that does not use `strategy = "cut"`, this command printed plain text:

```bash
monochange step open-release-request --banner-only --format json
```

```text
Log
  skipped banner update: no open cut pull request was found
```

It now prints the same JSON object as with an open cut:

```json
{
	"active_cut_pr": null,
	"command": "step open-release-request",
	"command_logs": ["skipped banner update: no open cut pull request was found"],
	"dry_run": false,
	"release_request": null,
	"release_request_result": null
}
```
