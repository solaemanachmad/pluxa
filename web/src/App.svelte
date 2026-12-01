<script>
  import { onMount } from 'svelte';

  let theme = $state('dark');
  let authenticated = $state(false);
  let sessionToken = $state('');
  let currentUser = $state(null);
  let openSignup = $state(true);

  // Email / Password + 2FA + Email OTP auth form state
  let authMode = $state('login'); // 'login' | 'register' | 'verify' | 'forgot' | 'reset'
  let email = $state('');
  let password = $state('');
  let emailOtp = $state('');
  let totpLoginCode = $state('');
  let totpRequired = $state(false);
  let loginError = $state('');
  let authNotice = $state('');
  let authLoading = $state(false);

  // Account & 2FA Settings state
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
  let activeSessions = $state([]);

  // Navigation & Fleet state
  let activeTab = $state('fleet');
  let hubOnline = $state(true);
  let version = $state('0.2.0');
  let mcpEndpoint = $state('https://pluxa.tech/mcp');
  let routerUrl = $state('https://router.pluxa.tech/v1');
  let researchUrl = $state('https://research.pluxa.tech');
  let devices = $state([]);
  let pairedDevices = $state([]);
  let pendingPairs = $state([]);
  let auditLogs = $state([]);

  // Platform icon selector
  let selectedOs = $state('windows');
  let enrollOs = $state('windows');

  // Interactive Machine Inspector state
  let selectedDevice = $state(null);
  let inspectorTab = $state('files');
  let explorerPath = $state('.');
  let explorerEntries = $state([]);
  let explorerFileContent = $state('');
  let explorerLoading = $state(false);
  let quickCmd = $state('hostname');
  let quickShellOut = $state('// Select a machine and run a command.');
  let quickShellLoading = $state(false);

  // Enroll & Pairing state
  let pairCode = $state('');
  let pairNotice = $state('');
  let builderName = $state('workstation-01');
  let builderMode = $state('workspace');
  let builderDir = $state('./workspace');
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

  let copiedKey = $state('');

  let baseUrl = $derived(mcpEndpoint.replace(/\/mcp$/, ''));
  let wsUrl = $derived(baseUrl.replace(/^http/, 'ws') + '/ws/agent');

  let platformCommand = $derived.by(() => {
    if (selectedOs === 'windows') return `irm ${baseUrl}/win | iex`;
    if (selectedOs === 'linux' || selectedOs === 'macos') return `curl -fsSL ${baseUrl}/sh | sh`;
    return `docker run -d --name pluxa-node -v $(pwd):/workspace pluxa-runtime agent --hub ${wsUrl} --name docker-node`;
  });

  let customCli = $derived.by(() => {
    const n = builderName || 'workstation-01';
    const m = builderMode || 'workspace';
    const d = builderDir || './workspace';
    const eph = builderEphemeral ? "; $env:PLUXA_EPHEMERAL='1'" : '';
    if (enrollOs === 'windows') {
      return `$env:PLUXA_NAME='${n}'; $env:PLUXA_MODE='${m}'; $env:PLUXA_DIR='${d}'${eph}; irm ${baseUrl}/win | iex`;
    }
    const ephSh = builderEphemeral ? ' PLUXA_EPHEMERAL=1' : '';
    return `PLUXA_NAME='${n}' PLUXA_MODE='${m}' PLUXA_DIR='${d}'${ephSh} sh -c "$(curl -fsSL ${baseUrl}/sh)"`;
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

  function applyTheme(next) {
    theme = next;
    document.documentElement.setAttribute('data-theme', next);
    localStorage.setItem('pluxa_theme', next);
  }

  function toggleTheme() {
    applyTheme(theme === 'dark' ? 'light' : 'dark');
  }

  async function fetchStatus(tokenToUse) {
    const tok = (tokenToUse !== undefined ? tokenToUse : sessionToken).trim();
    const headers = tok ? { Authorization: `Bearer ${tok}` } : {};
    try {
      const r = await fetch('/api/status', { cache: 'no-store', headers });
      const j = await r.json();
      if (!r.ok || !j.ok) throw new Error('Offline');
      hubOnline = true;
      version = j.version || '0.2.0';
      if (j.mcp_endpoint) mcpEndpoint = j.mcp_endpoint;
      if (j.nine_router_url) routerUrl = j.nine_router_url;
      if (j.research_url) researchUrl = j.research_url;
      if (typeof j.open_signup === 'boolean') openSignup = j.open_signup;

      if (j.authenticated) {
        authenticated = true;
        currentUser = j.user || null;
        if (currentUser && !editUsername) {
          editUsername = currentUser.username || '';
        }
        devices = j.online_devices || [];
        pairedDevices = j.paired_devices || [];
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
        currentUser = null;
        devices = [];
        pairedDevices = [];
        pendingPairs = [];
        return false;
      }
    } catch {
      hubOnline = false;
      return false;
    }
  }

  async function fetchAuditLogs() {
    if (!authenticated || !sessionToken) return;
    try {
      const r = await fetch('/api/audit', {
        cache: 'no-store',
        headers: { Authorization: `Bearer ${sessionToken}` }
      });
      const j = await r.json();
      if (r.ok && j.ok) auditLogs = j.logs || [];
    } catch {
      // ignore transient error
    }
  }

  async function fetchSessions() {
    if (!authenticated || !sessionToken) return;
    try {
      const r = await fetch('/api/account/sessions', {
        cache: 'no-store',
        headers: { Authorization: `Bearer ${sessionToken}` }
      });
      const j = await r.json();
      if (r.ok && j.ok) activeSessions = j.sessions || [];
    } catch {}
  }

  async function handleUpdateProfile(e) {
    if (e) e.preventDefault();
    profileNotice = '';
    const r = await fetch('/api/account/profile', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        Authorization: `Bearer ${sessionToken}`
      },
      body: JSON.stringify({ username: editUsername })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      profileNotice = `Username updated to @${j.username}`;
      fetchStatus();
    } else {
      profileNotice = `Error: ${j.error || r.status}`;
    }
  }

  async function handleChangePassword(e) {
    if (e) e.preventDefault();
    passNotice = '';
    const r = await fetch('/api/account/password', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        Authorization: `Bearer ${sessionToken}`
      },
      body: JSON.stringify({ current: currentPass, next: nextPass })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      passNotice = j.message || 'Password updated.';
      currentPass = '';
      nextPass = '';
      fetchSessions();
    } else {
      passNotice = `Error: ${j.error || r.status}`;
    }
  }

  async function startTotpSetup() {
    totpNotice = '';
    const r = await fetch('/api/account/totp/setup', {
      method: 'POST',
      headers: { Authorization: `Bearer ${sessionToken}` }
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      totpQr = j.qr;
      totpSecret = j.secret;
      totpVerifyCode = '';
    } else {
      totpNotice = `Error: ${j.error || r.status}`;
    }
  }

  async function verifyTotpSetup(e) {
    if (e) e.preventDefault();
    totpNotice = '';
    const r = await fetch('/api/account/totp/verify', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        Authorization: `Bearer ${sessionToken}`
      },
      body: JSON.stringify({ code: totpVerifyCode })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      totpNotice = '2FA Authenticator enabled successfully!';
      totpQr = '';
      totpSecret = '';
      totpVerifyCode = '';
      fetchStatus();
    } else {
      totpNotice = `Error: ${j.error || r.status}`;
    }
  }

  async function handleDisableTotp(e) {
    if (e) e.preventDefault();
    totpNotice = '';
    const r = await fetch('/api/account/totp/disable', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        Authorization: `Bearer ${sessionToken}`
      },
      body: JSON.stringify({ password: totpDisablePass, code: totpDisableCode })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      totpNotice = '2FA disabled.';
      totpDisablePass = '';
      totpDisableCode = '';
      fetchStatus();
    } else {
      totpNotice = `Error: ${j.error || r.status}`;
    }
  }

  async function revokeSession(id) {
    await fetch('/api/account/sessions/revoke', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        Authorization: `Bearer ${sessionToken}`
      },
      body: JSON.stringify({ id })
    });
    fetchSessions();
  }

  async function handleAuthSubmit(e) {
    if (e) e.preventDefault();
    loginError = '';
    authNotice = '';

    if (authMode === 'verify') {
      authLoading = true;
      try {
        const r = await fetch('/api/auth/verify', {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ email: email.trim(), otp: emailOtp.trim() })
        });
        const j = await r.json();
        if (r.ok && j.ok && j.token) {
          sessionToken = j.token;
          localStorage.setItem('pluxa_session', j.token);
          emailOtp = '';
          password = '';
          authMode = 'login';
          await fetchStatus(j.token);
          await fetchAuditLogs();
        } else {
          loginError = j.error || 'Verification failed.';
        }
      } catch (err) {
        loginError = `Network error: ${err.message}`;
      } finally {
        authLoading = false;
      }
      return;
    }

    if (authMode === 'forgot') {
      authLoading = true;
      try {
        const r = await fetch('/api/auth/forgot', {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ email: email.trim() })
        });
        const j = await r.json();
        if (r.ok && j.ok) {
          authNotice = j.message || 'Reset code sent to your email.';
          authMode = 'reset';
        } else {
          loginError = j.error || 'Failed to send reset code.';
        }
      } catch (err) {
        loginError = `Network error: ${err.message}`;
      } finally {
        authLoading = false;
      }
      return;
    }

    if (authMode === 'reset') {
      authLoading = true;
      try {
        const r = await fetch('/api/auth/reset', {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ email: email.trim(), otp: emailOtp.trim(), password })
        });
        const j = await r.json();
        if (r.ok && j.ok) {
          authNotice = j.message || 'Password updated. Sign in below.';
          emailOtp = '';
          password = '';
          authMode = 'login';
        } else {
          loginError = j.error || 'Reset failed.';
        }
      } catch (err) {
        loginError = `Network error: ${err.message}`;
      } finally {
        authLoading = false;
      }
      return;
    }

    if (!email.trim() || !password) {
      loginError = 'Enter both email and password.';
      return;
    }
    authLoading = true;
    const endpoint = authMode === 'register' ? '/api/auth/register' : '/api/auth/login';
    try {
      const r = await fetch(endpoint, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ email: email.trim(), password, code: totpLoginCode.trim() })
      });
      const j = await r.json();
      if (j.verify_required) {
        authMode = 'verify';
        authNotice = j.message || j.error || 'Enter the 6-digit code sent to your email.';
      } else if (j.totp_required && !j.ok) {
        totpRequired = true;
        loginError = j.error || 'Enter your 6-digit 2FA code.';
      } else if (r.ok && j.ok && j.token) {
        sessionToken = j.token;
        localStorage.setItem('pluxa_session', j.token);
        password = '';
        totpLoginCode = '';
        totpRequired = false;
        await fetchStatus(j.token);
        await fetchAuditLogs();
      } else {
        loginError = j.error || 'Authentication failed.';
      }
    } catch (err) {
      loginError = `Network error: ${err.message}`;
    } finally {
      authLoading = false;
    }
  }

  async function handleSignOut() {
    if (sessionToken) {
      try {
        await fetch('/api/auth/logout', {
          method: 'POST',
          headers: { Authorization: `Bearer ${sessionToken}` }
        });
      } catch {}
    }
    sessionToken = '';
    authenticated = false;
    currentUser = null;
    selectedDevice = null;
    devices = [];
    pairedDevices = [];
    pendingPairs = [];
    auditLogs = [];
    localStorage.removeItem('pluxa_session');
  }

  onMount(() => {
    const savedTheme = localStorage.getItem('pluxa_theme') || 'dark';
    applyTheme(savedTheme);

    const savedTok = localStorage.getItem('pluxa_session');
    if (savedTok) {
      sessionToken = savedTok;
    }
    fetchStatus(savedTok || '').then(ok => {
      if (ok) fetchAuditLogs();
    });

    const timer = setInterval(() => {
      fetchStatus();
      if (activeTab === 'audit') fetchAuditLogs();
    }, 3500);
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
        Authorization: `Bearer ${sessionToken.trim()}`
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
          Authorization: `Bearer ${sessionToken.trim()}`
        },
        body: JSON.stringify({ code })
      });
      const j = await r.json();
      if (r.ok && j.ok) {
        pairNotice = `Approved ${j.device_id} (${j.code}). Saved permanently to PostgreSQL.`;
        pairCode = '';
        fetchStatus();
      } else {
        pairNotice = `Error: ${j.error || r.status}`;
      }
    } catch (e) {
      pairNotice = `Network error: ${e.message}`;
    }
  }

  async function revokeDevice(deviceId) {
    try {
      const r = await fetch('/api/devices/revoke', {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          Authorization: `Bearer ${sessionToken.trim()}`
        },
        body: JSON.stringify({ device_id: deviceId })
      });
      if (r.ok) {
        if (selectedDevice && selectedDevice.device_id === deviceId) {
          selectedDevice = null;
        }
        fetchStatus();
      }
    } catch {}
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
        playOutput = `// Error (${j.error.code})\n${j.error.message}`;
      } else if (j.result && j.result.content && j.result.content[0]) {
        playOutput = j.result.content[0].text;
      } else {
        playOutput = JSON.stringify(j, null, 2);
      }
      fetchAuditLogs();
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
        <span>pluxa</span>
      </a>

      {#if authenticated}
        <nav class="nav-links desktop-nav">
          <button class="nav-btn" class:active={activeTab === 'fleet'} onclick={() => (activeTab = 'fleet')}>
            Machines
            <span class="count-pill">{devices.length}</span>
          </button>
          <button class="nav-btn" class:active={activeTab === 'enroll'} onclick={() => (activeTab = 'enroll')}>
            Enroll
            {#if pendingPairs.length > 0}
              <span class="count-pill amber">{pendingPairs.length}</span>
            {/if}
          </button>
          <button class="nav-btn" class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')}>
            Console
          </button>
          <button
            class="nav-btn"
            class:active={activeTab === 'audit'}
            onclick={() => {
              activeTab = 'audit';
              fetchAuditLogs();
            }}
          >
            Activity
          </button>
          <button
            class="nav-btn"
            class:active={activeTab === 'account'}
            onclick={() => {
              activeTab = 'account';
              fetchSessions();
            }}
          >
            Account
          </button>
        </nav>
      {/if}
    </div>

    <div class="topbar-actions">
      <div class="status-chip">
        <span class="pulse-dot" class:offline={!hubOnline}></span>
        <span>{hubOnline ? 'Operational' : 'Offline'}</span>
      </div>

      <button class="icon-btn" onclick={toggleTheme} title="Toggle Theme">
        {theme === 'dark' ? '☀' : '☾'}
      </button>

      {#if authenticated}
        {#if currentUser}
          <span class="badge desktop-nav">@{currentUser.username || currentUser.email}</span>
        {/if}
        <button class="btn" onclick={handleSignOut}>Sign Out</button>
      {/if}
    </div>
  </div>
</header>

{#if !authenticated}
  <!-- PUBLIC FRONT PAGE -->
  <div class="landing-wrap">
    <div class="landing-grid">
      <div class="landing-hero">
        <div>
          <span class="badge emerald">REMOTE WORKSPACE</span>
          <h1>Control any machine from your AI conversation.</h1>
          <p>Connect workstations, lab computers, and containers in one command. Protected by per-user accounts, OAuth 2.0, and directory sandboxing.</p>

          <!-- Clean Visual Topology -->
          <div class="topology">
            <div class="topo-row">
              <div class="topo-node">
                <strong>AI Assistant</strong>
              </div>
              <div class="topo-line"><span class="signal-dot"></span></div>
              <div class="topo-node active-node">
                <strong>Pluxa</strong>
              </div>
              <div class="topo-line"><span class="signal-dot"></span></div>
              <div class="topo-node">
                <strong>Your Machines</strong>
              </div>
            </div>
          </div>
        </div>

        <div>
          <!-- OS Logo Selector Bar -->
          <div class="os-bar">
            <button
              class="os-logo-btn"
              class:active={selectedOs === 'windows'}
              onclick={() => (selectedOs = 'windows')}
              title="Windows"
              aria-label="Windows"
            >
              <svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor">
                <path d="M3 5.3v6.35h7.25V4.3L3 5.3zm0 13.4l7.25 1V12.4H3v6.3zm8.1 1.12L21 21.2v-8.8h-9.9v7.42zm0-15.64v7.47H21V2.8l-9.9 1.38z"/>
              </svg>
            </button>

            <button
              class="os-logo-btn"
              class:active={selectedOs === 'linux'}
              onclick={() => (selectedOs = 'linux')}
              title="Linux"
              aria-label="Linux"
            >
              <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                <polyline points="4 17 10 11 4 5"></polyline>
                <line x1="12" y1="19" x2="20" y2="19"></line>
              </svg>
            </button>

            <button
              class="os-logo-btn"
              class:active={selectedOs === 'macos'}
              onclick={() => (selectedOs = 'macos')}
              title="macOS"
              aria-label="macOS"
            >
              <svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor">
                <path d="M18.71 19.5c-.83 1.24-1.71 2.45-3.05 2.47-1.34.03-1.77-.79-3.29-.79-1.53 0-2 .77-3.27.82-1.31.05-2.3-1.32-3.14-2.53C4.25 17 2.94 12.45 4.7 9.39c.87-1.52 2.43-2.48 4.12-2.51 1.28-.02 2.5.87 3.29.87.78 0 2.26-1.07 3.81-.91.65.03 2.47.26 3.64 1.98-.09.06-2.17 1.28-2.15 3.81.03 3.02 2.65 4.03 2.68 4.04-.03.07-.42 1.44-1.38 2.83M15.96 6.33c.64-.78 1.08-1.86.96-2.94-.93.04-2.06.62-2.72 1.4-.58.68-1.1 1.79-.96 2.84 1.04.08 2.08-.52 2.72-1.3z"/>
              </svg>
            </button>

            <button
              class="os-logo-btn"
              class:active={selectedOs === 'docker'}
              onclick={() => (selectedOs = 'docker')}
              title="Docker Container"
              aria-label="Docker Container"
            >
              <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor">
                <path d="M13.5 11.2h2.1v2.1h-2.1v-2.1zm-2.6 0H13v2.1h-2.1v-2.1zm-2.6 0h2.1v2.1H8.3v-2.1zm-2.6 0h2.1v2.1H5.7v-2.1zm2.6-2.6h2.1v2.1H8.3V8.6zm2.6 0H13v2.1h-2.1V8.6zm2.6 0h2.1v2.1h-2.1V8.6zm0-2.6h2.1v2.1h-2.1V6zm8.2 7.2c-.5-.3-1.6-.4-2.4-.2-.1-.9-.7-1.7-1.4-2.2l-.3-.2-.2.3c-.4.6-.5 1.5-.1 2.2-.3.2-.9.4-1.7.4H3.1c-.4 1.5-.1 3.4 1 4.7 1.2 1.4 3 2.1 5.4 2.1 4.5 0 7.9-2.1 9.5-5.9.6 0 1.9 0 2.6-1.3l.1-.2-.2-.7z"/>
              </svg>
            </button>
          </div>

          <div class="code-line">
            <span>{platformCommand}</span>
            <button class="btn" onclick={() => copyText(platformCommand, 'os-cmd')}>
              {copiedKey === 'os-cmd' ? 'Copied' : 'Copy'}
            </button>
          </div>
        </div>
      </div>

      <!-- Production Email Sign-In / Register / Verify / Reset Card -->
      <div class="auth-card">
        {#if openSignup && (authMode === 'login' || authMode === 'register')}
          <div style="display:flex;gap:8px;margin-bottom:18px">
            <button
              class="btn"
              class:btn-primary={authMode === 'login'}
              onclick={() => {
                authMode = 'login';
                loginError = '';
                authNotice = '';
              }}
            >
              Sign In
            </button>
            <button
              class="btn"
              class:btn-primary={authMode === 'register'}
              onclick={() => {
                authMode = 'register';
                loginError = '';
                authNotice = '';
              }}
            >
              Create Account
            </button>
          </div>
        {/if}

        <h2>
          {#if authMode === 'register'}Create Account
          {:else if authMode === 'verify'}Verify Email
          {:else if authMode === 'forgot'}Forgot Password
          {:else if authMode === 'reset'}Set New Password
          {:else}Sign In{/if}
        </h2>
        <p>
          {#if authMode === 'register'}Register with your email to manage private machines and connect AI assistants.
          {:else if authMode === 'verify'}Enter the 6-digit verification code sent to {email}.
          {:else if authMode === 'forgot'}We will send a 6-digit reset code to your email.
          {:else if authMode === 'reset'}Enter the 6-digit code from your email and choose a new password.
          {:else}Sign in with your email to access your private fleet and console.{/if}
        </p>

        <form onsubmit={handleAuthSubmit}>
          <div class="field">
            <label class="field-label" for="auth-email">Email</label>
            <input
              id="auth-email"
              class="input"
              type="email"
              required
              bind:value={email}
              placeholder="you@example.com"
              autocomplete="email"
            />
          </div>

          {#if authMode === 'verify' || authMode === 'reset'}
            <div class="field">
              <label class="field-label" for="auth-otp">6-Digit Email Code</label>
              <input
                id="auth-otp"
                class="input mono"
                type="text"
                inputmode="numeric"
                maxlength="6"
                required
                bind:value={emailOtp}
                placeholder="123456"
                autocomplete="one-time-code"
              />
            </div>
          {/if}

          {#if authMode === 'login' || authMode === 'register' || authMode === 'reset'}
            <div class="field">
              <label class="field-label" for="auth-pass">
                {authMode === 'reset' ? 'New Password' : 'Password'}
              </label>
              <input
                id="auth-pass"
                class="input"
                type="password"
                required
                bind:value={password}
                placeholder={authMode === 'login' ? '••••••••' : 'Minimum 8 characters'}
                autocomplete={authMode === 'login' ? 'current-password' : 'new-password'}
              />
            </div>
          {/if}

          {#if totpRequired && authMode === 'login'}
            <div class="field">
              <label class="field-label" for="auth-totp">2FA Authenticator Code</label>
              <input
                id="auth-totp"
                class="input mono"
                type="text"
                inputmode="numeric"
                maxlength="6"
                required
                bind:value={totpLoginCode}
                placeholder="123456"
                autocomplete="one-time-code"
              />
            </div>
          {/if}

          {#if authNotice}
            <p style="color:var(--emerald);font-size:12.5px;margin:0 0 12px">{authNotice}</p>
          {/if}
          {#if loginError}
            <p style="color:var(--red);font-size:12.5px;margin:0 0 12px">{loginError}</p>
          {/if}

          <button class="btn btn-primary" type="submit" style="width:100%;padding:10px" disabled={authLoading}>
            {#if authLoading}Please wait…
            {:else if authMode === 'register'}Create Account →
            {:else if authMode === 'verify'}Verify &amp; Sign In →
            {:else if authMode === 'forgot'}Send Reset Code →
            {:else if authMode === 'reset'}Update Password →
            {:else}Sign In →{/if}
          </button>
        </form>

        <div style="margin-top:14px;display:flex;justify-content:space-between;font-size:12px">
          {#if authMode === 'login'}
            <button
              type="button"
              style="background:none;border:none;color:var(--text-secondary);cursor:pointer;padding:0;font-size:12px"
              onclick={() => {
                authMode = 'forgot';
                loginError = '';
                authNotice = '';
              }}
            >
              Forgot password?
            </button>
          {:else}
            <button
              type="button"
              style="background:none;border:none;color:var(--text-secondary);cursor:pointer;padding:0;font-size:12px"
              onclick={() => {
                authMode = 'login';
                loginError = '';
                authNotice = '';
              }}
            >
              ← Back to Sign In
            </button>
          {/if}
        </div>

        <div style="margin-top:22px;padding-top:14px;border-top:1px solid var(--border);display:flex;justify-content:space-between;font-size:12px;color:var(--text-muted)">
          <span>MCP OAuth 2.0</span>
          <span class="mono">{mcpEndpoint}</span>
        </div>
      </div>
    </div>
  </div>
{:else}
  <!-- AUTHENTICATED CONSOLE -->
  <main class="container">
    <div class="endpoint-strip">
      <div class="strip-card">
        <div class="strip-meta">
          <span class="strip-label">MCP Endpoint (OAuth 2.0 + Bearer)</span>
          <span class="strip-val">{mcpEndpoint}</span>
        </div>
        <button class="btn" onclick={() => copyText(mcpEndpoint, 'mcp')}>
          {copiedKey === 'mcp' ? 'Copied' : 'Copy'}
        </button>
      </div>

      <div class="strip-card">
        <div class="strip-meta">
          <span class="strip-label">LLM Router</span>
          <span class="strip-val">{routerUrl}</span>
        </div>
        <button class="btn" onclick={() => copyText(routerUrl, 'router')}>
          {copiedKey === 'router' ? 'Copied' : 'Copy'}
        </button>
      </div>

      <div class="strip-card">
        <div class="strip-meta">
          <span class="strip-label">Research Hub</span>
          <span class="strip-val">{researchUrl}</span>
        </div>
        <a class="btn" href={researchUrl} target="_blank" rel="noopener noreferrer" style="text-decoration:none">
          Open ↗
        </a>
      </div>
    </div>

    {#if activeTab === 'fleet'}
      <div class="fleet-layout" class:with-drawer={selectedDevice !== null}>
        <div class="card">
          <div class="card-head">
            <div>
              <h2>Online Machines ({devices.length})</h2>
              <p>Select a machine to browse files or run terminal commands.</p>
            </div>
            <button class="btn" onclick={() => fetchStatus()}>Refresh</button>
          </div>

          {#if devices.length === 0}
            <div style="padding:36px 20px;text-align:center;color:var(--text-secondary)">
              <strong>No machines online</strong>
              <p style="margin:4px 0 0;font-size:12.5px">Open the Enroll tab to connect a machine.</p>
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

          {#if pairedDevices.length > 0}
            <div style="border-top:1px solid var(--border);padding:14px 18px">
              <span class="field-label">Saved Paired Devices (PostgreSQL)</span>
              {#each pairedDevices as pd (pd.device_id + pd.created_at)}
                <div style="display:flex;justify-content:space-between;align-items:center;padding:8px 0;border-bottom:1px solid var(--border)">
                  <div>
                    <strong style="font-size:13px">{pd.device_id}</strong>
                    <span class="badge" style="margin-left:6px">{pd.os} · {pd.mode}</span>
                  </div>
                  <button
                    class="btn"
                    style="color:var(--red);border-color:rgba(239,68,68,0.3)"
                    onclick={() => revokeDevice(pd.device_id)}
                  >
                    Revoke
                  </button>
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
              <button class="btn" onclick={() => (selectedDevice = null)}>Close ✕</button>
            </div>

            <div class="inspector-tabs">
              <button class="insp-tab" class:active={inspectorTab === 'files'} onclick={() => (inspectorTab = 'files')}>
                Files
              </button>
              <button class="insp-tab" class:active={inspectorTab === 'shell'} onclick={() => (inspectorTab = 'shell')}>
                Terminal ({selectedDevice.os === 'windows' ? 'PowerShell' : 'Shell'})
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
                      <span class="field-label" style="margin:0">Preview</span>
                      <button class="btn" onclick={() => (explorerFileContent = '')}>← Back</button>
                    </div>
                    <pre class="terminal-box">{explorerFileContent}</pre>
                  </div>
                {:else}
                  <div class="file-list">
                    {#if explorerEntries.length === 0}
                      <div style="color:var(--text-muted);font-size:12.5px;padding:12px">
                        Empty directory.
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
                    placeholder={selectedDevice.os === 'windows' ? 'dir, whoami, hostname…' : 'uname -a, ls -la…'}
                  />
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
              <h2>1. Agent Launch Command</h2>
              <p>Configure access boundaries for your machine.</p>
            </div>
          </div>
          <div class="card-body">
            <div class="field-grid">
              <div>
                <label class="field-label" for="e-name">Device ID</label>
                <input id="e-name" class="input mono" type="text" bind:value={builderName} />
              </div>
              <div>
                <label class="field-label" for="e-mode">Access Mode</label>
                <select id="e-mode" class="select" bind:value={builderMode}>
                  <option value="workspace">workspace (Sandboxed)</option>
                  <option value="readonly">readonly (Inspect only)</option>
                  <option value="full">full (Unrestricted)</option>
                </select>
              </div>
              <div>
                <label class="field-label" for="e-dir">Directory</label>
                <input id="e-dir" class="input mono" type="text" bind:value={builderDir} />
              </div>
            </div>

            <div class="field">
              <label style="display:flex;align-items:center;gap:8px;cursor:pointer;font-size:12.5px;color:var(--text-secondary)">
                <input type="checkbox" bind:checked={builderEphemeral} />
                <span>Ephemeral session (do not save token to disk)</span>
              </label>
            </div>

            <div class="field">
              <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:6px">
                <span class="field-label" style="margin:0">One-Liner Command</span>
                <div class="os-bar" style="margin:0">
                  <button
                    class="os-logo-btn"
                    class:active={enrollOs === 'windows'}
                    onclick={() => (enrollOs = 'windows')}
                    title="Windows"
                  >
                    <svg viewBox="0 0 24 24" width="15" height="15" fill="currentColor">
                      <path d="M3 5.3v6.35h7.25V4.3L3 5.3zm0 13.4l7.25 1V12.4H3v6.3zm8.1 1.12L21 21.2v-8.8h-9.9v7.42zm0-15.64v7.47H21V2.8l-9.9 1.38z"/>
                    </svg>
                  </button>
                  <button
                    class="os-logo-btn"
                    class:active={enrollOs === 'linux'}
                    onclick={() => (enrollOs = 'linux')}
                    title="Linux / macOS"
                  >
                    <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                      <polyline points="4 17 10 11 4 5"></polyline>
                      <line x1="12" y1="19" x2="20" y2="19"></line>
                    </svg>
                  </button>
                </div>
              </div>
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
              <h2>2. Approve Pairing Code</h2>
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
              <h2>Tool Console</h2>
              <p>Run tools on any connected machine.</p>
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
              {playLoading ? 'Running…' : `Run ${playTool}`}
            </button>

            <div style="margin-top:22px;padding-top:16px;border-top:1px solid var(--border)">
              <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
                <span class="field-label" style="margin:0">Personal MCP Client Config (mcp.json)</span>
                <button class="btn" onclick={() => copyText(mcpConfigSnippet, 'mcp-json')}>
                  {copiedKey === 'mcp-json' ? 'Copied' : 'Copy JSON'}
                </button>
              </div>
              <pre class="terminal-box" style="min-height:110px">{mcpConfigSnippet}</pre>
            </div>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <h2>Output</h2>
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

    {#if activeTab === 'audit'}
      <div class="card">
        <div class="card-head">
          <div>
            <h2>Audit Log</h2>
            <p>Recent MCP tool executions recorded in PostgreSQL.</p>
          </div>
          <button class="btn" onclick={fetchAuditLogs}>Refresh</button>
        </div>

        {#if auditLogs.length === 0}
          <div style="padding:32px;text-align:center;color:var(--text-muted)">
            No tool executions recorded yet.
          </div>
        {:else}
          <div class="card-body" style="padding:0;overflow-x:auto">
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
                    <td class="mono" style="padding:10px 16px;color:var(--text-muted)">
                      {new Date(log.created_at).toLocaleString()}
                    </td>
                    <td class="mono" style="padding:10px 16px">{log.device_id}</td>
                    <td class="mono" style="padding:10px 16px">{log.tool}</td>
                    <td style="padding:10px 16px">
                      <span class="badge" class:emerald={log.ok} style={!log.ok ? 'color:var(--red)' : ''}>
                        {log.ok ? 'ok' : 'error'}
                      </span>
                    </td>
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
        <!-- 2FA TOTP Security Card -->
        <div class="card">
          <div class="card-head">
            <div>
              <h2>Two-Factor Authentication (2FA)</h2>
              <p>Protect web login and AI OAuth sign-ins with Google Authenticator or Authy.</p>
            </div>
            {#if currentUser && currentUser.totp_enabled}
              <span class="badge emerald">2FA Active</span>
            {:else}
              <span class="badge amber">Not Enabled</span>
            {/if}
          </div>
          <div class="card-body">
            {#if currentUser && currentUser.totp_enabled}
              <p style="margin:0 0 14px;font-size:13px;color:var(--text-secondary)">
                Your account requires a 6-digit authenticator code on every login and OAuth authorization.
              </p>
              <form onsubmit={handleDisableTotp}>
                <div class="field">
                  <label class="field-label" for="dis-pass">Current Password</label>
                  <input id="dis-pass" class="input" type="password" required bind:value={totpDisablePass} placeholder="••••••••" />
                </div>
                <div class="field">
                  <label class="field-label" for="dis-code">6-Digit Authenticator Code</label>
                  <input id="dis-code" class="input mono" type="text" maxlength="6" required bind:value={totpDisableCode} placeholder="123456" />
                </div>
                <button class="btn" type="submit" style="color:var(--red);border-color:rgba(239,68,68,0.3)">
                  Disable 2FA
                </button>
              </form>
            {:else if totpQr}
              <div style="text-align:center;margin-bottom:16px">
                <div style="display:inline-block;background:#ffffff;padding:12px;border-radius:10px;border:1px solid var(--border)">
                  <img src={totpQr} alt="2FA QR Code" width="190" height="190" style="display:block" />
                </div>
                <div style="margin-top:10px;font-size:12px;color:var(--text-secondary)">
                  Scan with Google Authenticator / Authy, or enter key manually:
                </div>
                <div class="code-line" style="margin-top:8px">
                  <span>{totpSecret}</span>
                  <button class="btn" onclick={() => copyText(totpSecret, 'totp-sec')}>
                    {copiedKey === 'totp-sec' ? 'Copied' : 'Copy'}
                  </button>
                </div>
              </div>
              <form onsubmit={verifyTotpSetup}>
                <div class="field">
                  <label class="field-label" for="ver-code">Enter 6-Digit Code to Activate</label>
                  <div style="display:flex;gap:8px">
                    <input id="ver-code" class="input mono" type="text" maxlength="6" required bind:value={totpVerifyCode} placeholder="123456" />
                    <button class="btn btn-primary" type="submit">Verify &amp; Enable</button>
                  </div>
                </div>
              </form>
            {:else}
              <p style="margin:0 0 16px;font-size:13px;color:var(--text-secondary)">
                Generate an RFC 6238 TOTP QR code locally on your server (zero third-party tracking).
              </p>
              <button class="btn btn-primary" onclick={startTotpSetup}>
                Setup 2FA with QR Code
              </button>
            {/if}

            {#if totpNotice}
              <p style="margin:12px 0 0;font-size:12.5px;color:var(--emerald)">{totpNotice}</p>
            {/if}
          </div>
        </div>

        <!-- Profile, Password & Sessions Card -->
        <div class="card">
          <div class="card-head">
            <div>
              <h2>Profile &amp; Password</h2>
              <p>{currentUser ? currentUser.email : ''}</p>
            </div>
          </div>
          <div class="card-body">
            <form onsubmit={handleUpdateProfile} style="margin-bottom:20px;padding-bottom:18px;border-bottom:1px solid var(--border)">
              <label class="field-label" for="prof-user">Username</label>
              <div style="display:flex;gap:8px">
                <input id="prof-user" class="input mono" type="text" bind:value={editUsername} placeholder="achmad" />
                <button class="btn" type="submit">Save</button>
              </div>
              {#if profileNotice}
                <p style="margin:8px 0 0;font-size:12px;color:var(--emerald)">{profileNotice}</p>
              {/if}
            </form>

            <form onsubmit={handleChangePassword} style="margin-bottom:20px;padding-bottom:18px;border-bottom:1px solid var(--border)">
              <div class="field-grid">
                <div>
                  <label class="field-label" for="cp-cur">Current Password</label>
                  <input id="cp-cur" class="input" type="password" required bind:value={currentPass} placeholder="••••••••" />
                </div>
                <div>
                  <label class="field-label" for="cp-new">New Password</label>
                  <input id="cp-new" class="input" type="password" required bind:value={nextPass} placeholder="Min 8 chars" />
                </div>
              </div>
              <button class="btn btn-primary" type="submit">Change Password</button>
              {#if passNotice}
                <p style="margin:8px 0 0;font-size:12px;color:var(--emerald)">{passNotice}</p>
              {/if}
            </form>

            <span class="field-label">Active Sessions ({activeSessions.length})</span>
            {#if activeSessions.length === 0}
              <div style="color:var(--text-muted);font-size:12.5px">No active sessions listed.</div>
            {:else}
              {#each activeSessions as s (s.id)}
                <div style="display:flex;justify-content:space-between;align-items:center;padding:8px 0;border-bottom:1px solid var(--border)">
                  <div>
                    <strong class="mono" style="font-size:12px">{s.label}</strong>
                    <div style="font-size:11.5px;color:var(--text-muted)">
                      Created {new Date(s.created_at).toLocaleDateString()} · Exp {new Date(s.expires_at).toLocaleDateString()}
                    </div>
                  </div>
                  <button class="btn" onclick={() => revokeSession(s.id)}>Revoke</button>
                </div>
              {/each}
            {/if}
          </div>
        </div>
      </div>
    {/if}
  </main>

  <nav class="mobile-nav">
    <button class:active={activeTab === 'fleet'} onclick={() => (activeTab = 'fleet')}>
      <span>🖥</span>
      <span>Machines</span>
    </button>
    <button class:active={activeTab === 'enroll'} onclick={() => (activeTab = 'enroll')}>
      <span>➕</span>
      <span>Enroll</span>
    </button>
    <button class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')}>
      <span>⚡</span>
      <span>Console</span>
    </button>
    <button
      class:active={activeTab === 'account'}
      onclick={() => {
        activeTab = 'account';
        fetchSessions();
      }}
    >
      <span>🔐</span>
      <span>Account</span>
    </button>
  </nav>
{/if}
