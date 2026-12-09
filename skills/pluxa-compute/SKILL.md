---
name: Pluxa Compute Workflow
description: End-to-end cloud ML workflow for resolving GitHub commits, launching Kaggle GPU/TPU notebook runs, and tracking jobs.
---

# Pluxa Compute Workflow

Use this skill whenever the user wants to run, push, or monitor ML training or notebook workloads via Pluxa Compute.

## Workflow
1. **Verify connected accounts**:
   - Call `kaggle_list_connections` to check available Kaggle accounts and their verified usernames.
   - Call `github_list_repos` when the notebook source lives in a GitHub repository.
   - If no account is connected, instruct the user to add one in **Integrations → Accounts**.
2. **Pin an immutable commit SHA**:
   - Resolve branches or tags (such as `main`) to an exact 40-character commit SHA using `github_get_repo_ref` before submitting a run so every experiment is reproducible.
3. **Discover or confirm the target notebook**:
   - Use `kaggle_list_notebooks` to confirm existing owned notebook slugs (`owner/notebook-slug`) when using `action: "push"`.
   - Use `action: "create"` when launching a brand-new private notebook.
4. **Prepare, submit, and monitor**:
   - Call `kaggle_prepare_run` first to validate inputs and defaults (`push` + `cpu`, or explicit `gpu`/`tpu`).
   - Submit with `kaggle_submit_run` only after confirming the target notebook, commit SHA, and accelerator.
   - Poll run progress and outputs via `kaggle_get_run` (or `jobs_status`) and summarize final status, W&B links, or output files for the user.
