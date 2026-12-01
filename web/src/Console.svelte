<script>
  import { onMount } from 'svelte';

  let {
    theme,
    toggleTheme,
    sessionToken,
    currentUser,
    mcpEndpoint,
    routerUrl,
    researchUrl,
    devices,
    pairedDevices,
    pendingPairs,
    refreshStatus,
    onSignOut,
    navigate
  } = $props();

  let activeTab = $state('fleet');
  let sidebarCollapsed = $state(false);
  let auditLogs = $state([]);
  let activeSessions = $state([]);

  function toggleSidebar() {
    sidebarCollapsed = !sidebarCollapsed;
    localStorage.setItem('pluxa_sidebar', sidebarCollapsed ? '1' : '0');
  }

  // Machine Inspector state
  let selectedDevice = $state(null);
  let inspectorTab = $state('files');
  let explorerPath = $state('.');
  let explorerEntries = $state([]);
  let explorerFileContent = $state('');
  let explorerLoading = $state(false);
  let quickCmd = $state('dir');
  let quickShellOut = $state('// Select a machine and run a command.');
  let quickShellLoading = $state(false);

  // Enroll & Pairing state
  let enrollOs = $state('windows');
  let pairCode = $state('');
  let pairNotice = $state('');
  let builderName = $state('');
  let builderMode = $state('workspace');
  let builderDir = $state('');
  let builderEphemeral = $state(false);

  // RPC Console state
  let playDevice = $state('');
  let playTool = $state('sys_info');
  let playPath = $state('.');
  let playCommand = $state('whoami');
  let playContent = $state('');
  let playOutput = $state('// Ready.');
  let playLoading = $state(false);
  let playLatency = $state(null);
  let srcDevice = $state('');
  let srcPath = $state('');
  let dstDevice = $state('');
  let dstPath = $state('');

  // Account & 2FA state
  let editUsername = $state('');
  let profileNotice = $state('');
  let currentPass = $state('');
  let nextPass = $state('');
  let passNotice = $state('');
  let totpQr = $state('');
  let totpSecret = $state('');
  let totpVerifyCode = $state('');
  let totpDisablePass = $state('');
  let totpDisableCode = $state('');
  let totpNotice = $state('');

  let copiedKey = $state('');

  $effect(() => {
    if (currentUser && !editUsername) {
      editUsername = currentUser.username || '';
    }
    if (!playDevice && devices.length > 0) {
      playDevice = devices[0].device_id;
    }
    if (selectedDevice) {
      const updated = devices.find(d => d.device_id === selectedDevice.device_id);
      if (updated) selectedDevice = updated;
    }
  });

  let baseUrl = $derived(mcpEndpoint.replace(/\/mcp$/, ''));

  let customCli = $derived.by(() => {
    const params = new URLSearchParams();
    const n = builderName.trim();
    const d = builderDir.trim();
    if (n) params.set('name', n);
    if (builderMode && builderMode !== 'workspace') params.set('mode', builderMode);
    if (d) params.set('dir', d);
    if (builderEphemeral) params.set('ephemeral', '1');
    const qs = params.toString();
    const path = enrollOs === 'windows' ? '/win' : '/sh';
    const url = qs ? `${baseUrl}${path}?${qs}` : `${baseUrl}${path}`;
    if (enrollOs === 'windows') {
      return qs ? `irm "${url}" | iex` : `irm ${url} | iex`;
    }
    return qs ? `curl -fsSL "${url}" | sh` : `curl -fsSL ${url} | sh`;
  });

  let mcpConfigSnippet = $derived(
    JSON.stringify(
      {
        mcpServers: {
          pluxa: {
            url: mcpEndpoint,
            headers: {
              Authorization: `Bearer ${sessionToken || '<YOUR_TOKEN>'}`
            }
          }
        }
      },
      null,
      2
    )
  );

  const tabTitles = {
    fleet: 'Machines',
    enroll: 'Enroll Machine',
    console: 'Tool Console',
    audit: 'Activity Log',
    account: 'Account & Security'
  };

  async function copyText(text, key) {
    try {
      await navigator.clipboard.writeText(text);
      copiedKey = key;
      setTimeout(() => {
        if (copiedKey === key) copiedKey = '';
      }, 1500);
    } catch {}
  }

  async function callMcpTool(toolName, args) {
    const r = await fetch('/mcp', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        Authorization: `Bearer ${sessionToken}`
      },
      body: JSON.stringify({
        jsonrpc: '2.0',
        id: Date.now(),
        method: 'tools/call',
        params: { name: toolName, arguments: args }
      })
    });
    return await r.json();
  }

  async function fetchAuditLogs() {
    try {
      const r = await fetch('/api/audit', {
        cache: 'no-store',
        headers: { Authorization: `Bearer ${sessionToken}` }
      });
      const j = await r.json();
      if (r.ok && j.ok) auditLogs = j.logs || [];
    } catch {}
  }

  async function fetchSessions() {
    try {
      const r = await fetch('/api/account/sessions', {
        cache: 'no-store',
        headers: { Authorization: `Bearer ${sessionToken}` }
      });
      const j = await r.json();
      if (r.ok && j.ok) activeSessions = j.sessions || [];
    } catch {}
  }

  onMount(() => {
    sidebarCollapsed = localStorage.getItem('pluxa_sidebar') === '1';
    fetchAuditLogs();
  });

  async function selectMachine(device) {
    selectedDevice = device;
    playDevice = device.device_id;
    quickCmd = device.os === 'windows' ? 'dir' : 'uname -a';
    explorerPath = '.';
    explorerFileContent = '';
    await loadDirectory('.');
  }

  async function loadDirectory(path) {
    if (!selectedDevice) return;
    explorerLoading = true;
    explorerFileContent = '';
    try {
      const j = await callMcpTool('fs_list', { device: selectedDevice.device_id, path });
      if (j.result?.content?.[0]) {
        const parsed = JSON.parse(j.result.content[0].text);
        explorerPath = parsed.path || path;
        explorerEntries = parsed.entries || [];
      }
    } catch {
      explorerEntries = [];
    } finally {
      explorerLoading = false;
    }
  }

  async function openEntry(entry) {
    if (!selectedDevice) return;
    const nextPath = explorerPath === '.' ? entry.name : `${explorerPath}/${entry.name}`;
    if (entry.type === 'dir') {
      await loadDirectory(nextPath);
    } else {
      explorerLoading = true;
      try {
        const j = await callMcpTool('fs_read', { device: selectedDevice.device_id, path: nextPath });
        if (j.result?.content?.[0]) {
          const parsed = JSON.parse(j.result.content[0].text);
          explorerFileContent = parsed.content || '';
        }
      } catch (e) {
        explorerFileContent = `Error: ${e.message}`;
      } finally {
        explorerLoading = false;
      }
    }
  }

  async function runQuickShell(e) {
    if (e) e.preventDefault();
    if (!selectedDevice || !quickCmd.trim()) return;
    quickShellLoading = true;
    try {
      const j = await callMcpTool('shell_exec', {
        device: selectedDevice.device_id,
        command: quickCmd
      });
      if (j.result?.content?.[0]) {
        const text = j.result.content[0].text;
        try {
          const parsed = JSON.parse(text);
          quickShellOut = `$ ${quickCmd}\n${parsed.stdout || ''}${parsed.stderr ? '\n[stderr]\n' + parsed.stderr : ''}\n(exit code: ${parsed.exit_code})`;
        } catch {
          quickShellOut = text;
        }
      }
    } catch (err) {
      quickShellOut = `Error: ${err.message}`;
    } finally {
      quickShellLoading = false;
    }
  }

  async function approveDevice(codeOverride) {
    const code = (codeOverride || pairCode).trim();
    if (!code) {
      pairNotice = 'Enter a PLX-XXXX pairing code.';
      return;
    }
    const r = await fetch('/api/pair/approve', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ code })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      pairNotice = `Approved ${j.device_id} (${j.code}).`;
      pairCode = '';
      refreshStatus();
    } else {
      pairNotice = `Error: ${j.error || r.status}`;
    }
  }

  async function revokeDevice(deviceId) {
    await fetch('/api/devices/revoke', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ device_id: deviceId })
    });
    if (selectedDevice?.device_id === deviceId) selectedDevice = null;
    refreshStatus();
  }

  async function runConsoleTool() {
    playLoading = true;
    const t0 = performance.now();
    let args = {};
    if (playTool === 'transfer_file') {
      args = { source_device: srcDevice, source_path: srcPath, target_device: dstDevice, target_path: dstPath };
    } else {
      if (playDevice) args.device = playDevice;
      if (playTool === 'fs_list' || playTool === 'fs_read') args.path = playPath;
      else if (playTool === 'fs_write') { args.path = playPath; args.content = playContent; }
      else if (playTool === 'shell_exec') args.command = playCommand;
    }
    try {
      const j = await callMcpTool(playTool, args);
      playLatency = Math.round(performance.now() - t0);
      playOutput = j.error
        ? `// Error (${j.error.code})\n${j.error.message}`
        : j.result?.content?.[0]?.text || JSON.stringify(j, null, 2);
      fetchAuditLogs();
    } catch (e) {
      playOutput = `// Request failed\n${e.message}`;
    } finally {
      playLoading = false;
    }
  }

  async function handleUpdateProfile(e) {
    e.preventDefault();
    profileNotice = '';
    const r = await fetch('/api/account/profile', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ username: editUsername })
    });
    const j = await r.json();
    profileNotice = r.ok && j.ok ? `Saved @${j.username}` : `Error: ${j.error || r.status}`;
    if (r.ok && j.ok) refreshStatus();
  }

  async function handleChangePassword(e) {
    e.preventDefault();
    passNotice = '';
    const r = await fetch('/api/account/password', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ current: currentPass, next: nextPass })
    });
    const j = await r.json();
    passNotice = r.ok && j.ok ? (j.message || 'Password updated.') : `Error: ${j.error || r.status}`;
    if (r.ok && j.ok) { currentPass = ''; nextPass = ''; fetchSessions(); }
  }

  async function startTotpSetup() {
    totpNotice = '';
    const r = await fetch('/api/account/totp/setup', {
      method: 'POST',
      headers: { Authorization: `Bearer ${sessionToken}` }
    });
    const j = await r.json();
    if (r.ok && j.ok) { totpQr = j.qr; totpSecret = j.secret; totpVerifyCode = ''; }
    else totpNotice = `Error: ${j.error || r.status}`;
  }

  async function verifyTotpSetup(e) {
    e.preventDefault();
    totpNotice = '';
    const r = await fetch('/api/account/totp/verify', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ code: totpVerifyCode })
    });
    const j = await r.json();
    if (r.ok && j.ok) { totpNotice = '2FA enabled.'; totpQr = ''; totpSecret = ''; totpVerifyCode = ''; refreshStatus(); }
    else totpNotice = `Error: ${j.error || r.status}`;
  }

  async function handleDisableTotp(e) {
    e.preventDefault();
    totpNotice = '';
    const r = await fetch('/api/account/totp/disable', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ password: totpDisablePass, code: totpDisableCode })
    });
    const j = await r.json();
    if (r.ok && j.ok) { totpNotice = '2FA disabled.'; totpDisablePass = ''; totpDisableCode = ''; refreshStatus(); }
    else totpNotice = `Error: ${j.error || r.status}`;
  }

  async function revokeSession(id) {
    await fetch('/api/account/sessions/revoke', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ id })
    });
    fetchSessions();
  }
</script>

<div class="console-shell" class:collapsed={sidebarCollapsed}>
  <!-- Clean Desktop Left Sidebar (Collapsible) -->
  <aside class="sidebar">
    <div class="sidebar-top">
      <div class="sidebar-brand">
        <button class="brand" onclick={() => navigate('/')} title="Pluxa Home">
          <span class="brand-mark">P</span>
          {#if !sidebarCollapsed}<span>pluxa</span>{/if}
        </button>
        {#if !sidebarCollapsed}
          <span class="dot-live" title="Operational"></span>
        {/if}
      </div>

      <nav class="side-nav">
        <button class="side-item" class:active={activeTab === 'fleet'} onclick={() => (activeTab = 'fleet')} title="Machines">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
            {#if !sidebarCollapsed}<span>Machines</span>{/if}
          </span>
          {#if !sidebarCollapsed}<span class="badge">{devices.length}</span>{/if}
        </button>

        <button class="side-item" class:active={activeTab === 'enroll'} onclick={() => (activeTab = 'enroll')} title="Enroll Machine">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="16"/><line x1="8" y1="12" x2="16" y2="12"/></svg>
            {#if !sidebarCollapsed}<span>Enroll</span>{/if}
          </span>
          {#if !sidebarCollapsed && pendingPairs.length > 0}
            <span class="badge amber">{pendingPairs.length}</span>
          {:else if sidebarCollapsed && pendingPairs.length > 0}
            <span class="dot-amber"></span>
          {/if}
        </button>

        <button class="side-item" class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')} title="Tool Console">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
            {#if !sidebarCollapsed}<span>Console</span>{/if}
          </span>
        </button>

        <button class="side-item" class:active={activeTab === 'audit'} onclick={() => { activeTab = 'audit'; fetchAuditLogs(); }} title="Activity Log">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>
            {#if !sidebarCollapsed}<span>Activity</span>{/if}
          </span>
        </button>

        <button class="side-item" class:active={activeTab === 'account'} onclick={() => { activeTab = 'account'; fetchSessions(); }} title="Account & Security">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>
            {#if !sidebarCollapsed}<span>Account</span>{/if}
          </span>
        </button>
      </nav>

      <div class="sidebar-section">
        {#if !sidebarCollapsed}
          <div class="sidebar-label">Services</div>
        {/if}
        <a class="sidebar-ext" href={routerUrl.replace(/\/v1$/, '')} target="_blank" rel="noopener noreferrer" title="LLM Router">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><circle cx="18" cy="5" r="3"/><circle cx="6" cy="12" r="3"/><circle cx="18" cy="19" r="3"/><line x1="8.59" y1="13.51" x2="15.42" y2="17.49"/><line x1="15.41" y1="6.51" x2="8.59" y2="10.49"/></svg>
            {#if !sidebarCollapsed}<span>LLM Router</span>{/if}
          </span>
          {#if !sidebarCollapsed}<span>↗</span>{/if}
        </a>
        <a class="sidebar-ext" href={researchUrl} target="_blank" rel="noopener noreferrer" title="Research Hub">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20"/><path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z"/></svg>
            {#if !sidebarCollapsed}<span>Research Hub</span>{/if}
          </span>
          {#if !sidebarCollapsed}<span>↗</span>{/if}
        </a>
      </div>
    </div>

    <div class="sidebar-bottom">
      {#if !sidebarCollapsed && currentUser}
        <div class="user-chip">
          <div class="user-chip-meta">
            <div class="user-chip-name">@{currentUser.username || 'admin'}</div>
            <div class="user-chip-email">{currentUser.email}</div>
          </div>
          <button class="icon-btn" onclick={toggleTheme} title="Toggle Theme">
            {#if theme === 'dark'}
              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.93 4.93l1.41 1.41m11.32 11.32l1.41 1.41M2 12h2m16 0h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
            {:else}
              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>
            {/if}
          </button>
        </div>
        <button class="btn" style="width:100%" onclick={onSignOut}>Sign Out</button>
      {:else}
        <div class="sidebar-collapsed-actions">
          <button class="icon-btn" onclick={toggleTheme} title="Toggle Theme">
            {#if theme === 'dark'}
              <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.93 4.93l1.41 1.41m11.32 11.32l1.41 1.41M2 12h2m16 0h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
            {:else}
              <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>
            {/if}
          </button>
          <button class="icon-btn" onclick={onSignOut} title="Sign Out">
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/><polyline points="16 17 21 12 16 7"/><line x1="21" y1="12" x2="9" y2="12"/></svg>
          </button>
        </div>
      {/if}
    </div>
  </aside>

  <!-- Main Workspace Area -->
  <div class="console-content">
    <header class="console-header">
      <div style="display:flex;align-items:center;gap:10px">
        <button
          class="icon-btn sidebar-toggle-btn"
          onclick={toggleSidebar}
          title={sidebarCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
          aria-label="Toggle sidebar"
        >
          <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <rect x="3" y="3" width="18" height="18" rx="2"/>
            <line x1="9" y1="3" x2="9" y2="21"/>
          </svg>
        </button>
        <h1>{tabTitles[activeTab]}</h1>
      </div>
      <div style="display:flex;align-items:center;gap:8px">
        <button class="btn btn-sm" onclick={() => copyText(mcpEndpoint, 'hdr-mcp')}>
          {copiedKey === 'hdr-mcp' ? 'Copied MCP URL' : 'Copy MCP URL'}
        </button>
        <button class="btn btn-sm btn-primary" onclick={() => (activeTab = 'enroll')}>+ Add Machine</button>
      </div>
    </header>

    <main class="console-body">
      {#if activeTab === 'fleet'}
        <div class="endpoint-strip">
          <div class="strip-card">
            <div class="strip-meta">
              <span class="strip-label">MCP Endpoint</span>
              <span class="strip-val">{mcpEndpoint}</span>
            </div>
            <button class="btn btn-sm" onclick={() => copyText(mcpEndpoint, 'mcp')}>
              {copiedKey === 'mcp' ? 'Copied' : 'Copy'}
            </button>
          </div>
          <div class="strip-card">
            <div class="strip-meta">
              <span class="strip-label">LLM Router</span>
              <span class="strip-val">{routerUrl}</span>
            </div>
            <button class="btn btn-sm" onclick={() => copyText(routerUrl, 'router')}>
              {copiedKey === 'router' ? 'Copied' : 'Copy'}
            </button>
          </div>
        </div>

        <div class="fleet-layout" class:with-drawer={selectedDevice !== null}>
          <div class="card">
            <div class="card-head">
              <div>
                <h2>Online Machines ({devices.length})</h2>
                <p>Click a machine to inspect files or open a terminal.</p>
              </div>
              <button class="btn btn-sm" onclick={() => refreshStatus()}>Refresh</button>
            </div>

            {#if devices.length === 0}
              <div style="padding:36px 20px;text-align:center;color:var(--text-secondary)">
                <strong>No machines online</strong>
                <p style="margin:4px 0 0;font-size:12.5px">Click "+ Add Machine" to connect your first workstation.</p>
              </div>
            {:else}
              <div class="machine-grid">
                {#each devices as d (d.device_id)}
                  <div
                    class="machine-row"
                    class:selected={selectedDevice?.device_id === d.device_id}
                    role="button"
                    tabindex="0"
                    onclick={() => selectMachine(d)}
                    onkeydown={(e) => e.key === 'Enter' && selectMachine(d)}
                  >
                    <div>
                      <div class="machine-title">
                        <span class="dot-live"></span>
                        <span>{d.device_id}</span>
                        <span class="badge">{d.os}/{d.arch}</span>
                        {#if d.container}<span class="badge">container</span>{/if}
                      </div>
                      <div class="machine-sub">{d.hostname} · {d.workspace}</div>
                    </div>
                    <span class="badge" class:emerald={d.mode === 'workspace'} class:amber={d.mode === 'full'}>{d.mode}</span>
                  </div>
                {/each}
              </div>
            {/if}

            {#if pairedDevices.length > 0}
              <div style="border-top:1px solid var(--border);padding:14px 18px">
                <span class="field-label">Paired Devices</span>
                {#each pairedDevices as pd (pd.device_id + pd.created_at)}
                  <div style="display:flex;justify-content:space-between;align-items:center;padding:8px 0;border-bottom:1px solid var(--border)">
                    <div>
                      <strong style="font-size:13px">{pd.device_id}</strong>
                      <span class="badge" style="margin-left:6px">{pd.os} · {pd.mode}</span>
                    </div>
                    <button class="btn btn-sm btn-danger" onclick={() => revokeDevice(pd.device_id)}>Revoke</button>
                  </div>
                {/each}
              </div>
            {/if}
          </div>

          {#if selectedDevice}
            <div class="card">
              <div class="card-head">
                <div>
                  <h2>{selectedDevice.device_id}</h2>
                  <p class="mono" style="font-size:11.5px">{selectedDevice.workspace}</p>
                </div>
                <button class="btn btn-sm" onclick={() => (selectedDevice = null)}>Close</button>
              </div>

              <div class="inspector-tabs">
                <button class="insp-tab" class:active={inspectorTab === 'files'} onclick={() => (inspectorTab = 'files')}>Files</button>
                <button class="insp-tab" class:active={inspectorTab === 'shell'} onclick={() => (inspectorTab = 'shell')}>
                  Terminal ({selectedDevice.os === 'windows' ? 'PowerShell' : 'Shell'})
                </button>
              </div>

              <div class="card-body">
                {#if inspectorTab === 'files'}
                  <div style="display:flex;gap:8px;margin-bottom:10px">
                    <input class="input mono" type="text" bind:value={explorerPath} placeholder="." />
                    <button class="btn btn-sm" onclick={() => loadDirectory(explorerPath)} disabled={explorerLoading}>
                      {explorerLoading ? '…' : 'Open'}
                    </button>
                    <button class="btn btn-sm" onclick={() => loadDirectory('.')}>Root</button>
                  </div>

                  {#if explorerFileContent}
                    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:6px">
                      <span class="field-label" style="margin:0">Preview</span>
                      <button class="btn btn-sm" onclick={() => (explorerFileContent = '')}>← Back</button>
                    </div>
                    <pre class="terminal-box">{explorerFileContent}</pre>
                  {:else}
                    <div class="file-list">
                      {#if explorerEntries.length === 0}
                        <div style="color:var(--text-muted);font-size:12.5px;padding:12px">Empty directory.</div>
                      {:else}
                        {#each explorerEntries as entry}
                          <div class="file-item" role="button" tabindex="0" onclick={() => openEntry(entry)} onkeydown={(e) => e.key === 'Enter' && openEntry(entry)}>
                            <span>{entry.type === 'dir' ? '[dir]' : '[file]'} {entry.name}</span>
                            <span style="color:var(--text-muted)">{entry.type === 'dir' ? '' : `${entry.size} B`}</span>
                          </div>
                        {/each}
                      {/if}
                    </div>
                  {/if}
                {:else}
                  <form onsubmit={runQuickShell} style="display:flex;gap:8px;margin-bottom:12px">
                    <input class="input mono" type="text" bind:value={quickCmd} placeholder={selectedDevice.os === 'windows' ? 'dir, whoami, hostname…' : 'uname -a, ls -la…'} />
                    <button class="btn btn-primary" type="submit" disabled={quickShellLoading}>
                      {quickShellLoading ? 'Running…' : 'Run'}
                    </button>
                  </form>
                  <pre class="terminal-box">{quickShellOut}</pre>
                {/if}
              </div>
            </div>
          {/if}
        </div>
      {/if}

      {#if activeTab === 'enroll'}
        <div class="split-2">
          <div class="card">
            <div class="card-head">
              <div>
                <h2>1. Launch Command</h2>
                <p>Configure access boundaries for your machine.</p>
              </div>
            </div>
            <div class="card-body">
              <div class="field">
                <span class="field-label">Access Mode</span>
                <div class="mode-segment" role="radiogroup" aria-label="Access Mode">
                  <button type="button" class="mode-opt" class:active={builderMode === 'readonly'} onclick={() => (builderMode = 'readonly')}>Read Only</button>
                  <button type="button" class="mode-opt" class:active={builderMode === 'workspace'} onclick={() => (builderMode = 'workspace')}>Workspace</button>
                  <button type="button" class="mode-opt" class:active={builderMode === 'full'} onclick={() => (builderMode = 'full')}>Full</button>
                </div>
              </div>

              <div class="field-grid-2">
                <div>
                  <label class="field-label" for="e-name">Machine Name</label>
                  <input id="e-name" class="input mono" type="text" bind:value={builderName} placeholder="Auto (hostname)" />
                </div>
                <div>
                  <label class="field-label" for="e-dir">Directory</label>
                  <input id="e-dir" class="input mono" type="text" bind:value={builderDir} placeholder="Auto (default workspace)" />
                </div>
              </div>

              <div class="field">
                <label style="display:flex;align-items:center;gap:8px;cursor:pointer;font-size:12.5px;color:var(--text-secondary)">
                  <input type="checkbox" bind:checked={builderEphemeral} />
                  <span>Ephemeral session (do not persist token on disk)</span>
                </label>
              </div>

              <div class="field" style="margin-bottom:0">
                <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
                  <span class="field-label" style="margin:0">One-Liner Command</span>
                  <div class="os-bar">
                    <button class="os-logo-btn" class:active={enrollOs === 'windows'} onclick={() => (enrollOs = 'windows')} title="Windows">
                      <svg viewBox="0 0 24 24" width="15" height="15" fill="currentColor"><path d="M3 5.3v6.35h7.25V4.3L3 5.3zm0 13.4l7.25 1V12.4H3v6.3zm8.1 1.12L21 21.2v-8.8h-9.9v7.42zm0-15.64v7.47H21V2.8l-9.9 1.38z"/></svg>
                    </button>
                    <button class="os-logo-btn" class:active={enrollOs === 'linux'} onclick={() => (enrollOs = 'linux')} title="Linux / macOS">
                      <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
                    </button>
                  </div>
                </div>
                <div class="code-line">
                  <span>{customCli}</span>
                  <button class="btn btn-sm" onclick={() => copyText(customCli, 'c-cli')}>{copiedKey === 'c-cli' ? 'Copied' : 'Copy'}</button>
                </div>
              </div>
            </div>
          </div>

          <div class="card">
            <div class="card-head">
              <div>
                <h2>2. Approve Pairing</h2>
                <p>Authorize the <code>PLX-XXXX</code> code shown in your terminal.</p>
              </div>
            </div>
            <div class="card-body">
              <div style="display:flex;gap:8px;margin-bottom:14px">
                <input class="input mono" type="text" bind:value={pairCode} placeholder="PLX-XXXX" />
                <button class="btn btn-primary" onclick={() => approveDevice()}>Approve</button>
              </div>
              {#if pairNotice}
                <p style="color:var(--emerald);font-size:12.5px;margin:0 0 12px">{pairNotice}</p>
              {/if}

              <span class="field-label">Pending ({pendingPairs.length})</span>
              {#if pendingPairs.length === 0}
                <div style="color:var(--text-muted);font-size:12.5px">No pending requests.</div>
              {:else}
                {#each pendingPairs as p (p.code)}
                  <div style="display:flex;justify-content:space-between;align-items:center;padding:8px 0;border-bottom:1px solid var(--border)">
                    <div>
                      <strong>{p.device_id}</strong> <span class="mono">{p.code}</span>
                      <div style="font-size:11.5px;color:var(--text-muted)">{p.os} · {p.mode}</div>
                    </div>
                    <button class="btn btn-sm btn-emerald" onclick={() => approveDevice(p.code)}>Approve</button>
                  </div>
                {/each}
              {/if}
            </div>
          </div>
        </div>
      {/if}

      {#if activeTab === 'console'}
        <div class="split-2">
          <div class="card">
            <div class="card-head">
              <div>
                <h2>Tool Dispatcher</h2>
                <p>Invoke MCP tools directly on any connected machine.</p>
              </div>
            </div>
            <div class="card-body">
              <div class="field-grid">
                <div>
                  <label class="field-label" for="r-dev">Machine</label>
                  <select id="r-dev" class="select" bind:value={playDevice}>
                    {#each devices as d (d.device_id)}
                      <option value={d.device_id}>{d.device_id} ({d.mode})</option>
                    {/each}
                  </select>
                </div>
                <div>
                  <label class="field-label" for="r-tool">Tool</label>
                  <select id="r-tool" class="select" bind:value={playTool}>
                    <option value="sys_info">sys_info</option>
                    <option value="fs_list">fs_list</option>
                    <option value="fs_read">fs_read</option>
                    <option value="fs_write">fs_write</option>
                    <option value="shell_exec">shell_exec</option>
                    <option value="transfer_file">transfer_file</option>
                    <option value="list_devices">list_devices</option>
                  </select>
                </div>
              </div>

              {#if playTool === 'fs_list' || playTool === 'fs_read' || playTool === 'fs_write'}
                <div class="field"><label class="field-label" for="r-path">Path</label><input id="r-path" class="input mono" type="text" bind:value={playPath} /></div>
              {/if}
              {#if playTool === 'fs_write'}
                <div class="field"><label class="field-label" for="r-content">Content</label><textarea id="r-content" class="textarea mono" rows="4" bind:value={playContent}></textarea></div>
              {/if}
              {#if playTool === 'shell_exec'}
                <div class="field"><label class="field-label" for="r-cmd">Command</label><input id="r-cmd" class="input mono" type="text" bind:value={playCommand} /></div>
              {/if}
              {#if playTool === 'transfer_file'}
                <div class="field-grid">
                  <input class="input mono" type="text" bind:value={srcDevice} placeholder="source_device" />
                  <input class="input mono" type="text" bind:value={srcPath} placeholder="source_path" />
                </div>
                <div class="field-grid">
                  <input class="input mono" type="text" bind:value={dstDevice} placeholder="target_device" />
                  <input class="input mono" type="text" bind:value={dstPath} placeholder="target_path" />
                </div>
              {/if}

              <button class="btn btn-primary" onclick={runConsoleTool} disabled={playLoading}>
                {playLoading ? 'Running…' : `Run ${playTool}`}
              </button>

              <div style="margin-top:22px;padding-top:16px;border-top:1px solid var(--border)">
                <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
                  <span class="field-label" style="margin:0">Client Config (mcp.json)</span>
                  <button class="btn btn-sm" onclick={() => copyText(mcpConfigSnippet, 'mcp-json')}>{copiedKey === 'mcp-json' ? 'Copied' : 'Copy JSON'}</button>
                </div>
                <pre class="terminal-box" style="min-height:110px">{mcpConfigSnippet}</pre>
              </div>
            </div>
          </div>

          <div class="card">
            <div class="card-head">
              <h2>Output</h2>
              {#if playLatency !== null}<span class="badge emerald">{playLatency} ms</span>{/if}
            </div>
            <div class="card-body">
              <pre class="terminal-box">{playOutput}</pre>
            </div>
          </div>
        </div>
      {/if}

      {#if activeTab === 'audit'}
        <div class="card">
          <div class="card-head">
            <div>
              <h2>Activity Log</h2>
              <p>Recent MCP tool executions recorded in PostgreSQL.</p>
            </div>
            <button class="btn btn-sm" onclick={fetchAuditLogs}>Refresh</button>
          </div>
          {#if auditLogs.length === 0}
            <div style="padding:36px;text-align:center;color:var(--text-muted)">No executions recorded yet.</div>
          {:else}
            <div style="overflow-x:auto">
              <table style="width:100%;border-collapse:collapse;text-align:left">
                <thead>
                  <tr style="border-bottom:1px solid var(--border);font-size:11px;color:var(--text-muted);text-transform:uppercase">
                    <th style="padding:10px 16px">Time</th>
                    <th style="padding:10px 16px">Machine</th>
                    <th style="padding:10px 16px">Tool</th>
                    <th style="padding:10px 16px">Status</th>
                    <th style="padding:10px 16px">Latency</th>
                  </tr>
                </thead>
                <tbody>
                  {#each auditLogs as log (log.id)}
                    <tr style="border-bottom:1px solid var(--border);font-size:12.5px">
                      <td class="mono" style="padding:10px 16px;color:var(--text-muted)">{new Date(log.created_at).toLocaleString()}</td>
                      <td class="mono" style="padding:10px 16px">{log.device_id}</td>
                      <td class="mono" style="padding:10px 16px">{log.tool}</td>
                      <td style="padding:10px 16px"><span class="badge" class:emerald={log.ok} class:red={!log.ok}>{log.ok ? 'ok' : 'error'}</span></td>
                      <td class="mono" style="padding:10px 16px">{log.duration_ms} ms</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}
        </div>
      {/if}

      {#if activeTab === 'account'}
        <div class="split-2">
          <div class="card">
            <div class="card-head">
              <div>
                <h2>Two-Factor Authentication</h2>
                <p>Protect sign-in and OAuth with Google Authenticator or Authy.</p>
              </div>
              {#if currentUser?.totp_enabled}
                <span class="badge emerald">Active</span>
              {:else}
                <span class="badge amber">Disabled</span>
              {/if}
            </div>
            <div class="card-body">
              {#if currentUser?.totp_enabled}
                <form onsubmit={handleDisableTotp}>
                  <div class="field"><label class="field-label" for="dis-pass">Current Password</label><input id="dis-pass" class="input" type="password" required bind:value={totpDisablePass} placeholder="••••••••" /></div>
                  <div class="field"><label class="field-label" for="dis-code">6-Digit Code</label><input id="dis-code" class="input mono" type="text" maxlength="6" required bind:value={totpDisableCode} placeholder="123456" /></div>
                  <button class="btn btn-danger" type="submit">Disable 2FA</button>
                </form>
              {:else if totpQr}
                <div style="text-align:center;margin-bottom:16px">
                  <div style="display:inline-block;background:#ffffff;padding:12px;border-radius:10px;border:1px solid var(--border)">
                    <img src={totpQr} alt="2FA QR Code" width="190" height="190" style="display:block" />
                  </div>
                  <div class="code-line" style="margin-top:12px">
                    <span>{totpSecret}</span>
                    <button class="btn btn-sm" onclick={() => copyText(totpSecret, 'totp-sec')}>{copiedKey === 'totp-sec' ? 'Copied' : 'Copy'}</button>
                  </div>
                </div>
                <form onsubmit={verifyTotpSetup}>
                  <label class="field-label" for="ver-code">6-Digit Verification Code</label>
                  <div style="display:flex;gap:8px">
                    <input id="ver-code" class="input mono" type="text" maxlength="6" required bind:value={totpVerifyCode} placeholder="123456" />
                    <button class="btn btn-primary" type="submit">Enable</button>
                  </div>
                </form>
              {:else}
                <button class="btn btn-primary" onclick={startTotpSetup}>Setup 2FA with QR Code</button>
              {/if}
              {#if totpNotice}<p style="margin:12px 0 0;font-size:12.5px;color:var(--emerald)">{totpNotice}</p>{/if}
            </div>
          </div>

          <div class="card">
            <div class="card-head">
              <div>
                <h2>Profile &amp; Sessions</h2>
                <p>{currentUser?.email || ''}</p>
              </div>
            </div>
            <div class="card-body">
              <form onsubmit={handleUpdateProfile} style="margin-bottom:18px;padding-bottom:16px;border-bottom:1px solid var(--border)">
                <label class="field-label" for="prof-user">Username</label>
                <div style="display:flex;gap:8px">
                  <input id="prof-user" class="input mono" type="text" bind:value={editUsername} />
                  <button class="btn" type="submit">Save</button>
                </div>
                {#if profileNotice}<p style="margin:8px 0 0;font-size:12px;color:var(--emerald)">{profileNotice}</p>{/if}
              </form>

              <form onsubmit={handleChangePassword} style="margin-bottom:18px;padding-bottom:16px;border-bottom:1px solid var(--border)">
                <div class="field-grid">
                  <div><label class="field-label" for="cp-cur">Current Password</label><input id="cp-cur" class="input" type="password" required bind:value={currentPass} /></div>
                  <div><label class="field-label" for="cp-new">New Password</label><input id="cp-new" class="input" type="password" required bind:value={nextPass} placeholder="Min 8 chars" /></div>
                </div>
                <button class="btn btn-primary" type="submit">Update Password</button>
                {#if passNotice}<p style="margin:8px 0 0;font-size:12px;color:var(--emerald)">{passNotice}</p>{/if}
              </form>

              <span class="field-label">Active Sessions ({activeSessions.length})</span>
              {#if activeSessions.length === 0}
                <div style="color:var(--text-muted);font-size:12.5px">No active sessions listed.</div>
              {:else}
                {#each activeSessions as s (s.id)}
                  <div style="display:flex;justify-content:space-between;align-items:center;padding:8px 0;border-bottom:1px solid var(--border)">
                    <div>
                      <strong class="mono" style="font-size:12px">{s.label}</strong>
                      <div style="font-size:11px;color:var(--text-muted)">Exp {new Date(s.expires_at).toLocaleDateString()}</div>
                    </div>
                    <button class="btn btn-sm" onclick={() => revokeSession(s.id)}>Revoke</button>
                  </div>
                {/each}
              {/if}
            </div>
          </div>
        </div>
      {/if}
    </main>
  </div>

  <!-- Crisp Monochrome Mobile Bottom Bar -->
  <nav class="mobile-bar">
    <button class:active={activeTab === 'fleet'} onclick={() => (activeTab = 'fleet')}>
      <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
      <span>Machines</span>
    </button>
    <button class:active={activeTab === 'enroll'} onclick={() => (activeTab = 'enroll')}>
      <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="16"/><line x1="8" y1="12" x2="16" y2="12"/></svg>
      <span>Enroll</span>
    </button>
    <button class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')}>
      <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
      <span>Console</span>
    </button>
    <button class:active={activeTab === 'account'} onclick={() => { activeTab = 'account'; fetchSessions(); }}>
      <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>
      <span>Account</span>
    </button>
  </nav>
</div>
