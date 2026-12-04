<script>
  import {
    ArrowRight,
    FolderOpen,
    ListChecks,
    Lock,
    Monitor,
    ShieldCheck,
    Terminal,
  } from '@lucide/svelte';
  import PluxaLogo from './PluxaLogo.svelte';
  import ThemeToggle from './ThemeToggle.svelte';
  import AccountMenu from './AccountMenu.svelte';

  let { theme, toggleTheme, authenticated, openSignup, hubOnline, currentUser, onSignOut, navigate } = $props();

  const workflows = [
    {
      icon: Monitor,
      title: 'Connect a device',
      details: 'Pair a Windows, macOS, or Linux agent and choose the exact access mode it needs.',
    },
    {
      icon: Terminal,
      title: 'Work from Console or chat',
      details: 'Operate files, terminal, or screen in Console, or connect an AI client through MCP.',
    },
    {
      icon: ListChecks,
      title: 'Track jobs & artifacts',
      details: 'Inspect execution history and download SHA-256 verified artifacts even when offline.',
    },
  ];

  const permissions = [
    {
      icon: Lock,
      name: 'Read Only',
      details: 'Inspect devices and read files inside the permitted workspace.',
    },
    {
      icon: FolderOpen,
      name: 'Workspace',
      details: 'Read and write files inside the scoped workspace directory.',
    },
    {
      icon: ShieldCheck,
      name: 'Full',
      details: 'Explicit owner opt-in for terminal, desktop, and clipboard controls.',
    },
  ];

  const previewMachines = [
    { name: 'workstation', os: 'Windows', mode: 'Workspace', status: 'Online', online: true },
    { name: 'mac-mini', os: 'macOS', mode: 'Full', status: 'Online', online: true },
    { name: 'lab-server', os: 'Linux', mode: 'Read Only', status: 'Offline', online: false },
  ];

  function openConsole() {
    navigate(authenticated ? '/console' : '/login');
  }
</script>

<div class="landing">
  <header class="landing-header">
    <div class="landing-width landing-bar">
      <a href="/" class="landing-brand" aria-label="Pluxa home">
        <PluxaLogo size={26} /> <span>Pluxa</span>
      </a>
      <nav aria-label="Main navigation">
        <a href="#how-it-works">How it works</a>
        <a href="#access">Access</a>
      </nav>
      <div class="landing-actions">
        <ThemeToggle {theme} onclick={toggleTheme} />
        {#if authenticated}<AccountMenu user={currentUser} {onSignOut} />{/if}
      </div>
    </div>
  </header>

  <main class="landing-width">
    <section class="landing-hero" aria-labelledby="landing-title">
      <div class="hero-copy">
        <h1 id="landing-title">Operate your machines from one place.</h1>
        <p>
          Connect Windows, macOS, and Linux workstations with scoped permissions, supervised
          sessions, and durable job history in one control plane.
        </p>
        <div class="landing-actions">
          <button class="btn btn-primary btn-lg" onclick={openConsole}>
            {authenticated ? 'Open Console' : 'Sign in to Console'}
            <ArrowRight size={16} strokeWidth={2} aria-hidden="true" />
          </button>
          {#if openSignup && !authenticated}
            <button class="btn btn-lg" onclick={() => navigate('/signup')}>Create account</button>
          {/if}
        </div>
      </div>

      <div class="preview-card" aria-label="Pluxa Console preview">
        <div class="preview-head">
          <div class="preview-brand">
            <PluxaLogo size={18} />
            <strong>Machines</strong>
          </div>
          <span class="preview-badge">Sample view</span>
        </div>
        <div class="preview-list">
          {#each previewMachines as item (item.name)}
            <div class="preview-row">
              <div class="preview-id">
                <div>
                  <strong>{item.name}</strong>
                  <small>{item.os}</small>
                </div>
              </div>
              <span class="preview-mode">{item.mode}</span>
              <span class="status-dot" class:status-online={item.online} role="img"
                    aria-label={item.status} title={item.status}></span>
            </div>
          {/each}
        </div>

      </div>
    </section>

    <section class="landing-section" id="how-it-works">
      <h2>How it works</h2>
      <ol class="landing-grid">
        {#each workflows as workflow (workflow.title)}
          {@const Icon = workflow.icon}
          <li>
            <span class="card-icon"><Icon size={18} strokeWidth={1.9} aria-hidden="true" /></span>
            <h3>{workflow.title}</h3>
            <p>{workflow.details}</p>
          </li>
        {/each}
      </ol>
    </section>

    <section class="landing-section" id="access">
      <h2>Choose the access each device needs</h2>
      <div class="landing-grid">
        {#each permissions as permission (permission.name)}
          {@const Icon = permission.icon}
          <article>
            <span class="card-icon"><Icon size={18} strokeWidth={1.9} aria-hidden="true" /></span>
            <h3>{permission.name}</h3>
            <p>{permission.details}</p>
          </article>
        {/each}
      </div>
    </section>
  </main>
  <footer class="landing-footer">
    <div class="landing-width footer-inner">
      <a href="/" class="landing-brand"><PluxaLogo size={20} /> <span>Pluxa</span></a>
      <nav aria-label="Footer navigation">
        <a href="#how-it-works">How it works</a>
        <a href="#access">Device access</a>
      </nav>
      {#if hubOnline !== null}
        <span class="footer-status">
          <span class="status-dot" class:status-online={hubOnline} role="img"
                aria-label={hubOnline ? 'Hub reachable' : 'Hub unavailable'}
                title={hubOnline ? 'Hub reachable' : 'Hub unavailable'}></span>
          Service
        </span>
      {/if}
    </div>
  </footer>
</div>

<style>
  .landing {
    min-height: 100dvh;
    background:
      radial-gradient(ellipse 80% 45% at 50% -10%, color-mix(in srgb, var(--accent) 14%, transparent), transparent),
      var(--bg);
    color: var(--text);
  }
  .landing-width { width: min(100% - clamp(32px, 8vw, 112px), 1140px); margin-inline: auto; }
  .landing-header { border-bottom: 1px solid var(--border); }
  .landing-bar {
    display: flex; align-items: center; justify-content: space-between; gap: 16px; min-height: 68px;
  }
  .landing-brand { display: inline-flex; align-items: center; gap: 10px; font-weight: 700; color: var(--text); text-decoration: none; }
  .landing-bar nav, .landing-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 10px 18px; }
  .landing-bar nav a { color: var(--text-secondary); text-decoration: none; font-size: 0.92rem; }
  .landing-bar nav a:hover { color: var(--text); text-decoration: underline; }
  .landing-hero {
    display: grid; grid-template-columns: minmax(0, 1.15fr) minmax(0, .95fr);
    align-items: center; gap: clamp(28px, 5vw, 72px); padding-block: clamp(48px, 8vw, 96px);
  }
  .hero-copy h1 {
    margin: 0; max-width: 14ch; font-size: clamp(2.4rem, 5.2vw, 4.3rem);
    line-height: 1.04; letter-spacing: -.05em; text-wrap: balance;
  }
  .hero-copy p { max-width: 50ch; margin: 20px 0 26px; color: var(--text-secondary); font-size: clamp(1rem, 1.8vw, 1.1rem); line-height: 1.65; }
  .preview-card {
    border: 1px solid var(--border-strong);
    border-radius: 16px;
    background: var(--surface);
    box-shadow: var(--shadow);
    overflow: hidden;
  }
  .preview-head {
    display: flex; align-items: center; justify-content: space-between;
    padding: 14px 18px; border-bottom: 1px solid var(--border); background: var(--bg-subtle);
  }
  .preview-brand { display: inline-flex; align-items: center; gap: 8px; font-size: 0.92rem; }
  .preview-badge {
    font-size: 0.74rem; color: var(--text-muted); border: 1px solid var(--border);
    padding: 2px 8px; border-radius: 999px;
  }
  .preview-list { display: grid; }
  .preview-row {
    display: grid; grid-template-columns: minmax(0, 1fr) auto auto;
    align-items: center; gap: 12px; padding: 14px 18px; border-bottom: 1px solid var(--border);
  }
  .preview-row:last-child { border-bottom: 0; }
  .preview-id { display: flex; align-items: center; gap: 10px; }
  .preview-id strong { display: block; font-size: 0.92rem; line-height: 1.25; }
  .preview-id small { color: var(--text-muted); font-size: 0.78rem; }
  .preview-mode {
    font-size: 0.76rem; color: var(--text-secondary); background: var(--surface-raised);
    border: 1px solid var(--border); padding: 3px 9px; border-radius: 999px;
  }
  .landing-section { margin-bottom: 56px; scroll-margin-top: 20px; }
  .landing-section h2 { margin: 0 0 18px; font-size: clamp(1.35rem, 2.8vw, 1.95rem); letter-spacing: -.03em; }
  .landing-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 14px; margin: 0; padding: 0; list-style: none; }
  .landing-grid > * {
    padding: 22px; background: var(--surface); border: 1px solid var(--border);
    border-radius: 14px; box-shadow: var(--shadow-sm);
  }
  .card-icon {
    display: inline-flex; align-items: center; justify-content: center;
    width: 34px; height: 34px; border-radius: 9px; margin-bottom: 14px;
    background: var(--accent-bg); color: var(--accent); border: 1px solid var(--accent-border);
  }
  .landing-grid h3 { margin: 0 0 8px; font-size: 1rem; }
  .landing-grid p { margin: 0; color: var(--text-secondary); line-height: 1.58; font-size: 0.92rem; }
  @media (max-width: 850px) {
    .landing-hero { grid-template-columns: 1fr; }
    .preview-card { width: min(100%, 540px); }
  }
  @media (max-width: 580px) {
    .landing-bar nav { order: 3; width: 100%; font-size: .9rem; }
    .landing-bar { flex-wrap: wrap; gap: 8px; padding-block: 12px; }
    .landing-actions { gap: 8px; }
    .landing-grid { grid-template-columns: 1fr; }
  }
  .landing-footer { border-top: 1px solid var(--border); background: var(--surface); }
  .footer-inner { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 16px 24px; padding-block: 22px; }
  .footer-inner nav { display: flex; flex-wrap: wrap; gap: 16px; }
  .footer-inner nav a, .footer-status { color: var(--text-secondary); font-size: 13px; }
  .footer-inner nav a { text-decoration: none; }
  .footer-inner nav a:hover { text-decoration: underline; }
  .footer-status { display: inline-flex; align-items: center; gap: 8px; }
  @media (max-width: 480px) { .footer-inner nav { flex: 1 0 100%; order: 1; } }
</style>
