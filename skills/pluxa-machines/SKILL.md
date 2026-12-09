---
name: Pluxa Machines Operations
description: Safely inspect and control connected PCs and servers via Pluxa MCP (files, shell, screen, and desktop automation).
---

# Pluxa Machines Operations

Use this skill whenever the user asks to inspect, edit, or control a connected machine through Pluxa.

## Workflow
1. **Discover online devices first**: Call `devices` to verify the target machine's `device_id`, online status, OS, and access mode (`readonly`, `workspace`, or `full`).
2. **Respect access modes**:
   - `readonly`: Only call read-only tools (`files`, `read`). Do not attempt `write`, `rename`, `mkdir`, `delete`, `run`, or desktop input.
   - `workspace`: File mutations (`write`, `rename`, `mkdir`, `delete`) are scoped inside the configured workspace directory; shell and desktop tools are disabled.
   - `full`: Shell (`run`), desktop capture (`screen`, `desktop_windows`, `desktop_focus`), and input (`click`, `type`, `scroll`, `open`) are permitted.
3. **Read before modifying**:
   - List a directory with `files` and read existing files with `read` before overwriting or renaming them.
   - For multi-machine copies, prefer `transfer` when moving a single file directly between two online devices.
4. **Confirm destructive actions**:
   - Always ask the user for explicit confirmation before calling `delete` (especially with `recursive: true`), running destructive shell commands, or closing unsaved desktop applications.
5. **Desktop automation hygiene**:
   - Call `screen` before sending `click` or `scroll` coordinates so coordinates match the latest logical screen dimensions (`width`, `height`).
   - Re-capture with `screen` after UI interactions to verify the visual result.
