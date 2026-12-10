---
name: Pluxa Machines Operations
description: Safely inspect and control connected PCs, browsers, and servers via Pluxa MCP (files, download, shell, Playwright browser, and desktop automation).
---

# Pluxa Machines Operations

Use this skill whenever the user asks to inspect, edit, download files, browse websites, or control a connected machine through Pluxa.

## Tool Selection (Pick the Most Reliable Layer)
1. **Direct public file downloads (`download`)**: Always prefer `download` (native HTTP/HTTPS TLS 1.2+ streaming, up to 250 MB) instead of clicking download buttons or running `Invoke-WebRequest` in PowerShell.
2. **Local logged-in browser (`browser` on the user's PC via Edge/Chrome CDP)**: When working with authenticated web portals (campus SSO like Simaster, Gmail, journals, intranet/VPN) or downloading multiple files/PDFs from a webpage:
   - Call `browser(action="status")` first; if not connected, call `browser(action="launch", engine="edge", url="...")` to open a visible local Edge window with a persistent Pluxa login profile.
   - Use `browser(action="snapshot")` to read the **entire DOM, tables, links, and `pdf_links`** (including everything below the fold) in a single call.
   - Use `browser(action="download", urls=[...], dir="downloads/...")` to batch-download up to 30 authenticated PDFs/files straight to the user's PC using the browser's live session cookies — never rely on `Ctrl+S` inside Edge's built-in PDF viewer!
3. **Cloud headless browser (`pw-*` Playwright MCP)**: Use for isolated/public web research or when the user's PC is offline. Files saved by Playwright appear in `oracle-sandbox-01` under `downloads/` and can be moved to the user's PC via `transfer`.
4. **Native Windows desktop apps (`ui`, `click`, `type`, `drag`, `scroll`, `desktop_windows`, `desktop_focus`, `wait`, `open`)**:
   - Prefer **`ui`** over raw `screen`: `ui` inspects the active window via **Windows UI Automation**, crops tightly to that window, draws numbered **Set-of-Mark boxes `[1]`, `[2]`, ...**, and returns all interactive elements with exact IDs.
   - Follow up with **`click(element_id=N)`** (supports `left`, `right`, `double`, `hover`) or **`type(element_id=N, clear=true, text="...", key="enter")`** — zero pixel guessing!
   - Use **`drag`** for drag-and-drop, sliders, scrollbars, or text selection, and `type(key="pagedown", repeat=3)` to scroll long views cleanly.

## Workflow
1. **Discover online devices first**: Call `devices` to verify the target machine's `device_id`, online status, OS, and access mode (`readonly`, `workspace`, or `full`).
2. **Respect access modes**:
   - `readonly`: Only call read-only tools (`files`, `read`). Do not attempt mutations, shell, browser, or desktop input.
   - `workspace`: File mutations (`write`, `rename`, `mkdir`, `delete`, `download`) are scoped inside the configured workspace directory; shell, local browser CDP, and desktop tools are disabled.
   - `full`: Shell (`run` with optional `timeout` up to 300s), native `download`, local `browser` CDP, and desktop tools (`ui`, `screen`, `desktop_windows`, `desktop_focus`, `click`, `drag`, `type`, `scroll`, `open`, `wait`) are permitted.
3. **Confirm destructive or sensitive actions**:
   - Always ask the user for confirmation before calling `delete`, running destructive shell commands, or completing CAPTCHA / 2FA / payment gates (with local `browser`, the user can complete SSO/2FA directly in their visible Edge window while you wait).
4. **Verify after actions**:
   - Use `wait` (e.g. `ms: 800`) after launching an app or submitting a form, then call `ui` or `browser(action="snapshot")` to verify the new state.
