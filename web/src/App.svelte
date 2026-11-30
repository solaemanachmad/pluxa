<script>
  import { onMount } from 'svelte';

  // Theme state ('dark' | 'light')
  let theme = $state('dark');

  // Authentication & Session state
  let authenticated = $state(false);
  let masterToken = $state('');
  let loginError = $state('');
  let authLoading = $state(false);

  // Navigation & Fleet state
  let activeTab = $state('fleet');
  let hubOnline = $state(true);
  let version = $state('0.1.0');
  let mcpEndpoint = $state('https://mcp.pluxa.tech/mcp');
  let routerUrl = $state('https://router.pluxa.tech/v1');
  let devices = $state([]);
  let pendingPairs = $state([]);

  // Landing page quick bootstrap tab ('windows' | 'unix' | 'cli')
  let landingOs = $state('unix');

  // Interactive Machine Inspector state
  let selectedDevice = $state(null);
  let inspectorTab = $state('files'); // 'files' | 'shell'
  let explorerPath = $state('.');
  let explorerEntries = $state([]);
  let explorerFileContent = $state('');
  let explorerLoading = $state(false);
  let quickCmd = $state('uname -a');
  let quickShellOut = $state('// Select a machine and run a command to see live stdout/stderr.');
  let quickShellLoading = $state(false);

  // Enroll & Pairing state
  let pairCode = $state('');
  let pairNotice = $state('');
  let builderName = $state('workstation-01');
  let builderMode = $state('workspace');
  let builderDir = $state('./workspace');
  let builderEphemeral = $state(false);

  // Advanced RPC Console state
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

  let copiedKey = $state('');

  let baseUrl = $derived(mcpEndpoint.replace(/\/mcp$/, ''));
  let wsUrl = $derived(baseUrl.replace(/^http/, 'ws') + '/ws/agent');
  let psBootstrap = $derived(`irm ${baseUrl}/install.ps1 | iex`);
  let shBootstrap = $derived(`curl -fsSL ${baseUrl}/install.sh | sh`);
  let customCli = $derived(
    `agent --hub ${wsUrl} --name ${builderName || 'node-01'} --mode ${builderMode} --workspace ${builderDir || '.'}${builderEphemeral ? ' --ephemeral' : ''}`
  );

  function applyTheme(next) {
    theme = next;
    document.documentElement.setAttribute('data-theme', next);
    localStorage.setItem('pluxa_theme', next);
  }

  function toggleTheme() {
    applyTheme(theme === 'dark' ? 'light' : 'dark');
  }

  async function fetchStatus(tokenToUse) {
    const tok = (tokenToUse !== undefined ? tokenToUse : masterToken).trim();
    const headers = tok ? { 'x-pluxa-token': tok } : {};
    try {
      const r = await fetch('/api/status', { cache: 'no-store', headers });
      const j = await r.json();
      if (!r.ok || !j.ok) throw new Error('Offline');
      hubOnline = true;
      version = j.version || '0.1.0';
      if (j.mcp_endpoint) mcpEndpoint = j.mcp_endpoint;
      if (j.nine_router_url) routerUrl = j.nine_router_url;

      if (j.authenticated) {
        authenticated = true;
        devices = j.online_devices || [];
        pendingPairs = j.pending_pairs || [];
        if (!playDevice && devices.length > 0) {
          playDevice = devices[0].device_id;
        }
        if (selectedDevice) {
          const updated = devices.find(d => d.device_id === selectedDevice.device_id);
          if (updated) selectedDevice = updated;
        }
        return true;
      } else {
        authenticated = false;
        devices = [];
        pendingPairs = [];
        return false;
      }
    } catch {
      hubOnline = false;
      return false;
    }
  }

  async function handleSignIn(e) {
    if (e) e.preventDefault();
    loginError = '';
    if (!masterToken.trim()) {
      loginError = 'Please enter your Master Token.';
      return;
    }
    authLoading = true;
    const ok = await fetchStatus(masterToken);
    authLoading = false;
    if (ok) {
      sessionStorage.setItem('pluxa_token', masterToken.trim());
      if (devices.length > 0 && !selectedDevice) {
        selectMachine(devices[0]);
      }
    } else {
      loginError = 'Invalid Master Token. Access denied.';
    }
  }

  function handleSignOut() {
    masterToken = '';
    authenticated = false;
    selectedDevice = null;
    devices = [];
    pendingPairs = [];
    sessionStorage.removeItem('pluxa_token');
  }

  onMount(() => {
    const savedTheme = localStorage.getItem('pluxa_theme') || 'dark';
    applyTheme(savedTheme);

    const savedTok = sessionStorage.getItem('pluxa_token');
    if (savedTok) {
      masterToken = savedTok;
    }
    fetchStatus(savedTok || '');

    const timer = setInterval(() => fetchStatus(), 3500);
    return () => clearInterval(timer);
  });

  async function copyText(text, key) {
    try {
      await navigator.clipboard.writeText(text);
      copiedKey = key;
      setTimeout(() => {
        if (copiedKey === key) copiedKey = '';
      }, 1500);
    } catch {
      copiedKey = '';
    }
  }

  async function callMcpTool(toolName, args) {
    const r = await fetch('/mcp', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        'x-pluxa-token': masterToken.trim()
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

  async function selectMachine(device) {
    selectedDevice = device;
    playDevice = device.device_id;
    explorerPath = '.';
    explorerFileContent = '';
    await loadDirectory('.');
  }

  async function loadDirectory(path) {
    if (!selectedDevice) return;
    explorerLoading = true;
    explorerFileContent = '';
    try {
      const j = await callMcpTool('fs_list', {
        device: selectedDevice.device_id,
        path
      });
      if (j.result && j.result.content && j.result.content[0]) {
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
        const j = await callMcpTool('fs_read', {
          device: selectedDevice.device_id,
          path: nextPath
        });
        if (j.result && j.result.content && j.result.content[0]) {
          const parsed = JSON.parse(j.result.content[0].text);
          explorerFileContent = parsed.content || '';
        }
      } catch (e) {
        explorerFileContent = `Error reading file: ${e.message}`;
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
      if (j.result && j.result.content && j.result.content[0]) {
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
      pairNotice = 'Enter a valid PLX-XXXX pairing code.';
      return;
    }
    try {
      const r = await fetch('/api/pair/approve', {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'x-pluxa-token': masterToken.trim()
        },
        body: JSON.stringify({ code })
      });
      const j = await r.json();
      if (r.ok && j.ok) {
        pairNotice = `Approved ${j.device_id} (${j.code}).`;
        pairCode = '';
        fetchStatus();
      } else {
        pairNotice = `Error: ${j.error || r.status}`;
      }
    } catch (e) {
      pairNotice = `Network error: ${e.message}`;
    }
  }

  async function runConsoleTool() {
    playLoading = true;
    const t0 = performance.now();
    let args = {};
    if (playTool === 'transfer_file') {
      args = {
        source_device: srcDevice,
        source_path: srcPath,
        target_device: dstDevice,
        target_path: dstPath
      };
    } else {
      if (playDevice) args.device = playDevice;
      if (playTool === 'fs_list' || playTool === 'fs_read') {
        args.path = playPath;
      } else if (playTool === 'fs_write') {
        args.path = playPath;
        args.content = playContent;
      } else if (playTool === 'shell_exec') {
        args.command = playCommand;
      }
    }

    try {
      const j = await callMcpTool(playTool, args);
      playLatency = Math.round(performance.now() - t0);
      if (j.error) {
        playOutput = `// JSON-RPC Error (${j.error.code})\n${j.error.message}`;
      } else if (j.result && j.result.content && j.result.content[0]) {
        playOutput = j.result.content[0].text;
      } else {
        playOutput = JSON.stringify(j, null, 2);
      }
    } catch (e) {
      playOutput = `// Request failed\n${e.message}`;
    } finally {
      playLoading = false;
    }
  }
</script>

<!-- Topbar -->
<header class="topbar">
  <div class="topbar-inner">
    <div style="display:flex;align-items:center;gap:22px">
      <a class="brand" href="/">
        <span class="brand-icon">P</span>
        <span>pluxa.tech</span>
        <span class="brand-tag">v{version}</span>
      </a>

      {#if authenticated}
        <nav class="nav-links desktop-nav">
          <button class="nav-btn" class:active={activeTab === 'fleet'} onclick={() => (activeTab = 'fleet')}>
            Fleet
            <span class="count-pill">{devices.length}</span>
          </button>
          <button class="nav-btn" class:active={activeTab === 'enroll'} onclick={() => (activeTab = 'enroll')}>
            Enroll
            {#if pendingPairs.length > 0}
              <span class="count-pill amber">{pendingPairs.length}</span>
            {/if}
          </button>
          <button class="nav-btn" class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')}>
            RPC Console
          </button>
        </nav>
      {/if}
    </div>

    <div class="topbar-actions">
      <div class="status-chip">
        <span class="pulse-dot" class:offline={!hubOnline}></span>
        <span>{hubOnline ? 'Relay Healthy' : 'Offline'}</span>
      </div>

      <button class="icon-btn" onclick={toggleTheme} title="Toggle Dark / Light Theme">
        {theme === 'dark' ? '☀' : '☾'}
      </button>

      {#if authenticated}
        <button class="btn" onclick={handleSignOut}>Lock</button>
      {/if}
    </div>
  </div>
</header>

{#if !authenticated}
  <!-- PUBLIC FRONT PAGE (Zero device metadata exposed!) -->
  <div class="landing-wrap">
    <div class="landing-grid">
      <div class="landing-hero">
        <div>
          <span class="badge emerald">CLOUD-TO-EDGE MCP CONTROL PLANE</span>
          <h1>Outbound device relay for isolated workstations &amp; containers.</h1>
          <p>Connect remote machines over encrypted WebSocket tunnels without opening inbound firewall ports. Protected by per-device pairing and workspace sandboxing.</p>

          <!-- Interactive Architecture Topology Preview -->
          <div class="topology">
            <div class="topo-row">
              <div class="topo-node">
                <strong>AI Client</strong>
                <small>HTTPS / JSON-RPC</small>
              </div>
              <div class="topo-line"></div>
              <div class="topo-node" style="border-color:var(--emerald-border)">
                <strong>pluxa.tech</strong>
                <small>Rust Relay Hub</small>
              </div>
              <div class="topo-line"></div>
              <div class="topo-node">
                <strong>Edge Nodes</strong>
                <small>Outbound WSS</small>
              </div>
            </div>
          </div>
        </div>

        <div>
          <div class="os-tabs">
            <button class="os-tab" class:active={landingOs === 'unix'} onclick={() => (landingOs = 'unix')}>
              Linux / macOS
            </button>
            <button class="os-tab" class:active={landingOs === 'windows'} onclick={() => (landingOs = 'windows')}>
              Windows PowerShell
            </button>
            <button class="os-tab" class:active={landingOs === 'cli'} onclick={() => (landingOs = 'cli')}>
              Agent Binary
            </button>
          </div>

          <div class="code-line">
            {#if landingOs === 'unix'}
              <span>{shBootstrap}</span>
              <button class="btn" onclick={() => copyText(shBootstrap, 'l-sh')}>
                {copiedKey === 'l-sh' ? 'Copied' : 'Copy'}
              </button>
            {:else if landingOs === 'windows'}
              <span>{psBootstrap}</span>
              <button class="btn" onclick={() => copyText(psBootstrap, 'l-ps')}>
                {copiedKey === 'l-ps' ? 'Copied' : 'Copy'}
              </button>
            {:else}
              <span>agent --hub {wsUrl} --name node-01 --mode workspace</span>
              <button class="btn" onclick={() => copyText(`agent --hub ${wsUrl} --name node-01 --mode workspace`, 'l-cli')}>
                {copiedKey === 'l-cli' ? 'Copied' : 'Copy'}
              </button>
            {/if}
          </div>
        </div>
      </div>

      <!-- Private Console Sign-In Gate -->
      <div class="auth-card">
        <span class="badge" style="align-self:flex-start;margin-bottom:12px">PRIVATE WORKSPACE</span>
        <h2>Unlock Control Plane</h2>
        <p>Connected machines, filesystem paths, and live RPC execution are restricted to authenticated operators.</p>

        <form onsubmit={handleSignIn}>
          <div class="field">
            <label class="field-label" for="login-token">Master Token (PLUXA_TOKEN)</label>
            <input
              id="login-token"
              class="input mono"
              type="password"
              bind:value={masterToken}
              placeholder="Enter operator token…"
              autocomplete="current-password"
            />
          </div>

          {#if loginError}
            <p style="color:var(--red);font-size:12.5px;margin:0 0 12px">{loginError}</p>
          {/if}

          <button class="btn btn-primary" type="submit" style="width:100%;padding:10px" disabled={authLoading}>
            {authLoading ? 'Verifying…' : 'Unlock Console →'}
          </button>
        </form>

        <div style="margin-top:24px;padding-top:16px;border-top:1px solid var(--border);display:flex;justify-content:space-between;font-size:12px;color:var(--text-muted)">
          <span>MCP Endpoint</span>
          <span class="mono">{mcpEndpoint}</span>
        </div>
      </div>
    </div>
  </div>
{:else}
  <!-- AUTHENTICATED OPERATOR CONSOLE -->
  <main class="container">
    <!-- Clean 3-Card Endpoint Strip -->
    <div class="endpoint-strip">
      <div class="strip-card">
        <div class="strip-meta">
          <span class="strip-label">MCP Endpoint</span>
          <span class="strip-val">{mcpEndpoint}</span>
        </div>
        <button class="btn" onclick={() => copyText(mcpEndpoint, 'mcp')}>
          {copiedKey === 'mcp' ? 'Copied' : 'Copy'}
        </button>
      </div>

      <div class="strip-card">
        <div class="strip-meta">
          <span class="strip-label">LLM Router Gateway</span>
          <span class="strip-val">{routerUrl}</span>
        </div>
        <button class="btn" onclick={() => copyText(routerUrl, 'router')}>
          {copiedKey === 'router' ? 'Copied' : 'Copy'}
        </button>
      </div>

      <div class="strip-card">
        <div class="strip-meta">
          <span class="strip-label">Outbound Agent Relay</span>
          <span class="strip-val">{wsUrl}</span>
        </div>
        <button class="btn" onclick={() => (activeTab = 'enroll')}>+ Enroll</button>
      </div>
    </div>

    {#if activeTab === 'fleet'}
      <div class="fleet-layout" class:with-drawer={selectedDevice !== null}>
        <!-- Machine List Card -->
        <div class="card">
          <div class="card-head">
            <div>
              <h2>Connected Fleet ({devices.length})</h2>
              <p>Click any machine to inspect its live filesystem or run quick commands.</p>
            </div>
            <button class="btn" onclick={() => fetchStatus()}>Refresh</button>
          </div>

          {#if devices.length === 0}
            <div style="padding:36px 20px;text-align:center;color:var(--text-secondary)">
              <strong>No machines connected</strong>
              <p style="margin:4px 0 0;font-size:12.5px">Open the Enroll tab to pair a workstation or container.</p>
            </div>
          {:else}
            <div class="machine-grid">
              {#each devices as d (d.device_id)}
                <div
                  class="machine-row"
                  class:selected={selectedDevice && selectedDevice.device_id === d.device_id}
                  role="button"
                  tabindex="0"
                  onclick={() => selectMachine(d)}
                  onkeydown={(e) => e.key === 'Enter' && selectMachine(d)}
                >
                  <div>
                    <div class="machine-title">
                      <span class="pulse-dot"></span>
                      <span>{d.device_id}</span>
                      <span class="badge">{d.os}/{d.arch}</span>
                      {#if d.container}
                        <span class="badge">container</span>
                      {/if}
                    </div>
                    <div class="machine-sub">{d.hostname} · {d.workspace}</div>
                  </div>

                  <div style="display:flex;align-items:center;gap:8px">
                    <span class="badge" class:emerald={d.mode === 'workspace'} class:amber={d.mode === 'full'}>
                      {d.mode}
                    </span>
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>

        <!-- Interactive Machine Inspector Drawer -->
        {#if selectedDevice}
          <div class="card">
            <div class="card-head">
              <div>
                <h2>Inspector: {selectedDevice.device_id}</h2>
                <p class="mono" style="font-size:11.5px">{selectedDevice.workspace}</p>
              </div>
              <button class="btn" onclick={() => (selectedDevice = null)}>Close ✕</button>
            </div>

            <div class="inspector-tabs">
              <button class="insp-tab" class:active={inspectorTab === 'files'} onclick={() => (inspectorTab = 'files')}>
                File Explorer
              </button>
              <button class="insp-tab" class:active={inspectorTab === 'shell'} onclick={() => (inspectorTab = 'shell')}>
                Quick Terminal
              </button>
            </div>

            <div class="card-body">
              {#if inspectorTab === 'files'}
                <div style="display:flex;gap:8px;margin-bottom:10px">
                  <input class="input mono" type="text" bind:value={explorerPath} placeholder="." />
                  <button class="btn" onclick={() => loadDirectory(explorerPath)} disabled={explorerLoading}>
                    {explorerLoading ? '…' : 'Open'}
                  </button>
                  <button class="btn" onclick={() => loadDirectory('.')}>Root</button>
                </div>

                {#if explorerFileContent}
                  <div style="margin-bottom:10px">
                    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:6px">
                      <span class="field-label" style="margin:0">File Preview</span>
                      <button class="btn" onclick={() => (explorerFileContent = '')}>← Back to folder</button>
                    </div>
                    <pre class="terminal-box">{explorerFileContent}</pre>
                  </div>
                {:else}
                  <div class="file-list">
                    {#if explorerEntries.length === 0}
                      <div style="color:var(--text-muted);font-size:12.5px;padding:12px">
                        Directory is empty or unreadable.
                      </div>
                    {:else}
                      {#each explorerEntries as entry}
                        <div
                          class="file-item"
                          role="button"
                          tabindex="0"
                          onclick={() => openEntry(entry)}
                          onkeydown={(e) => e.key === 'Enter' && openEntry(entry)}
                        >
                          <span>{entry.type === 'dir' ? '📁' : '📄'} {entry.name}</span>
                          <span style="color:var(--text-muted)">{entry.type === 'dir' ? 'DIR' : `${entry.size} B`}</span>
                        </div>
                      {/each}
                    {/if}
                  </div>
                {/if}
              {:else}
                <form onsubmit={runQuickShell} style="display:flex;gap:8px;margin-bottom:12px">
                  <input
                    class="input mono"
                    type="text"
                    bind:value={quickCmd}
                    placeholder="Enter shell command…"
                  />
                  <button class="btn btn-primary" type="submit" disabled={quickShellLoading}>
                    {quickShellLoading ? 'Running…' : 'Execute'}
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
              <h2>1. Agent Launch Configuration</h2>
              <p>Generate a scoped command for your workstation or container.</p>
            </div>
          </div>
          <div class="card-body">
            <div class="field-grid">
              <div>
                <label class="field-label" for="e-name">Device ID</label>
                <input id="e-name" class="input mono" type="text" bind:value={builderName} />
              </div>
              <div>
                <label class="field-label" for="e-mode">Policy Mode</label>
                <select id="e-mode" class="select" bind:value={builderMode}>
                  <option value="workspace">workspace (Sandboxed)</option>
                  <option value="readonly">readonly (Inspect only)</option>
                  <option value="full">full (Unrestricted)</option>
                </select>
              </div>
              <div>
                <label class="field-label" for="e-dir">Workspace Path</label>
                <input id="e-dir" class="input mono" type="text" bind:value={builderDir} />
              </div>
            </div>

            <div class="field">
              <label style="display:flex;align-items:center;gap:8px;cursor:pointer;font-size:12.5px;color:var(--text-secondary)">
                <input type="checkbox" bind:checked={builderEphemeral} />
                <span>Ephemeral mode (do not save device token on disk)</span>
              </label>
            </div>

            <div class="field">
              <span class="field-label">Generated CLI Command</span>
              <div class="code-line">
                <span>{customCli}</span>
                <button class="btn" onclick={() => copyText(customCli, 'c-cli')}>
                  {copiedKey === 'c-cli' ? 'Copied' : 'Copy'}
                </button>
              </div>
            </div>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <div>
              <h2>2. Approve Pairing Request</h2>
              <p>Authorize the <code>PLX-XXXX</code> code displayed on the node.</p>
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

            <span class="field-label">Pending Queue ({pendingPairs.length})</span>
            {#if pendingPairs.length === 0}
              <div style="color:var(--text-muted);font-size:12.5px">No devices waiting for approval.</div>
            {:else}
              {#each pendingPairs as p (p.code)}
                <div style="display:flex;justify-content:space-between;align-items:center;padding:8px 0;border-bottom:1px solid var(--border)">
                  <div>
                    <strong>{p.device_id}</strong> <span class="mono">{p.code}</span>
                    <div style="font-size:11.5px;color:var(--text-muted)">{p.os} · {p.mode}</div>
                  </div>
                  <button class="btn btn-emerald" onclick={() => approveDevice(p.code)}>Approve</button>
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
              <h2>MCP JSON-RPC Dispatcher</h2>
              <p>Execute any registered tool across your connected fleet.</p>
            </div>
          </div>
          <div class="card-body">
            <div class="field-grid">
              <div>
                <label class="field-label" for="r-dev">Target Machine</label>
                <select id="r-dev" class="select" bind:value={playDevice}>
                  {#each devices as d (d.device_id)}
                    <option value={d.device_id}>{d.device_id} ({d.mode})</option>
                  {/each}
                </select>
              </div>
              <div>
                <label class="field-label" for="r-tool">Tool Name</label>
                <select id="r-tool" class="select" bind:value={playTool}>
                  <option value="sys_info">sys_info</option>
                  <option value="fs_list">fs_list</option>
                  <option value="fs_read">fs_read</option>
                  <option value="fs_write">fs_write</option>
                  <option value="shell_exec">shell_exec</option>
                  <option value="transfer_file">transfer_file (Cross-PC)</option>
                  <option value="list_devices">list_devices</option>
                </select>
              </div>
            </div>

            {#if playTool === 'fs_list' || playTool === 'fs_read' || playTool === 'fs_write'}
              <div class="field">
                <label class="field-label" for="r-path">Path</label>
                <input id="r-path" class="input mono" type="text" bind:value={playPath} />
              </div>
            {/if}
            {#if playTool === 'fs_write'}
              <div class="field">
                <label class="field-label" for="r-content">Content</label>
                <textarea id="r-content" class="textarea mono" rows="4" bind:value={playContent}></textarea>
              </div>
            {/if}
            {#if playTool === 'shell_exec'}
              <div class="field">
                <label class="field-label" for="r-cmd">Command</label>
                <input id="r-cmd" class="input mono" type="text" bind:value={playCommand} />
              </div>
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
              {playLoading ? 'Executing…' : `Dispatch ${playTool}`}
            </button>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <h2>Tool Output</h2>
            {#if playLatency !== null}
              <span class="badge emerald">{playLatency} ms</span>
            {/if}
          </div>
          <div class="card-body">
            <pre class="terminal-box">{playOutput}</pre>
          </div>
        </div>
      </div>
    {/if}
  </main>

  <!-- Mobile Bottom Navigation -->
  <nav class="mobile-nav">
    <button class:active={activeTab === 'fleet'} onclick={() => (activeTab = 'fleet')}>
      <span>🖥</span>
      <span>Fleet ({devices.length})</span>
    </button>
    <button class:active={activeTab === 'enroll'} onclick={() => (activeTab = 'enroll')}>
      <span>➕</span>
      <span>Enroll</span>
    </button>
    <button class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')}>
      <span>⚡</span>
      <span>Console</span>
    </button>
  </nav>
{/if}
