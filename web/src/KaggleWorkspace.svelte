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
    Trash2,
  } from '@lucide/svelte';

  let { token, onSubmitted, onOpenConnections } = $props();

  let kaggleConns = $state([]);
  let githubConns = $state([]);
  let loading = $state(true);

  // Source (GitHub)
  let selectedGhId = $state('');
  let ghRepos = $state([]);
  let ghLoading = $state(false);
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
    ghLoading = true;
    try {
      const res = await fetch(`/api/github/connections/${encodeURIComponent(connId)}/repos`, {
        headers: { Authorization: 'Bearer ' + token },
      });
      const data = await res.json();
      if (res.ok) ghRepos = data.repos || [];
    } catch {
      // Keep manual repo entry available
    } finally {
      ghLoading = false;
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

  function pickNotebookForFirstTarget(ref) {
    targets = targets.map((t, i) =>
      i === 0 ? { ...t, connection_id: browseConnId, target: ref, action: 'push' } : t
    );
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

{#if loading}
  <section class="card">
    <div class="empty-state"><strong>Loading Kaggle workspace…</strong></div>
  </section>
{:else if kaggleConns.length === 0}
  <section class="card">
    <div class="empty-state">
      <Cpu size={28} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
      <strong>No Kaggle accounts connected</strong>
      <span>Connect one or more Kaggle accounts first, then return here to launch single or parallel runs.</span>
      <button type="button" class="btn btn-sm btn-primary" onclick={onOpenConnections}>
        Connect Kaggle in Account
      </button>
    </div>
  </section>
{:else}
  <div class="kg-grid">
    <!-- Left: Parallel Run Composer -->
    <section class="card" aria-labelledby="kg-composer-heading">
      <div class="card-head">
        <h2 id="kg-composer-heading"><Layers size={16} aria-hidden="true" /> Run Workspace</h2>
        <button type="button" class="btn btn-sm" onclick={onOpenConnections}>Manage accounts</button>
      </div>
      <div class="card-body">
        <form class="kg-form" onsubmit={launchRuns}>
          <div class="kg-section">
            <div class="kg-section-head">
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

          <div class="kg-section">
            <div class="kg-section-head">
              <h3><Cpu size={14} aria-hidden="true" /> 2. Kaggle Targets ({targets.length})</h3>
              <button
                type="button"
                class="btn btn-sm"
                onclick={addParallelTarget}
                disabled={targets.length >= 8}
              >
                <Plus size={14} aria-hidden="true" /> Add parallel account
              </button>
            </div>

            <div class="kg-targets">
              {#each targets as item, idx (item.key)}
                <div class="kg-target-row">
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
                      onclick={() => removeTarget(item.key)}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
          </div>

          <div class="kg-submit-bar">
            <span class="kg-hint">
              {targets.length > 1
                ? `Will dispatch ${targets.length} parallel runs to Kaggle.`
                : 'Runs are tracked in Jobs with output files and W&B links.'}
            </span>
            <button type="submit" class="btn btn-primary" disabled={submitBusy}>
              <Play size={14} aria-hidden="true" />
              {submitBusy
                ? 'Submitting…'
                : targets.length > 1
                  ? `Launch ${targets.length} Parallel Runs`
                  : 'Launch Kaggle Run'}
            </button>
          </div>
        </form>
      </div>
    </section>

    <!-- Right: Account-Scoped Notebook Browser -->
    <section class="card" aria-labelledby="kg-browser-heading">
      <div class="card-head">
        <h2 id="kg-browser-heading"><BookOpen size={16} aria-hidden="true" /> Notebooks</h2>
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
      </div>
      <div class="card-body">
        <div class="kg-browser-tools">
          <input class="input" type="search" bind:value={nbSearch} placeholder="Search owned notebooks…" />
          <button type="button" class="btn btn-sm" onclick={() => fetchNotebooks(browseConnId, 1)} disabled={nbLoading}>
            <RefreshCw size={13} aria-hidden="true" />
          </button>
        </div>

        {#if nbLoading}
          <p class="kg-muted">Loading notebooks…</p>
        {:else if notebooks.length === 0}
          <p class="kg-muted">No owned notebooks found on page {nbPage}.</p>
        {:else}
          <div class="kg-nb-list">
            {#each notebooks as nb (nb.reference)}
              <button
                type="button"
                class="kg-nb-row"
                onclick={() => pickNotebookForFirstTarget(nb.reference)}
              >
                <span class="kg-nb-title">{nb.title || nb.reference}</span>
                <span class="mono kg-nb-ref">{nb.reference}</span>
              </button>
            {/each}
          </div>
          <div class="kg-pager">
            <button type="button" class="btn btn-sm" disabled={nbPage <= 1 || nbLoading} onclick={() => fetchNotebooks(browseConnId, nbPage - 1)}>Prev</button>
            <span>Page {nbPage}</span>
            <button type="button" class="btn btn-sm" disabled={notebooks.length < 20 || nbLoading} onclick={() => fetchNotebooks(browseConnId, nbPage + 1)}>Next</button>
          </div>
        {/if}

        <form class="kg-shared" onsubmit={inspectShared}>
          <input class="input" type="text" bind:value={sharedRef} placeholder="Inspect shared (owner/slug)" />
          <button type="submit" class="btn btn-sm" disabled={nbLoading || !sharedRef.trim()}>Inspect</button>
        </form>

        {#if inspected}
          <div class="kg-inspect">
            <div style="display:flex;justify-content:space-between;align-items:center;gap:8px">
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
    </section>
  </div>
{/if}

<style>
  .kg-grid {
    display: grid;
    grid-template-columns: minmax(0, 1.45fr) minmax(0, 1fr);
    gap: 16px;
    align-items: start;
  }
  .kg-grid h2 {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .kg-form {
    display: grid;
    gap: 18px;
  }
  .kg-section {
    display: grid;
    gap: 10px;
    padding-bottom: 14px;
    border-bottom: 1px solid var(--border);
  }
  .kg-section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }
  .kg-section-head h3 {
    margin: 0;
    font-size: 13.5px;
    font-weight: 600;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .kg-targets {
    display: grid;
    gap: 8px;
  }
  .kg-target-row {
    display: grid;
    grid-template-columns: minmax(110px, 1fr) 115px minmax(140px, 1.3fr) 82px auto;
    gap: 6px;
    align-items: center;
  }
  .kg-submit-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .kg-hint, .kg-muted {
    font-size: 12.5px;
    color: var(--text-muted);
    margin: 0;
  }
  .kg-browser-tools {
    display: flex;
    gap: 8px;
    margin-bottom: 12px;
  }
  .kg-browser-tools .input { flex: 1; }
  .kg-nb-list {
    display: grid;
    gap: 6px;
  }
  .kg-nb-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }
  .kg-nb-row:hover { background: var(--surface-hover); }
  .kg-nb-title {
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .kg-nb-ref { font-size: 11.5px; color: var(--text-muted); flex-shrink: 0; }
  .kg-pager {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
    font-size: 12.5px;
    color: var(--text-secondary);
  }
  .kg-shared {
    display: flex;
    gap: 8px;
    margin-top: 14px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
  }
  .kg-shared .input { flex: 1; }
  .kg-inspect {
    margin-top: 10px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    display: grid;
    gap: 6px;
    font-size: 13px;
  }
  @media (max-width: 980px) {
    .kg-grid { grid-template-columns: 1fr; }
  }
  @media (max-width: 680px) {
    .kg-target-row {
      grid-template-columns: 1fr 1fr;
      padding: 10px;
      border: 1px solid var(--border);
      border-radius: 8px;
    }
  }
</style>
