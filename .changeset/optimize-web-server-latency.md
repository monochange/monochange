---
monochange_app: breaking
monochange_extension: patch
---

# Eliminate web server N+1 queries, redundant GitHub calls, and read-only state writes

- Embed precomputed `FeedbackStageCounts` on `ProjectSummary` via batched `SQLite` `json_each` aggregation (`monochange_app_db::feedback::load_feedback_stage_counts`) and `find_organizations_by_ids` / `list_projects_for_organizations`, removing per-card and project-page `feedback_console` RPC fan-outs. `ProjectFeedbackSummary` now takes precomputed `counts: FeedbackStageCounts` directly instead of fetching `feedback_console` per card.
- Cache GitHub App installation tokens (bounded, respecting `expires_at` with a 5-minute safety buffer) and `/app` requested permissions in `GitHubAppAuth`, sharing `/app` metadata with `installation_url`.
- Coalesce concurrent in-flight `organization_owner` GitHub membership checks via `AppState::org_owner_coalescer` with zero cross-request staleness.
- Wire batched `detect_repositories_release_cut_suggestions` into the `release_cut_suggestions` server function.
- Replace O(M^2) scans and repeated tokenization in `console_view` with single-pass `FeedbackService::similar_for_all_items` and indexed lookups, and debounce `ShareForm` draft similarity queries by 300 ms on `wasm32`.
- Stop read-only embedded feedback endpoints (`POST /suggestions`, `GET /conversations/{id}`, `GET /items/{id}`) from rewriting `project_feedback.state_json` by tracking read quota deltas in `EmbeddedReadQuotaTracker` alongside persisted quotas, use `BEGIN IMMEDIATE` in `save_feedback`, and precompute lowercased book titles in `BookIndex`.

Callers constructing `ProjectSummary` literals should populate `feedback_counts` (or set `None`):

```rust
let summary = ProjectSummary {
	slug: "api".to_owned(),
	name: "API".to_owned(),
	description: String::new(),
	repository_count: 1,
	feedback_counts: None,
};
```
