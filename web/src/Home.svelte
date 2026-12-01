<script>
  let {
    theme,
    toggleTheme,
    authenticated,
    openSignup,
    hubOnline,
    mcpEndpoint,
    navigate
  } = $props();

  let selectedOs = $state('windows');
  let activeNode = $state('relay'); // 'client' | 'relay' | 'edge'
  let copied = $state(false);

  let baseUrl = $derived(mcpEndpoint.replace(/\/mcp$/, ''));
  let wsUrl = $derived(baseUrl.replace(/^http/, 'ws') + '/ws/agent');

  let platformCommand = $derived.by(() => {
    if (selectedOs === 'windows') return `irm ${baseUrl}/win | iex`;
    if (selectedOs === 'linux' || selectedOs === 'macos') return `curl -fsSL ${baseUrl}/sh | sh`;
    return `docker run -d --name pluxa-node -v $(pwd):/workspace pluxa-runtime agent --hub ${wsUrl} --name docker-node`;
  });

  const nodeDetails = {
    client: 'Connect from any MCP-compatible AI client using standard OAuth 2.0 + PKCE or personal Bearer tokens.',
    relay: 'Pluxa isolates every user workspace, authenticates requests, logs tool calls, and multiplexes encrypted tunnels.',
    edge: 'Single-binary agents connect outbound through campus or corporate firewalls with zero open inbound ports.'
  };

  async function copyCmd() {
    try {
      await navigator.clipboard.writeText(platformCommand);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch {}
  }
</script>

<div class="home-page">
  <header class="home-header">
    <div class="home-header-inner">
      <button class="brand" onclick={() => navigate('/')}>
        <span class="brand-mark">P</span>
        <span>pluxa</span>
      </button>

      <nav class="home-nav">
        <a href="#quickstart">Quick Start</a>
        <a href="#architecture">Architecture</a>
        <a href="#security">Security</a>
      </nav>

      <div style="display:flex;align-items:center;gap:8px">
        <button class="icon-btn" onclick={toggleTheme} title="Toggle Theme" aria-label="Toggle Theme">
          {#if theme === 'dark'}
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.93 4.93l1.41 1.41m11.32 11.32l1.41 1.41M2 12h2m16 0h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
          {:else}
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>
          {/if}
        </button>

        {#if authenticated}
          <button class="btn btn-primary" onclick={() => navigate('/console')}>Open Console →</button>
        {:else}
          <button class="btn btn-ghost" onclick={() => navigate('/login')}>Sign In</button>
          {#if openSignup}
            <button class="btn btn-primary" onclick={() => navigate('/signup')}>Get Started</button>
          {:else}
            <button class="btn btn-primary" onclick={() => navigate('/login')}>Console →</button>
          {/if}
        {/if}
      </div>
    </div>
  </header>

  <main class="home-main">
    <section class="hero-center">
      <span class="badge emerald">
        <span class="dot-live" class:offline={!hubOnline}></span>
        {hubOnline ? 'All Systems Operational' : 'Relay Offline'}
      </span>
      <h1>Remote workspaces for your AI assistant.</h1>
      <p>
        Connect workstations, lab computers, and containers to a private control plane in one command.
        Sandboxed directories, per-device approval, and zero open firewall ports.
      </p>
      <div class="hero-actions">
        {#if authenticated}
          <button class="btn btn-primary btn-lg" onclick={() => navigate('/console')}>
            Go to Console →
          </button>
        {:else}
          <button class="btn btn-primary btn-lg" onclick={() => navigate('/login')}>
            Sign In to Console →
          </button>
          {#if openSignup}
            <button class="btn btn-lg" onclick={() => navigate('/signup')}>Create Account</button>
          {/if}
        {/if}
      </div>
    </section>

    <!-- One-Liner Platform Bootstrap Showcase -->
    <section id="quickstart" class="install-showcase">
      <div class="showcase-top">
        <span class="showcase-label">Connect a machine in seconds</span>
        <div class="os-bar">
          <button class="os-logo-btn" class:active={selectedOs === 'windows'} onclick={() => (selectedOs = 'windows')} title="Windows" aria-label="Windows">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor"><path d="M3 5.3v6.35h7.25V4.3L3 5.3zm0 13.4l7.25 1V12.4H3v6.3zm8.1 1.12L21 21.2v-8.8h-9.9v7.42zm0-15.64v7.47H21V2.8l-9.9 1.38z"/></svg>
          </button>
          <button class="os-logo-btn" class:active={selectedOs === 'linux'} onclick={() => (selectedOs = 'linux')} title="Linux" aria-label="Linux">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
          </button>
          <button class="os-logo-btn" class:active={selectedOs === 'macos'} onclick={() => (selectedOs = 'macos')} title="macOS" aria-label="macOS">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor"><path d="M18.71 19.5c-.83 1.24-1.71 2.45-3.05 2.47-1.34.03-1.77-.79-3.29-.79-1.53 0-2 .77-3.27.82-1.31.05-2.3-1.32-3.14-2.53C4.25 17 2.94 12.45 4.7 9.39c.87-1.52 2.43-2.48 4.12-2.51 1.28-.02 2.5.87 3.29.87.78 0 2.26-1.07 3.81-.91.65.03 2.47.26 3.64 1.98-.09.06-2.17 1.28-2.15 3.81.03 3.02 2.65 4.03 2.68 4.04-.03.07-.42 1.44-1.38 2.83M15.96 6.33c.64-.78 1.08-1.86.96-2.94-.93.04-2.06.62-2.72 1.4-.58.68-1.1 1.79-.96 2.84 1.04.08 2.08-.52 2.72-1.3z"/></svg>
          </button>
          <button class="os-logo-btn" class:active={selectedOs === 'docker'} onclick={() => (selectedOs = 'docker')} title="Docker" aria-label="Docker">
            <svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor"><path d="M13.5 11.2h2.1v2.1h-2.1v-2.1zm-2.6 0H13v2.1h-2.1v-2.1zm-2.6 0h2.1v2.1H8.3v-2.1zm-2.6 0h2.1v2.1H5.7v-2.1zm2.6-2.6h2.1v2.1H8.3V8.6zm2.6 0H13v2.1h-2.1V8.6zm2.6 0h2.1v2.1h-2.1V8.6zm0-2.6h2.1v2.1h-2.1V6zm8.2 7.2c-.5-.3-1.6-.4-2.4-.2-.1-.9-.7-1.7-1.4-2.2l-.3-.2-.2.3c-.4.6-.5 1.5-.1 2.2-.3.2-.9.4-1.7.4H3.1c-.4 1.5-.1 3.4 1 4.7 1.2 1.4 3 2.1 5.4 2.1 4.5 0 7.9-2.1 9.5-5.9.6 0 1.9 0 2.6-1.3l.1-.2-.2-.7z"/></svg>
          </button>
        </div>
      </div>

      <div class="code-line">
        <span>{platformCommand}</span>
        <button class="btn btn-sm" onclick={copyCmd}>{copied ? 'Copied' : 'Copy'}</button>
      </div>
    </section>

    <!-- Interactive Topology Card -->
    <section id="architecture" class="topo-card">
      <div class="topo-row">
        <button class="topo-node" class:active={activeNode === 'client'} onclick={() => (activeNode = 'client')}>
          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/></svg>
          <strong>AI Assistant</strong>
        </button>

        <div class="topo-wire"><span class="topo-pulse"></span></div>

        <button class="topo-node" class:active={activeNode === 'relay'} onclick={() => (activeNode = 'relay')}>
          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="2" y="2" width="20" height="8" rx="2" ry="2"/><rect x="2" y="14" width="20" height="8" rx="2" ry="2"/><line x1="6" y1="6" x2="6.01" y2="6"/><line x1="6" y1="18" x2="6.01" y2="18"/></svg>
          <strong>Pluxa</strong>
        </button>

        <div class="topo-wire"><span class="topo-pulse"></span></div>

        <button class="topo-node" class:active={activeNode === 'edge'} onclick={() => (activeNode = 'edge')}>
          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="2" y="3" width="20" height="14" rx="2" ry="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
          <strong>Your Machines</strong>
        </button>
      </div>

      <div class="topo-desc">
        {nodeDetails[activeNode]}
      </div>
    </section>

    <!-- 3-Column Feature Bento -->
    <section id="security" class="bento-grid">
      <div class="bento-card">
        <div class="bento-icon">
          <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>
        </div>
        <h3>Zero Inbound Ports</h3>
        <p>Machines initiate outbound encrypted tunnels, working seamlessly behind strict campus or office NAT firewalls.</p>
      </div>

      <div class="bento-card">
        <div class="bento-icon">
          <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="11" width="18" height="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>
        </div>
        <h3>Scoped Sandboxing</h3>
        <p>Lock every agent to readonly inspection, a single project directory, or full access with symlink-escape protection.</p>
      </div>

      <div class="bento-card">
        <div class="bento-icon">
          <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2"><path d="M16 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="8.5" cy="7" r="4"/><polyline points="17 11 19 13 23 9"/></svg>
        </div>
        <h3>OAuth 2.0 &amp; 2FA</h3>
        <p>Protected by Argon2id password hashing, 6-digit email verification, TOTP authenticator 2FA, and audit trails.</p>
      </div>
    </section>
  </main>

  <footer class="home-footer">
    <div class="home-footer-inner">
      <span>pluxa.tech</span>
      <span class="mono">{mcpEndpoint}</span>
    </div>
  </footer>
</div>
