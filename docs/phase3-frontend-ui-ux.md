# Pluxa Phase 3 — Frontend UI/UX specification

Status: implementation handoff. Companion to the [Phase 3 architecture](phase3-orchestrator-blueprint.md).

## Direction

Design a compact, quiet operator console. The visual hierarchy is page title → primary action → live data. Use a neutral canvas, a single blue accent for actions and selection, thin borders, and strong type contrast. Keep decorations out of the console. Use icons throughout navigation, control groups, device metadata, and statuses. Preserve visible text for primary actions, precise states, and destructive choices.

## Shell and spacing

| Token or region | Starting value and behavior |
| --- | --- |
| Typography | Reuse one existing sans family if suitable. Otherwise use a system sans stack. Page title 28/36, section 18/26, body 14/22, metadata 13/18. Use a monospace font only for commands, hashes, and logs. |
| Spacing | 4, 8, 12, 16, 24, 32, 48 px. Use CSS variables and logical properties. |
| Grid | Desktop content max 1280 px, 32 px side padding. Tablet 24 px. Mobile 16 px. Header and content share the same offset and width. |
| Desktop ≥1024 px | 216 px sidebar and 64 px header on a shared grid. Center title, icons, and avatar vertically. Use a 52 px minimum table row height and 8 px control corners. |
| Tablet 768–1023 px | 64 px icon rail, labelled by accessible name and tooltip. Show primary columns and move secondary fields into device details. |
| Mobile ≤767 px | 56 px top bar with product identity and account avatar. Use labelled Machines and Jobs destinations in a bottom bar with safe-area padding. Display compact lists, use full-screen pairing, and keep the primary action reachable. |
| Themes | Surface, text, muted text, border, accent, focus and status each have semantic tokens. Suggested base light canvas #F7F8FA, surface #FFFFFF, text #141B2D and accent #2454D7. Suggested dark canvas #0F1218, surface #171C26, text #EDF1FA and accent #8DA9FF. Verify contrast for every used foreground/background pair. |
| Icon scale | 16 px inline, 20 px for controls/navigation, 24 px for empty states. Keep a consistent stroke. Use ≥44×44 CSS px for touch targets on mobile. |

### Icon vocabulary

Prefer Lucide with named Svelte imports if no equivalent shared icon set exists. Verify package compatibility and individual icon names before adding the dependency. One icon family across the product.

| Intent | Icon | Label behavior |
| --- | --- | --- |
| Machines, Jobs, Files | Monitor, ListChecks, FolderOpen | Icon and text in navigation and tabs |
| Add device, inspect, approve | Plus, Play, Check | Icon and verb on the button |
| Search, filter, more | Search, SlidersHorizontal, Ellipsis | Give each button an accessible name. The search field has a label. Overflow menu items use visible text. |
| Ready, offline, needs approval | CircleCheck, WifiOff, ShieldCheck | Status text stays visible. Offline is muted. Pending approval uses an attention color. |
| Running, failed, interrupted | LoaderCircle, CircleX, CircleAlert | Show the state in text. Respect reduced motion. |
| Artifacts and details | File, Download, ExternalLink, ChevronRight | Use visible action labels in important locations. Repeated row buttons can use names such as “Download report.csv”. |
| Theme, logout, terminal | Sun, Moon, Monitor, LogOut, Terminal | In the Console, put theme and logout in the avatar menu. Keep Terminal inside device details. |

Use decorative SVGs with aria-hidden when nearby text conveys the meaning. Icon-only controls need accessible names and tooltips that work on keyboard focus as well as hover. Never make a tooltip the sole source of a permission explanation.

## Page contracts

### Homepage and sign-in

- Header shows the wordmark at left and one theme control and one sign-in action in the public shell. Place the primary sign-in CTA in the hero on the homepage and omit the redundant header sign-in on that route. In all cases show one primary entry action per page.
- Hero states the purpose in one sentence and uses a product preview of Machines and Jobs at desktop sizes. On mobile, stack copy, CTA, then preview. Use representative fixtures clearly marked if the preview shows sample data.
- Keep recovery and registration links in Auth when supported by current server configuration. Avoid duplicate sign-in, theme, and Console links in the footer. Successful sign-in and logout use the existing auth contracts.

### Machines

```text
Machines                                        [+ Add machine]
[Search machines…] [Filters]                    [2 pending]*
Name / OS                  Status          Mode         Last seen     ⋯
workstation · Windows      ● Online        Workspace    Just now      ⋯
lab-pc · Linux             Offline         Read         2 hours ago   ⋯
*Only shown when the current user can review a pending request.
```

- Use a semantic table on desktop. Device names are links. Preserve sort and filters when returning from details. Search by name, filter by online state and mode, and expose clear filters when applicable. Mobile rows prioritize device name, OS, status and last seen. Move secondary metadata into details. Keep a visible overflow trigger.
- Represent offline, pending and revoked according to API data. Use row-level status and contextual guidance in details. Reserve the page banner for an actual service failure affecting the page. Drop persistent “All machines online”, “Waiting for agent”, and “Agent offline” banners. Show waiting inside active pairing only.
- Provide distinct states for initial loading, empty fleet, no filter results, stale data, request failure and permission denial. Keep last known data visible during a refresh failure with a timestamp and retry action. Avoid toast messages for every heartbeat.

### Pairing

- On desktop, use a drawer or dialog that returns focus to Add machine when closed. Mobile uses a full-screen flow. Present steps in order: select OS and see installation instructions, review pending identity and access mode, explicitly approve, then show connection status.
- Display the candidate name, OS and requested access where verified by the backend. Use one clear Approve button on the identified request. A checkbox is optional for a distinct opt-in such as a policy acknowledgement, never for ambiguous bulk approval. Hide raw codes from the happy path only when the server can securely correlate the request to the current account. Keep the existing code flow as fallback. Preserve expiry, single use, role checks and device modes.
- Show install command copy feedback. Represent expired, denied, unavailable and already handled requests inline. After approval, distinguish “Approved · waiting for connection” from “Online” using confirmed server state. Offer Open machine after confirmation.

### Machine detail

- Heading includes device name and compact state. Overview, Jobs and Files appear once. Show available operations via existing capability checks. Put terminal and remote desktop inside this view only after their actual policy and availability checks. A device can be offline while its past jobs and artifacts remain accessible.
- Use contextual actions. Run inspection is the primary action when authorized. Pairing revocation requires a separate confirmation that names the device. Never show fake progress or grant access from the client.

### Jobs and artifacts

- Desktop columns are job, target, status, started and actions. Mobile puts target and status immediately below job title. Use filters for status, target and provider only when data exists. Status must distinguish queued, running, cancelling, cancelled, failed and interrupted. An unconfirmed stop stays visibly unconfirmed.
- Job details show timestamped state transitions, permission-aware cancel action, and artifacts in context. Use determinate progress only from credible backend values. Keep indeterminate progress restrained. Display digest or provenance on demand. Mark expired artifacts inline and preserve the rest of the job history.
- Keep the existing upload validation, resumption and ownership behavior. Use distinct inline retry and error messages per file. Do not expose an artifact download button until the artifact is ready and authorized.

## Implementation and acceptance

1. Start from the latest integrated branch and audit `web/src/App.svelte`, `Home.svelte`, `Auth.svelte`, `Console.svelte`, `AccountMenu.svelte`, `ThemeToggle.svelte`, `DeviceJobs.svelte`, `Artifacts.svelte`, and `app.css`. Reuse session and data fetch logic. Introduce only shared components that have immediate callers. Keep compatibility with existing URLs and deep links.
2. Land shell, theme and shared status/icon patterns first, then Machines and pairing, then details and Jobs. Use real API-backed states. If an endpoint lacks safe pairing correlation, ship the existing fallback and track the missing contract explicitly. Validate server-side permissions independently from control visibility.
3. Review screenshots at 360, 390, 768, 1024 and 1440 px in both themes. Check 320 CSS px reflow, 200% text scaling, long device labels, keyboard navigation, visible focus, focus restoration, contrast, reduced motion and touch targets. Use WCAG 2.2 AA as the target. Run an automated accessibility scan and manually test the primary pairing and Jobs flows with a keyboard and screen reader. Announce significant state changes without broadcasting routine poll updates.
4. Verify logout, theme persistence, a disposable real agent pairing, offline state without global noise, inspection through its artifact view, failure and retry, and denied cross-account access. Include build output and before/after screenshots in the implementation PR. Record limitations that depend on backend changes.

## References and what to borrow

- Tailscale Machines for scanning a fleet, last-seen filtering and remembering filter context. [Device filters](https://tailscale.com/docs/features/access-control/device-management/how-to/filter)
- IBM Carbon for table anatomy, toolbar grouping and row actions. [Data table usage](https://carbondesignsystem.com/components/data-table/usage/)
- GitHub Primer for icon-plus-label menus, keyboard behavior and focus. [Action menu accessibility](https://primer.style/product/components/action-menu/accessibility/)
- Lucide for a coherent outline icon vocabulary and named Svelte imports. [Lucide packages](https://lucide.dev/packages)
- W3C for measurable accessibility acceptance criteria. [WCAG 2.2](https://www.w3.org/TR/WCAG22/)
