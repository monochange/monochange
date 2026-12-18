# Review breaking changes before queue entry

Open the **change-classification** summary for the exact pull request head and base. On same-repository PRs the action also tries to update its comment. Fork authors can use the summary. A mismatch leaves classification successful.

| `breaking_changes` status  | What to do                                                                                                           |
| -------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `matched`                  | The declaration covers the break. No extra approval is needed.                                                       |
| `review`                   | Inspect the evidence. This finding is advisory.                                                                      |
| `missing` or `understated` | Add or correct the breaking changeset with migration instructions, or obtain an explicit exception for that package. |

Use the package IDs in the report. Findings inherited from a previous release or the base branch alone do not require an exception. The gate uses the CLI's reconciliation for this PR. It doesn't infer breaks from a release-wide recommendation.

## Approve an exception

A human reviewer other than the PR author must have write access to the base repository. Inspect the findings and explain why callers can safely accept the declared bump. Choose **Review changes → Approve** on the current head. Put a separate, unquoted line in the review body for each package you authorize.

```text
Breaking-change justification: monochange_core: The removed helper only appeared on an unreleased branch.
Breaking-change justification: monochange_cli: The command still accepts the old flag through its documented alias.
```

Use the exact prefix, package ID and colon spacing shown above. Give at least four words with at least 16 letters or digits in total. This catches short placeholders. Reviewers remain responsible for the substance of each explanation. Different writers can cover different packages. A replacement approval by the same writer must repeat every reason that still applies.

For PRs targeting `main`, **ci / coverage** reports **Waiting for authorization** until all exceptions are covered. After approval, use **Re-run failed jobs** on the latest CI run. Approval itself doesn't trigger a run. A new push needs approval on its new head. Retargeting a stack to `main` triggers a fresh comparison. An approval on the same head can still count for the same package after retargeting.

The check reads the live PR and all review pages. It considers each reviewer's latest decision, ignores ordinary comments, and checks current write access through GitHub's collaborator permission API. Dismissals, change requests, superseded approvals, stale commits, bots and self-approvals don't count. Labels, PR descriptions and issue comments cannot authorize a break. A failed API call, stale PR, skipped classification or invalid report blocks the check. Check the logs and rerun after fixing the cause.

## Other checks and limits

The separate changeset policy still checks package coverage, including its existing release and label rules. An approval cannot supply a missing required changeset. For PRs to `main`, only a failure consisting entirely of major bump alignment errors with full package coverage defers to breaking review. Other policy failures still need correction. The gate runs without label skips, including on release PRs. Routine version, changelog and documentation changes with no unmatched break need no exception.

The required check runs per PR before queue entry. A [merge group](https://docs.github.com/en/webhooks/webhook-events-and-payloads#merge_group) identifies a synthetic head and base. It doesn't supply a complete mapping to individual reviewed PR heads. A batch can contain five PRs. The queue keeps running the existing required checks, without inferring an approval for the batch.

The result is a snapshot. If an approval is dismissed or edited, or access changes after a green run, remove the PR from the queue and rerun CI before requeueing. The gate has read-only permissions and uses the repository's workflow, classifier and script from the proposed changes. Review changes to those files and the classification configuration carefully. A contributor who can alter the checking code can affect its result. Independent enforcement would require a trusted workflow or service outside the PR.
