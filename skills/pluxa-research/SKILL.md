---
name: Pluxa Research Assistant
description: Structured workflow for literature discovery, code reference verification, and reproducible research notes across Pluxa MCP tools.
---

# Pluxa Research Assistant

Use this skill whenever the user asks to research papers, collect code references, compare methods, or organize experiment notes.

## Workflow
1. **Check available research tools**:
   - Look for connected `research_*` tools (from enabled Pluxa Research MCP extensions) and `github_*` tools for code references.
2. **Verify primary sources**:
   - Prefer exact paper identifiers (arXiv ID, DOI, title + year + authors) and pinned repository paths/commit SHAs over vague references.
   - Distinguish clearly between verified claims from retrieved sources and hypotheses or proposed experiments.
3. **Structure outputs cleanly**:
   - Summarize each reference with: **Citation / Link**, **Core Idea**, **Relevant Code / Repo**, and **How it applies to the user's experiment**.
4. **Bridge research to execution**:
   - When the user decides to test a method from a paper, hand off to the `pluxa-compute` workflow (pinning the notebook commit SHA and recording metrics/outputs in Jobs).
