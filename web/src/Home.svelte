<script>
  import { ArrowUpRight, CircleCheck, FileCheck2, ListChecks, Monitor, ShieldCheck } from '@lucide/svelte';
  import PluxaLogo from './PluxaLogo.svelte';
  import ThemeToggle from './ThemeToggle.svelte';
  import AccountMenu from './AccountMenu.svelte';

  let { theme, toggleTheme, authenticated, openSignup, hubOnline, currentUser, onSignOut, navigate } = $props();

  const steps = [
    { icon: Monitor, title: 'Connect a machine', description: 'Pair a Windows, macOS, or Linux agent.' },
    { icon: ShieldCheck, title: 'Work in scope', description: 'Use files, terminal, and screen with device-specific permissions.' },
    { icon: FileCheck2, title: 'Collect results', description: 'Track jobs and retrieve artifacts from the same workspace.' },
  ];
</script>

<div class="landing">
  <header class="landing-header">
    <div class="landing-width landing-bar">
      <a
        href={authenticated ? '/console' : '/'}
        class="landing-brand"
        aria-label={authenticated ? 'Pluxa Console' : 'Pluxa home'}
        onclick={(event) => {
          if (!authenticated || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
          event.preventDefault();
          navigate('/console');
        }}
      ><PluxaLogo size={25} /> Pluxa</a>
      <div class="landing-actions">
        <ThemeToggle {theme} onclick={toggleTheme} />
        {#if authenticated}
          <AccountMenu user={currentUser} {theme} {onSignOut} />
        {/if}
      </div>
    </div>
  </header>

  <main class="landing-width">
    <section class="landing-hero" aria-labelledby="landing-title">
      <div class="hero-copy">
        <h1 id="landing-title">Your machines.<br /><span>One workspace.</span></h1>
        <p>Connect your devices, run jobs, and collect results from one secure workspace.</p>
        <div class="landing-actions">
          <button class="btn btn-primary btn-lg landing-entry" onclick={() => navigate(authenticated ? '/console' : '/login')}>
            {authenticated ? 'Open Pluxa' : 'Sign in to Pluxa'} <ArrowUpRight size={17} aria-hidden="true" />
          </button>
          {#if openSignup && !authenticated}
            <a class="signup-link" href="/signup" onclick={(event) => {
              if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
              event.preventDefault();
              navigate('/signup');
            }}>Create account</a>
          {/if}
        </div>
      </div>

      <figure class="product-preview" aria-labelledby="preview-caption">
        <figcaption id="preview-caption">
          <span><PluxaLogo size={18} /> Workspace</span>
          <small>Sample data</small>
        </figcaption>
        <div class="preview-grid">
          <aside class="preview-rail" aria-hidden="true">
            <span class="selected"><Monitor size={17} /></span>
            <span><ListChecks size={17} /></span>
          </aside>
          <div class="preview-main">
            <div class="preview-heading"><strong>Machines</strong></div>
            <div class="preview-row">
              <span class="preview-icon"><Monitor size={17} aria-hidden="true" /></span>
              <div><strong>Studio workstation</strong><small>Windows · Workspace</small></div>
              <span class="status-dot status-online" role="img" aria-label="Online"></span>
            </div>
            <div class="preview-row">
              <span class="preview-icon"><Monitor size={17} aria-hidden="true" /></span>
              <div><strong>Lab server</strong><small>Linux · Read only</small></div>
              <span class="status-dot" role="img" aria-label="Offline"></span>
            </div>
            <div class="preview-result">
              <CircleCheck size={18} aria-hidden="true" />
              <div><strong>Inspection complete</strong><small>Device report available</small></div>
            </div>
          </div>
        </div>
      </figure>
    </section>

    <section class="landing-workflow" aria-labelledby="workflow-title" id="how-it-works">
      <h2 id="workflow-title">How Pluxa works</h2>
      <ol>
        {#each steps as step (step.title)}
          {@const Icon = step.icon}
          <li>
            <Icon size={22} strokeWidth={1.8} aria-hidden="true" />
            <div><h3>{step.title}</h3><p>{step.description}</p></div>
          </li>
        {/each}
      </ol>
    </section>
  </main>

  <footer class="landing-footer">
    <div class="landing-width footer-inner">
      <a href="/docs">Documentation <ArrowUpRight size={14} aria-hidden="true" /></a>
      {#if hubOnline !== null}
        <span class="footer-status">
          <i class="status-dot" class:status-online={hubOnline} aria-hidden="true"></i>
          {hubOnline ? 'Service online' : 'Service unavailable'}
        </span>
      {/if}
    </div>
  </footer>
</div>

<style>
  .landing {
    min-height: 100dvh;
    display: flex;
    flex-direction: column;
    color: var(--text);
    background: radial-gradient(ellipse at 78% 20%, var(--accent-bg), transparent 45%), var(--bg);
  }
  .landing-width { width: min(calc(100% - 2 * var(--shell-gutter)), 1180px); margin-inline: auto; }
  .landing-header {
    position: sticky;
    top: 0;
    z-index: 5;
    background: var(--glass-surface);
    backdrop-filter: var(--glass-filter);
    border-bottom: 1px solid var(--border);
  }
  .landing-bar, .footer-inner { display: flex; justify-content: space-between; align-items: center; gap: 16px; }
  .landing-bar { min-height: 64px; }
  .landing-brand { display: inline-flex; align-items: center; gap: 10px; color: var(--text); font-size: 17px; font-weight: 720; text-decoration: none; }
  .landing-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 12px 16px; }
  .landing-entry { min-height: 48px; border-radius: 999px; padding-inline: 20px; }
  .signup-link { color: var(--text-secondary); font-size: 14px; }
  .landing-hero {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.05fr);
    align-items: center;
    gap: clamp(28px, 6vw, 84px);
    padding-block: clamp(48px, 9vw, 128px);
  }
  .hero-copy h1 {
    margin: 0;
    font-size: clamp(2.25rem, 5.55vw, 5rem);
    letter-spacing: -.067em;
    line-height: 1.02;
  }
  .hero-copy h1 span { color: var(--text-secondary); }
  .hero-copy p { max-width: 39ch; margin: 21px 0 28px; color: var(--text-secondary); font-size: clamp(1rem, 1.8vw, 1.13rem); line-height: 1.65; }
  .product-preview {
    min-width: 0;
    margin: 0;
    border: 1px solid var(--border-strong);
    border-radius: 24px;
    overflow: hidden;
    background: var(--surface);
    box-shadow: var(--shadow);
  }
  .product-preview figcaption { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 15px 19px; background: var(--bg-subtle); border-bottom: 1px solid var(--border); }
  .product-preview figcaption span { display: inline-flex; align-items: center; gap: 8px; font-size: 13px; font-weight: 650; }
  .product-preview small { display: block; color: var(--text-secondary); font-size: 12px; }
  .preview-grid { display: grid; grid-template-columns: 58px minmax(0, 1fr); }
  .preview-rail { display: flex; flex-direction: column; align-items: center; gap: 9px; padding-top: 16px; border-right: 1px solid var(--border); color: var(--text-secondary); }
  .preview-rail span, .preview-icon { display: grid; place-items: center; width: 34px; height: 34px; border-radius: 10px; }
  .preview-rail .selected, .preview-icon { background: var(--accent-bg); color: var(--accent); }
  .preview-main { padding: clamp(12px, 3vw, 24px); }
  .preview-heading { padding: 2px 0 12px; border-bottom: 1px solid var(--border); font-size: 17px; }
  .preview-row { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center; gap: 11px; padding-block: 13px; border-bottom: 1px solid var(--border); }
  .preview-row strong, .preview-result strong { display: block; margin-bottom: 3px; font-size: 13px; overflow-wrap: anywhere; }
  .preview-result { display: flex; align-items: center; gap: 10px; padding-top: 15px; }
  .preview-result > :global(svg) { color: var(--emerald); flex: none; }
  .landing-workflow { margin-bottom: clamp(40px, 7vw, 92px); }
  .landing-workflow h2 { margin: 0 0 16px; font-size: 1.25rem; letter-spacing: -.025em; }
  .landing-workflow ol { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 18px 28px; padding: 22px 0 0; margin: 0; border-top: 1px solid var(--border); list-style: none; }
  .landing-workflow li { display: flex; align-items: flex-start; gap: 12px; }
  .landing-workflow li > :global(svg) { flex: none; color: var(--accent); }
  .landing-workflow h3 { margin: 0 0 4px; font-size: 15px; }
  .landing-workflow p { margin: 0; color: var(--text-secondary); font-size: 14px; line-height: 1.55; }
  .landing-footer { margin-top: auto; border-top: 1px solid var(--border); }
  .footer-inner { min-height: 60px; flex-wrap: wrap; padding-block: 12px; font-size: 13px; color: var(--text-secondary); }
  .footer-inner a, .footer-status { display: inline-flex; align-items: center; gap: 8px; color: inherit; }
  @media (max-width: 800px) {
    .landing-hero { grid-template-columns: 1fr; }
    .product-preview { width: min(100%, 550px); }
    .hero-copy h1 { font-size: clamp(2.25rem, 9vw, 4.5rem); }
  }
  @media (max-width: 570px) {
    .landing-bar { min-height: 56px; }
    .landing-workflow ol { grid-template-columns: 1fr; }
    .preview-grid { grid-template-columns: 1fr; }
    .preview-rail { display: none; }
  }
</style>
