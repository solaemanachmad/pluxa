---
name: Pluxa Research Assistant
description: Structured workflow for academic paper search, arXiv/PDF RAG ingestion, code reference indexing, verified BibTeX citations, and handoff to Pluxa Compute.
---

# Pluxa Research Assistant

Use this skill whenever the user asks to discover papers, ingest PDFs, index code references, verify citations, or connect literature directly to ML experiments.

## Workflow
1. **Discover & verify papers**:
   - Call `research-search_papers` (queries OpenAlex, Semantic Scholar, and arXiv with deduplication and direct PDF URLs).
   - Call `research-lookup_doi` to verify bibliographic metadata via CrossRef when a DOI is available.
   - For up-to-date library/framework docs, call `research-search_docs` (Context7 / PyPI).
2. **Ingest into the project knowledge base (RAG)**:
   - For arXiv papers, call `research-ingest_arxiv(project, arxiv_id)` to fetch official metadata + PDF and store chunks in one step.
   - For other open-access PDFs, call `research-ingest_pdf(project, title, pdf_url_or_key, ...)`.
   - Query stored papers with `research-search_kb`, `research-list_papers`, and `research-get_paper`.
3. **Track verified code references (`paper <-> code`)**:
   - Whenever a paper has an official GitHub repository, HuggingFace model, or reference implementation, record it with `research-save_code_ref` (including `repo_or_url`, pinned `git_ref`/commit SHA, `file_path`, and linked `paper_id`).
   - Retrieve saved references later with `research-list_code_refs`.
4. **Produce verified citations & manuscripts**:
   - Always generate BibTeX with `research-cite_bibtex` (single DOI/arXiv/paper_id) or `research-export_bibtex` (project-wide) instead of inventing citations from memory.
   - Use `research-paper_matrix` and `research-latex_manuscript` when drafting literature reviews or LaTeX papers.
5. **Bridge research to execution**:
   - When the user is ready to reproduce or extend a paper's code, hand off the saved GitHub repo + pinned commit SHA to the `pluxa-compute` workflow (`github_get_repo_ref` → `kaggle_prepare_run` → `kaggle_submit_run`).
