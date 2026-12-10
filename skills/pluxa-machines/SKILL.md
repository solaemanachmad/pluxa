---
name: Pluxa Machines Operations
description: Safely inspect and control connected PCs, browsers, and servers via Pluxa MCP (files, download, shell, Playwright browser, and desktop automation).
---

# Pluxa Machines Operations

Use this skill whenever the user asks to inspect, edit, download files, browse websites, or control a connected machine through Pluxa.

## Tool Selection (Pick the Most Reliable Layer)
1. **Direct file downloads (`download`)**: Always prefer `download` (native HTTP/HTTPS TLS 1.2+ streaming, up to 250 MB) instead of clicking download buttons or running `Invoke-WebRequest` in PowerShell.
2. **Interactive websites (`pw-*` Playwright Browser tools)**: For web navigation, form filling, clicking web buttons, reading JS-rendered pages, and web downloads, prefer the **`pw-*`** Playwright MCP tools (`pw-browser-navigate`, `pw-browser-snapshot`, `pw-browser-click`, `pw-browser-type`) over blind desktop pixel-clicking. Files saved by Playwright appear in `oracle-sandbox-01` under `downloads/` and can be moved to the user's Windows PC via `transfer`.
3. **Native Windows desktop apps (`screen`, `click`, `type`, `scroll`, `desktop_windows`, `desktop_focus`, `wait`, `open`)**: Use for native Windows desktop apps or when the user specifically wants actions on their local Windows desktop.

## Workflow
1. **Discover online devices first**: Call `devices` to verify the target machine's `device_id`, online status, OS, and access mode (`readonly`, `workspace`, or `full`).
2. **Respect access modes**:
   - `readonly`: Only call read-only tools (`files`, `read`). Do not attempt mutations, shell, or desktop input.
   - `workspace`: File mutations (`write`, `rename`, `mkdir`, `delete`, `download`) are scoped inside the configured workspace directory; shell and desktop tools are disabled.
   - `full`: Shell (`run` with optional `timeout` up to 300s), native `download`, desktop capture (`screen`, `desktop_windows`, `desktop_focus`), and input (`click`, `type`, `scroll`, `open`, `wait`) are permitted.
3. **Confirm destructive or sensitive actions**:
   - Always ask the user for confirmation before calling `delete`, running destructive shell commands, or completing CAPTCHA / 2FA / payment gates.
4. **Accurate Windows desktop clicks**:
   - Call `desktop_windows` + `desktop_focus` to bring the target app to the foreground first.
   - Call `screen` before `click` or `scroll`. When passing coordinates read from the scaled JPEG returned by `screen`, set `coord_space: "image"` so the agent automatically scales them to physical DPI-aware screen pixels.
   - Use `wait` (e.g. `ms: 1000`) after opening an app or submitting a form, then call `screen` again to verify the result.
