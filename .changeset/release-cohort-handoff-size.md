---
monochange_graph: refactor
---

# Reduce the compiled size of cohort handoff planning

Programs that embed `monochange_graph` link less code for cohort handoffs. The planner now builds its lookup maps one entry at a time, because collecting into a `BTreeMap` compiles a separate merge sort at every call site. Release plans, handoffs, and their order are unchanged, and callers have nothing to update.
