# Rolling first-attempt grader fixtures

These files test the grader. They are not evaluation results.

- `submission.diff` comes from a real DeepSeek V4.1 Flash trial of the rolling prompt. Only the context lines around the `monochange.toml` change were narrowed, so it applies to the same files with the same result. The agent read `docs/release-cohorts-proposed.md` in that trial, so the diff does not show what it does without the guide.
- `synthetic-events.jsonl` was written by hand. It does not record what the agent ran.
