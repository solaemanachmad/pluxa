<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import {
    BookOpen,
    Cpu,
    Database,
    GitBranch,
    Layers,
    Play,
    Plus,
    RefreshCw,
    Settings,
    Trash2,
    X,
  } from '@lucide/svelte';
  import DatasetWorkspace from './DatasetWorkspace.svelte';
  import PageCard from './ui/PageCard.svelte';
  import SegmentedTabs from './ui/SegmentedTabs.svelte';
  import IconButton from './ui/IconButton.svelte';
  import RowMenu from './ui/RowMenu.svelte';

  let { token, onSubmitted, onOpenConnections } = $props();

  const COMPUTE_PROVIDERS = [
    { id: 'kaggle', label: 'Kaggle' },
  ];

  let provider = $state(COMPUTE_PROVIDERS[0].id);
  let subTab = $state('run'); // 'run' | 'notebooks' | 'datasets'

  let kaggleConns = $state([]);
  let githubConns = $state([]);
  let loading = $state(true);

  // Source (GitHub)
  let selectedGhId = $state('');
  let ghRepos = $state([]);
  let ghReposLoading = $state(false);
  let ghBranches = $state([]);
  let ghBranchesLoading = $state(false);
  let ghNotebooks = $state([]);
  let ghNotebooksLoading = $state(false);
  let customRepoMode = $state(false);
  let customBranchMode = $state(false);
  let customPathMode = $state(false);
  let sourceRepo = $state('');
  let sourcePath = $state('');
  let gitBranch = $state('main');
  let revision = $state('');
  let resolvingSha = $state(false);

  // Parallel Targets (1..N Kaggle accounts)
  let targets = $state([
    { key: 1, connection_id: '', action: 'push', target: '', accelerator: 'gpu', customTarget: false },
  ]);
  let nextKey = 2;
  let submitBusy = $state(false);
  let notebooksByConn = $state({});

  // Input datasets attached to the run ('keep' leaves the notebook's own datasets untouched)
  let runDsMode = $state('keep'); // 'keep' | 'set'
  let runDatasets = $state([]);
  let runDsInput = $state('');
  let runDsCustom = $state(false);
  let runDsOptions = $state({ my: [], shared: [] });
  let runDsLoading = $state(false);
  let runDsConn = '';

  async function loadRunDatasetOptions() {
    const connId = targets[0]?.connection_id;
    if (!connId || runDsConn === connId || runDsLoading) return;
    runDsLoading = true;
    try {
      const fetchGroup = async (group) => {
        const res = await fetch(
          `/api/kaggle/connections/${encodeURIComponent(connId)}/datasets?group=${group}`,
          { headers: { Authorization: 'Bearer ' + token } }
        );
        const data = await res.json();
        if (!res.ok) throw new Error(data.error || 'Could not load datasets.');
        return (data.datasets || []).map((d) => ({ reference: d.reference, title: d.title || '' }));
      };
      const [my, shared] = await Promise.all([fetchGroup('my'), fetchGroup('shared')]);
      const mine = new Set(my.map((d) => d.reference));
      runDsOptions = { my, shared: shared.filter((d) => !mine.has(d.reference)) };
      runDsConn = connId;
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      runDsLoading = false;
    }
  }

  function pickRunDataset(value) {
    if (value === '__custom__') {
      runDsCustom = true;
      return;
    }
    if (!value) return;
    if (runDatasets.length >= 20) {
      notify('You can attach up to 20 datasets.', 'error');
      return;
    }
    if (!runDatasets.includes(value)) runDatasets = [...runDatasets, value];
  }

  function addRunDataset() {
    const ref = normalizeDatasetRef(runDsInput);
    if (!ref) return;
    if (!/^[a-z0-9_-]+\/[a-z0-9_-]+$/.test(ref)) {
      notify('Use owner/dataset-slug or a kaggle.com/datasets link.', 'error');
      return;
    }
    if (runDatasets.length >= 20) {
      notify('You can attach up to 20 datasets.', 'error');
      return;
    }
    if (!runDatasets.includes(ref)) runDatasets = [...runDatasets, ref];
    runDsInput = '';
  }

  function removeRunDataset(ref) {
    runDatasets = runDatasets.filter((d) => d !== ref);
  }

  // Notebook Discovery
  let browseConnId = $state('');
  let notebooks = $state([]);
  let nbLoading = $state(false);
  let nbPage = $state(1);
  let nbSearch = $state('');
  let nbGroup = $state('mine'); // 'mine' | 'shared'

  // Full-Page Notebook Workspace (lazy-loaded with CodeMirror 6)
  let activeNotebook = $state(null); // { key, mode: 'create' | 'edit', reference, initialTab, initialDataset }
  let notebookKeySeq = 1;
  let NotebookWorkspaceComponent = $state(null);
  let nbEditorLoading = $state(false);

  // Dataset Discovery & Full-Page Workspace
  let datasets = $state([]);
  let dsLoading = $state(false);
  let dsLoadedOnce = $state(false);
  let dsPage = $state(1);
  let dsSearch = $state('');
  let dsGroup = $state('my'); // 'my' | 'private' | 'shared' | 'public'
  let activeDataset = $state(null); // { key, reference, summary }
  let datasetKeySeq = 1;

  const browseConn = $derived(kaggleConns.find((c) => c.id === browseConnId) || null);
  const searchLooksLikeRef = $derived(
    /^[a-z0-9_-]+\/[a-z0-9_-]+$/i.test(normalizeRef(nbSearch))
  );
  const dsSearchLooksLikeRef = $derived(
    /^[a-z0-9_-]+\/[a-z0-9_-]+$/i.test(normalizeDatasetRef(dsSearch))
  );

  function normalizeRef(value) {
    const trimmed = value.trim();
    if (!trimmed) return '';
    const link = trimmed.match(/^https:\/\/(?:www\.)?kaggle\.com\/code\/([^/?#]+)\/([^/?#]+)\/?(?:[?#].*)?$/i);
    return (link ? `${link[1]}/${link[2]}` : trimmed).toLowerCase();
  }

  function normalizeDatasetRef(value) {
    const trimmed = value.trim();
    if (!trimmed) return '';
    const link = trimmed.match(/^https:\/\/(?:www\.)?kaggle\.com\/datasets\/([^/?#]+)\/([^/?#]+)\/?(?:[?#].*)?$/i);
    return (link ? `${link[1]}/${link[2]}` : trimmed).toLowerCase();
  }

  function formatBytes(bytes) {
    const n = Number(bytes);
    if (!Number.isFinite(n) || n <= 0) return '';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let i = 0;
    let val = n;
    while (val >= 1024 && i < units.length - 1) {
      val /= 1024;
      i++;
    }
    return `${val >= 10 || i === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[i]}`;
  }

  async function copyText(text, label = 'Copied') {
    try {
      await navigator.clipboard.writeText(text);
      notify(`${label}: ${text}`);
    } catch {
      notify('Could not copy to clipboard.', 'error');
    }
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
    ghReposLoading = true;
    try {
      const res = await fetch(`/api/github/connections/${encodeURIComponent(connId)}/repos`, {
        headers: { Authorization: 'Bearer ' + token },
      });
      const data = await res.json();
      if (res.ok) {
        ghRepos = data.repos || [];
        if (ghRepos.length > 0) {
          customRepoMode = false;
          const existing = ghRepos.find((r) => r.full_name === sourceRepo);
          const chosen = existing || ghRepos[0];
          sourceRepo = chosen.full_name;
          gitBranch = chosen.default_branch || 'main';
          await fetchRepoBranches(connId, sourceRepo, gitBranch);
        }
      }
    } catch {
      // Manual repo entry remains available
    } finally {
      ghReposLoading = false;
    }
  }

  async function fetchRepoBranches(connId = selectedGhId, repo = sourceRepo, preferredBranch = '') {
    if (!connId || !repo.trim()) {
      ghBranches = [];
      ghNotebooks = [];
      return;
    }
    ghBranchesLoading = true;
    try {
      const params = new URLSearchParams({ repo: repo.trim() });
      const res = await fetch(
        `/api/github/connections/${encodeURIComponent(connId)}/branches?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (res.ok) {
        ghBranches = data.branches || [];
        if (ghBranches.length > 0) {
          customBranchMode = false;
          const chosen =
            ghBranches.find((b) => b.name === preferredBranch) ||
            ghBranches.find((b) => b.name === gitBranch) ||
            ghBranches[0];
          gitBranch = chosen.name;
          if (chosen.sha) revision = chosen.sha;
          await fetchRepoNotebooks(connId, repo, chosen.sha || chosen.name);
        } else {
          await fetchRepoNotebooks(connId, repo, gitBranch || 'main');
        }
      }
    } catch {
      ghBranches = [];
    } finally {
      ghBranchesLoading = false;
    }
  }

  async function fetchRepoNotebooks(connId = selectedGhId, repo = sourceRepo, ref = revision || gitBranch) {
    if (!connId || !repo.trim() || !ref.trim()) {
      ghNotebooks = [];
      return;
    }
    ghNotebooksLoading = true;
    try {
      const params = new URLSearchParams({ repo: repo.trim(), ref: ref.trim() });
      const res = await fetch(
        `/api/github/connections/${encodeURIComponent(connId)}/notebooks?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (res.ok) {
        ghNotebooks = data.notebooks || [];
        if (ghNotebooks.length > 0) {
          customPathMode = false;
          if (!ghNotebooks.includes(sourcePath)) {
            sourcePath = ghNotebooks[0];
          }
        }
      }
    } catch {
      ghNotebooks = [];
    } finally {
      ghNotebooksLoading = false;
    }
  }

  async function resolveCommitSha(silent = false) {
    if (!selectedGhId || !sourceRepo.trim()) return '';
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
      if (!silent) {
        notify(`Pinned ${data.commit.repo}@${data.commit.sha.slice(0, 7)}`);
      }
      return data.commit.sha;
    } catch (e) {
      if (!silent) notify(e.message, 'error');
      return '';
    } finally {
      resolvingSha = false;
    }
  }

  async function ensureConnNotebooks(connId) {
    if (!connId || notebooksByConn[connId]) return;
    try {
      const params = new URLSearchParams({ page: '1', page_size: '50', group: 'mine' });
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(connId)}/notebooks?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (res.ok) {
        const list = data.notebooks || [];
        notebooksByConn = { ...notebooksByConn, [connId]: list };
      }
    } catch {
      // Manual target input remains available
    }
  }

  async function fetchNotebooks(connId = browseConnId, page = 1) {
    if (!connId) return;
    nbLoading = true;
    try {
      const params = new URLSearchParams({
        page: String(page),
        page_size: '20',
        group: nbGroup,
      });
      if (nbSearch.trim()) params.set('search', nbSearch.trim());
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(connId)}/notebooks?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok) throw new Error(data.error || 'Could not load notebooks.');
      notebooks = data.notebooks || [];
      nbPage = page;
      if (nbGroup === 'mine' && page === 1 && !nbSearch.trim()) {
        notebooksByConn = { ...notebooksByConn, [connId]: notebooks };
        // Pre-select first owned notebook on target[0] if still empty or trailing slash
        if (
          notebooks.length > 0 &&
          targets[0]?.connection_id === connId &&
          targets[0]?.action === 'push' &&
          (!targets[0].target || targets[0].target.endsWith('/'))
        ) {
          targets[0].target = notebooks[0].reference;
        }
      }
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      nbLoading = false;
    }
  }

  async function fetchDatasets(connId = browseConnId, page = 1) {
    if (!connId) return;
    dsLoading = true;
    try {
      const params = new URLSearchParams({
        page: String(page),
        group: dsGroup,
      });
      if (dsSearch.trim()) params.set('search', dsSearch.trim());
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(connId)}/datasets?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok) throw new Error(data.error || 'Could not load datasets.');
      datasets = data.datasets || [];
      dsPage = page;
      dsLoadedOnce = true;
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      dsLoading = false;
    }
  }

  function openDataset(reference) {
    const cleanRef = normalizeDatasetRef(reference);
    if (!browseConnId || !cleanRef) return;
    subTab = 'datasets';
    activeNotebook = null;
    const summary = datasets.find((d) => d.reference === cleanRef) || null;
    activeDataset = {
      key: datasetKeySeq++,
      reference: cleanRef,
      summary,
    };
  }

  function closeDatasetWorkspace() {
    activeDataset = null;
  }

  function switchSubTab(next) {
    subTab = next;
    if (next === 'datasets' && browseConnId && !dsLoadedOnce && !dsLoading) {
      fetchDatasets(browseConnId, 1);
    }
  }

  async function ensureNotebookWorkspace() {
    if (NotebookWorkspaceComponent) return true;
    nbEditorLoading = true;
    try {
      const mod = await import('./NotebookWorkspace.svelte');
      NotebookWorkspaceComponent = mod.default;
      return true;
    } catch (e) {
      notify(e?.message || 'Could not load notebook editor.', 'error');
      return false;
    } finally {
      nbEditorLoading = false;
    }
  }

  async function openNewNotebook(initialDatasetRef = '') {
    if (!browseConnId) return;
    const cleanDs = normalizeDatasetRef(initialDatasetRef);
    activeDataset = null;
    subTab = 'notebooks';
    activeNotebook = {
      key: notebookKeySeq++,
      mode: 'create',
      reference: '',
      initialTab: 'notebook',
      initialDataset: cleanDs,
    };
    await ensureNotebookWorkspace();
  }

  async function openNotebook(reference, initialTab = 'notebook') {
    const cleanRef = normalizeRef(reference);
    if (!browseConnId || !cleanRef) return;
    subTab = 'notebooks';
    activeNotebook = {
      key: notebookKeySeq++,
      mode: 'edit',
      reference: cleanRef,
      initialTab: initialTab === 'status' ? 'outputs' : 'notebook',
      initialDataset: '',
    };
    await ensureNotebookWorkspace();
  }

  function closeNotebookWorkspace() {
    activeNotebook = null;
  }

  function addParallelTarget() {
    if (targets.length >= 8) return;
    const nextConn = kaggleConns[targets.length % kaggleConns.length] || kaggleConns[0];
    const connId = nextConn?.id || '';
    if (connId) ensureConnNotebooks(connId);
    const cached = connId ? notebooksByConn[connId] : null;
    targets = [
      ...targets,
      {
        key: nextKey++,
        connection_id: connId,
        action: 'push',
        target:
          cached?.[0]?.reference ||
          nextConn?.notebook ||
          (nextConn?.kaggle_username ? `${nextConn.kaggle_username}/` : ''),
        accelerator: 'gpu',
        customTarget: false,
      },
    ];
  }

  function removeTarget(key) {
    if (targets.length <= 1) return;
    targets = targets.filter((t) => t.key !== key);
  }

  function useNotebookInRun(ref) {
    targets = targets.map((t, i) =>
      i === 0 ? { ...t, connection_id: browseConnId, target: ref, action: 'push', customTarget: false } : t
    );
    subTab = 'run';
  }

  async function launchRuns(e) {
    e.preventDefault();
    if (submitBusy) return;
    submitBusy = true;
    try {
      let resolvedRev = revision.trim();
      if (!/^[0-9a-f]{40}$/i.test(resolvedRev) && selectedGhId && sourceRepo.trim()) {
        const pinned = await resolveCommitSha(true);
        if (pinned) resolvedRev = pinned;
      }
      const cleanItems = targets.map((t) => ({
        connection_id: t.connection_id,
        action: t.action,
        target: normalizeRef(t.target),
        source_repo: sourceRepo.trim(),
        source_path: sourcePath.trim(),
        revision: resolvedRev,
        accelerator: t.accelerator,
        ...(runDsMode === 'set' ? { dataset_sources: runDatasets } : {}),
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

{#if activeNotebook}
  {#if NotebookWorkspaceComponent}
    {#key activeNotebook.key}
      <NotebookWorkspaceComponent
        {token}
        connId={browseConnId}
        conn={browseConn}
        mode={activeNotebook.mode}
        reference={activeNotebook.reference}
        initialTab={activeNotebook.initialTab}
        initialDataset={activeNotebook.initialDataset}
        knownDatasets={datasets}
        onBack={closeNotebookWorkspace}
        onSaved={(savedRef) => {
          fetchNotebooks(browseConnId, 1);
          if (activeNotebook && activeNotebook.mode === 'create' && savedRef) {
            activeNotebook = {
              ...activeNotebook,
              mode: 'edit',
              reference: savedRef,
            };
          }
        }}
        onUseInRun={(ref) => {
          closeNotebookWorkspace();
          useNotebookInRun(ref);
        }}
      />
    {/key}
  {:else}
    <PageCard label="Notebook workspace" className="compute-shell" headerClass="compute-bar">
      {#snippet header()}
        <span style="font-size:13.5px;font-weight:600">Loading notebook editor…</span>
      {/snippet}
      <div class="card-body">
        <p class="compute-muted">{nbEditorLoading ? 'Loading CodeMirror editor…' : 'Preparing workspace…'}</p>
      </div>
    </PageCard>
  {/if}
{:else if activeDataset}
  {#key activeDataset.key}
    <DatasetWorkspace
      {token}
      connId={browseConnId}
      reference={activeDataset.reference}
      initialSummary={activeDataset.summary}
      onBack={closeDatasetWorkspace}
      onNewNotebook={(dsRef) => openNewNotebook(dsRef)}
    />
  {/key}
{:else}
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
        onChange={switchSubTab}
        items={[
          { id: 'run', label: 'Run', icon: Layers },
          { id: 'notebooks', label: 'Notebooks', icon: BookOpen },
          { id: 'datasets', label: 'Datasets', icon: Database },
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
                <div class="compute-gh-picker">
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
                  <IconButton
                    label="Refresh GitHub repositories"
                    disabled={ghReposLoading || ghBranchesLoading}
                    onclick={() => fetchRepos(selectedGhId)}
                  >
                    <RefreshCw size={14} class={ghReposLoading ? 'spin' : ''} aria-hidden="true" />
                  </IconButton>
                </div>
              {/if}
            </div>

            <div class="field-grid-2">
              <label class="field">
                <span class="field-label">Repository</span>
                {#if githubConns.length > 0 && ghRepos.length > 0 && !customRepoMode}
                  <select
                    class="select"
                    value={sourceRepo}
                    onchange={(e) => {
                      const val = e.currentTarget.value;
                      if (val === '__custom__') {
                        customRepoMode = true;
                        ghBranches = [];
                        ghNotebooks = [];
                        return;
                      }
                      sourceRepo = val;
                      const found = ghRepos.find((r) => r.full_name === val);
                      gitBranch = found?.default_branch || 'main';
                      fetchRepoBranches(selectedGhId, val, gitBranch);
                    }}
                  >
                    {#each ghRepos as repo (repo.full_name)}
                      <option value={repo.full_name}>
                        {repo.full_name}{repo.private ? ' (private)' : ''}
                      </option>
                    {/each}
                    <option value="__custom__">Custom owner/repo…</option>
                  </select>
                {:else}
                  <div class="compute-inline-field">
                    <input
                      class="input mono"
                      type="text"
                      bind:value={sourceRepo}
                      placeholder="owner/repo"
                      required
                      onblur={() => {
                        if (selectedGhId && sourceRepo.includes('/')) {
                          fetchRepoBranches(selectedGhId, sourceRepo, gitBranch);
                        }
                      }}
                    />
                    {#if ghRepos.length > 0}
                      <button
                        type="button"
                        class="btn btn-sm"
                        onclick={() => {
                          customRepoMode = false;
                          sourceRepo = ghRepos[0].full_name;
                          fetchRepoBranches(selectedGhId, sourceRepo, ghRepos[0].default_branch);
                        }}
                      >
                        List
                      </button>
                    {/if}
                  </div>
                {/if}
              </label>

              <label class="field">
                <span class="field-label">
                  Branch{ghBranchesLoading ? ' (loading…)' : ''}
                </span>
                {#if githubConns.length > 0 && ghBranches.length > 0 && !customBranchMode}
                  <select
                    class="select mono"
                    value={gitBranch}
                    onchange={(e) => {
                      const val = e.currentTarget.value;
                      if (val === '__custom__') {
                        customBranchMode = true;
                        return;
                      }
                      gitBranch = val;
                      const found = ghBranches.find((b) => b.name === val);
                      if (found?.sha) revision = found.sha;
                      fetchRepoNotebooks(selectedGhId, sourceRepo, found?.sha || val);
                    }}
                  >
                    {#each ghBranches as br (br.name)}
                      <option value={br.name}>{br.name}</option>
                    {/each}
                    <option value="__custom__">Custom branch / tag…</option>
                  </select>
                {:else}
                  <div class="compute-inline-field">
                    <input
                      class="input mono"
                      type="text"
                      bind:value={gitBranch}
                      placeholder="main"
                      onblur={() => {
                        if (selectedGhId && sourceRepo.includes('/')) {
                          resolveCommitSha(true).then((sha) =>
                            fetchRepoNotebooks(selectedGhId, sourceRepo, sha || gitBranch)
                          );
                        }
                      }}
                    />
                    {#if ghBranches.length > 0}
                      <button
                        type="button"
                        class="btn btn-sm"
                        onclick={() => {
                          customBranchMode = false;
                          gitBranch = ghBranches[0].name;
                          if (ghBranches[0].sha) revision = ghBranches[0].sha;
                          fetchRepoNotebooks(selectedGhId, sourceRepo, revision || gitBranch);
                        }}
                      >
                        List
                      </button>
                    {/if}
                  </div>
                {/if}
              </label>
            </div>

            <div class="field-grid-2">
              <label class="field">
                <span class="field-label">
                  Notebook (.ipynb){ghNotebooksLoading ? ' (scanning…)' : ''}
                </span>
                {#if githubConns.length > 0 && ghNotebooks.length > 0 && !customPathMode}
                  <select
                    class="select mono"
                    value={sourcePath}
                    onchange={(e) => {
                      const val = e.currentTarget.value;
                      if (val === '__custom__') {
                        customPathMode = true;
                        return;
                      }
                      sourcePath = val;
                    }}
                  >
                    {#each ghNotebooks as nbPath (nbPath)}
                      <option value={nbPath}>{nbPath}</option>
                    {/each}
                    <option value="__custom__">Custom .ipynb path…</option>
                  </select>
                {:else}
                  <div class="compute-inline-field">
                    <input
                      class="input mono"
                      type="text"
                      bind:value={sourcePath}
                      placeholder={
                        githubConns.length > 0 && !ghNotebooksLoading && ghNotebooks.length === 0 && sourceRepo
                          ? 'No .ipynb found — type path (e.g. train.ipynb)'
                          : 'notebooks/train.ipynb'
                      }
                      required
                    />
                    {#if ghNotebooks.length > 0}
                      <button
                        type="button"
                        class="btn btn-sm"
                        onclick={() => {
                          customPathMode = false;
                          sourcePath = ghNotebooks[0];
                        }}
                      >
                        List
                      </button>
                    {/if}
                  </div>
                {/if}
              </label>

              <label class="field">
                <span class="field-label">Commit SHA</span>
                <div class="compute-inline-field">
                  <input
                    class="input mono"
                    type="text"
                    bind:value={revision}
                    placeholder="Auto-pinned from branch"
                    required
                  />
                  {#if githubConns.length > 0}
                    <IconButton
                      label="Refresh latest commit SHA"
                      disabled={resolvingSha || !sourceRepo.trim()}
                      onclick={() => resolveCommitSha(false)}
                    >
                      <RefreshCw size={14} class={resolvingSha ? 'spin' : ''} aria-hidden="true" />
                    </IconButton>
                  {/if}
                </div>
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
                {@const connNotebooks = notebooksByConn[item.connection_id] || []}
                {@const useTargetSelect =
                  item.action === 'push' && connNotebooks.length > 0 && !item.customTarget}
                <div class="compute-target-row">
                  <select
                    class="select"
                    bind:value={item.connection_id}
                    aria-label={`Kaggle account ${idx + 1}`}
                    onchange={async () => {
                      item.customTarget = false;
                      await ensureConnNotebooks(item.connection_id);
                      const list = notebooksByConn[item.connection_id] || [];
                      const conn = kaggleConns.find((c) => c.id === item.connection_id);
                      if (item.action === 'push' && list.length > 0) {
                        item.target = list[0].reference;
                      } else if (conn) {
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
                  <select
                    class="select"
                    bind:value={item.action}
                    aria-label="Action"
                    onchange={() => {
                      if (item.action === 'push') {
                        item.customTarget = false;
                        const list = notebooksByConn[item.connection_id] || [];
                        if (list.length > 0 && (!item.target || item.target.endsWith('/'))) {
                          item.target = list[0].reference;
                        }
                      } else {
                        const conn = kaggleConns.find((c) => c.id === item.connection_id);
                        if (conn?.kaggle_username && (!item.target || !item.target.includes('/'))) {
                          item.target = `${conn.kaggle_username}/`;
                        }
                      }
                    }}
                  >
                    <option value="push">Push</option>
                    <option value="create">Create private</option>
                  </select>
                  {#if useTargetSelect}
                    <select
                      class="select mono"
                      value={connNotebooks.some((n) => n.reference === item.target) ? item.target : connNotebooks[0].reference}
                      aria-label={`Target notebook ${idx + 1}`}
                      onchange={(e) => {
                        const val = e.currentTarget.value;
                        if (val === '__custom__') {
                          item.customTarget = true;
                          return;
                        }
                        item.target = val;
                      }}
                    >
                      {#each connNotebooks as nb (nb.reference)}
                        <option value={nb.reference}>
                          {nb.title ? `${nb.title} (${nb.reference})` : nb.reference}
                        </option>
                      {/each}
                      <option value="__custom__">Custom owner/slug…</option>
                    </select>
                  {:else}
                    <div class="compute-inline-field">
                      <input
                        class="input mono"
                        type="text"
                        bind:value={item.target}
                        placeholder="owner/notebook-slug"
                        required
                      />
                      {#if item.action === 'push' && connNotebooks.length > 0}
                        <button
                          type="button"
                          class="btn btn-sm"
                          onclick={() => {
                            item.customTarget = false;
                            item.target = connNotebooks[0].reference;
                          }}
                        >
                          List
                        </button>
                      {/if}
                    </div>
                  {/if}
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

          <div class="compute-datasets">
            <div class="compute-inline-field">
              <select class="select" bind:value={runDsMode} aria-label="Input datasets mode" onchange={() => runDsMode === 'set' && loadRunDatasetOptions()}>
                <option value="keep">Datasets: keep notebook's</option>
                <option value="set">Datasets: set for this run</option>
              </select>
              {#if runDsMode === 'set'}
                <select
                  class="select mono"
                  value=""
                  aria-label="Add input dataset"
                  disabled={runDsLoading}
                  onchange={(e) => {
                    pickRunDataset(e.currentTarget.value);
                    e.currentTarget.value = '';
                  }}
                >
                  <option value="">{runDsLoading ? 'Loading datasets…' : 'Add dataset…'}</option>
                  {#if runDsOptions.my.length}
                    <optgroup label="Mine">
                      {#each runDsOptions.my as ds (ds.reference)}
                        <option value={ds.reference} disabled={runDatasets.includes(ds.reference)}>{ds.title ? `${ds.title} (${ds.reference})` : ds.reference}</option>
                      {/each}
                    </optgroup>
                  {/if}
                  {#if runDsOptions.shared.length}
                    <optgroup label="Shared with me">
                      {#each runDsOptions.shared as ds (ds.reference)}
                        <option value={ds.reference} disabled={runDatasets.includes(ds.reference)}>{ds.title ? `${ds.title} (${ds.reference})` : ds.reference}</option>
                      {/each}
                    </optgroup>
                  {/if}
                  <option value="__custom__">Custom owner/slug…</option>
                </select>
                {#if runDsCustom}
                  <input
                    class="input mono"
                    type="text"
                    bind:value={runDsInput}
                    placeholder="owner/dataset-slug"
                    aria-label="Custom input dataset"
                    onkeydown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        addRunDataset();
                      }
                    }}
                  />
                  <button type="button" class="btn btn-sm" onclick={addRunDataset}>Add</button>
                {/if}
              {/if}
            </div>
            {#if runDsMode === 'set'}
              <div class="compute-ds-list">
                {#each runDatasets as ref (ref)}
                  <span class="compute-ds-chip mono">
                    {ref}
                    <button type="button" aria-label={`Remove ${ref}`} onclick={() => removeRunDataset(ref)}>
                      <X size={12} aria-hidden="true" />
                    </button>
                  </span>
                {:else}
                  <span class="compute-hint">No datasets: the run detaches all inputs.</span>
                {/each}
              </div>
              <span class="compute-hint">Every dataset must be shared with, or owned by, each selected Kaggle account.</span>
            {/if}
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
  {:else if subTab === 'notebooks'}
    <div class="card-body">
        <form
          class="compute-browser-tools"
          onsubmit={(e) => {
            e.preventDefault();
            fetchNotebooks(browseConnId, 1);
          }}
        >
          <div class="compute-filter-pair">
            <select
              class="select compute-account-select"
              bind:value={browseConnId}
              onchange={() => {
                dsLoadedOnce = false;
                fetchNotebooks(browseConnId, 1);
              }}
              aria-label="Browse account"
            >
              {#each kaggleConns as conn (conn.id)}
                <option value={conn.id}>
                  {conn.kaggle_username ? `@${conn.kaggle_username}` : conn.label}
                </option>
              {/each}
            </select>
            <select
              class="select compute-scope-select"
              bind:value={nbGroup}
              onchange={() => fetchNotebooks(browseConnId, 1)}
              aria-label="Notebook scope"
            >
              <option value="mine">Mine</option>
              <option value="shared">Shared</option>
            </select>
          </div>
          <div class="compute-search-row">
            <input
              class="input"
              type="search"
              bind:value={nbSearch}
              placeholder="Search notebooks or owner/slug…"
              aria-label="Search notebooks"
            />
            <IconButton
              label="Refresh notebooks"
              disabled={nbLoading}
              onclick={() => fetchNotebooks(browseConnId, 1)}
            >
              <RefreshCw size={15} class={nbLoading ? 'spin' : ''} aria-hidden="true" />
            </IconButton>
            <IconButton
              label="New notebook"
              variant="primary"
              disabled={nbLoading || !browseConnId}
              onclick={() => openNewNotebook()}
            >
              <Plus size={16} aria-hidden="true" />
            </IconButton>
          </div>
        </form>

        {#if searchLooksLikeRef}
          <div class="compute-quick-open">
            <span class="mono">{normalizeRef(nbSearch)}</span>
            <button
              type="button"
              class="btn btn-sm"
              onclick={() => openNotebook(nbSearch, 'editor')}
            >
              Open notebook
            </button>
          </div>
        {/if}

        {#if nbLoading}
          <p class="compute-muted">Loading notebooks…</p>
        {:else if notebooks.length === 0}
          <div class="compute-empty-nb">
            <p class="compute-muted">
              No {nbGroup === 'shared' ? 'shared' : 'owned'} notebooks found on page {nbPage}.
            </p>
            {#if nbGroup === 'mine'}
              <button type="button" class="btn btn-sm btn-primary" onclick={() => openNewNotebook()}>
                Create notebook
              </button>
            {/if}
          </div>
        {:else}
          <div class="compute-nb-list">
            {#each notebooks as nb (nb.reference)}
              <div class="compute-nb-row">
                <button
                  type="button"
                  class="compute-nb-open"
                  onclick={() => openNotebook(nb.reference, 'editor')}
                >
                  <div class="compute-nb-head">
                    <span class="compute-nb-title">{nb.title || nb.reference}</span>
                    {#if nb.is_private}
                      <span class="badge">Private</span>
                    {/if}
                  </div>
                  <span class="mono compute-nb-ref">{nb.reference}</span>
                </button>
                <RowMenu
                  label={`Actions for ${nb.title || nb.reference}`}
                  items={[
                    { label: 'Open & edit', onclick: () => openNotebook(nb.reference, 'editor') },
                    { label: 'Status & outputs', onclick: () => openNotebook(nb.reference, 'status') },
                    { label: 'Use in Run', onclick: () => useNotebookInRun(nb.reference) },
                    {
                      label: 'Open on Kaggle',
                      onclick: () =>
                        window.open(
                          `https://www.kaggle.com/code/${nb.reference}`,
                          '_blank',
                          'noopener,noreferrer'
                        ),
                    },
                  ]}
                />
              </div>
            {/each}
          </div>
          <div class="compute-pager">
            <button type="button" class="btn btn-sm" disabled={nbPage <= 1 || nbLoading} onclick={() => fetchNotebooks(browseConnId, nbPage - 1)}>Prev</button>
            <span>Page {nbPage}</span>
            <button type="button" class="btn btn-sm" disabled={notebooks.length < 20 || nbLoading} onclick={() => fetchNotebooks(browseConnId, nbPage + 1)}>Next</button>
          </div>
        {/if}
    </div>
  {:else}
    <div class="card-body">
        <form
          class="compute-browser-tools"
          onsubmit={(e) => {
            e.preventDefault();
            fetchDatasets(browseConnId, 1);
          }}
        >
          <div class="compute-filter-pair">
            <select
              class="select compute-account-select"
              bind:value={browseConnId}
              onchange={() => fetchDatasets(browseConnId, 1)}
              aria-label="Browse account"
            >
              {#each kaggleConns as conn (conn.id)}
                <option value={conn.id}>
                  {conn.kaggle_username ? `@${conn.kaggle_username}` : conn.label}
                </option>
              {/each}
            </select>
            <select
              class="select compute-scope-select"
              bind:value={dsGroup}
              onchange={() => fetchDatasets(browseConnId, 1)}
              aria-label="Dataset scope"
            >
              <option value="my">Mine</option>
              <option value="private">Private</option>
              <option value="shared">Shared</option>
              <option value="public">Public</option>
            </select>
          </div>
          <div class="compute-search-row">
            <input
              class="input"
              type="search"
              bind:value={dsSearch}
              placeholder="Search datasets or owner/slug…"
              aria-label="Search datasets"
            />
            <IconButton
              label="Refresh datasets"
              disabled={dsLoading}
              onclick={() => fetchDatasets(browseConnId, 1)}
            >
              <RefreshCw size={15} class={dsLoading ? 'spin' : ''} aria-hidden="true" />
            </IconButton>
          </div>
        </form>

        {#if dsSearchLooksLikeRef}
          <div class="compute-quick-open">
            <span class="mono">{normalizeDatasetRef(dsSearch)}</span>
            <button
              type="button"
              class="btn btn-sm"
              onclick={() => openDataset(dsSearch)}
            >
              Inspect dataset
            </button>
          </div>
        {/if}

        {#if dsLoading}
          <p class="compute-muted">Loading datasets…</p>
        {:else if datasets.length === 0}
          <p class="compute-muted">
            No {dsGroup === 'shared' ? 'shared' : dsGroup === 'private' ? 'private' : dsGroup === 'public' ? 'public' : 'owned'} datasets found on page {dsPage}.
          </p>
        {:else}
          <div class="compute-nb-list">
            {#each datasets as ds (ds.reference)}
              <div class="compute-nb-row">
                <button
                  type="button"
                  class="compute-nb-open"
                  onclick={() => openDataset(ds.reference)}
                >
                  <div class="compute-nb-head">
                    <span class="compute-nb-title">{ds.title || ds.reference}</span>
                    {#if ds.is_private}
                      <span class="badge">Private</span>
                    {/if}
                    {#if ds.version}
                      <span class="badge mono">v{ds.version}</span>
                    {/if}
                  </div>
                  <div class="compute-ds-meta">
                    <span class="mono compute-nb-ref">{ds.reference}</span>
                    {#if formatBytes(ds.total_bytes)}
                      <span class="compute-ds-size">· {formatBytes(ds.total_bytes)}</span>
                    {/if}
                  </div>
                </button>
                <RowMenu
                  label={`Actions for ${ds.title || ds.reference}`}
                  items={[
                    { label: 'View files', onclick: () => openDataset(ds.reference) },
                    {
                      label: 'Copy /kaggle/input path',
                      onclick: () => copyText(ds.input_path, 'Copied path'),
                    },
                    {
                      label: 'New notebook with dataset',
                      onclick: () => openNewNotebook(ds.reference),
                    },
                    {
                      label: 'Open on Kaggle',
                      onclick: () =>
                        window.open(ds.url, '_blank', 'noopener,noreferrer'),
                    },
                  ]}
                />
              </div>
            {/each}
          </div>
          <div class="compute-pager">
            <button type="button" class="btn btn-sm" disabled={dsPage <= 1 || dsLoading} onclick={() => fetchDatasets(browseConnId, dsPage - 1)}>Prev</button>
            <span>Page {dsPage}</span>
            <button type="button" class="btn btn-sm" disabled={datasets.length < 20 || dsLoading} onclick={() => fetchDatasets(browseConnId, dsPage + 1)}>Next</button>
          </div>
        {/if}
    </div>
  {/if}
</PageCard>
{/if}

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
    min-width: 286px;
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
  .compute-gh-picker {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
  }
  .compute-inline-field {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .compute-inline-field .input {
    flex: 1;
    min-width: 0;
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
  .compute-datasets {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 12px;
  }
  .compute-ds-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .compute-ds-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 2px 8px;
    border: 1px solid var(--border, rgba(127, 127, 127, 0.3));
    border-radius: var(--radius-sm, 6px);
    font-size: 12px;
  }
  .compute-ds-chip button {
    display: inline-flex;
    background: none;
    border: 0;
    padding: 0;
    color: inherit;
    cursor: pointer;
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
    align-items: center;
    gap: 8px;
    margin-bottom: 12px;
  }
  .compute-filter-pair {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }
  .compute-account-select {
    width: auto;
    max-width: 155px;
  }
  .compute-scope-select {
    width: auto;
    min-width: 96px;
  }
  .compute-search-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
    min-width: 0;
  }
  .compute-search-row .input { flex: 1; min-width: 0; }
  .compute-quick-open {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 12px;
    margin-bottom: 10px;
    border: 1px dashed var(--border);
    border-radius: 8px;
    font-size: 12.5px;
  }
  .compute-empty-nb {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    padding: 6px 0;
  }
  .compute-nb-list {
    display: grid;
    gap: 8px;
  }
  .compute-nb-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    padding: 8px 10px 8px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    min-width: 0;
    transition: border-color 0.14s ease, background-color 0.14s ease;
  }
  .compute-nb-row:hover {
    border-color: var(--border-strong, var(--border));
    background: var(--bg-subtle, transparent);
  }
  .compute-nb-open {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 2px;
    text-align: left;
    background: none;
    border: 0;
    padding: 2px 0;
    color: inherit;
    cursor: pointer;
    font: inherit;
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
  .compute-nb-head {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .compute-ds-meta {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .compute-ds-size {
    font-size: 12px;
    color: var(--text-muted);
    white-space: nowrap;
    flex-shrink: 0;
  }
  :global(.compute-shell), :global(.compute-shell .card-body) {
    min-width: 0;
    max-width: 100%;
  }
  :global(.compute-shell) :is(input, select) {
    min-width: 0;
    max-width: 100%;
  }
  :global(.spin) {
    animation: compute-spin 0.9s linear infinite;
  }
  @keyframes compute-spin {
    to { transform: rotate(360deg); }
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
    .compute-browser-tools {
      flex-direction: column;
      align-items: stretch;
    }
    .compute-filter-pair {
      display: grid;
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
      width: 100%;
    }
    .compute-account-select,
    .compute-scope-select {
      width: 100%;
      max-width: 100%;
      min-width: 0;
    }
    .compute-search-row {
      width: 100%;
    }
    .compute-target-row {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
      padding: 10px;
      border: 1px solid var(--border);
      border-radius: 8px;
    }
  }
</style>
