---
monochange_app: website_fix
---

# Switch one release cohort to frozen release cuts, not all of them

If your repository has release cohorts, the frozen release cuts suggestion on your dashboard now asks which cohort to switch. The setup pull request changes only that one, and your other cohorts keep releasing as before. Until now it changed the setting that every cohort inherits.

- **Choose the busy cohort yourself:** merges are counted for the whole repository, so monochange.dev can't tell which cohort they belong to. It makes no suggestion once one of your cohorts uses frozen cuts.
- **Finish the setup in the pull request:** it leaves your workflows alone and lists the workflow and release branch changes that the cohort still needs. Run `monochange step validate` before you merge it, because older versions of monochange don't accept frozen cuts together with cohorts.
- **Set up several cohorts side by side:** each one gets its own pull request.

The prompt for your coding agent follows the same rules. Nothing changes for repositories without cohorts.
