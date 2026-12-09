<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import {
    BookOpen,
    Cpu,
    ExternalLink,
    GitBranch,
    Layers,
    Play,
    Plus,
    RefreshCw,
    Settings,
    Trash2,
  } from '@lucide/svelte';
  import PageCard from './ui/PageCard.svelte';
  import SegmentedTabs from './ui/SegmentedTabs.svelte';
  import IconButton from './ui/IconButton.svelte';

  let { token, onSubmitted, onOpenConnections } = $props();

  const COMPUTE_PROVIDERS = [
    { id: 'kaggle', label: 'Kaggle' },
  ];

  let provider = $state(COMPUTE_PROVIDERS[0].id);
  let subTab = $state('run'); // 'run' | 'notebooks'

  let kaggleConns = $state([]);
  let githubConns = $state([]);
  let loading = $state(true);

  // Source (GitHub)
  let selectedGhId = $state('');
  let ghRepos = $state([]);
  let sourceRepo = $state('solaemanachmad/pluxa');
  let sourcePath = $state('notebooks/train.ipynb');
  let gitBranch = $state('main');
  let revision = $state('main');
  let resolvingSha = $state(false);

  // Parallel Targets (1..N Kaggle accounts)
  let targets = $state([
    { key: 1, connection_id: '', action: 'push', target: '', accelerator: 'gpu' },
  ]);
  let nextKey = 2;
  let submitBusy = $state(false);

  // Notebook Discovery
  let browseConnId = $state('');
  let notebooks = $state([]);
  let nbLoading = $state(false);
  let nbPage = $state(1);
  let nbSearch = $state('');
  let sharedRef = $state('');
  let inspected = $state(null);

  function normalizeRef(value) {
    const trimmed = value.trim();
    if (!trimmed) return '';
    const link = trimmed.match(/^https:\/\/(?:www\.)?kaggle\.com\/code\/([^/?#]+)\/([^/?#]+)\/?(?:[?#].*)?$/i);
    return (link ? `${link[1]}/${link[2]}` : trimmed).toLowerCase();
  }

  async function loadAll() {
    loading = true;
    try {
      const [kgRes, ghRes] = await Promise.all([
        fetch('/api/kaggle/connections', { headers: { Authorization: 'Bearer ' + token } }),
        fetch('/api/github/connections', { headers: { Authorization: 'Bearer ' + token } }),
      ]);
      const kgData = await kgRes.json();
      const ghData = ghRes.ok ? await ghRes.json() : { connections: [] };
      kaggleConns = kgData.connections || [];
      githubConns = ghData.connections || [];

      if (kaggleConns.length > 0) {
        if (!targets[0].connection_id) {
          targets[0].connection_id = kaggleConns[0].id;
          targets[0].target =
            kaggleConns[0].notebook ||
            (kaggleConns[0].kaggle_username ? `${kaggleConns[0].kaggle_username}/` : '');
        }
        if (!browseConnId) {
          browseConnId = kaggleConns[0].id;
          fetchNotebooks(browseConnId, 1);
        }
      }
      if (githubConns.length > 0 && !selectedGhId) {
        selectedGhId = githubConns[0].id;
        fetchRepos(selectedGhId);
      }
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      loading = false;
    }
  }

  async function fetchRepos(connId) {
    if (!connId) return;
    try {
      const res = await fetch(`/api/github/connections/${encodeURIComponent(connId)}/repos`, {
        headers: { Authorization: 'Bearer ' + token },
      });
      const data = await res.json();
      if (res.ok) ghRepos = data.repos || [];
    } catch {
      // Manual repo entry remains available
    }
  }

  async function resolveCommitSha() {
    if (!selectedGhId || !sourceRepo.trim()) return;
    resolvingSha = true;
    try {
      const params = new URLSearchParams({
        repo: sourceRepo.trim(),
        ref: gitBranch.trim() || 'main',
      });
      const res = await fetch(
        `/api/github/connections/${encodeURIComponent(selectedGhId)}/ref?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok) throw new Error(data.error || 'Could not resolve commit SHA.');
      revision = data.commit.sha;
      notify(`Pinned ${data.commit.repo}@${data.commit.sha.slice(0, 7)}`);
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      resolvingSha = false;
    }
  }

  async function fetchNotebooks(connId = browseConnId, page = 1) {
    if (!connId) return;
    nbLoading = true;
    inspected = null;
    try {
      const params = new URLSearchParams({ page: String(page), page_size: '20' });
      if (nbSearch.trim()) params.set('search', nbSearch.trim());
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(connId)}/notebooks?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok) throw new Error(data.error || 'Could not load notebooks.');
      notebooks = data.notebooks || [];
      nbPage = page;
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      nbLoading = false;
    }
  }

  async function inspectShared(e) {
    e.preventDefault();
    if (!browseConnId || !sharedRef.trim()) return;
    nbLoading = true;
    try {
      const params = new URLSearchParams({ notebook: normalizeRef(sharedRef) });
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(browseConnId)}/notebooks?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok) throw new Error(data.error || 'Could not inspect notebook.');
      inspected = data.notebook;
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      nbLoading = false;
    }
  }

  function addParallelTarget() {
    if (targets.length >= 8) return;
    const nextConn = kaggleConns[targets.length % kaggleConns.length] || kaggleConns[0];
    targets = [
      ...targets,
      {
        key: nextKey++,
        connection_id: nextConn?.id || '',
        action: 'push',
        target:
          nextConn?.notebook ||
          (nextConn?.kaggle_username ? `${nextConn.kaggle_username}/` : ''),
        accelerator: 'gpu',
      },
    ];
  }

  function removeTarget(key) {
    if (targets.length <= 1) return;
    targets = targets.filter((t) => t.key !== key);
  }

  function useNotebookInRun(ref) {
    targets = targets.map((t, i) =>
      i === 0 ? { ...t, connection_id: browseConnId, target: ref, action: 'push' } : t
    );
    subTab = 'run';
  }

  async function launchRuns(e) {
    e.preventDefault();
    if (submitBusy) return;
    submitBusy = true;
    try {
      const cleanItems = targets.map((t) => ({
        connection_id: t.connection_id,
        action: t.action,
        target: normalizeRef(t.target),
        source_repo: sourceRepo.trim(),
        source_path: sourcePath.trim(),
        revision: revision.trim(),
        accelerator: t.accelerator,
      }));
      const batchKey = `kg-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

      if (cleanItems.length === 1) {
        const res = await fetch('/api/kaggle/runs', {
          method: 'POST',
          headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
          body: JSON.stringify({ ...cleanItems[0], idempotency_key: batchKey }),
        });
        const data = await res.json();
        if (!res.ok || !data.ok) throw new Error(data.error || 'Could not submit Kaggle run.');
        notify(`Queued Kaggle run for ${data.run.target} (${data.run.accelerator?.toUpperCase()}).`);
      } else {
        const res = await fetch('/api/kaggle/runs/batch', {
          method: 'POST',
          headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
          body: JSON.stringify({ idempotency_key: batchKey, items: cleanItems }),
        });
        const data = await res.json();
        if (!res.ok || !data.ok) throw new Error(data.error || 'Could not submit parallel runs.');
        notify(`Queued ${data.runs.length} parallel Kaggle runs.`);
      }
      onSubmitted?.();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      submitBusy = false;
    }
  }

  onMount(loadAll);
</script>

<PageCard label="Compute workspace" className="compute-shell" headerClass="compute-bar">
  {#snippet header()}
    <div class="compute-provider-picker">
      <span class="compute-provider-icon" aria-hidden="true">
        {#if provider === 'kaggle'}
          <svg viewBox="0 0 24 24" width="14" height="14" fill="#20BEFF">
            <path d="M18.825 23.859c-.022.092-.117.141-.281.141h-3.139c-.187 0-.351-.082-.492-.248l-5.178-6.589-1.448 1.374v5.111c0 .235-.117.352-.351.352H5.505c-.236 0-.354-.117-.354-.352V.353c0-.233.118-.353.354-.353h2.431c.234 0 .351.12.351.353v14.343l6.203-6.272c.165-.165.33-.246.495-.246h3.239c.144 0 .236.06.281.18.046.149.034.255-.036.315l-6.555 6.344 6.836 8.507c.095.104.117.208.075.339"/>
          </svg>
        {:else}
          <Cpu size={14} />
        {/if}
      </span>
      <select
        class="select compute-provider-select"
        aria-label="Compute provider"
        bind:value={provider}
      >
        {#each COMPUTE_PROVIDERS as item (item.id)}
          <option value={item.id}>{item.label}</option>
        {/each}
      </select>
    </div>

    {#if kaggleConns.length > 0}
      <SegmentedTabs
        ariaLabel="Compute workspace views"
        className="compute-subtabs"
        value={subTab}
        onChange={(next) => (subTab = next)}
        items={[
          { id: 'run', label: 'Run', icon: Layers },
          { id: 'notebooks', label: 'Notebooks', icon: BookOpen },
        ]}
      />
    {/if}

    <div class="compute-bar-actions">
      <IconButton label="Manage accounts" onclick={() => onOpenConnections?.(provider)}>
        <Settings size={16} aria-hidden="true" />
      </IconButton>
    </div>
  {/snippet}

  {#if loading}
    <div class="empty-state"><strong>Loading compute workspace…</strong></div>
  {:else if kaggleConns.length === 0}
    <div class="empty-state">
      <Cpu size={28} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
      <strong>No compute accounts connected</strong>
      <span>Connect a Kaggle account in Integrations → Accounts to launch runs.</span>
      <button type="button" class="btn btn-sm btn-primary" onclick={() => onOpenConnections?.(provider)}>
        Connect account
      </button>
    </div>
  {:else if subTab === 'run'}
    <div class="card-body">
      <form class="compute-form" onsubmit={launchRuns}>
          <div class="compute-section">
            <div class="compute-section-head">
              <h3><GitBranch size={14} aria-hidden="true" /> 1. Source Code (GitHub)</h3>
              {#if githubConns.length > 0}
                <select
                  class="select"
                  bind:value={selectedGhId}
                  onchange={() => fetchRepos(selectedGhId)}
                  aria-label="Select GitHub account"
                >
                  {#each githubConns as gh (gh.id)}
                    <option value={gh.id}>@{gh.github_username} ({gh.label})</option>
                  {/each}
                </select>
              {/if}
            </div>

            {#if githubConns.length > 0 && ghRepos.length > 0}
              <div class="field-grid-2">
                <label class="field">
                  <span class="field-label">Repository</span>
                  <select
                    class="select"
                    bind:value={sourceRepo}
                    onchange={() => {
                      const found = ghRepos.find((r) => r.full_name === sourceRepo);
                      if (found) {
                        gitBranch = found.default_branch;
                        revision = found.default_branch;
                      }
                    }}
                  >
                    {#each ghRepos as repo (repo.full_name)}
                      <option value={repo.full_name}>{repo.full_name}{repo.private ? ' (private)' : ''}</option>
                    {/each}
                  </select>
                </label>
                <label class="field">
                  <span class="field-label">Branch / Tag</span>
                  <div style="display:flex;gap:6px">
                    <input class="input mono" type="text" bind:value={gitBranch} placeholder="main" />
                    <button type="button" class="btn btn-sm" onclick={resolveCommitSha} disabled={resolvingSha}>
                      {resolvingSha ? 'Pinning…' : 'Pin SHA'}
                    </button>
                  </div>
                </label>
              </div>
            {:else}
              <div class="field-grid-2">
                <label class="field">
                  <span class="field-label">Repository (owner/repo)</span>
                  <input class="input mono" type="text" bind:value={sourceRepo} placeholder="owner/repo" />
                </label>
                <label class="field">
                  <span class="field-label">Revision (branch or commit SHA)</span>
                  <input class="input mono" type="text" bind:value={revision} placeholder="main" required />
                </label>
              </div>
            {/if}

            <div class="field-grid-2">
              <label class="field">
                <span class="field-label">Notebook path</span>
                <input class="input mono" type="text" bind:value={sourcePath} placeholder="notebooks/train.ipynb" />
              </label>
              <label class="field">
                <span class="field-label">Pinned revision</span>
                <input class="input mono" type="text" bind:value={revision} required />
              </label>
            </div>
          </div>

          <div class="compute-section">
            <div class="compute-section-head">
              <h3><Cpu size={14} aria-hidden="true" /> 2. Execution Targets{targets.length > 1 ? ` (${targets.length})` : ''}</h3>
              <button
                type="button"
                class="icon-btn btn-primary"
                onclick={addParallelTarget}
                disabled={targets.length >= 8}
                aria-label="Add parallel account"
                title="Add parallel account"
              >
                <Plus size={16} aria-hidden="true" />
              </button>
            </div>

            <div class="compute-targets">
              {#each targets as item, idx (item.key)}
                <div class="compute-target-row">
                  <select
                    class="select"
                    bind:value={item.connection_id}
                    aria-label={`Kaggle account ${idx + 1}`}
                    onchange={() => {
                      const conn = kaggleConns.find((c) => c.id === item.connection_id);
                      if (conn) {
                        item.target =
                          conn.notebook ||
                          (conn.kaggle_username ? `${conn.kaggle_username}/` : '');
                      }
                    }}
                  >
                    {#each kaggleConns as conn (conn.id)}
                      <option value={conn.id}>
                        {conn.kaggle_username ? `@${conn.kaggle_username}` : conn.label}
                      </option>
                    {/each}
                  </select>
                  <select class="select" bind:value={item.action} aria-label="Action">
                    <option value="push">Push</option>
                    <option value="create">Create private</option>
                  </select>
                  <input
                    class="input mono"
                    type="text"
                    bind:value={item.target}
                    placeholder="owner/notebook-slug"
                    required
                  />
                  <select class="select" bind:value={item.accelerator} aria-label="Accelerator">
                    <option value="cpu">CPU</option>
                    <option value="gpu">GPU</option>
                    <option value="tpu">TPU</option>
                  </select>
                  {#if targets.length > 1}
                    <button
                      type="button"
                      class="icon-btn danger"
                      aria-label="Remove target"
                      title="Remove target"
                      onclick={() => removeTarget(item.key)}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
          </div>

          <div class="compute-submit-bar">
            <span class="compute-hint">
              {targets.length > 1
                ? `Will dispatch ${targets.length} parallel runs to Kaggle.`
                : 'Runs are tracked in Jobs with output files and W&B links.'}
            </span>
            <button
              type="submit"
              class="icon-btn btn-primary"
              disabled={submitBusy}
              aria-label={submitBusy ? 'Submitting…' : targets.length > 1 ? `Launch ${targets.length} Parallel Runs` : 'Launch Run'}
              title={submitBusy ? 'Submitting…' : targets.length > 1 ? `Launch ${targets.length} Parallel Runs` : 'Launch Run'}
            >
              <Play size={16} aria-hidden="true" />
            </button>
          </div>
        </form>
    </div>
  {:else}
    <div class="card-body">
        <div class="compute-browser-tools">
          <select
            class="select"
            bind:value={browseConnId}
            onchange={() => fetchNotebooks(browseConnId, 1)}
            aria-label="Browse account"
          >
            {#each kaggleConns as conn (conn.id)}
              <option value={conn.id}>
                {conn.kaggle_username ? `@${conn.kaggle_username}` : conn.label}
              </option>
            {/each}
          </select>
          <input class="input" type="search" bind:value={nbSearch} placeholder="Search owned notebooks…" />
          <button type="button" class="btn btn-sm" onclick={() => fetchNotebooks(browseConnId, 1)} disabled={nbLoading}>
            <RefreshCw size={13} aria-hidden="true" /> Refresh
          </button>
        </div>

        {#if nbLoading}
          <p class="compute-muted">Loading notebooks…</p>
        {:else if notebooks.length === 0}
          <p class="compute-muted">No owned notebooks found on page {nbPage}.</p>
        {:else}
          <div class="compute-nb-list">
            {#each notebooks as nb (nb.reference)}
              <div class="compute-nb-row">
                <div class="compute-nb-info">
                  <span class="compute-nb-title">{nb.title || nb.reference}</span>
                  <span class="mono compute-nb-ref">{nb.reference}</span>
                </div>
                <button
                  type="button"
                  class="btn btn-sm"
                  onclick={() => useNotebookInRun(nb.reference)}
                >
                  Use in Run
                </button>
              </div>
            {/each}
          </div>
          <div class="compute-pager">
            <button type="button" class="btn btn-sm" disabled={nbPage <= 1 || nbLoading} onclick={() => fetchNotebooks(browseConnId, nbPage - 1)}>Prev</button>
            <span>Page {nbPage}</span>
            <button type="button" class="btn btn-sm" disabled={notebooks.length < 20 || nbLoading} onclick={() => fetchNotebooks(browseConnId, nbPage + 1)}>Next</button>
          </div>
        {/if}

        <form class="compute-shared" onsubmit={inspectShared}>
          <input class="input" type="text" bind:value={sharedRef} placeholder="Inspect shared notebook (owner/slug)" />
          <button type="submit" class="btn btn-sm" disabled={nbLoading || !sharedRef.trim()}>Inspect</button>
        </form>

        {#if inspected}
          <div class="compute-inspect">
            <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap">
              <strong class="mono">{inspected.reference}</strong>
              <span class="badge">{inspected.status}</span>
            </div>
            {#if inspected.url}
              <a href={inspected.url} target="_blank" rel="noreferrer">
                Open on Kaggle <ExternalLink size={12} aria-hidden="true" />
              </a>
            {/if}
          </div>
        {/if}
    </div>
  {/if}
</PageCard>

<style>
  :global(.compute-shell) {
    display: block;
    width: 100%;
    max-width: 100%;
  }
  :global(.compute-bar) {
    display: grid;
    grid-template-columns: minmax(150px, 210px) 1fr auto;
    align-items: center;
    gap: 10px 12px;
  }
  .compute-provider-picker {
    position: relative;
    display: flex;
    align-items: center;
    min-width: 0;
    grid-column: 1;
  }
  .compute-provider-icon {
    position: absolute;
    left: 11px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    pointer-events: none;
    color: var(--text-secondary);
  }
  select.compute-provider-select {
    width: 100%;
    padding: 0 28px 0 32px;
    font-weight: 500;
    cursor: pointer;
  }
  :global(.compute-subtabs) {
    grid-column: 2;
    justify-self: end;
    width: auto;
    min-width: 224px;
  }
  .compute-bar-actions {
    grid-column: 3;
    justify-self: end;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .compute-form {
    display: grid;
    gap: 18px;
  }
  .compute-section {
    display: grid;
    gap: 10px;
    padding-bottom: 14px;
    border-bottom: 1px solid var(--border);
  }
  .compute-section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }
  .compute-section-head h3 {
    margin: 0;
    font-size: 13.5px;
    font-weight: 600;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .compute-targets {
    display: grid;
    gap: 8px;
  }
  .compute-target-row {
    display: grid;
    grid-template-columns: minmax(120px, 1fr) 118px minmax(160px, 1.4fr) 84px auto;
    gap: 8px;
    align-items: center;
  }
  .compute-submit-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .compute-hint, .compute-muted {
    font-size: 12.5px;
    color: var(--text-muted);
    margin: 0;
  }
  .compute-browser-tools {
    display: flex;
    gap: 8px;
    margin-bottom: 12px;
  }
  .compute-browser-tools .input { flex: 1; min-width: 0; }
  .compute-nb-list {
    display: grid;
    gap: 8px;
  }
  .compute-nb-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    min-width: 0;
  }
  .compute-nb-info {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .compute-nb-title {
    font-size: 13.5px;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .compute-nb-ref { font-size: 12px; color: var(--text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .compute-pager {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
    font-size: 12.5px;
    color: var(--text-secondary);
  }
  .compute-shared {
    display: flex;
    gap: 8px;
    margin-top: 16px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
  }
  .compute-shared .input { flex: 1; min-width: 0; }
  .compute-inspect {
    margin-top: 12px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    display: grid;
    gap: 6px;
    font-size: 13px;
  }
  :global(.compute-shell), :global(.compute-shell .card-body) {
    min-width: 0;
    max-width: 100%;
  }
  :global(.compute-shell) :is(input, select) {
    min-width: 0;
    max-width: 100%;
  }
  @media (max-width: 720px) {
    :global(.compute-bar) {
      grid-template-columns: minmax(0, 1fr) auto;
      gap: 10px 8px;
    }
    .compute-provider-picker {
      grid-column: 1;
      grid-row: 1;
    }
    .compute-bar-actions {
      grid-column: 2;
      grid-row: 1;
    }
    :global(.compute-bar .compute-subtabs) {
      grid-column: 1 / -1;
      grid-row: 2;
      justify-self: stretch;
      width: 100%;
      min-width: 0;
    }
    .compute-target-row {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
      padding: 10px;
      border: 1px solid var(--border);
      border-radius: 8px;
    }
  }
</style>
