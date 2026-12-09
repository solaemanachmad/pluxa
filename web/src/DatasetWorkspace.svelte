<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import {
    ArrowLeft,
    Copy,
    Database,
    ExternalLink,
    FileCode2,
    FileSpreadsheet,
    FileText,
    Folder,
    HardDrive,
    Lock,
    Globe,
    Plus,
    RefreshCw,
    Search,
  } from '@lucide/svelte';
  import PageCard from './ui/PageCard.svelte';
  import IconButton from './ui/IconButton.svelte';
  import RowMenu from './ui/RowMenu.svelte';

  let {
    token,
    connId,
    reference = '',
    initialSummary = null,
    onBack,
    onNewNotebook,
  } = $props();

  let loading = $state(true);
  let detail = $state(null);
  let fileFilter = $state('');

  const slug = $derived((detail?.reference || reference || '').split('/')[1] || reference);
  const inputPath = $derived(detail?.input_path || `/kaggle/input/${slug}`);
  const files = $derived(Array.isArray(detail?.files) ? detail.files : []);
  const filteredFiles = $derived.by(() => {
    const q = fileFilter.trim().toLowerCase();
    if (!q) return files;
    return files.filter((f) => String(f.name || '').toLowerCase().includes(q));
  });
  const pythonSnippet = $derived(
    `import os\nDATA_DIR = "${inputPath}"\nprint(os.listdir(DATA_DIR))`
  );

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

  function fileIconKind(name = '') {
    const lower = String(name).toLowerCase();
    if (lower.endsWith('.csv') || lower.endsWith('.tsv') || lower.endsWith('.parquet') || lower.endsWith('.xlsx')) {
      return 'table';
    }
    if (lower.endsWith('.py') || lower.endsWith('.json') || lower.endsWith('.yaml') || lower.endsWith('.yml') || lower.endsWith('.ipynb')) {
      return 'code';
    }
    return 'text';
  }

  async function copyText(text, label = 'Copied') {
    try {
      await navigator.clipboard.writeText(text);
      notify(`${label}: ${text}`);
    } catch {
      notify('Could not copy to clipboard.', 'error');
    }
  }

  async function loadDetail() {
    if (!connId || !reference) return;
    loading = true;
    try {
      const params = new URLSearchParams({ dataset: reference });
      const res = await fetch(
        `/api/kaggle/connections/${encodeURIComponent(connId)}/datasets/detail?${params}`,
        { headers: { Authorization: 'Bearer ' + token } }
      );
      const data = await res.json();
      if (!res.ok || !data.ok) throw new Error(data.error || 'Could not load dataset details.');
      detail = data.dataset || detail;
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    detail = initialSummary
      ? {
          ...initialSummary,
          files: [],
        }
      : {
          reference,
          title: slug,
          subtitle: '',
          input_path: `/kaggle/input/${slug}`,
          url: `https://www.kaggle.com/datasets/${reference}`,
          files: [],
        };
    loadDetail();
  });
</script>

<PageCard label="Dataset workspace" className="ds-ws-shell" headerClass="ds-ws-bar">
  {#snippet header()}
    <div class="ds-ws-head-left">
      <IconButton label="Back to datasets" onclick={() => onBack?.()}>
        <ArrowLeft size={16} aria-hidden="true" />
      </IconButton>
      <div class="ds-ws-identity">
        <div class="ds-ws-title-row">
          <strong class="ds-ws-title">{detail?.title || slug}</strong>
          {#if detail?.is_private === true}
            <span class="badge ds-ws-badge">
              <Lock size={10} aria-hidden="true" /> Private
            </span>
          {:else if detail?.is_private === false}
            <span class="badge ds-ws-badge">
              <Globe size={10} aria-hidden="true" /> Public
            </span>
          {/if}
          {#if detail?.version}
            <span class="badge mono ds-ws-badge">v{detail.version}</span>
          {/if}
        </div>
        <span class="mono ds-ws-sub">{detail?.reference || reference}</span>
      </div>
    </div>

    <div class="ds-ws-head-right">
      <button
        type="button"
        class="btn btn-sm btn-primary ds-ws-new-nb"
        title="Create notebook with this dataset attached"
        onclick={() => onNewNotebook?.(detail?.reference || reference)}
      >
        <Plus size={14} aria-hidden="true" />
        <span class="ds-ws-new-label">New notebook</span>
      </button>

      <RowMenu
        label="Dataset actions"
        items={[
          { label: 'Refresh dataset', onclick: loadDetail },
          { label: 'Copy /kaggle/input path', onclick: () => copyText(inputPath, 'Copied path') },
          {
            label: 'Copy owner/slug',
            onclick: () => copyText(detail?.reference || reference, 'Copied reference'),
          },
          {
            label: 'Open on Kaggle',
            onclick: () =>
              window.open(
                detail?.url || `https://www.kaggle.com/datasets/${reference}`,
                '_blank',
                'noopener,noreferrer'
              ),
          },
        ]}
      />
    </div>
  {/snippet}

  <div class="card-body ds-ws-body">
    {#if detail?.subtitle}
      <p class="ds-ws-subtitle">{detail.subtitle}</p>
    {/if}

    <div class="ds-ws-stats">
      <div class="ds-stat-card">
        <span class="ds-stat-label">
          <Folder size={12} aria-hidden="true" /> Mount path
        </span>
        <div class="ds-stat-value-row">
          <code class="mono ds-stat-code">{inputPath}</code>
          <IconButton
            label="Copy mount path"
            onclick={() => copyText(inputPath, 'Copied mount path')}
          >
            <Copy size={13} aria-hidden="true" />
          </IconButton>
        </div>
      </div>

      <div class="ds-stat-card">
        <span class="ds-stat-label">
          <Database size={12} aria-hidden="true" /> Dataset reference
        </span>
        <div class="ds-stat-value-row">
          <code class="mono ds-stat-code">{detail?.reference || reference}</code>
          <IconButton
            label="Copy dataset reference"
            onclick={() => copyText(detail?.reference || reference, 'Copied reference')}
          >
            <Copy size={13} aria-hidden="true" />
          </IconButton>
        </div>
      </div>

      <div class="ds-stat-card ds-stat-compact">
        <span class="ds-stat-label">
          <HardDrive size={12} aria-hidden="true" /> Size & files
        </span>
        <div class="ds-stat-value-row">
          <span class="ds-stat-summary">
            {#if formatBytes(detail?.total_bytes)}
              {formatBytes(detail.total_bytes)}
            {:else}
              —
            {/if}
            {#if !loading}
              <span class="ds-stat-sep">·</span>
              {files.length} {files.length === 1 ? 'file' : 'files'}
            {/if}
          </span>
          {#if detail?.url}
            <a
              class="icon-btn ds-ext-btn"
              href={detail.url}
              target="_blank"
              rel="noreferrer"
              aria-label="Open on Kaggle"
              title="Open on Kaggle"
            >
              <ExternalLink size={14} aria-hidden="true" />
            </a>
          {/if}
        </div>
      </div>
    </div>

    <section class="ds-section">
      <div class="ds-section-head">
        <h3>Files ({files.length})</h3>
        <div class="ds-files-tools">
          {#if files.length > 5}
            <div class="ds-filter-wrap">
              <Search size={13} aria-hidden="true" />
              <input
                class="input ds-filter-input"
                type="search"
                bind:value={fileFilter}
                placeholder="Filter files…"
                aria-label="Filter dataset files"
              />
            </div>
          {/if}
          <IconButton label="Refresh files" disabled={loading} onclick={loadDetail}>
            <RefreshCw size={14} class={loading ? 'spin' : ''} aria-hidden="true" />
          </IconButton>
        </div>
      </div>

      {#if loading}
        <div class="ds-loading-row">
          <RefreshCw size={15} class="spin" aria-hidden="true" />
          <span>Loading dataset files from Kaggle…</span>
        </div>
      {:else if files.length === 0}
        <div class="ds-empty-box">
          No files listed for this dataset.
        </div>
      {:else if filteredFiles.length === 0}
        <div class="ds-empty-box">
          No files match "{fileFilter}".
        </div>
      {:else}
        <div class="ds-files-table">
          {#each filteredFiles as file (file.name)}
            {@const kind = fileIconKind(file.name)}
            {@const fullPath = `${inputPath}/${file.name}`}
            <div class="ds-file-item">
              <div class="ds-file-left">
                <span class="ds-file-icon" aria-hidden="true">
                  {#if kind === 'table'}
                    <FileSpreadsheet size={15} />
                  {:else if kind === 'code'}
                    <FileCode2 size={15} />
                  {:else}
                    <FileText size={15} />
                  {/if}
                </span>
                <span class="mono ds-file-name" title={file.name}>{file.name}</span>
              </div>
              <div class="ds-file-right">
                {#if formatBytes(file.total_bytes)}
                  <span class="ds-file-size">{formatBytes(file.total_bytes)}</span>
                {/if}
                <IconButton
                  label={`Copy ${fullPath}`}
                  onclick={() => copyText(fullPath, 'Copied file path')}
                >
                  <Copy size={13} aria-hidden="true" />
                </IconButton>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <section class="ds-section">
      <div class="ds-section-head">
        <h3>Quick usage in notebook</h3>
        <IconButton
          label="Copy Python snippet"
          onclick={() => copyText(pythonSnippet, 'Copied snippet')}
        >
          <Copy size={13} aria-hidden="true" />
        </IconButton>
      </div>
      <pre class="ds-snippet mono">{pythonSnippet}</pre>
    </section>
  </div>
</PageCard>

<style>
  :global(.ds-ws-shell) {
    display: block;
    width: 100%;
    max-width: 100%;
  }
  :global(.ds-ws-bar) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: nowrap;
  }
  .ds-ws-head-left {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    flex: 1;
  }
  .ds-ws-identity {
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .ds-ws-title-row {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }
  .ds-ws-title {
    font-size: 14px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ds-ws-badge {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 10.5px;
    flex-shrink: 0;
  }
  .ds-ws-sub {
    font-size: 11.5px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ds-ws-head-right {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }
  .ds-ws-new-nb {
    white-space: nowrap;
  }
  .ds-ws-body {
    display: grid;
    gap: 18px;
  }
  .ds-ws-subtitle {
    margin: 0;
    font-size: 13px;
    line-height: 1.55;
    color: var(--text-secondary);
  }
  .ds-ws-stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
  }
  .ds-stat-card {
    display: grid;
    gap: 6px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-subtle);
    min-width: 0;
  }
  .ds-stat-label {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    font-weight: 500;
    color: var(--text-muted);
    text-transform: uppercase;
    letter-spacing: 0.03em;
  }
  .ds-stat-value-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-width: 0;
  }
  .ds-stat-code {
    font-size: 12px;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .ds-stat-summary {
    font-size: 13px;
    font-weight: 500;
    color: var(--text);
    white-space: nowrap;
  }
  .ds-stat-sep {
    margin: 0 5px;
    color: var(--text-muted);
  }
  .ds-ext-btn {
    text-decoration: none;
    color: var(--text-secondary);
  }
  .ds-section {
    display: grid;
    gap: 10px;
  }
  .ds-section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }
  .ds-section-head h3 {
    margin: 0;
    font-size: 13.5px;
    font-weight: 600;
  }
  .ds-files-tools {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .ds-filter-wrap {
    position: relative;
    display: flex;
    align-items: center;
    color: var(--text-muted);
  }
  .ds-filter-wrap :global(svg) {
    position: absolute;
    left: 10px;
    pointer-events: none;
  }
  .ds-filter-input {
    width: 190px;
    padding-left: 30px;
  }
  .ds-loading-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 16px 4px;
    font-size: 13px;
    color: var(--text-muted);
  }
  .ds-empty-box {
    padding: 18px 14px;
    border: 1px dashed var(--border);
    border-radius: 10px;
    font-size: 12.5px;
    color: var(--text-muted);
    text-align: center;
  }
  .ds-files-table {
    display: grid;
    gap: 6px;
  }
  .ds-file-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 8px 7px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle);
    min-width: 0;
    transition: border-color 0.14s ease, background-color 0.14s ease;
  }
  .ds-file-item:hover {
    border-color: var(--border-strong);
    background: var(--surface-raised);
  }
  .ds-file-left {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
    flex: 1;
  }
  .ds-file-icon {
    display: inline-flex;
    align-items: center;
    color: var(--text-muted);
    flex-shrink: 0;
  }
  .ds-file-name {
    font-size: 12.5px;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .ds-file-right {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    flex-shrink: 0;
  }
  .ds-file-size {
    font-size: 12px;
    color: var(--text-muted);
    white-space: nowrap;
  }
  .ds-snippet {
    margin: 0;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-subtle);
    font-size: 12.5px;
    line-height: 1.55;
    color: var(--text);
    overflow-x: auto;
  }
  @media (max-width: 820px) {
    .ds-ws-stats {
      grid-template-columns: 1fr;
    }
  }
  @media (max-width: 720px) {
    .ds-ws-new-label {
      display: none;
    }
    .ds-ws-new-nb {
      width: 34px;
      padding: 0;
    }
    .ds-filter-input {
      width: 148px;
    }
  }
</style>
