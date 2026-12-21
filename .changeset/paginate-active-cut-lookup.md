---
monochange: fix
monochange_github: fix
---

# Paginate the active cut pull request lookup

`find_active_cut_pull_request` now requests open pull requests 100 at a time and keeps paging until it finds the matching open cut PR or reaches the last page. Previously it read only the first 50 open pull requests, so a repository with more than 50 open PRs could miss its active cut and open a duplicate cut branch.

The branch-prefix and cut-metadata matching rules are unchanged. The lookup still stops as soon as it finds the first match, now including matches beyond the first page.
