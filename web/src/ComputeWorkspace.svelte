<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import {
    BookOpen,
    Code2,
    Copy,
    Cpu,
    Database,
    ExternalLink,
    FileText,
    GitBranch,
    Layers,
    Play,
    Plus,
    RefreshCw,
    Settings,
    Trash2,
    X,
  } from '@lucide/svelte';
  import Dialog from './Dialog.svelte';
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

  // Notebook Discovery & Quick Editor
  let browseConnId = $state('');
  let notebooks = $state([]);
  let nbLoading = $state(false);
  let nbPage = $state(1);
  let nbSearch = $state('');
  let nbGroup = $state('mine'); // 'mine' | 'shared'

  // Dataset Discovery & Inspector
  let datasets = $state([]);
  let dsLoading = $state(false);
  let dsLoadedOnce = $state(false);
  let dsPage = $state(1);
  let dsSearch = $state('');
  let dsGroup = $state('my'); // 'my' | 'private' | 'shared' | 'public'
  let dsModalOpen = $state(false);
  let dsDetailLoading = $state(false);
  let dsDetail = $state(null);

  // Notebook Modal (Create / Open & Edit)
  let nbModalOpen = $state(false);
  let nbModalMode = $state('edit'); // 'create' | 'edit'
  let nbModalTab = $state('editor'); // 'editor' | 'status'
  let nbEditorView = $state('cells'); // 'cells' | 'raw'
  let nbDetailLoading = $state(false);
  let nbSaveBusy = $state(false);
  let nbRef = $state('');
  let nbTitle = $state('');
  let nbStatus = $state('');
  let nbFailure = $state('');
  let nbUrl = $state('');
  let nbFiles = $state([]);
  let nbAccel = $state('gpu');
  let nbInternet = $state(true);
  let nbDatasets = $state([]);
  let nbDatasetDraft = $state('');
  let nbRawSource = $state('');
  let nbCells = $state([]);
  let nbBaseJson = $state(null);
  let nextCellId = 1;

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

  async function openDataset(reference) {
    const cleanRef = normalizeDatasetRef(reference);
    if (!browseConnId || !cleanRef) return;
    const slug = cleanRef.split('/')[1] || cleanRef;
    dsDetail = {
      reference: cleanRef,
      title: slug,
      subtitle: '',
      input_path: `/kaggle/input/${slug}`,
      url: `https://www.kaggle.com/datasets/${cleanRef}`,
      files: [],
    };
    dsDetailLoading = true;
    dsModalOpen = true;
    try {
      const params = new URLSearchParams({ dataset: cleanRef });
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(browseConnId)}/datasets/detail?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok || !data.ok) throw new Error(data.error || 'Could not load dataset details.');
      dsDetail = data.dataset || dsDetail;
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      dsDetailLoading = false;
    }
  }

  function switchSubTab(next) {
    subTab = next;
    if (next === 'datasets' && browseConnId && !dsLoadedOnce && !dsLoading) {
      fetchDatasets(browseConnId, 1);
    }
  }

  function addDraftDataset(rawRef = nbDatasetDraft) {
    const clean = normalizeDatasetRef(rawRef);
    if (!clean || !/^[a-z0-9_-]+\/[a-z0-9_-]+$/i.test(clean)) {
      notify('Use owner/dataset-slug format to attach a dataset.', 'error');
      return;
    }
    if (!nbDatasets.includes(clean)) {
      nbDatasets = [...nbDatasets, clean];
    }
    nbDatasetDraft = '';
  }

  function removeDraftDataset(ref) {
    nbDatasets = nbDatasets.filter((d) => d !== ref);
  }

  function parseNotebookSource(source) {
    const raw = (source || '').trim();
    if (!raw) {
      return {
        base: null,
        cells: [{ id: nextCellId++, type: 'code', source: '' }],
        parsed: true,
      };
    }
    try {
      const parsed = JSON.parse(raw);
      if (parsed && Array.isArray(parsed.cells)) {
        const cells = parsed.cells.map((c) => ({
          id: nextCellId++,
          type: c.cell_type === 'markdown' ? 'markdown' : 'code',
          source: Array.isArray(c.source) ? c.source.join('') : String(c.source || ''),
        }));
        return {
          base: parsed,
          cells: cells.length > 0 ? cells : [{ id: nextCellId++, type: 'code', source: '' }],
          parsed: true,
        };
      }
    } catch {
      // Plain Python script or non-JSON source
    }
    return {
      base: null,
      cells: [{ id: nextCellId++, type: 'code', source: raw }],
      parsed: false,
    };
  }

  function serializeNotebookCells(cells, baseJson) {
    const toLines = (text) => {
      if (!text) return [];
      const parts = text.split('\n');
      return parts.map((line, idx) => (idx < parts.length - 1 ? line + '\n' : line));
    };
    const nb = baseJson
      ? { ...baseJson }
      : {
          nbformat: 4,
          nbformat_minor: 4,
          metadata: {
            kernelspec: { display_name: 'Python 3', language: 'python', name: 'python3' },
            language_info: { name: 'python' },
          },
        };
    nb.cells = cells.map((cell) =>
      cell.type === 'markdown'
        ? { cell_type: 'markdown', metadata: {}, source: toLines(cell.source) }
        : {
            cell_type: 'code',
            execution_count: null,
            metadata: {},
            outputs: [],
            source: toLines(cell.source),
          }
    );
    return JSON.stringify(nb, null, 2);
  }

  function switchNbEditorView(next) {
    if (next === nbEditorView) return;
    if (next === 'raw') {
      nbRawSource = serializeNotebookCells(nbCells, nbBaseJson);
    } else {
      const parsed = parseNotebookSource(nbRawSource);
      nbBaseJson = parsed.base;
      nbCells = parsed.cells;
    }
    nbEditorView = next;
  }

  function addCell(type = 'code') {
    nbCells = [...nbCells, { id: nextCellId++, type, source: '' }];
  }

  function removeCell(id) {
    if (nbCells.length <= 1) return;
    nbCells = nbCells.filter((c) => c.id !== id);
  }

  function openNewNotebook(initialDatasetRef = '') {
    if (!browseConnId) return;
    const cleanDs = normalizeDatasetRef(initialDatasetRef);
    const dsSlug = cleanDs ? cleanDs.split('/')[1] : '';
    nbModalMode = 'create';
    nbModalTab = 'editor';
    nbEditorView = 'cells';
    nbDetailLoading = false;
    nbRef = '';
    nbTitle = '';
    nbStatus = '';
    nbFailure = '';
    nbUrl = '';
    nbFiles = [];
    nbAccel = 'gpu';
    nbInternet = true;
    nbDatasets = cleanDs ? [cleanDs] : [];
    nbDatasetDraft = '';
    nbBaseJson = null;
    nbCells = [
      {
        id: nextCellId++,
        type: 'code',
        source: cleanDs
          ? `import os, torch\nprint("CUDA:", torch.cuda.is_available())\nprint("Dataset files:", os.listdir("/kaggle/input/${dsSlug}"))\n`
          : 'import torch\nprint("CUDA:", torch.cuda.is_available())\n',
      },
    ];
    nbRawSource = serializeNotebookCells(nbCells, null);
    dsModalOpen = false;
    nbModalOpen = true;
  }

  async function openNotebook(reference, initialTab = 'editor') {
    const cleanRef = normalizeRef(reference);
    if (!browseConnId || !cleanRef) return;
    nbModalMode = 'edit';
    nbModalTab = initialTab;
    nbDetailLoading = true;
    nbRef = cleanRef;
    nbTitle = cleanRef.split('/')[1] || cleanRef;
    nbStatus = '';
    nbFailure = '';
    nbUrl = `https://www.kaggle.com/code/${cleanRef}`;
    nbFiles = [];
    nbDatasets = [];
    nbDatasetDraft = '';
    nbModalOpen = true;
    try {
      const params = new URLSearchParams({ notebook: cleanRef });
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(browseConnId)}/notebooks/detail?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok || !data.ok) throw new Error(data.error || 'Could not load notebook details.');
      const nb = data.notebook || {};
      nbTitle = nb.title || nbTitle;
      nbStatus = nb.status || 'unknown';
      nbFailure = nb.failure_message || '';
      nbUrl = nb.url || nbUrl;
      nbFiles = nb.files || [];
      nbAccel = nb.accelerator || 'gpu';
      nbInternet = nb.enable_internet !== false;
      nbDatasets = Array.isArray(nb.dataset_data_sources) ? nb.dataset_data_sources : [];
      nbRawSource = nb.source || '';
      const parsed = parseNotebookSource(nbRawSource);
      nbBaseJson = parsed.base;
      nbCells = parsed.cells;
      nbEditorView = parsed.parsed ? 'cells' : 'raw';
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      nbDetailLoading = false;
    }
  }

  async function saveNotebookDirect(e) {
    e.preventDefault();
    if (nbSaveBusy || !browseConnId) return;
    const source =
      nbEditorView === 'cells'
        ? serializeNotebookCells(nbCells, nbBaseJson)
        : nbRawSource;
    if (!source.trim()) {
      notify('Add at least one cell or line of code before saving.', 'error');
      return;
    }
    nbSaveBusy = true;
    try {
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(browseConnId)}/notebooks/save`,
        {
          method: 'POST',
          headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
          body: JSON.stringify({
            action: nbModalMode === 'create' ? 'create' : 'push',
            target: normalizeRef(nbRef),
            title: nbTitle.trim(),
            source,
            accelerator: nbAccel,
            enable_internet: nbInternet,
            dataset_data_sources: nbDatasets,
          }),
        }
      );
      const data = await res.json();
      if (!res.ok || !data.ok) throw new Error(data.error || 'Could not save Kaggle notebook.');
      notify(
        data.version
          ? `Saved & queued ${data.reference} (${data.version}).`
          : `Saved & queued ${data.reference}.`
      );
      nbModalOpen = false;
      await fetchNotebooks(browseConnId, 1);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      nbSaveBusy = false;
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

<Dialog
  open={nbModalOpen}
  title={nbModalMode === 'create' ? 'New Kaggle notebook' : (nbTitle || nbRef || 'Kaggle notebook')}
  maxWidth="740px"
  closeOnBackdrop={false}
  onClose={() => { if (!nbSaveBusy) nbModalOpen = false; }}
>
  {#if nbDetailLoading}
    <p class="compute-muted" style="padding:12px 0">Loading notebook from Kaggle…</p>
  {:else}
    <form class="nb-modal-form modal-form" onsubmit={saveNotebookDirect}>
      {#if nbModalMode === 'edit'}
        <div class="nb-modal-top">
          <div class="nb-modal-meta">
            <span class="mono nb-ref-pill">{nbRef}</span>
            {#if nbStatus}
              <span class="badge">{nbStatus}</span>
            {/if}
            {#if nbUrl}
              <a class="nb-ext-link" href={nbUrl} target="_blank" rel="noreferrer">
                Kaggle <ExternalLink size={12} aria-hidden="true" />
              </a>
            {/if}
          </div>
          <SegmentedTabs
            ariaLabel="Notebook view"
            maxWidth="240px"
            value={nbModalTab}
            onChange={(next) => (nbModalTab = next)}
            items={[
              { id: 'editor', label: 'Editor' },
              { id: 'status', label: `Outputs${nbFiles.length ? ` (${nbFiles.length})` : ''}` },
            ]}
          />
        </div>
      {/if}

      {#if nbModalTab === 'status' && nbModalMode === 'edit'}
        <div class="nb-status-panel">
          <div class="nb-status-row">
            <span>Last session status</span>
            <strong class="badge">{nbStatus || 'unknown'}</strong>
          </div>
          {#if nbFailure}
            <pre class="nb-failure-box">{nbFailure}</pre>
          {/if}
          <div class="nb-files-head">
            <span>Output files ({nbFiles.length})</span>
            <IconButton
              label="Refresh status"
              disabled={nbDetailLoading}
              onclick={() => openNotebook(nbRef, 'status')}
            >
              <RefreshCw size={14} aria-hidden="true" />
            </IconButton>
          </div>
          {#if nbFiles.length === 0}
            <p class="compute-muted">No output files recorded for this notebook session.</p>
          {:else}
            <ul class="nb-files-list">
              {#each nbFiles as file (file.fileName)}
                <li class="mono">{file.fileName}</li>
              {/each}
            </ul>
          {/if}
          <div class="dialog-actions">
            <button type="button" class="btn btn-sm" onclick={() => useNotebookInRun(nbRef)}>
              Use in Run
            </button>
            <button type="button" class="btn btn-sm" onclick={() => (nbModalOpen = false)}>
              Close
            </button>
          </div>
        </div>
      {:else}
        <div class="field-grid-2">
          {#if nbModalMode === 'create'}
            <label class="field">
              <span class="field-label">
                Slug {browseConn?.kaggle_username ? `(@${browseConn.kaggle_username}/…)` : '(owner/slug)'}
              </span>
              <input
                class="input mono"
                type="text"
                bind:value={nbRef}
                placeholder={browseConn?.kaggle_username ? 'my-experiment' : 'owner/my-experiment'}
                required
              />
            </label>
          {/if}
          <label class="field" style={nbModalMode === 'edit' ? 'grid-column: 1 / -1' : ''}>
            <span class="field-label">Title</span>
            <input
              class="input"
              type="text"
              bind:value={nbTitle}
              placeholder="Experiment title"
              maxlength="120"
            />
          </label>
        </div>

        <div class="nb-editor-toolbar">
          <SegmentedTabs
            ariaLabel="Editor format"
            maxWidth="180px"
            value={nbEditorView}
            onChange={switchNbEditorView}
            items={[
              { id: 'cells', label: 'Cells', icon: Code2 },
              { id: 'raw', label: 'Raw', icon: FileText },
            ]}
          />
          {#if nbEditorView === 'cells'}
            <div class="nb-cell-add-group">
              <button type="button" class="btn btn-sm" onclick={() => addCell('code')}>+ Code</button>
              <button type="button" class="btn btn-sm" onclick={() => addCell('markdown')}>+ Text</button>
            </div>
          {/if}
        </div>

        {#if nbEditorView === 'cells'}
          <div class="nb-cells-list">
            {#each nbCells as cell, idx (cell.id)}
              <div class="nb-cell-card">
                <div class="nb-cell-head">
                  <span class="badge mono">{cell.type === 'markdown' ? 'MD' : `In [${idx + 1}]`}</span>
                  <div class="nb-cell-controls">
                    <button
                      type="button"
                      class="btn btn-sm"
                      onclick={() => (cell.type = cell.type === 'code' ? 'markdown' : 'code')}
                    >
                      {cell.type === 'code' ? 'Code' : 'Markdown'}
                    </button>
                    {#if nbCells.length > 1}
                      <button
                        type="button"
                        class="icon-btn danger"
                        aria-label="Delete cell"
                        title="Delete cell"
                        onclick={() => removeCell(cell.id)}
                      >
                        <Trash2 size={13} aria-hidden="true" />
                      </button>
                    {/if}
                  </div>
                </div>
                <textarea
                  class="nb-cell-input mono"
                  bind:value={cell.source}
                  rows={Math.min(12, Math.max(3, (cell.source.match(/\n/g)?.length ?? 0) + 2))}
                  placeholder={cell.type === 'markdown' ? '# Notes…' : '# Python code…'}
                  spellcheck="false"
                ></textarea>
              </div>
            {/each}
          </div>
        {:else}
          <textarea
            class="nb-raw-input mono"
            bind:value={nbRawSource}
            rows="14"
            placeholder="Paste .ipynb JSON or plain Python code…"
            spellcheck="false"
          ></textarea>
        {/if}

        <div class="nb-datasets-box">
          <span class="field-label">Attached datasets ({nbDatasets.length})</span>
          {#if nbDatasets.length > 0}
            <div class="nb-dataset-chips">
              {#each nbDatasets as dsRef (dsRef)}
                <span class="nb-ds-chip mono">
                  {dsRef}
                  <button
                    type="button"
                    class="nb-ds-remove"
                    aria-label={`Detach ${dsRef}`}
                    onclick={() => removeDraftDataset(dsRef)}
                  >
                    <X size={12} aria-hidden="true" />
                  </button>
                </span>
              {/each}
            </div>
          {/if}
          <div class="nb-ds-add-row">
            <input
              class="input mono"
              type="text"
              list="kaggle-known-datasets"
              bind:value={nbDatasetDraft}
              placeholder="Attach dataset (owner/slug)"
              onkeydown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  addDraftDataset();
                }
              }}
            />
            <datalist id="kaggle-known-datasets">
              {#each datasets as ds (ds.reference)}
                <option value={ds.reference}>{ds.title}</option>
              {/each}
            </datalist>
            <button
              type="button"
              class="btn btn-sm"
              disabled={!nbDatasetDraft.trim()}
              onclick={() => addDraftDataset()}
            >
              Attach
            </button>
          </div>
        </div>

        <div class="nb-runtime-row">
          <label class="field nb-accel-field">
            <span class="field-label">Accelerator</span>
            <select class="select" bind:value={nbAccel}>
              <option value="cpu">CPU</option>
              <option value="gpu">GPU</option>
              <option value="tpu">TPU</option>
            </select>
          </label>
          <label class="nb-internet-toggle">
            <input type="checkbox" bind:checked={nbInternet} />
            <span>Internet access (pip install / HuggingFace)</span>
          </label>
        </div>

        <div class="dialog-actions">
          {#if nbModalMode === 'edit'}
            <button
              type="button"
              class="btn btn-sm"
              style="margin-right:auto"
              onclick={() => {
                nbModalOpen = false;
                useNotebookInRun(nbRef);
              }}
            >
              Use in Run
            </button>
          {/if}
          <button type="button" class="btn btn-sm" disabled={nbSaveBusy} onclick={() => (nbModalOpen = false)}>
            Cancel
          </button>
          <button type="submit" class="btn btn-sm btn-primary" disabled={nbSaveBusy}>
            {nbSaveBusy ? 'Saving…' : nbModalMode === 'create' ? 'Create & Run' : 'Save & Run'}
          </button>
        </div>
      {/if}
    </form>
  {/if}
</Dialog>

<Dialog
  open={dsModalOpen}
  title={dsDetail?.title || dsDetail?.reference || 'Kaggle dataset'}
  maxWidth="620px"
  onClose={() => (dsModalOpen = false)}
>
  {#if dsDetail}
    <div class="ds-detail">
      <div class="nb-modal-meta">
        <span class="mono nb-ref-pill">{dsDetail.reference}</span>
        {#if dsDetail.is_private}
          <span class="badge">Private</span>
        {:else if dsDetail.is_private === false}
          <span class="badge">Public</span>
        {/if}
        {#if dsDetail.version}
          <span class="badge mono">v{dsDetail.version}</span>
        {/if}
        {#if formatBytes(dsDetail.total_bytes)}
          <span class="badge">{formatBytes(dsDetail.total_bytes)}</span>
        {/if}
        {#if dsDetail.url}
          <a class="nb-ext-link" href={dsDetail.url} target="_blank" rel="noreferrer">
            Kaggle <ExternalLink size={12} aria-hidden="true" />
          </a>
        {/if}
      </div>

      {#if dsDetail.subtitle}
        <p class="compute-muted">{dsDetail.subtitle}</p>
      {/if}

      <div class="ds-path-row">
        <span class="field-label" style="margin:0">Notebook input path</span>
        <div class="ds-path-box">
          <code class="mono">{dsDetail.input_path}</code>
          <IconButton
            label="Copy input path"
            onclick={() => copyText(dsDetail.input_path, 'Copied path')}
          >
            <Copy size={14} aria-hidden="true" />
          </IconButton>
        </div>
      </div>

      <div class="nb-files-head">
        <span>Files ({dsDetail.files?.length || 0})</span>
        <IconButton
          label="Refresh dataset"
          disabled={dsDetailLoading}
          onclick={() => openDataset(dsDetail.reference)}
        >
          <RefreshCw size={14} class={dsDetailLoading ? 'spin' : ''} aria-hidden="true" />
        </IconButton>
      </div>

      {#if dsDetailLoading}
        <p class="compute-muted">Loading dataset files…</p>
      {:else if !dsDetail.files || dsDetail.files.length === 0}
        <p class="compute-muted">No files listed for this dataset.</p>
      {:else}
        <ul class="nb-files-list">
          {#each dsDetail.files as file (file.name)}
            <li class="ds-file-row">
              <span class="mono ds-file-name">{file.name}</span>
              {#if formatBytes(file.total_bytes)}
                <span class="compute-ds-size">{formatBytes(file.total_bytes)}</span>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}

      <div class="dialog-actions">
        <button
          type="button"
          class="btn btn-sm btn-primary"
          style="margin-right:auto"
          onclick={() => openNewNotebook(dsDetail.reference)}
        >
          New notebook with dataset
        </button>
        <button type="button" class="btn btn-sm" onclick={() => (dsModalOpen = false)}>
          Close
        </button>
      </div>
    </div>
  {/if}
</Dialog>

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
  .nb-modal-form {
    display: grid;
    gap: 12px;
  }
  .nb-modal-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    padding-bottom: 10px;
    border-bottom: 1px solid var(--border);
  }
  .nb-modal-meta {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    min-width: 0;
  }
  .nb-ref-pill {
    font-size: 12px;
    color: var(--text-secondary);
  }
  .nb-ext-link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    color: var(--emerald);
    text-decoration: none;
  }
  .nb-ext-link:hover { text-decoration: underline; }
  .nb-editor-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }
  .nb-cell-add-group {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .nb-cells-list {
    display: grid;
    gap: 10px;
    max-height: 46vh;
    overflow-y: auto;
    padding-right: 2px;
  }
  .nb-cell-card {
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg-subtle, transparent);
  }
  .nb-cell-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--border);
  }
  .nb-cell-controls {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .nb-cell-input, .nb-raw-input {
    width: 100%;
    box-sizing: border-box;
    padding: 10px;
    border: 0;
    background: var(--bg-card, transparent);
    color: inherit;
    font-size: 12.5px;
    line-height: 1.48;
    resize: vertical;
  }
  .nb-raw-input {
    border: 1px solid var(--border);
    border-radius: 8px;
    max-height: 48vh;
  }
  .nb-cell-input:focus, .nb-raw-input:focus {
    outline: none;
  }
  .nb-runtime-row {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    padding-top: 4px;
  }
  .nb-accel-field {
    min-width: 130px;
    margin: 0;
  }
  .nb-internet-toggle {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--text-secondary);
    height: var(--control-h, 36px);
    cursor: pointer;
  }
  .nb-status-panel {
    display: grid;
    gap: 12px;
  }
  .nb-status-row, .nb-files-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 13px;
  }
  .nb-failure-box {
    margin: 0;
    padding: 10px;
    border-radius: 8px;
    border: 1px solid var(--danger, #ef4444);
    font-size: 12px;
    white-space: pre-wrap;
    word-break: break-word;
  }
  .nb-files-list {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 6px;
    max-height: 36vh;
    overflow-y: auto;
  }
  .nb-files-list li {
    padding: 7px 10px;
    border: 1px solid var(--border);
    border-radius: 6px;
    font-size: 12px;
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
  .nb-datasets-box {
    display: grid;
    gap: 8px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle, transparent);
  }
  .nb-dataset-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .nb-ds-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    border: 1px solid var(--border);
    border-radius: 999px;
    font-size: 11.5px;
    background: var(--bg-card, transparent);
  }
  .nb-ds-remove {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-muted);
    cursor: pointer;
  }
  .nb-ds-remove:hover { color: var(--danger, #ef4444); }
  .nb-ds-add-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .nb-ds-add-row .input { flex: 1; min-width: 0; }
  .ds-detail {
    display: grid;
    gap: 12px;
  }
  .ds-path-row {
    display: grid;
    gap: 6px;
  }
  .ds-path-box {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 8px 6px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle, transparent);
    font-size: 12.5px;
    min-width: 0;
  }
  .ds-path-box code {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ds-file-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .ds-file-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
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
