<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import {
    ArrowLeft,
    ChevronDown,
    ChevronUp,
    Code2,
    Copy,
    Database,
    Download,
    ExternalLink,
    Eye,
    FileText,
    Pencil,
    Play,
    Plus,
    RefreshCw,
    SlidersHorizontal,
    Terminal,
    Trash2,
    X,
  } from '@lucide/svelte';
  import PageCard from './ui/PageCard.svelte';
  import SegmentedTabs from './ui/SegmentedTabs.svelte';
  import IconButton from './ui/IconButton.svelte';
  import RowMenu from './ui/RowMenu.svelte';
  import Dialog from './Dialog.svelte';
  import CodeMirrorEditor from './ui/CodeMirrorEditor.svelte';

  let {
    token,
    connId,
    conn = null,
    mode = 'edit', // 'create' | 'edit'
    reference = '',
    initialTab = 'notebook', // 'notebook' | 'config' | 'outputs'
    initialDataset = '',
    knownDatasets = [],
    onBack,
    onSaved,
    onUseInRun,
  } = $props();

  let activeTab = $state('notebook');
  let editorView = $state('cells'); // 'cells' | 'raw'
  let loading = $state(false);
  let saving = $state(false);
  let statusRefreshing = $state(false);
  let dirty = $state(false);
  let discardDialogOpen = $state(false);

  let nbRef = $state('');
  let nbTitle = $state('');
  let nbStatus = $state('');
  let nbFailure = $state('');
  let nbUrl = $state('');
  let nbFiles = $state([]);
  let nbLog = $state('');
  let nbAccel = $state('gpu');
  let nbInternet = $state(true);
  let nbDatasets = $state([]);
  let nbDatasetDraft = $state('');
  let nbRawSource = $state('');
  let nbCells = $state([]);
  let nbBaseJson = $state(null);
  let nextCellId = 1;

  const isCreate = $derived(mode === 'create');
  const displayTitle = $derived(
    isCreate ? (nbTitle.trim() || 'New Kaggle notebook') : (nbTitle.trim() || nbRef || 'Kaggle notebook')
  );
  const isActiveRun = $derived.by(() => {
    const s = (nbStatus || '').toUpperCase();
    return s === 'QUEUED' || s === 'RUNNING' || s === 'CANCEL_REQUESTED';
  });
  const statusTone = $derived.by(() => {
    const s = (nbStatus || '').toUpperCase();
    if (s === 'COMPLETE') return 'ok';
    if (s === 'ERROR' || s === 'FAILED') return 'err';
    if (s === 'RUNNING' || s === 'QUEUED' || s === 'CANCEL_REQUESTED') return 'warn';
    return '';
  });

  function normalizeRef(value) {
    const trimmed = String(value || '').trim();
    if (!trimmed) return '';
    const link = trimmed.match(/^https:\/\/(?:www\.)?kaggle\.com\/code\/([^/?#]+)\/([^/?#]+)\/?(?:[?#].*)?$/i);
    return (link ? `${link[1]}/${link[2]}` : trimmed).toLowerCase();
  }

  function normalizeDatasetRef(value) {
    const trimmed = String(value || '').trim();
    if (!trimmed) return '';
    const link = trimmed.match(/^https:\/\/(?:www\.)?kaggle\.com\/datasets\/([^/?#]+)\/([^/?#]+)\/?(?:[?#].*)?$/i);
    return (link ? `${link[1]}/${link[2]}` : trimmed).toLowerCase();
  }

  function stripAnsi(text) {
    return String(text || '').replace(/\x1b\[[0-9;]*[a-zA-Z]/g, '');
  }

  function escapeHtml(text) {
    return String(text || '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function renderInlineMarkdown(escaped) {
    return escaped
      .replace(/`([^`]+)`/g, '<code>$1</code>')
      .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
      .replace(/\*([^*]+)\*/g, '<em>$1</em>')
      .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noreferrer">$1</a>');
  }

  function renderMarkdown(source) {
    const lines = String(source || '').replace(/\r\n/g, '\n').split('\n');
    const out = [];
    let inCode = false;
    let codeBuf = [];
    let inList = false;

    const closeList = () => {
      if (inList) {
        out.push('</ul>');
        inList = false;
      }
    };

    for (const rawLine of lines) {
      if (rawLine.trim().startsWith('```')) {
        closeList();
        if (inCode) {
          out.push(`<pre class="md-pre"><code>${escapeHtml(codeBuf.join('\n'))}</code></pre>`);
          codeBuf = [];
          inCode = false;
        } else {
          inCode = true;
        }
        continue;
      }
      if (inCode) {
        codeBuf.push(rawLine);
        continue;
      }
      const trimmed = rawLine.trim();
      if (!trimmed) {
        closeList();
        continue;
      }
      const h = trimmed.match(/^(#{1,4})\s+(.+)$/);
      if (h) {
        closeList();
        const lvl = h[1].length;
        out.push(`<h${lvl}>${renderInlineMarkdown(escapeHtml(h[2]))}</h${lvl}>`);
        continue;
      }
      const li = trimmed.match(/^[-*]\s+(.+)$/);
      if (li) {
        if (!inList) {
          out.push('<ul>');
          inList = true;
        }
        out.push(`<li>${renderInlineMarkdown(escapeHtml(li[1]))}</li>`);
        continue;
      }
      closeList();
      out.push(`<p>${renderInlineMarkdown(escapeHtml(trimmed))}</p>`);
    }
    if (inCode) {
      out.push(`<pre class="md-pre"><code>${escapeHtml(codeBuf.join('\n'))}</code></pre>`);
    }
    closeList();
    return out.join('') || '<p class="md-empty">Empty markdown cell</p>';
  }

  function parseCellOutputs(rawOutputs) {
    if (!Array.isArray(rawOutputs)) return [];
    const parsed = [];
    for (const item of rawOutputs) {
      if (!item || typeof item !== 'object') continue;
      if (item.output_type === 'stream') {
        const text = Array.isArray(item.text) ? item.text.join('') : String(item.text || '');
        if (text) parsed.push({ kind: 'stream', name: item.name || 'stdout', text: stripAnsi(text) });
      } else if (item.output_type === 'error') {
        const tb = Array.isArray(item.traceback) ? item.traceback.join('\n') : '';
        const head = `${item.ename || 'Error'}: ${item.evalue || ''}`.trim();
        parsed.push({ kind: 'error', text: stripAnsi(tb || head) });
      } else if (item.output_type === 'execute_result' || item.output_type === 'display_data') {
        const data = item.data || {};
        if (data['image/png']) {
          const b64 = Array.isArray(data['image/png']) ? data['image/png'].join('') : String(data['image/png']);
          parsed.push({ kind: 'image', mime: 'image/png', data: b64.replace(/\s+/g, '') });
        } else if (data['image/jpeg']) {
          const b64 = Array.isArray(data['image/jpeg']) ? data['image/jpeg'].join('') : String(data['image/jpeg']);
          parsed.push({ kind: 'image', mime: 'image/jpeg', data: b64.replace(/\s+/g, '') });
        } else if (data['text/plain']) {
          const text = Array.isArray(data['text/plain']) ? data['text/plain'].join('') : String(data['text/plain']);
          if (text) parsed.push({ kind: 'text', text: stripAnsi(text) });
        }
      }
    }
    return parsed;
  }

  function parseNotebookSource(source) {
    const raw = (source || '').trim();
    if (!raw) {
      return {
        base: null,
        cells: [{ id: nextCellId++, type: 'code', source: '', preview: false, rawOutputs: [] }],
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
          preview: false,
          rawOutputs: Array.isArray(c.outputs) ? c.outputs : [],
        }));
        return {
          base: parsed,
          cells:
            cells.length > 0
              ? cells
              : [{ id: nextCellId++, type: 'code', source: '', preview: false, rawOutputs: [] }],
          parsed: true,
        };
      }
    } catch {
      // Plain Python script or non-JSON source
    }
    return {
      base: null,
      cells: [{ id: nextCellId++, type: 'code', source: raw, preview: false, rawOutputs: [] }],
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

  function initCreateState() {
    const cleanDs = normalizeDatasetRef(initialDataset);
    const dsSlug = cleanDs ? cleanDs.split('/')[1] : '';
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
        preview: false,
        rawOutputs: [],
        source: cleanDs
          ? `import os, torch\nprint("CUDA:", torch.cuda.is_available())\nprint("Dataset files:", os.listdir("/kaggle/input/${dsSlug}"))\n`
          : 'import torch\nprint("CUDA:", torch.cuda.is_available())\n',
      },
    ];
    nbRawSource = serializeNotebookCells(nbCells, null);
    editorView = 'cells';
    dirty = false;
  }

  async function loadNotebook() {
    const cleanRef = normalizeRef(reference);
    if (!connId || !cleanRef) return;
    loading = true;
    nbRef = cleanRef;
    nbTitle = cleanRef.split('/')[1] || cleanRef;
    nbUrl = `https://www.kaggle.com/code/${cleanRef}`;
    try {
      const params = new URLSearchParams({ notebook: cleanRef });
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(connId)}/notebooks/detail?${params}`,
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
      nbLog = nb.log || '';
      nbAccel = nb.accelerator || 'gpu';
      nbInternet = nb.enable_internet !== false;
      nbDatasets = Array.isArray(nb.dataset_data_sources) ? nb.dataset_data_sources : [];
      nbRawSource = nb.source || '';
      const parsed = parseNotebookSource(nbRawSource);
      nbBaseJson = parsed.base;
      nbCells = parsed.cells;
      editorView = parsed.parsed ? 'cells' : 'raw';
      dirty = false;
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      loading = false;
    }
  }

  async function pollSessionStatus(manual = false) {
    const cleanRef = normalizeRef(nbRef || reference);
    if (!connId || !cleanRef || statusRefreshing) return;
    const prevStatus = (nbStatus || '').toUpperCase();
    statusRefreshing = true;
    try {
      const params = new URLSearchParams({ notebook: cleanRef });
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(connId)}/notebooks/status?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok || !data.ok) {
        if (manual) throw new Error(data.error || 'Could not refresh notebook status.');
        return;
      }
      const sess = data.session || {};
      const nextStatus = sess.status || nbStatus || 'unknown';
      nbStatus = nextStatus;
      nbFailure = sess.failure_message || '';
      if (sess.url) nbUrl = sess.url;
      if (Array.isArray(sess.files)) nbFiles = sess.files;
      if (typeof sess.log === 'string') nbLog = sess.log;

      const wasActive = prevStatus === 'QUEUED' || prevStatus === 'RUNNING' || prevStatus === 'CANCEL_REQUESTED';
      const upper = nextStatus.toUpperCase();
      if (wasActive && upper === 'COMPLETE') {
        notify(`Notebook ${cleanRef} completed on Kaggle.`);
      } else if (wasActive && (upper === 'ERROR' || upper === 'FAILED')) {
        notify(`Notebook ${cleanRef} failed on Kaggle.`, 'error');
      }
    } catch (e) {
      if (manual) notify(e.message, 'error');
    } finally {
      statusRefreshing = false;
    }
  }

  function switchEditorView(next) {
    if (next === editorView) return;
    if (next === 'raw') {
      nbRawSource = serializeNotebookCells(nbCells, nbBaseJson);
    } else {
      const parsed = parseNotebookSource(nbRawSource);
      nbBaseJson = parsed.base;
      nbCells = parsed.cells;
    }
    editorView = next;
  }

  function insertCell(type = 'code', afterIndex = nbCells.length - 1) {
    const next = {
      id: nextCellId++,
      type,
      source: '',
      preview: false,
      rawOutputs: [],
    };
    const copy = [...nbCells];
    copy.splice(afterIndex + 1, 0, next);
    nbCells = copy;
    dirty = true;
  }

  function duplicateCell(idx) {
    const orig = nbCells[idx];
    if (!orig) return;
    const copy = [...nbCells];
    copy.splice(idx + 1, 0, {
      id: nextCellId++,
      type: orig.type,
      source: orig.source,
      preview: false,
      rawOutputs: [],
    });
    nbCells = copy;
    dirty = true;
  }

  function moveCell(idx, delta) {
    const target = idx + delta;
    if (target < 0 || target >= nbCells.length) return;
    const copy = [...nbCells];
    const [moved] = copy.splice(idx, 1);
    copy.splice(target, 0, moved);
    nbCells = copy;
    dirty = true;
  }

  function removeCell(id) {
    if (nbCells.length <= 1) return;
    nbCells = nbCells.filter((c) => c.id !== id);
    dirty = true;
  }

  function addDraftDataset(rawRef = nbDatasetDraft) {
    const clean = normalizeDatasetRef(rawRef);
    if (!clean || !/^[a-z0-9_-]+\/[a-z0-9_-]+$/i.test(clean)) {
      notify('Use owner/dataset-slug format to attach a dataset.', 'error');
      return;
    }
    if (!nbDatasets.includes(clean)) {
      nbDatasets = [...nbDatasets, clean];
      dirty = true;
    }
    nbDatasetDraft = '';
  }

  function removeDraftDataset(ref) {
    nbDatasets = nbDatasets.filter((d) => d !== ref);
    dirty = true;
  }

  async function copyText(text, label = 'Copied') {
    try {
      await navigator.clipboard.writeText(text);
      notify(`${label}: ${text}`);
    } catch {
      notify('Could not copy to clipboard.', 'error');
    }
  }

  function formatRawJson() {
    try {
      const parsed = JSON.parse(nbRawSource);
      nbRawSource = JSON.stringify(parsed, null, 2);
      dirty = true;
      notify('Formatted notebook JSON.');
    } catch {
      notify('Raw source is not valid JSON.', 'error');
    }
  }

  function downloadIpynb() {
    const content =
      editorView === 'cells'
        ? serializeNotebookCells(nbCells, nbBaseJson)
        : nbRawSource;
    const slug = (nbRef.split('/')[1] || nbTitle || 'notebook')
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, '-');
    const blob = new Blob([content], { type: 'application/x-ipynb+json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `${slug || 'notebook'}.ipynb`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  }

  async function saveNotebook(e) {
    e?.preventDefault?.();
    if (saving || !connId) return;
    const cleanTarget = normalizeRef(nbRef);
    if (!cleanTarget) {
      activeTab = 'notebook';
      notify('Provide a notebook slug (e.g. my-experiment) before saving.', 'error');
      return;
    }
    const source =
      editorView === 'cells'
        ? serializeNotebookCells(nbCells, nbBaseJson)
        : nbRawSource;
    if (!source.trim()) {
      notify('Add at least one cell or line of code before saving.', 'error');
      return;
    }
    saving = true;
    try {
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(connId)}/notebooks/save`,
        {
          method: 'POST',
          headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
          body: JSON.stringify({
            action: isCreate ? 'create' : 'push',
            target: cleanTarget,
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
      dirty = false;
      nbStatus = 'QUEUED';
      nbFailure = '';
      if (data.reference) nbRef = data.reference;
      if (data.url) nbUrl = data.url;
      notify(
        data.version
          ? `Saved & queued ${data.reference} (${data.version}).`
          : `Saved & queued ${data.reference}.`
      );
      onSaved?.(data.reference);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      saving = false;
    }
  }

  $effect(() => {
    if (isCreate || !nbRef || !isActiveRun) return;
    const timer = setInterval(() => {
      pollSessionStatus(false);
    }, 5000);
    return () => clearInterval(timer);
  });

  function requestBack() {
    if (saving) return;
    if (dirty) {
      discardDialogOpen = true;
      return;
    }
    onBack?.();
  }

  onMount(() => {
    activeTab = initialTab === 'status' ? 'outputs' : initialTab || 'notebook';
    if (mode === 'create') {
      initCreateState();
    } else {
      loadNotebook();
    }
  });
</script>

<PageCard label="Notebook workspace" className="nb-ws-shell" headerClass="nb-ws-bar">
  {#snippet header()}
    <div class="nb-ws-head-left">
      <IconButton label="Back to notebooks" onclick={requestBack}>
        <ArrowLeft size={16} aria-hidden="true" />
      </IconButton>
      <div class="nb-ws-identity">
        <div class="nb-ws-title-row">
          <strong class="nb-ws-title">{displayTitle}</strong>
          {#if dirty}
            <span class="nb-dirty-dot" title="Unsaved changes"></span>
          {/if}
          {#if nbStatus}
            <span class={`badge nb-status-badge ${statusTone}`}>
              {#if isActiveRun}
                <span class="nb-live-dot" aria-hidden="true"></span>
              {/if}
              {nbStatus}
            </span>
          {/if}
        </div>
        {#if !isCreate && nbRef}
          <span class="mono nb-ws-sub">{nbRef}</span>
        {:else if conn?.kaggle_username}
          <span class="mono nb-ws-sub">@{conn.kaggle_username}</span>
        {/if}
      </div>
    </div>

    <div class="nb-ws-head-right">
      <select
        class="select nb-ws-accel"
        bind:value={nbAccel}
        onchange={() => (dirty = true)}
        aria-label="Accelerator"
        title="Kaggle accelerator"
      >
        <option value="cpu">CPU</option>
        <option value="gpu">GPU</option>
        <option value="tpu">TPU</option>
      </select>

      <button
        type="button"
        class="btn btn-sm btn-primary nb-ws-save"
        disabled={saving || loading}
        title={isCreate ? 'Create & Run on Kaggle (Ctrl+S)' : 'Save & Run on Kaggle (Ctrl+S)'}
        onclick={saveNotebook}
      >
        <Play size={14} aria-hidden="true" />
        <span class="nb-ws-save-label">
          {saving ? 'Saving…' : isCreate ? 'Create & Run' : 'Save & Run'}
        </span>
      </button>

      <RowMenu
        label="Notebook actions"
        items={[
          ...(!isCreate && nbRef
            ? [
                { label: 'Refresh from Kaggle', onclick: loadNotebook },
                { label: 'Use in Run', onclick: () => onUseInRun?.(nbRef) },
                {
                  label: 'Open on Kaggle',
                  onclick: () =>
                    window.open(
                      nbUrl || `https://www.kaggle.com/code/${nbRef}`,
                      '_blank',
                      'noopener,noreferrer'
                    ),
                },
              ]
            : []),
          { label: 'Download .ipynb', onclick: downloadIpynb },
        ]}
      />
    </div>
  {/snippet}

  <div class="nb-ws-subbar">
    <SegmentedTabs
      ariaLabel="Notebook workspace sections"
      maxWidth="360px"
      value={activeTab}
      onChange={(next) => (activeTab = next)}
      items={[
        { id: 'notebook', label: 'Notebook', icon: Code2 },
        {
          id: 'config',
          label: `Config${nbDatasets.length ? ` (${nbDatasets.length})` : ''}`,
          icon: SlidersHorizontal,
        },
        ...(!isCreate
          ? [{ id: 'outputs', label: `Outputs${nbFiles.length ? ` (${nbFiles.length})` : ''}`, icon: Terminal }]
          : []),
      ]}
    />

    {#if activeTab === 'notebook' && !loading}
      <div class="nb-ws-editor-tools">
        <SegmentedTabs
          ariaLabel="Editor format"
          maxWidth="168px"
          value={editorView}
          onChange={switchEditorView}
          items={[
            { id: 'cells', label: 'Cells', icon: Code2 },
            { id: 'raw', label: 'Raw', icon: FileText },
          ]}
        />
        {#if editorView === 'cells'}
          <div class="nb-cell-add-group">
            <button type="button" class="btn btn-sm" onclick={() => insertCell('code')}>
              <Plus size={13} aria-hidden="true" /> Code
            </button>
            <button type="button" class="btn btn-sm" onclick={() => insertCell('markdown')}>
              <Plus size={13} aria-hidden="true" /> Text
            </button>
          </div>
        {:else}
          <div class="nb-cell-add-group">
            <button type="button" class="btn btn-sm" onclick={formatRawJson}>Format</button>
            <button type="button" class="btn btn-sm" onclick={() => copyText(nbRawSource, 'Copied JSON')}>
              <Copy size={13} aria-hidden="true" />
            </button>
          </div>
        {/if}
      </div>
    {/if}
  </div>

  <div class="card-body nb-ws-body">
    {#if loading}
      <div class="nb-ws-loading">
        <RefreshCw size={16} class="spin" aria-hidden="true" />
        <span>Loading notebook from Kaggle…</span>
      </div>
    {:else if activeTab === 'notebook'}
      {#if isCreate}
        <div class="nb-create-meta field-grid-2">
          <label class="field">
            <span class="field-label">
              Slug {conn?.kaggle_username ? `(@${conn.kaggle_username}/…)` : '(owner/slug)'}
            </span>
            <input
              class="input mono"
              type="text"
              bind:value={nbRef}
              oninput={() => (dirty = true)}
              placeholder={conn?.kaggle_username ? 'my-experiment' : 'owner/my-experiment'}
              required
            />
          </label>
          <label class="field">
            <span class="field-label">Title</span>
            <input
              class="input"
              type="text"
              bind:value={nbTitle}
              oninput={() => (dirty = true)}
              placeholder="Experiment title"
              maxlength="120"
            />
          </label>
        </div>
      {/if}

      {#if editorView === 'cells'}
        <div class="nb-cells-stack">
          {#each nbCells as cell, idx (cell.id)}
            {@const renderedOutputs = parseCellOutputs(cell.rawOutputs)}
            <div class="nb-cell-card" class:nb-cell-md={cell.type === 'markdown'}>
              <div class="nb-cell-head">
                <div class="nb-cell-head-left">
                  <span class="badge mono nb-cell-idx">
                    {cell.type === 'markdown' ? 'MD' : `In [${idx + 1}]`}
                  </span>
                  <button
                    type="button"
                    class="nb-cell-type-btn"
                    title="Switch cell type"
                    onclick={() => {
                      cell.type = cell.type === 'code' ? 'markdown' : 'code';
                      cell.preview = false;
                      dirty = true;
                    }}
                  >
                    {cell.type === 'code' ? 'Python' : 'Markdown'}
                  </button>
                </div>
                <div class="nb-cell-controls">
                  {#if cell.type === 'markdown'}
                    <button
                      type="button"
                      class="icon-btn nb-cell-btn"
                      aria-label={cell.preview ? 'Edit markdown' : 'Preview markdown'}
                      title={cell.preview ? 'Edit markdown' : 'Preview markdown'}
                      onclick={() => (cell.preview = !cell.preview)}
                    >
                      {#if cell.preview}
                        <Pencil size={13} aria-hidden="true" />
                      {:else}
                        <Eye size={13} aria-hidden="true" />
                      {/if}
                    </button>
                  {/if}
                  <button
                    type="button"
                    class="icon-btn nb-cell-btn"
                    aria-label="Move cell up"
                    title="Move up"
                    disabled={idx === 0}
                    onclick={() => moveCell(idx, -1)}
                  >
                    <ChevronUp size={14} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    class="icon-btn nb-cell-btn"
                    aria-label="Move cell down"
                    title="Move down"
                    disabled={idx === nbCells.length - 1}
                    onclick={() => moveCell(idx, 1)}
                  >
                    <ChevronDown size={14} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    class="icon-btn nb-cell-btn"
                    aria-label="Duplicate cell"
                    title="Duplicate cell"
                    onclick={() => duplicateCell(idx)}
                  >
                    <Copy size={13} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    class="icon-btn nb-cell-btn"
                    aria-label="Insert code cell below"
                    title="Insert cell below"
                    onclick={() => insertCell('code', idx)}
                  >
                    <Plus size={14} aria-hidden="true" />
                  </button>
                  {#if nbCells.length > 1}
                    <button
                      type="button"
                      class="icon-btn nb-cell-btn danger"
                      aria-label="Delete cell"
                      title="Delete cell"
                      onclick={() => removeCell(cell.id)}
                    >
                      <Trash2 size={13} aria-hidden="true" />
                    </button>
                  {/if}
                </div>
              </div>

              {#if cell.type === 'markdown' && cell.preview}
                <div class="nb-md-preview">
                  {@html renderMarkdown(cell.source)}
                </div>
              {:else}
                <CodeMirrorEditor
                  value={cell.source}
                  language={cell.type === 'markdown' ? 'markdown' : 'python'}
                  lineNumbers={cell.type !== 'markdown'}
                  minHeight={cell.type === 'markdown' ? '56px' : '74px'}
                  placeholder={cell.type === 'markdown' ? '# Notes or experiment summary…' : '# Write Python code…'}
                  ariaLabel={cell.type === 'markdown' ? `Markdown cell ${idx + 1}` : `Code cell ${idx + 1}`}
                  onChange={(next) => {
                    cell.source = next;
                    dirty = true;
                  }}
                  onSave={saveNotebook}
                  onShiftEnter={() => {
                    if (idx === nbCells.length - 1) insertCell('code', idx);
                  }}
                />
              {/if}

              {#if cell.type === 'code' && renderedOutputs.length > 0}
                <div class="nb-cell-outputs">
                  <span class="nb-output-tag mono">Out [{idx + 1}]</span>
                  <div class="nb-output-items">
                    {#each renderedOutputs as out, oIdx (oIdx)}
                      {#if out.kind === 'image'}
                        <img
                          class="nb-output-img"
                          src={`data:${out.mime};base64,${out.data}`}
                          alt={`Cell ${idx + 1} output`}
                        />
                      {:else if out.kind === 'error'}
                        <pre class="nb-output-pre nb-output-err mono">{out.text}</pre>
                      {:else}
                        <pre class="nb-output-pre mono">{out.text}</pre>
                      {/if}
                    {/each}
                  </div>
                </div>
              {/if}
            </div>
          {/each}

          <div class="nb-bottom-add">
            <button type="button" class="btn btn-sm" onclick={() => insertCell('code')}>
              <Plus size={14} aria-hidden="true" /> Add Code Cell
            </button>
            <button type="button" class="btn btn-sm" onclick={() => insertCell('markdown')}>
              <Plus size={14} aria-hidden="true" /> Add Markdown Cell
            </button>
          </div>
        </div>
      {:else}
        <div class="nb-raw-frame">
          <CodeMirrorEditor
            value={nbRawSource}
            language="json"
            lineNumbers={true}
            minHeight="440px"
            maxHeight="70vh"
            placeholder="Paste .ipynb JSON or plain Python code…"
            ariaLabel="Raw notebook JSON"
            onChange={(next) => {
              nbRawSource = next;
              dirty = true;
            }}
            onSave={saveNotebook}
          />
        </div>
      {/if}
    {:else if activeTab === 'config'}
      <div class="nb-config-stack">
        <div class="nb-config-section">
          <h3>Metadata</h3>
          <div class="field-grid-2">
            {#if isCreate}
              <label class="field">
                <span class="field-label">
                  Slug {conn?.kaggle_username ? `(@${conn.kaggle_username}/…)` : '(owner/slug)'}
                </span>
                <input
                  class="input mono"
                  type="text"
                  bind:value={nbRef}
                  oninput={() => (dirty = true)}
                  placeholder={conn?.kaggle_username ? 'my-experiment' : 'owner/my-experiment'}
                />
              </label>
            {/if}
            <label class="field" style={isCreate ? '' : 'grid-column: 1 / -1'}>
              <span class="field-label">Title</span>
              <input
                class="input"
                type="text"
                bind:value={nbTitle}
                oninput={() => (dirty = true)}
                placeholder="Experiment title"
                maxlength="120"
              />
            </label>
          </div>
        </div>

        <div class="nb-config-section">
          <h3>Runtime</h3>
          <div class="nb-runtime-row">
            <label class="field nb-accel-field">
              <span class="field-label">Accelerator</span>
              <select class="select" bind:value={nbAccel} onchange={() => (dirty = true)}>
                <option value="cpu">CPU</option>
                <option value="gpu">GPU</option>
                <option value="tpu">TPU</option>
              </select>
            </label>
            <label class="nb-internet-toggle">
              <input
                type="checkbox"
                bind:checked={nbInternet}
                onchange={() => (dirty = true)}
              />
              <span>Internet access (pip install / HuggingFace / GitHub)</span>
            </label>
          </div>
        </div>

        <div class="nb-config-section">
          <h3><Database size={14} aria-hidden="true" /> Attached datasets ({nbDatasets.length})</h3>
          <p class="nb-config-hint">
            Attached datasets are mounted automatically at <code class="mono">/kaggle/input/&lt;slug&gt;</code> when Kaggle runs this notebook.
          </p>
          {#if nbDatasets.length > 0}
            <div class="nb-dataset-list">
              {#each nbDatasets as dsRef (dsRef)}
                {@const slug = dsRef.split('/')[1] || dsRef}
                <div class="nb-ds-row">
                  <div class="nb-ds-row-meta">
                    <span class="mono nb-ds-ref">{dsRef}</span>
                    <span class="mono nb-ds-mount">/kaggle/input/{slug}</span>
                  </div>
                  <div class="nb-ds-row-actions">
                    <IconButton
                      label="Copy /kaggle/input path"
                      onclick={() => copyText(`/kaggle/input/${slug}`, 'Copied path')}
                    >
                      <Copy size={13} aria-hidden="true" />
                    </IconButton>
                    <IconButton
                      label={`Detach ${dsRef}`}
                      onclick={() => removeDraftDataset(dsRef)}
                    >
                      <X size={13} aria-hidden="true" />
                    </IconButton>
                  </div>
                </div>
              {/each}
            </div>
          {/if}
          <div class="nb-ds-add-row">
            <input
              class="input mono"
              type="text"
              list="nb-known-datasets"
              bind:value={nbDatasetDraft}
              placeholder="Attach dataset (owner/slug)"
              onkeydown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  addDraftDataset();
                }
              }}
            />
            <datalist id="nb-known-datasets">
              {#each knownDatasets as ds (ds.reference)}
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
      </div>
    {:else}
      <div class="nb-status-panel">
        <div class="nb-status-card">
          <div class="nb-status-row">
            <div class="nb-status-meta">
              <span>Kaggle session status</span>
              {#if isActiveRun}
                <span class="nb-polling-hint">Auto-updating every 5s…</span>
              {/if}
            </div>
            <div class="nb-status-actions">
              <strong class={`badge nb-status-badge ${statusTone}`}>
                {#if isActiveRun}
                  <span class="nb-live-dot" aria-hidden="true"></span>
                {/if}
                {nbStatus || 'unknown'}
              </strong>
              <IconButton
                label="Refresh status & outputs"
                disabled={statusRefreshing || loading}
                onclick={() => pollSessionStatus(true)}
              >
                <RefreshCw size={14} class={statusRefreshing ? 'spin' : ''} aria-hidden="true" />
              </IconButton>
            </div>
          </div>
          {#if nbFailure}
            <pre class="nb-failure-box mono">{nbFailure}</pre>
          {/if}
        </div>

        <section class="nb-out-section">
          <div class="nb-files-head">
            <h3>Output files ({nbFiles.length})</h3>
            {#if nbUrl}
              <a class="nb-ext-link" href={nbUrl} target="_blank" rel="noreferrer">
                View on Kaggle <ExternalLink size={12} aria-hidden="true" />
              </a>
            {/if}
          </div>
          {#if nbFiles.length === 0}
            <p class="nb-config-hint">
              {isActiveRun
                ? 'Waiting for Kaggle run to produce output files…'
                : 'No output files recorded for this notebook session yet.'}
            </p>
          {:else}
            <div class="nb-files-list">
              {#each nbFiles as file (file.fileName)}
                <div class="nb-file-row">
                  <div class="nb-file-left">
                    <FileText size={14} aria-hidden="true" />
                    <span class="mono nb-file-name" title={file.fileName}>{file.fileName}</span>
                  </div>
                  <div class="nb-file-actions">
                    <IconButton
                      label={`Copy ${file.fileName}`}
                      onclick={() => copyText(file.fileName, 'Copied filename')}
                    >
                      <Copy size={13} aria-hidden="true" />
                    </IconButton>
                    {#if file.url}
                      <a
                        class="icon-btn nb-download-btn"
                        href={file.url}
                        download={file.fileName}
                        target="_blank"
                        rel="noreferrer"
                        aria-label={`Download ${file.fileName}`}
                        title={`Download ${file.fileName}`}
                      >
                        <Download size={14} aria-hidden="true" />
                      </a>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </section>

        <section class="nb-out-section">
          <div class="nb-files-head">
            <h3><Terminal size={14} aria-hidden="true" /> Session log</h3>
            {#if nbLog}
              <IconButton
                label="Copy session log"
                onclick={() => copyText(nbLog, 'Copied session log')}
              >
                <Copy size={13} aria-hidden="true" />
              </IconButton>
            {/if}
          </div>
          {#if nbLog}
            <pre class="nb-log-box mono">{nbLog}</pre>
          {:else}
            <p class="nb-config-hint">
              {isActiveRun
                ? 'Session log will appear here as Kaggle executes the notebook…'
                : 'No session log available for this notebook.'}
            </p>
          {/if}
        </section>
      </div>
    {/if}
  </div>
</PageCard>

<Dialog
  open={discardDialogOpen}
  title="Discard unsaved changes?"
  maxWidth="420px"
  closeOnBackdrop={false}
  onClose={() => (discardDialogOpen = false)}
>
  <p class="dialog-copy">
    You have unsaved edits in this notebook. Leaving now will discard your local changes.
  </p>
  <div class="dialog-actions">
    <button type="button" class="btn btn-sm" onclick={() => (discardDialogOpen = false)}>
      Keep editing
    </button>
    <button
      type="button"
      class="btn btn-sm btn-danger"
      onclick={() => {
        discardDialogOpen = false;
        dirty = false;
        onBack?.();
      }}
    >
      Discard & leave
    </button>
  </div>
</Dialog>

<style>
  :global(.nb-ws-shell) {
    display: block;
    width: 100%;
    max-width: 100%;
  }
  :global(.nb-ws-bar) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: nowrap;
  }
  .nb-ws-head-left {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    flex: 1;
  }
  .nb-ws-identity {
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .nb-ws-title-row {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }
  .nb-ws-title {
    font-size: 14px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .nb-ws-sub {
    font-size: 11.5px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .nb-dirty-dot {
    width: 7px;
    height: 7px;
    border-radius: 999px;
    background: var(--amber);
    flex-shrink: 0;
  }
  .nb-status-badge {
    font-size: 10.5px;
    flex-shrink: 0;
  }
  .nb-status-badge.ok {
    color: var(--emerald);
    border-color: var(--emerald-border);
    background: var(--emerald-bg);
  }
  .nb-status-badge.warn {
    color: var(--amber);
    border-color: var(--amber-border);
    background: var(--amber-bg);
  }
  .nb-status-badge.err {
    color: var(--red);
    border-color: var(--red-border);
    background: var(--red-bg);
  }
  .nb-ws-head-right {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }
  .nb-ws-accel {
    width: 74px;
    padding: 0 22px 0 8px;
    font-size: 12px;
    font-weight: 500;
  }
  .nb-ws-save {
    white-space: nowrap;
  }
  .nb-ws-subbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    padding: 10px 18px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-subtle);
  }
  .nb-ws-editor-tools {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .nb-cell-add-group {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .nb-ws-body {
    display: grid;
    gap: 14px;
  }
  .nb-ws-loading {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 28px 8px;
    color: var(--text-muted);
    font-size: 13px;
  }
  .nb-create-meta {
    padding-bottom: 12px;
    border-bottom: 1px solid var(--border);
  }
  .nb-cells-stack {
    display: grid;
    gap: 12px;
  }
  .nb-cell-card {
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
    background: var(--surface);
    transition: border-color 0.14s ease;
  }
  .nb-cell-card:focus-within {
    border-color: var(--accent-border);
  }
  .nb-cell-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 5px 8px 5px 10px;
    background: var(--bg-subtle);
    border-bottom: 1px solid var(--border);
  }
  .nb-cell-head-left {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .nb-cell-idx {
    font-size: 11px;
  }
  .nb-cell-type-btn {
    border: 0;
    background: transparent;
    color: var(--text-muted);
    font-size: 11.5px;
    padding: 2px 6px;
    border-radius: 5px;
    cursor: pointer;
  }
  .nb-cell-type-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }
  .nb-cell-controls {
    display: inline-flex;
    align-items: center;
    gap: 2px;
  }
  .nb-cell-btn {
    width: 28px;
    height: 28px;
    min-width: 28px;
    min-height: 28px;
    border-color: transparent;
    background: transparent;
  }
  .nb-cell-btn:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .nb-cell-btn:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }
  .nb-md-preview {
    padding: 12px 14px;
    font-size: 13.5px;
    line-height: 1.6;
    color: var(--text);
  }
  .nb-md-preview :global(h1),
  .nb-md-preview :global(h2),
  .nb-md-preview :global(h3),
  .nb-md-preview :global(h4) {
    margin: 0 0 8px;
    font-weight: 600;
  }
  .nb-md-preview :global(h1) { font-size: 18px; }
  .nb-md-preview :global(h2) { font-size: 16px; }
  .nb-md-preview :global(h3) { font-size: 14.5px; }
  .nb-md-preview :global(p) { margin: 0 0 8px; }
  .nb-md-preview :global(p:last-child) { margin-bottom: 0; }
  .nb-md-preview :global(ul) { margin: 0 0 8px; padding-left: 20px; }
  .nb-md-preview :global(code) {
    font-family: 'JetBrains Mono', monospace;
    font-size: 12px;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--bg-subtle);
  }
  .nb-md-preview :global(.md-pre) {
    margin: 8px 0;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    overflow-x: auto;
  }
  .nb-md-preview :global(.md-pre code) {
    padding: 0;
    background: transparent;
  }
  .nb-md-preview :global(a) {
    color: var(--accent);
  }
  .nb-md-preview :global(.md-empty) {
    color: var(--text-muted);
    font-style: italic;
  }
  .nb-cell-outputs {
    display: grid;
    gap: 6px;
    padding: 8px 12px 10px;
    border-top: 1px solid var(--border);
    background: var(--bg-subtle);
  }
  .nb-output-tag {
    font-size: 11px;
    color: var(--text-muted);
  }
  .nb-output-items {
    display: grid;
    gap: 8px;
  }
  .nb-output-pre {
    margin: 0;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--surface);
    border: 1px solid var(--border);
    font-size: 12px;
    line-height: 1.48;
    max-height: 260px;
    overflow: auto;
    white-space: pre-wrap;
    word-break: break-word;
  }
  .nb-output-err {
    color: var(--red);
    border-color: var(--red-border);
    background: var(--red-bg);
  }
  .nb-output-img {
    max-width: 100%;
    height: auto;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: #ffffff;
  }
  .nb-bottom-add {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 10px;
    border: 1px dashed var(--border);
    border-radius: 10px;
  }
  .nb-raw-frame {
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
  }
  .nb-config-stack {
    display: grid;
    gap: 18px;
  }
  .nb-config-section {
    display: grid;
    gap: 10px;
    padding-bottom: 16px;
    border-bottom: 1px solid var(--border);
  }
  .nb-config-section:last-child {
    padding-bottom: 0;
    border-bottom: 0;
  }
  .nb-config-section h3 {
    margin: 0;
    font-size: 13.5px;
    font-weight: 600;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .nb-config-hint {
    margin: 0;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .nb-runtime-row {
    display: flex;
    align-items: flex-end;
    gap: 16px;
    flex-wrap: wrap;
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
  .nb-dataset-list {
    display: grid;
    gap: 8px;
  }
  .nb-ds-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle);
    min-width: 0;
  }
  .nb-ds-row-meta {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .nb-ds-ref {
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .nb-ds-mount {
    font-size: 11.5px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .nb-ds-row-actions {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }
  .nb-ds-add-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .nb-ds-add-row .input {
    flex: 1;
    min-width: 0;
  }
  .nb-live-dot {
    display: inline-block;
    width: 6px;
    height: 6px;
    border-radius: 999px;
    background: currentColor;
    margin-right: 4px;
    animation: nb-pulse 1.2s ease-in-out infinite;
  }
  @keyframes nb-pulse {
    0%, 100% { opacity: 1; transform: scale(1); }
    50% { opacity: 0.35; transform: scale(0.8); }
  }
  .nb-status-panel {
    display: grid;
    gap: 16px;
  }
  .nb-status-card {
    display: grid;
    gap: 10px;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-subtle);
  }
  .nb-status-meta {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    font-size: 13px;
    font-weight: 500;
  }
  .nb-polling-hint {
    font-size: 11.5px;
    font-weight: 400;
    color: var(--text-muted);
  }
  .nb-status-row,
  .nb-files-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 13px;
  }
  .nb-files-head h3 {
    margin: 0;
    font-size: 13.5px;
    font-weight: 600;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .nb-status-actions {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .nb-out-section {
    display: grid;
    gap: 10px;
  }
  .nb-failure-box {
    margin: 0;
    padding: 10px 12px;
    border-radius: 8px;
    border: 1px solid var(--red-border);
    background: var(--red-bg);
    color: var(--red);
    font-size: 12px;
    white-space: pre-wrap;
    word-break: break-word;
  }
  .nb-ext-link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    color: var(--emerald);
    text-decoration: none;
  }
  .nb-ext-link:hover {
    text-decoration: underline;
  }
  .nb-files-list {
    display: grid;
    gap: 6px;
  }
  .nb-file-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 8px 7px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle);
    min-width: 0;
  }
  .nb-file-left {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex: 1;
    color: var(--text-muted);
  }
  .nb-file-name {
    font-size: 12.5px;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .nb-file-actions {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }
  .nb-download-btn {
    text-decoration: none;
    color: var(--text-secondary);
  }
  .nb-log-box {
    margin: 0;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-subtle);
    color: var(--text);
    font-size: 12px;
    line-height: 1.55;
    max-height: 420px;
    overflow: auto;
    white-space: pre-wrap;
    word-break: break-word;
  }
  @media (max-width: 720px) {
    .nb-ws-subbar {
      padding: 10px 14px;
    }
    .nb-ws-save-label {
      display: none;
    }
    .nb-ws-save {
      width: 34px;
      padding: 0;
    }
    .nb-ws-accel {
      width: 66px;
    }
    .nb-ws-editor-tools {
      width: 100%;
      justify-content: space-between;
    }
  }
</style>
