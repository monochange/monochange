---
monochange: fix
"@monochange/skill": feat
---

# Teach agents to graduate a staging commit to production

The bundled skill now covers applications that deploy every merge to staging and release only chosen commits to production. The `release-workflows` topic has a table that maps what a user asks for to a release model, the setup steps in order, the `monochange.toml` for a manual frozen cut, and the rules that are easy to miss: a release commit never lands on `main`, a tag pushed with `GITHUB_TOKEN` starts no workflow, and `--from` needs a full commit SHA.

```bash
monochange skill read release-workflows
monochange run graduate --from "$(git rev-parse HEAD)" --dry-run
```

The second command needs the `[cli.graduate]` table from that topic. No configuration key or command changed.
