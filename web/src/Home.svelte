<script>
  import PluxaLogo from './PluxaLogo.svelte';
  import ThemeToggle from './ThemeToggle.svelte';
  import AccountMenu from './AccountMenu.svelte';

  let { theme, toggleTheme, authenticated, openSignup, hubOnline, currentUser, onSignOut, navigate } = $props();

  const workflows = [
    { title: 'Connect a device', details: 'Pair a Windows or Linux agent and choose the access it needs.' },
    { title: 'Work from Console or chat', details: 'Browse permitted files in Console or connect an AI client using MCP.' },
    { title: 'Find the results again', details: 'Open job history and download verified artifacts, even when the device is offline.' }
  ];

  const permissions = [
    { name: 'Read Only', details: 'Inspect devices and read files inside the workspace.' },
    { name: 'Workspace', details: 'Read and write files inside the workspace.' },
    { name: 'Full', details: 'Opt in to terminal and supported desktop actions under the agent account.' }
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
        <button class="btn btn-primary" onclick={openConsole}>{authenticated ? 'Open Console' : 'Sign in'}</button>
      </div>
    </div>
  </header>

  <main class="landing-width">
    <section class="landing-hero" aria-labelledby="landing-title">
      <div class="hero-copy">
        <h1 id="landing-title">Operate your machines from one place.</h1>
        <p>Connect workstations and servers, control access, and find job history and results in Pluxa. Use the Console directly or connect an AI client through MCP.</p>
        <div class="landing-actions">
          <button class="btn btn-primary btn-lg" onclick={openConsole}>{authenticated ? 'Open Console' : 'Sign in to Console'}</button>
          {#if openSignup && !authenticated}
            <button class="btn btn-lg" onclick={() => navigate('/signup')}>Create account</button>
          {/if}
        </div>
      </div>
      <div class="landing-flow" aria-label="Pluxa connection flow">
        <div class="flow-inputs">
          <span>Pluxa Console</span>
          <span>AI client via MCP</span>
        </div>
        <div class="flow-line" aria-hidden="true"></div>
        <div class="flow-hub">
          <PluxaLogo size={31} />
          <div>
            <strong>Pluxa Hub</strong>
            <small>Device access, jobs, and artifacts</small>
          </div>
        </div>
        <div class="flow-line" aria-hidden="true"></div>
        <div class="flow-inputs">
          <span>Windows PCs</span>
          <span>Linux servers</span>
        </div>
        {#if hubOnline !== null}
          <p class="landing-health"><span class={hubOnline ? 'dot-live' : 'dot-off'}></span>{hubOnline ? 'Hub reachable' : 'Hub unavailable'}</p>
        {/if}
      </div>
    </section>

    <section class="landing-section" id="how-it-works">
      <h2>How it works</h2>
      <ol class="landing-grid">
        {#each workflows as workflow (workflow.title)}
          <li><h3>{workflow.title}</h3><p>{workflow.details}</p></li>
        {/each}
      </ol>
    </section>

    <section class="landing-section" id="access">
      <h2>Choose the access each device needs</h2>
      <div class="landing-grid">
        {#each permissions as permission (permission.name)}
          <article><h3>{permission.name}</h3><p>{permission.details}</p></article>
        {/each}
      </div>
    </section>
  </main>

  <footer class="landing-footer">
    <div class="landing-width">
      <a href="/" class="landing-brand" aria-label="Pluxa home"><PluxaLogo size={21} /> <span>Pluxa</span></a>
      <button class="btn" onclick={openConsole}>Console</button>
    </div>
  </footer>
</div>

<style>
  .landing { min-height: 100dvh; background: var(--bg); color: var(--text); }
  .landing-width { width: min(100% - clamp(32px, 9vw, 120px), 1160px); margin-inline: auto; }
  .landing-header { border-bottom: 1px solid var(--border); }
  .landing-bar, .landing-footer > div {
    display: flex; align-items: center; justify-content: space-between; gap: 16px; min-height: 72px;
  }
  .landing-brand { display: inline-flex; align-items: center; gap: 10px; font-weight: 700; color: var(--text); text-decoration: none; }
  .landing-bar nav, .landing-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 10px 18px; }
  .landing-bar nav a { color: var(--text-secondary); text-decoration: none; }
  .landing-bar nav a:hover { color: var(--text); text-decoration: underline; }
  .landing-hero {
    display: grid; grid-template-columns: minmax(0, 1.2fr) minmax(0, .9fr);
    align-items: center; gap: clamp(28px, 6vw, 84px); padding-block: clamp(56px, 9vw, 112px);
  }
  .hero-copy h1 {
    margin: 0; max-width: 13ch; font-size: clamp(2.65rem, 6vw, 5.5rem);
    line-height: 1.02; letter-spacing: -.065em; text-wrap: balance;
  }
  .hero-copy p { max-width: 53ch; margin: 24px 0; color: var(--text-secondary); font-size: clamp(1rem, 2vw, 1.16rem); line-height: 1.65; }
  .landing-flow {
    padding: clamp(18px, 4vw, 35px); border: 1px solid var(--border-strong); border-radius: 24px;
    background: radial-gradient(ellipse at 50% 28%, color-mix(in srgb, var(--logo-accent) 16%, transparent), transparent 75%), var(--surface);
  }
  .flow-inputs { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
  .flow-inputs span, .flow-hub {
    border: 1px solid var(--border-strong); border-radius: 12px; padding: 12px 8px;
    background: var(--bg-subtle); color: var(--text);
  }
  .flow-inputs span { text-align: center; font-size: .83rem; }
  .flow-line { width: 1px; height: 25px; margin: auto; background: var(--logo-accent); }
  .flow-hub { display: flex; justify-content: center; align-items: center; gap: 10px; }
  .flow-hub small { display: block; margin-top: 2px; color: var(--text-secondary); }
  .landing-health { display: flex; justify-content: center; align-items: center; gap: 8px; margin: 20px 0 0; color: var(--text-secondary); font-size: .8rem; }
  .landing-section { margin-bottom: 55px; scroll-margin-top: 20px; }
  .landing-section h2 { margin: 0 0 16px; font-size: clamp(1.45rem, 3vw, 2.15rem); letter-spacing: -.035em; }
  .landing-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; margin: 0; padding: 0; list-style: none; }
  .landing-grid > * { padding: 18px; background: var(--surface); border: 1px solid var(--border); border-radius: 14px; }
  .landing-grid h3 { margin: 0 0 8px; font-size: 1rem; }
  .landing-grid p { margin: 0; color: var(--text-secondary); line-height: 1.55; }
  .landing-footer { border-top: 1px solid var(--border); }
  @media (max-width: 850px) {
    .landing-hero { grid-template-columns: 1fr; }
    .landing-flow { width: min(100%, 520px); }
  }
  @media (max-width: 580px) {
    .landing-bar nav { order: 3; width: 100%; font-size: .9rem; }
    .landing-bar { flex-wrap: wrap; gap: 8px; padding-block: 12px; }
    .landing-actions { gap: 8px; }
    .landing-grid { grid-template-columns: 1fr; }
  }
</style>
