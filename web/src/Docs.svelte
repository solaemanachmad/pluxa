<script>
  import ThemeToggle from './ThemeToggle.svelte';
  import PluxaLogo from './PluxaLogo.svelte';
  let { theme, toggleTheme, authenticated } = $props();
</script>

<div class="guide">
  <header>
    <div class="guide-width guide-bar">
      <a class="guide-home" href={authenticated ? '/console' : '/'}><PluxaLogo size={23} /> Pluxa</a>
      <ThemeToggle {theme} onclick={toggleTheme} />
    </div>
  </header>

  <main class="guide-width" id="guide-content">
    <div class="guide-intro">
      <h1>Pluxa guide</h1>
      <p>Connect a device, work with its files, and retrieve job results.</p>
      <a class="btn btn-primary" href={authenticated ? '/console' : '/login'}>{authenticated ? 'Open Console' : 'Sign in'}</a>
    </div>
    <nav aria-label="Guide topics">
      <a href="#pairing">Device pairing</a><a href="#files">Files and transfer</a><a href="#jobs">Jobs and artifacts</a>
    </nav>
    <section id="pairing" aria-labelledby="pairing-title">
      <h2 id="pairing-title">Add and approve a machine</h2>
      <ol>
        <li>Open <strong>Machines → Add machine</strong>, choose the operating system and the access mode, then run the shown installer on that machine.</li>
        <li>Open the approval link shown by the agent, check the device and access mode, then approve. If the link cannot be opened, enter the PLX code under <strong>Approve pairing</strong>.</li>
        <li>Keep the agent running until the device is online. Open its name or row to use available tools.</li>
      </ol>
      <dl>
        <dt>Read</dt><dd>Inspect the device and read files inside the workspace.</dd>
        <dt>Workspace</dt><dd>Read and write files inside the permitted workspace.</dd>
        <dt>Full</dt><dd>Allows additional features such as Terminal and Screen when the agent advertises them.</dd>
      </dl>
    </section>
    <section id="files" aria-labelledby="files-title">
      <h2 id="files-title">Work with files and transfer between machines</h2>
      <p>Open a machine and choose <strong>Files</strong>. Open a folder to browse it or use <strong>Upload</strong> to choose local files if the destination permits writing.</p>
      <p>To send a file between paired machines, open the file’s <strong>⋯</strong> menu and choose <strong>Copy</strong>. Switch to the destination machine and folder, then choose <strong>Paste Here</strong>. The destination must be online and allow writes. The system clipboard is a separate feature and depends on the device’s clipboard permission.</p>
    </section>
    <section id="jobs" aria-labelledby="jobs-title">
      <h2 id="jobs-title">Use Jobs to track work and Artifacts to retrieve results</h2>
      <p><strong>Jobs</strong> shows tracked work such as device inspections, including progress, completion, and failure. Open a machine’s <strong>Jobs</strong> tab and start an inspection, then use the main Jobs page to follow work across machines.</p>
      <p><strong>Artifacts</strong> are files kept by Pluxa for later access, such as job results or uploaded reports. The artifact panel linked to a job shows files attached to that job. A job may finish without producing a downloadable file.</p>
    </section>
  </main>
</div>

<style>
  .guide { min-height: 100dvh; background: var(--bg); color: var(--text); }
  .guide-width { width: min(calc(100% - 2 * var(--shell-gutter)), 760px); margin-inline: auto; }
  header { border-bottom: 1px solid var(--border); background: var(--glass-surface); }
  .guide-bar { display: flex; align-items: center; justify-content: space-between; min-height: 60px; }
  .guide-home { display: inline-flex; align-items: center; gap: 9px; color: var(--text); font-weight: 650; text-decoration: none; }
  main { padding-block: clamp(32px, 8vw, 72px); }
  .guide-intro h1 { margin: 0; font-size: clamp(2rem, 6vw, 3.5rem); letter-spacing: -.05em; }
  .guide-intro p, section p, li, dd { color: var(--text-secondary); line-height: 1.65; }
  nav { display: flex; flex-wrap: wrap; gap: 12px 18px; margin-block: 30px 24px; }
  nav a { color: var(--text); }
  section { border-top: 1px solid var(--border); padding-block: 22px; scroll-margin-top: 16px; }
  section h2 { margin: 0 0 12px; font-size: 1.25rem; }
  li + li { margin-top: 7px; }
  dt { font-weight: 650; margin-top: 10px; }
  dd { margin: 2px 0 0; }
</style>
