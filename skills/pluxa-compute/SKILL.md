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
4. **Prepare, submit, and monitor (single account)**:
   - Call `kaggle_prepare_run` first to validate inputs and defaults (`push` + `cpu`, or explicit `gpu`/`tpu`).
   - Submit with `kaggle_submit_run` only after confirming the target notebook, commit SHA, and accelerator.
   - Poll run progress and outputs via `kaggle_get_run` (or `jobs_status`) and summarize final status, W&B links, or output files for the user.
5. **Parallel batch (2-8 accounts) — preferred for multi-account experiments**:
   - Call `kaggle_run_batch` with `confirm: false` and one item per account. Each item needs `connection_id`, `action`, `target`, `source_repo`, `source_path` (a `.ipynb` path), `revision` (SHA or branch/tag), `accelerator`, and optionally `dataset_sources`.
   - The tool resolves each ref to a SHA, checks dataset access per account, and returns `approval_ids` plus a readable `plan`.
   - Present the plan to the user and ask for **one** confirmation. Do not submit until the user approves.
   - Call `kaggle_run_batch` again with the identical arguments plus `confirm: true` and the returned `approval_ids`. Each approval is single-use and expires after 5 minutes.
   - Check `submitted` / `failed` in the response, then monitor all runs with `jobs_status` (which now includes `runs`) or `kaggle_get_run` per run ID.
   - Never reuse an `idempotency_key` with different parameters; reuse the same key on a retry to avoid duplicate runs.
   - Private datasets shared with the account are supported: pass the bare `owner/dataset-slug` in `dataset_sources`. Hub attaches them through Kaggle's REST `kernels/push` path, so the notebook sees them under `/kaggle/input`. A quick-save version is used first when sources are attached, then the normal save-and-run version starts the run.
6. **Close the loop in Pluxa Research**:
   - After `jobs_status` / `kaggle_get_run` show `completed`, save one concise note per batch with `research-notes` (`action="save"`), including the project, source repo + pinned SHA, notebook target, accelerator, dataset slugs, key metrics, and W&B/output links.
   - Use `research-kb` only for reference material; raw run results belong in notes so the Research Studio stays searchable without polluting the literature store.
   - This handoff is intentionally an orchestration step, not a hub background job, so the server stays lightweight and no research write happens without the agent reviewing the finished run.
