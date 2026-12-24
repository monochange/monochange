---
monochange_app: patch
---

# Ship the feedback of a cohort release from its pull request list

The `release.published` webhook now reads the hidden cohort comment in the release body:

| Release body           | Feedback marked as shipped                                                                   |
| ---------------------- | -------------------------------------------------------------------------------------------- |
| No comment             | All merged feedback of the repository, as before                                             |
| Valid comment          | Merged feedback whose pull request is listed and belongs to the repository in the webhook    |
| Damaged or two of them | None. The app logs the warning `release ships no feedback` with the reason and repository id |

Prereleases still ship nothing. The body is read from the webhook, so there is no migration, no new permission, and no new GitHub request.

In `monochange_app_api`, `Delivery::ReleasePublished` gains `pull_requests: Option<BTreeSet<u64>>`; `None` keeps the previous behavior. `monochange_app_feedback` adds `FeedbackService::ship_merged_pull_requests`.
