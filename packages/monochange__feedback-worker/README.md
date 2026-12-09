# @monochange/feedback-worker

<!-- {=feedbackWorkerPackage} -->

Install `@monochange/feedback-worker` on Node 22+ to connect a local or self-hosted planning and implementation agent to a `monochange` project. Git is required; implementation checks run inside a preinstalled Docker or Podman container image with no network access.

Follow the [connected feedback agent setup and approval guide](https://monochange.dev/book/guide/feedback-connected-agents).

```sh
monochange-feedback-worker pair .monochange/local/feedback-worker.json
monochange-feedback-worker run .monochange/local/feedback-worker.json
```

The maintainer grants a repository scope during pairing. The worker exports a pinned commit without git credentials or local changes, keeps model credentials outside agent tools, restricts writes to approved paths, and runs configured checks in an offline container. It returns plans for maintainer approval and implementation results for draft PRs — it never merges or publishes.

Keep the worker config and adjacent `.pending.json` result file private (under `.monochange/local/`). Pending results are reconciled before new jobs are claimed. Run `monochange-feedback-worker run <config.json> --once` to process a single available job or pending result.

<!-- {/feedbackWorkerPackage} -->
