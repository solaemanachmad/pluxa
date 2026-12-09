---
name: Pluxa Research Assistant
description: Structured workflow for academic paper search, arXiv/PDF RAG ingestion, code reference indexing, verified BibTeX citations, and handoff to Pluxa Compute.
---

# Pluxa Research Assistant

Use this skill whenever the user asks to discover papers, ingest PDFs, index code references, verify citations, or connect literature directly to ML experiments.

## Workflow
1. **Discover & verify papers / docs**:
   - Call `research-find(query=...)` to search OpenAlex, Semantic Scholar, and arXiv with deduplication and direct PDF URLs, or `research-find(doi=...)` to verify a DOI via CrossRef.
   - Call `research-docs` for up-to-date library/framework docs (Context7 / PyPI), or `research-fetch` to inspect a specific public page/API.
2. **Ingest into the project knowledge base (RAG)**:
   - Call `research-ingest(project, source=...)` to auto-ingest an arXiv ID/URL, public PDF URL, or storage key into the project RAG store.
   - Manage and query stored literature with `research-kb`, `research-papers` (`list` | `get` | `review` | `delete`), and `research-notes` (`context` | `save` | `list` | `delete`).
3. **Track verified code & dataset references (`paper <-> code`)**:
   - Record official GitHub repositories, HuggingFace models, or reference code with `research-refs(action="save", project=..., title=..., repo_or_url=..., git_ref=..., file_path=..., paper_id=...)` and browse them with `research-refs(action="list", ...)`.
   - Track research datasets with `research-datasets` and snapshot entire projects with `research-backup`.
4. **Produce verified citations & manuscripts**:
   - Always generate BibTeX with `research-cite` (`paper_id`, `doi`, `arxiv_id`, or `project`) instead of inventing citations from memory.
   - Use `research-write` (`kind="matrix" | "table" | "manuscript" | "check"`) for literature matrices, experiment comparison tables, LaTeX drafts, and LaTeX syntax checks.
5. **Bridge research to execution**:
   - When the user is ready to reproduce or extend a paper's code, hand off the saved GitHub repo + pinned commit SHA to the `pluxa-compute` workflow (`github_get_repo_ref` → `kaggle_prepare_run` → `kaggle_submit_run`).
