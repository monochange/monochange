---
monochange: fix
monochange_github: fix
---

# Retry release file uploads that lose their connection

`CommitRelease` with `MONOCHANGE_RELEASE_BACKEND=hosted` stopped at the first network error while it uploaded the release files to GitHub with the workflow token. One stalled connection failed the release job and left the release pull request behind its base branch:

```text
GitHub API POST `/repos/acme/widgets/git/trees` failed: error sending request for url (...)
```

monochange now sends such a request again up to three times, after 2, 10, and 30 seconds, when it gets no answer or a `5xx` status. Git objects are named after their content, so repeating a request GitHub already finished creates nothing twice. Each wait is announced:

```text
warning: GitHub request failed (HTTP 502), retrying POST /repos/acme/widgets/git/trees in 2s (retry 1 of 3)
```

Rate limits keep their longer waits, and other errors still fail at once. No configuration changes are needed.
