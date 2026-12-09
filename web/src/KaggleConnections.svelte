<script>
  import { notify } from './notifications.js';
  import { onMount } from 'svelte';
  import { BookOpen, Check, ChevronDown, ChevronRight, Cpu, Ellipsis, ExternalLink, Pencil, Play, Plus, RefreshCw, ShieldCheck, Trash2 } from '@lucide/svelte';
  import Dialog from './Dialog.svelte';

  let { token, initialExpanded = false, embedded = false } = $props();
  let available = $state(false);
  let connections = $state([]);
  let loading = $state(true);
  let expanded = $state(false);
  let openConnMenu = $state('');
  let connMenuUp = $state(false);

  function shouldOpenMenuUp(event) {
    const rect = event?.currentTarget?.getBoundingClientRect?.();
    if (!rect) return false;
    const clearance = window.innerWidth <= 820 ? 290 : 220;
    return window.innerHeight - rect.bottom < clearance && rect.top > 160;
  }

  $effect(() => {
    if (initialExpanded) expanded = true;
  });
  let adding = $state(false);
  let editingId = $state('');
  let busy = $state(false);
  let label = $state('');
  let notebook = $state('');
  let credential = $state('');

  // Account-scoped notebook discovery & run submission
  let activeConnId = $state('');
  let notebooks = $state([]);
  let datasetSearch = $state('');
  let datasets = $state(null);
  let datasetLoading = $state(false);
  let nbLoading = $state(false);
  let nbPage = $state(1);
  let nbSearch = $state('');
  let sharedRef = $state('');
  let inspectedNotebook = $state(null);

  let runAction = $state('push');
  let runTarget = $state('');
  let sourceRepo = $state('solaemanachmad/pluxa');
  let sourcePath = $state('notebooks/run.ipynb');
  let revision = $state('');
  let accelerator = $state('cpu');
  let submitBusy = $state(false);

  const activeConn = $derived(connections.find((c) => c.id === activeConnId) || null);

  function notebookReference(value) {
    const trimmed = value.trim();
    if (!trimmed) return '';
    const link = trimmed.match(/^https:\/\/(?:www\.)?kaggle\.com\/code\/([^/?#]+)\/([^/?#]+)\/?(?:[?#].*)?$/i);
    return (link ? `${link[1]}/${link[2]}` : trimmed).toLowerCase();
  }

  async function request(suffix = '', method = 'GET', data) {
    const response = await fetch('/api/kaggle/connections' + suffix, {
      method,
      headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
      body: data ? JSON.stringify(data) : undefined,
    });
    const result = await response.json();
    if (!response.ok) {
      throw new Error(result.error || 'Could not update Kaggle connections.');
    }
    return result;
  }

  async function load() {
    try {
      const result = await request();
      available = result.available;
      connections = result.connections;
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      loading = false;
    }
  }

  async function perform(action) {
    if (busy) return;
    busy = true;
    try {
      notify(await action());
      await load();
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      busy = false;
    }
  }

  function openForm(connection) {
    adding = true;
    editingId = connection?.id ?? '';
    label = connection?.label ?? '';
    notebook = connection?.notebook ?? '';
    credential = '';
  }

  function save(event) {
    event.preventDefault();
    perform(async () => {
      try {
        const tokenVal = credential.trim();
        const data = { label, notebook: notebookReference(notebook) };
        if (tokenVal) data.token = tokenVal;
        const updating = Boolean(editingId);
        await request(updating ? '/' + encodeURIComponent(editingId) : '', updating ? 'PATCH' : 'POST', data);
        label = '';
        notebook = '';
        adding = false;
        editingId = '';
        return updating ? 'Connection updated.' : 'Connection saved. Verify identity to list notebooks.';
      } finally {
        credential = '';
      }
    });
  }

  function test(id) {
    perform(async () => {
      await request('/' + encodeURIComponent(id) + '/check', 'POST');
      return 'Kaggle notebook access verified.';
    });
  }

  function verifyIdentity(id) {
    perform(async () => {
      const res = await request('/' + encodeURIComponent(id) + '/verify', 'POST');
      return res.kaggle_username
        ? `Verified Kaggle identity @${res.kaggle_username}.`
        : 'Kaggle account verified.';
    });
  }

  function disconnect(connection) {
    if (!confirm('Disconnect ' + connection.label + ' from Pluxa?')) return;
    perform(async () => {
      await request('/' + encodeURIComponent(connection.id), 'DELETE');
      if (activeConnId === connection.id) {
        activeConnId = '';
        notebooks = [];
      }
      return 'Connection removed.';
    });
  }

  async function openNotebooks(conn) {
    if (activeConnId === conn.id) {
      activeConnId = '';
      return;
    }
    activeConnId = conn.id;
    datasets = null;
    datasetSearch = '';
    runTarget = conn.notebook || (conn.kaggle_username ? `${conn.kaggle_username}/` : '');
    await fetchNotebooks(conn.id, 1);
  }

  async function searchDatasets(event) {
    event.preventDefault();
    const id = activeConnId;
    const query = datasetSearch.trim();
    if (!id || !query || datasetLoading) return;
    datasetLoading = true;
    datasets = null;
    try {
      const params = new URLSearchParams({ search: query });
      const result = await request('/' + encodeURIComponent(id) + '/datasets?' + params);
      if (activeConnId === id) datasets = result.datasets;
    } catch (error) {
      if (activeConnId === id) notify(error.message, 'error');
    } finally {
      datasetLoading = false;
    }
  }

  async function fetchNotebooks(connId = activeConnId, page = 1) {
    if (!connId) return;
    nbLoading = true;
    inspectedNotebook = null;
    try {
      const params = new URLSearchParams({ page: String(page), page_size: '20' });
      if (nbSearch.trim()) params.set('search', nbSearch.trim());
      const res = await request('/' + encodeURIComponent(connId) + '/notebooks?' + params.toString());
      notebooks = res.notebooks || [];
      nbPage = page;
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      nbLoading = false;
    }
  }

  async function inspectShared(event) {
    event.preventDefault();
    if (!activeConnId || !sharedRef.trim()) return;
    nbLoading = true;
    try {
      const params = new URLSearchParams({ notebook: notebookReference(sharedRef) });
      const res = await request('/' + encodeURIComponent(activeConnId) + '/notebooks?' + params.toString());
      inspectedNotebook = res.notebook;
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      nbLoading = false;
    }
  }

  async function submitKaggleRun(event) {
    event.preventDefault();
    if (!activeConnId || !runTarget.trim() || submitBusy) return;
    if (!confirm(`Send ${sourceRepo.trim()} at ${revision.trim()} to Kaggle as ${notebookReference(runTarget)}?`)) return;
    submitBusy = true;
    try {
      const response = await fetch('/api/kaggle/runs', {
        method: 'POST',
        headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
        body: JSON.stringify({
          connection_id: activeConnId,
          action: runAction,
          target: notebookReference(runTarget),
          source_repo: sourceRepo.trim(),
          source_path: sourcePath.trim(),
          revision: revision.trim(),
          accelerator,
          idempotency_key: `kg-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
        }),
      });
      const result = await response.json();
      if (!response.ok || !result.ok) throw new Error(result.error || 'Could not queue Kaggle run.');
      notify(`Queued Kaggle run (${accelerator.toUpperCase()}) for ${result.run.target}.`);
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      submitBusy = false;
    }
  }

  onMount(load);
</script>

<svelte:window onclick={() => (openConnMenu = '')} />

<section class={embedded ? 'kaggle-connections embedded-conn' : 'card kaggle-connections'} aria-labelledby="kaggle-heading">
  <div class="card-head">
    <button
      type="button"
      class="collapse-head-btn"
      aria-expanded={expanded}
      onclick={() => (expanded = !expanded)}
    >
      {#if expanded}
        <ChevronDown size={15} aria-hidden="true" />
      {:else}
        <ChevronRight size={15} aria-hidden="true" />
      {/if}
      <svg viewBox="0 0 24 24" width="17" height="17" fill="#20BEFF" aria-hidden="true">
        <path d="M18.825 23.859c-.022.092-.117.141-.281.141h-3.139c-.187 0-.351-.082-.492-.248l-5.178-6.589-1.448 1.374v5.111c0 .235-.117.352-.351.352H5.505c-.236 0-.354-.117-.354-.352V.353c0-.233.118-.353.354-.353h2.431c.234 0 .351.12.351.353v14.343l6.203-6.272c.165-.165.33-.246.495-.246h3.239c.144 0 .236.06.281.18.046.149.034.255-.036.315l-6.555 6.344 6.836 8.507c.095.104.117.208.075.339"/>
      </svg>
      <span id="kaggle-heading">Kaggle accounts</span>
      <span class="badge">{connections.length}</span>
    </button>
    {#if available}
      <button type="button" class="icon-btn btn-primary"
              disabled={busy}
              aria-label="Add account"
              title="Add account"
              onclick={() => openForm()}>
        <Plus size={16} aria-hidden="true" />
      </button>
    {/if}
  </div>

  <Dialog open={adding} title={editingId ? 'Edit Kaggle account' : 'Add Kaggle account'} maxWidth="460px" onClose={() => { if (!busy) { adding = false; credential = ''; } }}>
    <form class="connection-form modal-form" onsubmit={save}>
      <label>Connection name <input class="input" bind:value={label} maxlength="64" required /></label>
      <label>Default notebook (optional) <input class="input" bind:value={notebook} placeholder="Kaggle notebook URL or owner/slug" maxlength="512" /></label>
      <label>API token <input class="input" type="password" bind:value={credential}
                              maxlength="512" autocomplete="off" aria-describedby="kaggle-token-help" required={!editingId} /></label>
      <p id="kaggle-token-help">{editingId ? 'Leave the field blank to keep the saved token. Kaggle MCP uses KGAT API tokens.' : 'Paste a Kaggle API token (KGAT_...). It is used with the official Kaggle MCP server.'}</p>
      <a href="https://www.kaggle.com/settings/api" target="_blank" rel="noreferrer">Open Kaggle API settings</a>
      <div class="dialog-actions">
        <button type="button" class="btn btn-sm" disabled={busy} onclick={() => { adding = false; credential = ''; }}>Cancel</button>
        <button type="submit" class="btn btn-sm btn-primary" disabled={busy}>{editingId ? 'Save changes' : 'Save connection'}</button>
      </div>
    </form>
  </Dialog>

  {#if expanded}
  <div class="card-body">
    {#if loading}
      <p role="status">Loading accounts…</p>
    {:else if !available}
      <p>Kaggle connection tests are unavailable in this environment.</p>
    {/if}
    {#if connections.length}
      <ul>
        {#each connections as connection (connection.id)}
          <li>
            <div class="connection-info">
              <strong>
                {connection.label}
                {#if connection.kaggle_username}
                  <span class="mono" style="font-weight:400;color:var(--emerald)">@{connection.kaggle_username}</span>
                {/if}
              </strong>
              {#if connection.notebook}
                <a href={'https://www.kaggle.com/code/' + connection.notebook} target="_blank" rel="noreferrer">{connection.notebook}</a>
              {/if}
              {#if connection.checked_at}
                <span>Last verified <time datetime={connection.checked_at}>{new Date(connection.checked_at).toLocaleString()}</time></span>
              {:else}
                <span>Awaiting verification</span>
              {/if}
            </div>
            <div class="connection-actions">
              <button type="button" class="btn btn-sm" onclick={() => verifyIdentity(connection.id)} disabled={busy}>
                <ShieldCheck size={15} aria-hidden="true" /> Verify
              </button>
              <button type="button" class="btn btn-sm" aria-expanded={activeConnId === connection.id} onclick={() => openNotebooks(connection)} disabled={busy}>
                <BookOpen size={15} aria-hidden="true" /> Notebooks
              </button>
              <button type="button" class="btn btn-sm" onclick={() => openForm(connection)} disabled={busy || !available}>
                <Pencil size={15} aria-hidden="true" /> Edit
              </button>
              {#if connection.notebook}
                <button type="button" class="btn btn-sm" onclick={() => test(connection.id)} disabled={busy || !available}>
                  <Check size={15} aria-hidden="true" /> Test
                </button>
              {/if}
              <button type="button" class="icon-btn" aria-label={'Disconnect ' + connection.label}
                      title="Disconnect" onclick={() => disconnect(connection)} disabled={busy}>
                <Trash2 size={15} aria-hidden="true" />
              </button>
            </div>
            <div class="connection-menu-mobile row-menu-wrap">
              <button
                type="button"
                class="icon-btn"
                aria-haspopup="menu"
                aria-expanded={openConnMenu === connection.id}
                aria-label={'Actions for ' + connection.label}
                title={'Actions for ' + connection.label}
                onclick={(e) => {
                  e.stopPropagation();
                  const opening = openConnMenu !== connection.id;
                  connMenuUp = opening ? shouldOpenMenuUp(e) : false;
                  openConnMenu = opening ? connection.id : '';
                }}
              >
                <Ellipsis size={16} aria-hidden="true" />
              </button>
              {#if openConnMenu === connection.id}
                <div class="row-menu" class:row-menu-up={connMenuUp} role="menu" aria-label={'Actions for ' + connection.label}>
                  <button type="button" role="menuitem" disabled={busy} onclick={() => { openConnMenu = ''; verifyIdentity(connection.id); }}>
                    Verify
                  </button>
                  <button type="button" role="menuitem" disabled={busy} onclick={() => { openConnMenu = ''; openNotebooks(connection); }}>
                    Notebooks
                  </button>
                  <button type="button" role="menuitem" disabled={busy || !available} onclick={() => { openConnMenu = ''; openForm(connection); }}>
                    Edit
                  </button>
                  {#if connection.notebook}
                    <button type="button" role="menuitem" disabled={busy || !available} onclick={() => { openConnMenu = ''; test(connection.id); }}>
                      Test
                    </button>
                  {/if}
                  <button type="button" role="menuitem" class="danger-item" disabled={busy} onclick={() => { openConnMenu = ''; disconnect(connection); }}>
                    Disconnect
                  </button>
                </div>
              {/if}
            </div>
          </li>
        {/each}
      </ul>

      {#if activeConn}
        <div class="kaggle-drawer">
          <div class="kaggle-drawer-head">
            <h3>Notebooks for {activeConn.kaggle_username ? '@' + activeConn.kaggle_username : activeConn.label}</h3>
            <div class="kaggle-drawer-tools">
              <input class="input" type="search" bind:value={nbSearch} placeholder="Filter owned notebooks…" />
              <button type="button" class="btn btn-sm" onclick={() => fetchNotebooks(activeConn.id, 1)} disabled={nbLoading}>
                <RefreshCw size={13} aria-hidden="true" /> Refresh
              </button>
            </div>
          </div>

          {#if nbLoading}
            <p>Loading notebooks…</p>
          {:else if notebooks.length > 0}
            <div class="kaggle-nb-list">
              {#each notebooks as nb (nb.reference)}
                <button type="button" class="kaggle-nb-item" class:selected={runTarget === nb.reference}
                        onclick={() => { runTarget = nb.reference; runAction = 'push'; }}>
                  <span>{nb.title || nb.reference}</span>
                  <span class="mono">{nb.reference}</span>
                </button>
              {/each}
            </div>
            <div class="kaggle-pager">
              <button type="button" class="btn btn-sm" disabled={nbPage <= 1 || nbLoading} onclick={() => fetchNotebooks(activeConn.id, nbPage - 1)}>Prev</button>
              <span>Page {nbPage}</span>
              <button type="button" class="btn btn-sm" disabled={notebooks.length < 20 || nbLoading} onclick={() => fetchNotebooks(activeConn.id, nbPage + 1)}>Next</button>
            </div>
          {:else}
            <p>No owned notebooks found on page {nbPage}.</p>
          {/if}

          <form class="kaggle-shared-form" onsubmit={inspectShared}>
            <input class="input" type="text" bind:value={sharedRef} placeholder="Inspect shared notebook (owner/slug or URL)" />
            <button type="submit" class="btn btn-sm" disabled={nbLoading || !sharedRef.trim()}>Inspect</button>
          </form>

          {#if inspectedNotebook}
            <div class="kaggle-inspect-box">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap">
                <strong class="mono">{inspectedNotebook.reference}</strong>
                <span class="badge">{inspectedNotebook.status}</span>
              </div>
              {#if inspectedNotebook.url}
                <a href={inspectedNotebook.url} target="_blank" rel="noreferrer">Open on Kaggle <ExternalLink size={12} aria-hidden="true" /></a>
              {/if}
            </div>
          {/if}

          <details>
            <summary>Datasets</summary>
            <form class="kaggle-drawer-tools" onsubmit={searchDatasets}>
              <input class="input" type="search" aria-label="Search Kaggle datasets" bind:value={datasetSearch} maxlength="120" required />
              <button type="submit" class="btn btn-sm" disabled={datasetLoading}>Search</button>
            </form>
            {#if datasetLoading}
              <p role="status">Searching datasets…</p>
            {:else if datasets?.length}
              <ul>
                {#each datasets as dataset (dataset.reference)}
                  <li>
                    <a href={dataset.url} target="_blank" rel="noreferrer">{dataset.title}</a>
                    {#if dataset.version}<span>Version {dataset.version}</span>{/if}
                  </li>
                {/each}
              </ul>
            {:else if datasets}
              <p>No datasets found.</p>
            {/if}
          </details>

          <form class="kaggle-run-form" onsubmit={submitKaggleRun}>
            <h4>Run approved notebook</h4>
            <div class="field-grid-2">
              <label>
                Action
                <select class="select" bind:value={runAction}>
                  <option value="push">Push new version (owned)</option>
                  <option value="create">Create private notebook</option>
                </select>
              </label>
              <label>
                Target (owner/slug)
                <input class="input mono" type="text" bind:value={runTarget} placeholder="owner/notebook-slug" required />
              </label>
            </div>
            <div class="field-grid-2">
              <label>
                Source repository
                <input class="input mono" type="text" bind:value={sourceRepo} placeholder="owner/public-repository" required />
              </label>
              <label>
                Notebook path &amp; revision
                <div style="display:grid;grid-template-columns:2fr 1fr;gap:6px">
                  <input class="input mono" type="text" bind:value={sourcePath} placeholder="notebooks/run.ipynb" required />
                  <input class="input mono" type="text" bind:value={revision} placeholder="40-character commit SHA" pattern={'[0-9a-fA-F]{40}'} required />
                </div>
              </label>
            </div>
            <div class="kaggle-run-foot">
              <label style="display:inline-flex;align-items:center;gap:8px">
                <Cpu size={14} aria-hidden="true" />
                <span>Accelerator</span>
                <select class="select" bind:value={accelerator}>
                  <option value="cpu">CPU</option>
                  <option value="gpu">GPU</option>
                  <option value="tpu">TPU</option>
                </select>
              </label>
              <button type="submit" class="btn btn-sm btn-primary" disabled={submitBusy || !runTarget.trim()}>
                <Play size={13} aria-hidden="true" />
                {submitBusy ? 'Submitting…' : 'Submit Kaggle Run'}
              </button>
            </div>
          </form>
        </div>
      {/if}
    {:else if available && !adding}
      <p>No Kaggle accounts connected.</p>
    {/if}
  </div>
  {/if}
</section>

<style>
  .kaggle-connections { margin-bottom: 16px; }
  .collapse-head-btn { display: inline-flex; align-items: center; gap: 8px; background: transparent; border: 0; padding: 0; color: inherit; font: inherit; font-weight: 600; font-size: 14px; cursor: pointer; }
  .connection-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
  .connection-form { display: grid; justify-items: start; gap: 12px; max-width: 400px; margin-bottom: 16px; }
  .connection-form label, .kaggle-run-form label { display: grid; width: 100%; gap: 5px; font-size: 13px; }
  .connection-form a { color: var(--text-secondary); }
  ul { padding: 0; margin: 0; list-style: none; }
  li { display: flex; justify-content: space-between; flex-wrap: wrap; gap: 10px; padding-block: 12px; border-bottom: 1px solid var(--border); }
  li:last-child { border-bottom: 0; }
  .connection-info { display: grid; gap: 3px; min-width: 0; overflow-wrap: anywhere; }
  .connection-info span, .connection-info a, p { color: var(--text-secondary); font-size: 13px; }
  .connection-actions :is(.btn, .icon-btn) { min-height: 36px; }
  .kaggle-drawer { margin-top: 16px; padding-top: 16px; border-top: 1px solid var(--border); display: grid; gap: 12px; }
  .kaggle-drawer-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; }
  .kaggle-drawer-head h3, .kaggle-run-form h4 { margin: 0; font-size: 13.5px; font-weight: 600; }
  .kaggle-drawer-tools { display: flex; gap: 8px; flex-wrap: wrap; }
  .kaggle-nb-list { display: grid; gap: 6px; }
  .kaggle-nb-item { display: flex; justify-content: space-between; gap: 10px; padding: 8px 10px; border: 1px solid var(--border); border-radius: 8px; background: transparent; color: var(--text); font: inherit; font-size: 13px; text-align: left; cursor: pointer; }
  .kaggle-nb-item.selected { border-color: var(--emerald); background: var(--surface-hover); }
  .kaggle-pager { display: flex; align-items: center; gap: 8px; font-size: 12.5px; color: var(--text-secondary); }
  .kaggle-shared-form { display: flex; gap: 8px; flex-wrap: wrap; }
  .kaggle-shared-form .input { flex: 1; min-width: 200px; }
  .kaggle-inspect-box { padding: 10px 12px; border: 1px solid var(--border); border-radius: 8px; display: grid; gap: 6px; }
  .kaggle-run-form { padding: 14px; border: 1px solid var(--border); border-radius: 10px; display: grid; gap: 10px; }
  .kaggle-run-foot { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 10px; }
  .connection-menu-mobile { display: none; }
  @media (max-width: 720px) { .connection-actions :is(.btn, .icon-btn) { min-height: 44px; } }
  @media (max-width: 680px) {
    .connection-actions { display: none; }
    .connection-menu-mobile { display: block; flex: none; }
    .connection-menu-mobile > .icon-btn { width: 44px; height: 44px; }
    .connection-menu-mobile .row-menu button { min-height: 44px; }
  }
</style>
