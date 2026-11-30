<script>
  import { onMount } from 'svelte';

  let activeTab = $state('fleet');
  let hubOnline = $state(true);
  let version = $state('0.1.0');
  let mcpEndpoint = $state('https://mcp.pluxa.tech/mcp');
  let routerUrl = $state('https://router.pluxa.tech/v1');
  let devices = $state([]);
  let pendingPairs = $state([]);

  // Master token persisted in sessionStorage for seamless operator actions
  let masterToken = $state('');
  let pairCode = $state('');
  let pairNotice = $state('');

  // Agent CLI Builder
  let builderName = $state('workstation-01');
  let builderMode = $state('workspace');
  let builderDir = $state('./workspace');
  let builderEphemeral = $state(false);

  // RPC Console / Playground
  let playDevice = $state('');
  let playTool = $state('sys_info');
  let playPath = $state('.');
  let playCommand = $state('uname -a');
  let playContent = $state('');
  let playOutput = $state('// Ready. Select a target machine and invoke an MCP tool to inspect the JSON-RPC response.');
  let playLoading = $state(false);
  let playLatency = $state(null);

  // Transfer File state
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

  async function refreshStatus() {
    try {
      const r = await fetch('/api/status', { cache: 'no-store' });
      const j = await r.json();
      if (!r.ok || !j.ok) throw new Error('Offline');
      hubOnline = true;
      version = j.version || '0.1.0';
      mcpEndpoint = j.mcp_endpoint;
      routerUrl = j.nine_router_url;
      devices = j.online_devices || [];
      pendingPairs = j.pending_pairs || [];
      if (!playDevice && devices.length > 0) {
        playDevice = devices[0].device_id;
      }
    } catch {
      hubOnline = false;
    }
  }

  onMount(() => {
    const saved = sessionStorage.getItem('pluxa_token');
    if (saved) masterToken = saved;
    refreshStatus();
    const timer = setInterval(refreshStatus, 3000);
    return () => clearInterval(timer);
  });

  function saveToken(e) {
    masterToken = e.target.value;
    sessionStorage.setItem('pluxa_token', masterToken);
  }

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

  async function approveDevice(codeOverride) {
    const code = (codeOverride || pairCode).trim();
    const token = masterToken.trim();
    if (!token) {
      pairNotice = 'Enter your Master Token in the top-right bar first.';
      return;
    }
    if (!code) {
      pairNotice = 'Enter a valid PLX-XXXX pairing code.';
      return;
    }
    try {
      const r = await fetch('/api/pair/approve', {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'x-pluxa-token': token
        },
        body: JSON.stringify({ code })
      });
      const j = await r.json();
      if (r.ok && j.ok) {
        pairNotice = `Approved ${j.device_id} (${j.code}). Tunnel established.`;
        pairCode = '';
        refreshStatus();
      } else {
        pairNotice = `Error: ${j.error || r.status}`;
      }
    } catch (e) {
      pairNotice = `Network error: ${e.message}`;
    }
  }

  function openDeviceConsole(deviceId) {
    playDevice = deviceId;
    activeTab = 'console';
  }

  async function runTool() {
    if (!masterToken.trim()) {
      playOutput = '// Error 401: Enter your Master Token in the top-right header bar to authenticate MCP calls.';
      return;
    }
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
          params: {
            name: playTool,
            arguments: args
          }
        })
      });
      const j = await r.json();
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

<header class="header">
  <div class="header-inner">
    <div class="header-left">
      <a class="logo" href="/">
        <span class="logo-mark">P</span>
        <span>pluxa.tech</span>
        <span class="logo-sep">/</span>
        <span class="logo-env">control-plane</span>
      </a>

      <nav class="nav">
        <button class="nav-item" class:active={activeTab === 'fleet'} onclick={() => (activeTab = 'fleet')}>
          Machines
          <span class="nav-count">{devices.length}</span>
        </button>
        <button class="nav-item" class:active={activeTab === 'enroll'} onclick={() => (activeTab = 'enroll')}>
          Enroll Node
          {#if pendingPairs.length > 0}
            <span class="nav-count alert">{pendingPairs.length}</span>
          {/if}
        </button>
        <button class="nav-item" class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')}>
          MCP Console
        </button>
      </nav>
    </div>

    <div class="header-right">
      <div class="auth-pill" title="Master Token used to approve devices and invoke MCP tools">
        <span style="font-size:11px;color:var(--text-muted);font-family:var(--font-mono)">TOKEN</span>
        <input
          type="password"
          value={masterToken}
          oninput={saveToken}
          placeholder="Enter PLUXA_TOKEN…"
        />
      </div>

      <div class="status-pill">
        <span class="status-dot" class:offline={!hubOnline}></span>
        <span>{hubOnline ? `v${version} · Online` : 'Disconnected'}</span>
      </div>
    </div>
  </div>
</header>

<main class="workspace">
  <!-- Compact Infrastructure Endpoint Strip -->
  <div class="endpoint-bar">
    <div class="endpoint-box">
      <div class="endpoint-meta">
        <span class="endpoint-label">MCP Streamable HTTP (Claude, ChatGPT, WorkBuddy, Cursor, Qwen)</span>
        <span class="endpoint-url">{mcpEndpoint}</span>
      </div>
      <button class="btn" onclick={() => copyText(mcpEndpoint, 'mcp')}>
        {copiedKey === 'mcp' ? 'Copied' : 'Copy'}
      </button>
    </div>

    <div class="endpoint-box">
      <div class="endpoint-meta">
        <span class="endpoint-label">9Router Unified LLM Endpoint (OpenAI / Anthropic Compatible)</span>
        <span class="endpoint-url">{routerUrl}</span>
      </div>
      <button class="btn" onclick={() => copyText(routerUrl, 'router')}>
        {copiedKey === 'router' ? 'Copied' : 'Copy'}
      </button>
    </div>

    <div class="endpoint-box" style="gap:16px">
      <div>
        <span class="endpoint-label">Agent WebSocket Relay</span>
        <span class="endpoint-url">{wsUrl}</span>
      </div>
      <button class="btn" onclick={() => (activeTab = 'enroll')}>+ Add Machine</button>
    </div>
  </div>

  <!-- Pending Device Pairing Alert Banner -->
  {#if pendingPairs.length > 0}
    <div class="alert-banner">
      <div class="alert-info">
        <span class="badge amber">PAIRING REQUEST</span>
        <span>
          <strong>{pendingPairs[0].device_id}</strong> ({pendingPairs[0].os}) is requesting access with code
          <code class="mono" style="color:var(--text);font-weight:600">{pendingPairs[0].code}</code>
          (mode: <code>{pendingPairs[0].mode}</code>)
        </span>
      </div>
      <div style="display:flex;gap:8px">
        <button class="btn btn-emerald" onclick={() => approveDevice(pendingPairs[0].code)}>
          Approve {pendingPairs[0].code}
        </button>
      </div>
    </div>
  {/if}

  {#if activeTab === 'fleet'}
    <div class="surface-card">
      <div class="card-header">
        <div>
          <h2>Connected Machines ({devices.length})</h2>
          <p>Active outbound WebSocket tunnels registered with this Hub.</p>
        </div>
        <button class="btn" onclick={refreshStatus}>Refresh</button>
      </div>

      {#if devices.length === 0}
        <div class="empty-state">
          <strong>No active machines connected</strong>
          <span>Deploy the single-binary agent on a workstation or container to establish a tunnel.</span>
        </div>
      {:else}
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>Machine ID / Host</th>
                <th>Platform</th>
                <th>Policy Mode</th>
                <th>Sandboxed Workspace</th>
                <th>Modules</th>
                <th style="text-align:right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {#each devices as d (d.device_id)}
                <tr>
                  <td>
                    <div class="machine-name">
                      <span class="status-dot"></span>
                      <span>{d.device_id}</span>
                      {#if d.container}
                        <span class="badge">container</span>
                      {/if}
                    </div>
                    <div class="machine-host">{d.hostname}</div>
                  </td>
                  <td>
                    <span class="mono">{d.os}/{d.arch}</span>
                  </td>
                  <td>
                    <span class="badge" class:emerald={d.mode === 'workspace'} class:amber={d.mode === 'full'}>
                      {d.mode}
                    </span>
                  </td>
                  <td>
                    <span class="mono">{d.workspace}</span>
                  </td>
                  <td>
                    <div class="module-tags">
                      {#each d.modules || [] as m}
                        <span class="badge">{m}</span>
                      {/each}
                    </div>
                  </td>
                  <td style="text-align:right">
                    <button class="btn" onclick={() => openDeviceConsole(d.device_id)}>
                      Inspect / Run →
                    </button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </div>
  {/if}

  {#if activeTab === 'enroll'}
    <div class="split-grid">
      <div class="surface-card">
        <div class="card-header">
          <div>
            <h2>1. Launch Agent on Target Machine</h2>
            <p>Configure access boundaries before starting the outbound tunnel.</p>
          </div>
        </div>
        <div class="card-body">
          <div class="field-row">
            <div>
              <label class="field-label" for="b-name">Device Identifier</label>
              <input id="b-name" class="input mono" type="text" bind:value={builderName} placeholder="campus-lab-01" />
            </div>
            <div>
              <label class="field-label" for="b-mode">Access Policy</label>
              <select id="b-mode" class="select" bind:value={builderMode}>
                <option value="workspace">workspace (Sandboxed dir)</option>
                <option value="readonly">readonly (Inspect only)</option>
                <option value="full">full (Unrestricted user)</option>
              </select>
            </div>
            <div>
              <label class="field-label" for="b-dir">Workspace Directory</label>
              <input id="b-dir" class="input mono" type="text" bind:value={builderDir} placeholder="./project" />
            </div>
          </div>

          <div class="field-group">
            <label class="field-label" style="display:flex;align-items:center;gap:8px;cursor:pointer">
              <input type="checkbox" bind:checked={builderEphemeral} />
              <span>Ephemeral session (do not persist token to disk — recommended for shared/campus PCs)</span>
            </label>
          </div>

          <div class="field-group">
            <span class="field-label">CLI Execution Command</span>
            <div class="code-block">
              <span>{customCli}</span>
              <button class="btn" onclick={() => copyText(customCli, 'cli')}>
                {copiedKey === 'cli' ? 'Copied' : 'Copy'}
              </button>
            </div>
          </div>

          <div class="field-group" style="margin-top:18px">
            <span class="field-label">Windows PowerShell Bootstrap</span>
            <div class="code-block">
              <span>{psBootstrap}</span>
              <button class="btn" onclick={() => copyText(psBootstrap, 'ps')}>
                {copiedKey === 'ps' ? 'Copied' : 'Copy'}
              </button>
            </div>
          </div>

          <div class="field-group" style="margin-bottom:0">
            <span class="field-label">Linux / macOS / Container Bootstrap</span>
            <div class="code-block">
              <span>{shBootstrap}</span>
              <button class="btn" onclick={() => copyText(shBootstrap, 'sh')}>
                {copiedKey === 'sh' ? 'Copied' : 'Copy'}
              </button>
            </div>
          </div>
        </div>
      </div>

      <div class="surface-card">
        <div class="card-header">
          <div>
            <h2>2. Authorize Device Code</h2>
            <p>Approve the short <code>PLX-XXXX</code> code displayed in the agent terminal.</p>
          </div>
        </div>
        <div class="card-body">
          <div class="field-group">
            <label class="field-label" for="p-code">Pairing Code</label>
            <input
              id="p-code"
              class="input mono"
              type="text"
              bind:value={pairCode}
              placeholder="PLX-XXXX"
            />
          </div>

          <button class="btn btn-primary" style="width:100%" onclick={() => approveDevice()}>
            Authorize Device
          </button>

          {#if pairNotice}
            <p style="margin:12px 0 0;font-size:12.5px;color:var(--emerald)">{pairNotice}</p>
          {/if}

          <div style="margin-top:22px;border-top:1px solid var(--border);padding-top:14px">
            <span class="field-label">Pending Requests ({pendingPairs.length})</span>
            {#if pendingPairs.length === 0}
              <p style="color:var(--text-muted);font-size:12.5px;margin:4px 0 0">
                No pending pairing requests right now.
              </p>
            {:else}
              {#each pendingPairs as p (p.code)}
                <div style="display:flex;align-items:center;justify-content:space-between;padding:8px 0;border-bottom:1px solid var(--border)">
                  <div>
                    <strong style="font-size:13px">{p.device_id}</strong>
                    <span class="mono" style="margin-left:6px">{p.code}</span>
                    <div style="font-size:11.5px;color:var(--text-muted)">{p.os} · mode: {p.mode}</div>
                  </div>
                  <button class="btn btn-emerald" onclick={() => approveDevice(p.code)}>
                    Approve
                  </button>
                </div>
              {/each}
            {/if}
          </div>
        </div>
      </div>
    </div>
  {/if}

  {#if activeTab === 'console'}
    <div class="split-grid">
      <div class="surface-card">
        <div class="card-header">
          <div>
            <h2>JSON-RPC Tool Invocation</h2>
            <p>Dispatch live MCP tool calls to any connected node.</p>
          </div>
        </div>
        <div class="card-body">
          <div class="field-row">
            <div>
              <label class="field-label" for="c-dev">Target Machine</label>
              <select id="c-dev" class="select" bind:value={playDevice}>
                {#each devices as d (d.device_id)}
                  <option value={d.device_id}>{d.device_id} ({d.os} · {d.mode})</option>
                {/each}
              </select>
            </div>
            <div>
              <label class="field-label" for="c-tool">MCP Tool</label>
              <select id="c-tool" class="select" bind:value={playTool}>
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
            <div class="field-group">
              <label class="field-label" for="c-path">Target Path (relative to workspace)</label>
              <input id="c-path" class="input mono" type="text" bind:value={playPath} placeholder="." />
            </div>
          {/if}

          {#if playTool === 'fs_write'}
            <div class="field-group">
              <label class="field-label" for="c-content">File Content</label>
              <textarea id="c-content" class="textarea mono" rows="4" bind:value={playContent} placeholder="Enter file contents…"></textarea>
            </div>
          {/if}

          {#if playTool === 'shell_exec'}
            <div class="field-group">
              <label class="field-label" for="c-cmd">Shell Command</label>
              <input id="c-cmd" class="input mono" type="text" bind:value={playCommand} placeholder="ls -la" />
            </div>
          {/if}

          {#if playTool === 'transfer_file'}
            <div class="field-row">
              <div>
                <label class="field-label" for="tf-sd">Source Machine</label>
                <input id="tf-sd" class="input mono" type="text" bind:value={srcDevice} placeholder="oracle-sandbox-01" />
              </div>
              <div>
                <label class="field-label" for="tf-sp">Source Path</label>
                <input id="tf-sp" class="input mono" type="text" bind:value={srcPath} placeholder="data.txt" />
              </div>
            </div>
            <div class="field-row">
              <div>
                <label class="field-label" for="tf-dd">Destination Machine</label>
                <input id="tf-dd" class="input mono" type="text" bind:value={dstDevice} placeholder="workstation-01" />
              </div>
              <div>
                <label class="field-label" for="tf-dp">Destination Path</label>
                <input id="tf-dp" class="input mono" type="text" bind:value={dstPath} placeholder="copied.txt" />
              </div>
            </div>
          {/if}

          <button class="btn btn-primary" onclick={runTool} disabled={playLoading}>
            {playLoading ? 'Dispatching RPC…' : `Run ${playTool}`}
          </button>
        </div>
      </div>

      <div class="surface-card">
        <div class="card-header">
          <div>
            <h2>Response Output</h2>
            <p>Standardized MCP ToolResult payload returned by the node.</p>
          </div>
          {#if playLatency !== null}
            <span class="badge emerald">{playLatency} ms</span>
          {/if}
        </div>
        <div class="card-body">
          <pre class="terminal-output">{playOutput}</pre>
        </div>
      </div>
    </div>
  {/if}
</main>
