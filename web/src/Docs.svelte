<script>
  import { ArrowUpRight } from '@lucide/svelte';
  import ThemeToggle from './ThemeToggle.svelte';
  import PluxaLogo from './PluxaLogo.svelte';

  let { theme, toggleTheme, authenticated } = $props();

  const topics = [
    { id: 'machines', label: 'Machines' },
    { id: 'compute', label: 'Compute' },
    { id: 'jobs', label: 'Jobs' },
    { id: 'integrations', label: 'Integrations' },
    { id: 'ai-clients', label: 'AI clients' },
  ];
</script>

<div class="guide">
  <header class="guide-header">
    <div class="guide-width guide-bar">
      <a class="guide-home" href={authenticated ? '/console' : '/'}>
        <PluxaLogo size={23} /> Pluxa
      </a>
      <div class="guide-bar-actions">
        <ThemeToggle {theme} onclick={toggleTheme} />
        <a class="btn btn-sm btn-primary" href={authenticated ? '/console' : '/login'}>
          {authenticated ? 'Open Console' : 'Sign in'}
          <ArrowUpRight size={14} aria-hidden="true" />
        </a>
      </div>
    </div>
  </header>

  <main class="guide-width" id="guide-content">
    <div class="guide-intro">
      <span class="guide-eyebrow">Documentation</span>
      <h1>Pluxa guide</h1>
      <p>
        Pair machines, run Kaggle compute, manage integrations, and connect AI clients from one workspace.
      </p>
    </div>

    <nav class="guide-nav" aria-label="Guide topics">
      {#each topics as topic (topic.id)}
        <a href={`#${topic.id}`}>{topic.label}</a>
      {/each}
    </nav>

    <section id="machines" aria-labelledby="machines-title">
      <h2 id="machines-title">Machines</h2>
      <p>
        Pair any Windows, macOS, or Linux machine with a single installer. The agent opens an outbound encrypted tunnel to Pluxa, so no inbound firewall rules are required.
      </p>
      <ol>
        <li>Open <strong>Machines</strong>, choose <strong>Add machine</strong>, select an operating system and access mode, then run the installer on the target device.</li>
        <li>Open the approval link printed by the agent, or enter the pairing code directly in the Console.</li>
        <li>Once online, select the machine to open its workspace for Files, Terminal, Screen, and device inspections.</li>
      </ol>
      <dl class="guide-defs">
        <div>
          <dt>Read</dt>
          <dd>Inspect system details and read files inside the configured workspace.</dd>
        </div>
        <div>
          <dt>Workspace</dt>
          <dd>Browse, upload, copy, rename, and transfer files across paired machines.</dd>
        </div>
        <div>
          <dt>Full</dt>
          <dd>Enables interactive Terminal and Screen access when supported by the host.</dd>
        </div>
      </dl>
      <p>
        To transfer a file or folder between machines, open the row menu on the source item and choose <strong>Copy</strong>, switch to the destination machine and folder, then select <strong>Paste</strong>.
      </p>
    </section>

    <section id="compute" aria-labelledby="compute-title">
      <h2 id="compute-title">Compute</h2>
      <p>
        Connect Kaggle and GitHub accounts under <strong>Integrations</strong> to author notebooks, inspect datasets, and launch GPU or TPU runs from Pluxa.
      </p>
      <dl class="guide-defs">
        <div>
          <dt>Run</dt>
          <dd>Select a GitHub repository, branch, and notebook file. Pluxa pins the exact commit SHA and dispatches reproducible runs to one or more Kaggle accounts in parallel, supporting both public and private repositories.</dd>
        </div>
        <div>
          <dt>Notebooks</dt>
          <dd>Browse owned and shared Kaggle notebooks, create new notebooks, edit Python or Markdown cells in a full-page editor, attach Kaggle datasets, and monitor live session status, logs, and downloadable outputs.</dd>
        </div>
        <div>
          <dt>Datasets</dt>
          <dd>Browse personal, private, shared, and public Kaggle datasets, inspect files, copy mount paths, or create a new notebook with a dataset pre-attached.</dd>
        </div>
      </dl>
    </section>

    <section id="jobs" aria-labelledby="jobs-title">
      <h2 id="jobs-title">Jobs</h2>
      <p>
        <strong>Jobs</strong> tracks device inspections and cloud compute runs across your workspace. Select any row to inspect execution timeline events, status changes, and linked artifacts.
      </p>
      <p>
        When a Kaggle run produces output files, download links appear directly inside the job details panel as well as in the notebook Outputs tab.
      </p>
    </section>

    <section id="integrations" aria-labelledby="integrations-title">
      <h2 id="integrations-title">Integrations</h2>
      <dl class="guide-defs">
        <div>
          <dt>Accounts</dt>
          <dd>Store encrypted Kaggle API tokens and GitHub personal access tokens with one-step verification.</dd>
        </div>
        <div>
          <dt>MCP extensions</dt>
          <dd>Register remote MCP services such as Pluxa Research so their tools appear alongside your paired machines.</dd>
        </div>
        <div>
          <dt>Agent skills</dt>
          <dd>Create, edit, or import reusable instruction bundles that guide connected AI assistants through repeatable workflows.</dd>
        </div>
      </dl>
    </section>

    <section id="ai-clients" aria-labelledby="ai-clients-title">
      <h2 id="ai-clients-title">AI clients</h2>
      <p>
        Pluxa exposes paired machines, compute tools, extensions, and skills over Streamable HTTP MCP with OAuth 2.0.
      </p>
      <div class="guide-code mono">https://mcp.pluxa.tech/mcp</div>
      <p>
        Add this URL as a remote MCP server in Claude, ChatGPT, Gemini, Cursor, or any compatible MCP client, then complete sign-in in your browser. Access remains scoped to your account and device policies.
      </p>
    </section>
  </main>
</div>

<style>
  .guide {
    min-height: 100dvh;
    background: var(--bg);
    color: var(--text);
  }
  .guide-width {
    width: min(calc(100% - 2 * var(--shell-gutter)), 760px);
    margin-inline: auto;
  }
  .guide-header {
    position: sticky;
    top: 0;
    z-index: 5;
    border-bottom: 1px solid var(--border);
    background: var(--glass-surface);
    backdrop-filter: var(--glass-filter);
  }
  .guide-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 60px;
  }
  .guide-home {
    display: inline-flex;
    align-items: center;
    gap: 9px;
    color: var(--text);
    font-weight: 650;
    text-decoration: none;
  }
  .guide-bar-actions {
    display: inline-flex;
    align-items: center;
    gap: 10px;
  }
  main {
    padding-block: clamp(36px, 7vw, 72px) clamp(56px, 9vw, 96px);
  }
  .guide-eyebrow {
    display: inline-block;
    margin-bottom: 10px;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  .guide-intro h1 {
    margin: 0;
    font-size: clamp(2rem, 5.5vw, 3.25rem);
    letter-spacing: -0.045em;
    line-height: 1.06;
  }
  .guide-intro p {
    margin: 14px 0 0;
    max-width: 54ch;
    font-size: 15.5px;
    color: var(--text-secondary);
    line-height: 1.65;
  }
  .guide-nav {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-block: 28px 32px;
  }
  .guide-nav a {
    display: inline-flex;
    align-items: center;
    padding: 6px 12px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface);
    color: var(--text-secondary);
    font-size: 13px;
    font-weight: 500;
    text-decoration: none;
    transition: border-color 0.14s ease, color 0.14s ease;
  }
  .guide-nav a:hover {
    border-color: var(--border-strong);
    color: var(--text);
  }
  section {
    border-top: 1px solid var(--border);
    padding-block: 28px;
    scroll-margin-top: 76px;
  }
  section h2 {
    margin: 0 0 12px;
    font-size: 1.25rem;
    letter-spacing: -0.02em;
  }
  section p,
  li,
  dd {
    color: var(--text-secondary);
    line-height: 1.68;
  }
  section p {
    margin: 0 0 14px;
  }
  section p:last-child {
    margin-bottom: 0;
  }
  ol {
    margin: 0 0 16px;
    padding-left: 20px;
  }
  li + li {
    margin-top: 8px;
  }
  .guide-defs {
    display: grid;
    gap: 12px;
    margin: 16px 0;
  }
  .guide-defs > div {
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
  }
  dt {
    font-size: 13.5px;
    font-weight: 600;
    color: var(--text);
  }
  dd {
    margin: 4px 0 0;
    font-size: 13.5px;
  }
  .guide-code {
    margin: 14px 0;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    color: var(--text);
    font-size: 13px;
    overflow-x: auto;
  }
</style>
