# Publishing workflow

Readiness and placeholder bootstrap are built-in commands — store intermediate artifacts under `.monochange/local/` so they stay gitignored:

```bash
monochange publish readiness --from HEAD --output .monochange/local/readiness.json
monochange publish placeholder
monochange step plan-publish-rate-limits --readiness .monochange/local/readiness.json --format json
monochange publish packages --output .monochange/local/publish-result.json
```

Prefer `monochange publish readiness`, `monochange publish placeholder`, and `monochange publish packages` over their `monochange step *` spellings; both run the exact same steps.

A repository workflow can wrap publish planning and publishing under `[cli.*]`. Every input a step binds must be declared on the command:

```toml
[cli.publish-check]
help_text = "Dry-run package publishing in CI without registry mutations"
dry_run = true

[[cli.publish-check.inputs]]
name = "format"
type = "choice"
choices = ["text", "json"]
default = "text"

[[cli.publish-check.steps]]
name = "dry-run publish"
type = "PublishPackages"
inputs = ["format"]

[cli.publish]
help_text = "Publish package artifacts"

[[cli.publish.inputs]]
name = "format"
type = "choice"
choices = ["text", "json"]
default = "text"

[[cli.publish.inputs]]
name = "package"
type = "string_list"
help_text = "Limit the publish to these package ids"

[[cli.publish.inputs]]
name = "output"
type = "path"
help_text = "Write the publish result JSON so a retry can resume"

[[cli.publish.inputs]]
name = "resume"
type = "path"
help_text = "Skip package versions already published by an earlier run"

[[cli.publish.steps]]
name = "publish packages"
type = "PublishPackages"
inputs = ["format", "package", "resume", "output"]
```

`PlanPublishRateLimits` and `PublishPackages` accept the same `package`, `group`, and `ecosystem` selectors. Keep the JSON result artifact from every run: `--resume` reads the previous result to skip versions that already published, recovering cleanly from partial failures without republishing.
