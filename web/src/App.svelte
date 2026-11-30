<script>
  import { onMount } from 'svelte';

  let activeTab = $state('devices');
  let hubOnline = $state(false);
  let version = $state('0.1.0');
  let mcpEndpoint = $state('https://mcp.pluxa.tech/mcp');
  let routerUrl = $state('https://router.pluxa.tech/v1');
  let devices = $state([]);
  let pendingPairs = $state([]);

  // Pairing & Auth state
  let pairCode = $state('');
  let masterToken = $state('');
  let pairFeedback = $state('');

  // Custom CLI Builder state
  let builderName = $state('lab-node-01');
  let builderMode = $state('workspace');
  let builderDir = $state('./project');
  let builderEphemeral = $state(true);

  // Live MCP Playground state
  let playDevice = $state('');
  let playTool = $state('sys_info');
  let playPath = $state('.');
  let playCommand = $state('echo "Hello from Pluxa!"');
  let playContent = $state('');
  let playOutput = $state('Run any MCP tool above to inspect real-time output from your target machine.');
  let playLoading = $state(false);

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
    refreshStatus();
    const timer = setInterval(refreshStatus, 3500);
    return () => clearInterval(timer);
  });

  async function copyText(text, key) {
    try {
      await navigator.clipboard.writeText(text);
      copiedKey = key;
      setTimeout(() => {
        if (copiedKey === key) copiedKey = '';
      }, 1400);
    } catch {
      copiedKey = '';
    }
  }

  async function approveDevice(codeToApprove) {
    const code = (codeToApprove || pairCode).trim();
    const token = masterToken.trim();
    if (!code || !token) {
      pairFeedback = 'Please enter both the Pairing Code (PLX-XXXX) and your Master Token.';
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
        pairFeedback = `Approved device '${j.device_id}' (${j.code})!`;
        pairCode = '';
        refreshStatus();
      } else {
        pairFeedback = `Approval failed: ${j.error || r.status}`;
      }
    } catch (e) {
      pairFeedback = `Network error: ${e.message}`;
    }
  }

  async function runPlaygroundTool() {
    if (!masterToken.trim()) {
      playOutput = 'Error: Enter your Master Token (PLUXA_TOKEN) first to invoke MCP tools.';
      return;
    }
    playLoading = true;
    let args = {};
    if (playDevice) args.device = playDevice;
    if (playTool === 'fs_list' || playTool === 'fs_read') {
      args.path = playPath;
    } else if (playTool === 'fs_write') {
      args.path = playPath;
      args.content = playContent;
    } else if (playTool === 'shell_exec') {
      args.command = playCommand;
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
      if (j.error) {
        playOutput = `JSON-RPC Error (${j.error.code}): ${j.error.message}`;
      } else if (j.result && j.result.content && j.result.content[0]) {
        playOutput = j.result.content[0].text;
      } else {
        playOutput = JSON.stringify(j, null, 2);
      }
    } catch (e) {
      playOutput = `Request failed: ${e.message}`;
    } finally {
      playLoading = false;
    }
  }
</script>

<header class="topbar">
  <div class="container row" style="padding-bottom:0">
    <div class="brand">
      <span class="dot"></span>
      <strong>pluxa<span>.</span>tech</strong>
      <small>SVELTE 5 · RUST MCP ENGINE</small>
    </div>
    <div class="badge" class:offline={!hubOnline}>
      {hubOnline ? `Hub Online · v${version}` : 'Hub Offline'}
    </div>
  </div>
</header>

<main class="container">
  <section class="hero">
    <div class="eyebrow">CLOUD-TO-EDGE WORKSPACE · MULTI-DEVICE RELAY</div>
    <h1>Control Any Workstation, Lab Node &amp; Container.<br /><span class="accent">From Any AI Assistant.</span></h1>
    <p>A single high-performance Rust gateway on Oracle Cloud connecting Windows, Linux, macOS, and Docker environments to WorkBuddy, Claude, ChatGPT, Gemini, Qwen, Cursor, and 9Router.</p>
  </section>

  <section class="grid-3">
    <div class="card">
      <span class="label">MCP STREAMABLE HTTP ENDPOINT</span>
      <code>{mcpEndpoint}</code>
      <button class="btn" onclick={() => copyText(mcpEndpoint, 'mcp')}>
        {copiedKey === 'mcp' ? 'Copied ✓' : 'Copy MCP URL'}
      </button>
    </div>
    <div class="card">
      <span class="label">9ROUTER LLM GATEWAY</span>
      <code>{routerUrl}</code>
      <button class="btn" onclick={() => copyText(routerUrl, 'router')}>
        {copiedKey === 'router' ? 'Copied ✓' : 'Copy 9Router URL'}
      </button>
    </div>
    <div class="card">
      <span class="label">ACTIVE FLEET STATUS</span>
      <strong class="stat">{devices.length} {devices.length === 1 ? 'Device' : 'Devices'} Online</strong>
      <small>{pendingPairs.length} pending pairing requests</small>
    </div>
  </section>

  <nav class="tabs">
    <button class="tab-btn" class:active={activeTab === 'devices'} onclick={() => (activeTab = 'devices')}>
      Connected Devices ({devices.length})
    </button>
    <button class="tab-btn" class:active={activeTab === 'pair'} onclick={() => (activeTab = 'pair')}>
      Pair &amp; Onboard {pendingPairs.length > 0 ? `(${pendingPairs.length})` : ''}
    </button>
    <button class="tab-btn" class:active={activeTab === 'playground'} onclick={() => (activeTab = 'playground')}>
      Live MCP Playground
    </button>
  </nav>

  {#if activeTab === 'devices'}
    <section class="panel">
      <div class="panel-head">
        <h2>Connected Workstations &amp; Containers</h2>
        <p>Mention any <code>device_id</code> below in WorkBuddy, Claude, ChatGPT, Gemini, or Qwen to route commands to that machine.</p>
      </div>
      {#if devices.length === 0}
        <div class="empty">No machines connected yet. Switch to the <b>Pair &amp; Onboard</b> tab to connect your first workstation or container.</div>
      {:else}
        <div class="device-list">
          {#each devices as d (d.device_id)}
            <div class="device-item">
              <div class="device-meta">
                <strong>{d.device_id}</strong>
                <span class="pill">{d.os}/{d.arch}</span>
                <small>Host: {d.hostname} · Workspace: {d.workspace} · Modules: [{(d.modules || []).join(', ')}]</small>
              </div>
              <div>
                <span class="pill">Mode: {d.mode}</span>
                {#if d.container}
                  <span class="pill">Docker Container</span>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/if}

  {#if activeTab === 'pair'}
    <section class="panel">
      <div class="panel-head">
        <h2>1. Interactive Agent Command Builder</h2>
        <p>Customize the device name, permission policy, and workspace directory before running the agent on your target machine.</p>
      </div>
      <div class="form-row">
        <input type="text" bind:value={builderName} placeholder="Device ID (e.g. campus-lab-01)" />
        <select bind:value={builderMode}>
          <option value="readonly">Mode: readonly (Inspect only)</option>
          <option value="workspace">Mode: workspace (Sandboxed directory)</option>
          <option value="full">Mode: full (Unrestricted user access)</option>
        </select>
        <input type="text" bind:value={builderDir} placeholder="Workspace path (e.g. ./research)" />
      </div>
      <div class="cmd-box">
        <div class="cmd-head">
          <strong>Generated Agent Launch Command</strong>
          <span>Single Binary · Zero Dependencies</span>
        </div>
        <code>{customCli}</code>
        <button class="btn" onclick={() => copyText(customCli, 'cli')}>
          {copiedKey === 'cli' ? 'Copied ✓' : 'Copy Agent Command'}
        </button>
      </div>

      <div class="grid-2" style="margin-top:16px">
        <div class="cmd-box">
          <div class="cmd-head"><strong>Windows PowerShell Bootstrap</strong><span>One-liner</span></div>
          <code>{psBootstrap}</code>
          <button class="btn" onclick={() => copyText(psBootstrap, 'ps')}>
            {copiedKey === 'ps' ? 'Copied ✓' : 'Copy PowerShell'}
          </button>
        </div>
        <div class="cmd-box">
          <div class="cmd-head"><strong>Linux / macOS / Container Bootstrap</strong><span>One-liner</span></div>
          <code>{shBootstrap}</code>
          <button class="btn" onclick={() => copyText(shBootstrap, 'sh')}>
            {copiedKey === 'sh' ? 'Copied ✓' : 'Copy Shell'}
          </button>
        </div>
      </div>
    </section>

    <section class="panel">
      <div class="panel-head">
        <h2>2. Approve Device Pairing Code</h2>
        <p>Enter your Hub Master Token and approve the <code>PLX-XXXX</code> pairing code printed in your agent terminal.</p>
      </div>
      <div class="form-row">
        <input type="text" bind:value={pairCode} placeholder="Pairing Code (e.g. PLX-84F2)" />
        <input type="password" bind:value={masterToken} placeholder="Master Token (PLUXA_TOKEN)" />
        <button class="btn primary" style="margin-top:0" onclick={() => approveDevice()}>Approve Device</button>
      </div>
      {#if pairFeedback}
        <div class="feedback">{pairFeedback}</div>
      {/if}

      {#if pendingPairs.length > 0}
        <div class="device-list">
          {#each pendingPairs as p (p.code)}
            <div class="device-item">
              <div class="device-meta">
                <strong>Awaiting Approval: {p.device_id}</strong> ({p.os})
                <small>Pairing Code: <b>{p.code}</b> · Requested Mode: {p.mode}</small>
              </div>
              <button class="btn primary" style="margin-top:0" onclick={() => approveDevice(p.code)}>
                Quick Approve {p.code}
              </button>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/if}

  {#if activeTab === 'playground'}
    <section class="panel">
      <div class="panel-head">
        <h2>Live MCP Tool Playground</h2>
        <p>Test executing MCP tools directly against any connected machine before connecting your AI assistant.</p>
      </div>
      <div class="form-row">
        <input type="password" bind:value={masterToken} placeholder="Master Token (PLUXA_TOKEN)" />
        <select bind:value={playDevice}>
          <option value="">Auto-select device (if 1 online)</option>
          {#each devices as d (d.device_id)}
            <option value={d.device_id}>{d.device_id} ({d.os} · {d.mode})</option>
          {/each}
        </select>
        <select bind:value={playTool}>
          <option value="list_devices">list_devices (Hub Fleet Overview)</option>
          <option value="sys_info">sys_info (Inspect Target OS &amp; Policy)</option>
          <option value="fs_list">fs_list (List Directory)</option>
          <option value="fs_read">fs_read (Read File Content)</option>
          <option value="fs_write">fs_write (Write File Content)</option>
          <option value="shell_exec">shell_exec (Execute Terminal Command)</option>
          <option value="bridge_status">bridge_status (Inspect Plugin Bridge)</option>
        </select>
      </div>

      {#if playTool === 'fs_list' || playTool === 'fs_read' || playTool === 'fs_write'}
        <div class="form-row">
          <input type="text" bind:value={playPath} placeholder="Relative or workspace file/directory path (e.g. . or notes.txt)" />
        </div>
      {/if}
      {#if playTool === 'fs_write'}
        <div class="form-row">
          <textarea rows="3" bind:value={playContent} placeholder="File content to write..."></textarea>
        </div>
      {/if}
      {#if playTool === 'shell_exec'}
        <div class="form-row">
          <input type="text" bind:value={playCommand} placeholder="Terminal command to run..." />
        </div>
      {/if}

      <button class="btn primary" style="margin-top:0;margin-bottom:14px" onclick={runPlaygroundTool} disabled={playLoading}>
        {playLoading ? 'Executing on device…' : `Invoke ${playTool}`}
      </button>

      <pre>{playOutput}</pre>
    </section>
  {/if}
</main>
