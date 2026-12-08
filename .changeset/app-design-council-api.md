---
monochange_app: feat
---

# Add one-step repository keys, project feedback summaries, and page descriptions

Server functions and components behind the monochange.dev design refresh:

- New `create_and_link_user_model_key(repository_id, label, provider, base_url, model, api_key)` server function (`POST /api/create_and_link_user_model_key`, tag `model_keys`). It creates a personal AI model key and links it to one personal repository. When the key can't be saved, nothing is linked.
- `ModelKeysChanged` gains `linked: RwSignal<Option<i32>>`, the repository whose row last added a key. `ModelKeyFormFields` takes an optional `submit_subject` that is spoken after the submit label. `focus_after_render(id)` focuses an element once the next frame renders it.
- `ProjectCard` takes an optional `organization`. With it, the card renders `ProjectFeedbackSummary`, which loads `feedback_console` and summarizes stages through the new `feedback_summary(stages) -> Vec<String>`.
- `PortalSnapshot` gains `maintains: bool`, so a maintainer viewing their own portal sees counts instead of vote buttons.
- `ConsoleContent` takes the project's feedback settings as optional children instead of rendering `EmbeddedFeedbackPanel` itself.
- Triage titles no longer prefix bug reports with `Problem on <route>:`; the title is the reporter's first sentence, and the page stays in `PageContext`.
- The portal tracker counts `Stage::Discussing` as step 2 (**Under review**).
- The document shell emits `description` and `og:description` from `page_description(path)`. Docs chapters derive theirs from the chapter introduction, and portals from the project description.
- `app/DESIGN.md` and `app/PRODUCT.md` describe the new tracker labels, the supported ecosystems, and the sign-in states. `docs/agents/changeset-quality.md` adds voice rules for user-facing notes.
