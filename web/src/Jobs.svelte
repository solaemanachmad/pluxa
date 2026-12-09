<script>
  import { notify } from './notifications.js';
  import { onMount } from 'svelte';
  import {
    AlertTriangle,
    ArrowLeft,
    Ban,
    CheckCircle2,
    Clock,
    Download,
    File,
    ListChecks,
    LoaderCircle,
    RefreshCw,
    SlidersHorizontal,
    XCircle,
  } from '@lucide/svelte';
  import Artifacts from './Artifacts.svelte';
  import Dialog from './Dialog.svelte';
  import PageCard from './ui/PageCard.svelte';

  let { token, machines = [] } = $props();

  let jobs = $state([]);
  let runs = $state([]);
  let loading = $state(true);
  let error = $state('');
  let statusFilter = $state('all');
  let targetFilter = $state('all');
  let filtersOpen = $state(false);
  let cancelling = $state('');
  let runEvents = $state({});
  let loadingDetail = $state('');
  let openJobKey = $state('');

  const STATUS_META = {
    queued: { label: 'Queued', attention: false },
    dispatching: { label: 'Dispatching', attention: false },
    running: { label: 'Running', attention: false },
    retrying: { label: 'Retrying', attention: true },
    cancelling: { label: 'Cancelling', attention: true },
    completed: { label: 'Completed', attention: false },
    cancelled: { label: 'Cancelled', attention: true },
    interrupted: { label: 'Interrupted', attention: true },
    unknown: { label: 'Unknown', attention: true },
    failed: { label: 'Failed', attention: true },
  };

  function statusMeta(status) {
    return STATUS_META[status] || {
      label: status ? status[0].toUpperCase() + status.slice(1) : 'Unknown',
      attention: false,
    };
  }

  const machineNames = $derived(
    Object.fromEntries(machines.map((m) => [m.device_id, m.name || m.device_id]))
  );

  const allItems = $derived([
    ...jobs.map((j) => ({
      key: `job:${j.id}`,
      id: j.id,
      kind: 'device',
      title: j.kind === 'deep' ? 'Deep inspection' : 'Device inspection',
      targetId: j.device_id,
      targetLabel: machineNames[j.device_id] || j.device_id,
      provider: 'Device',
      result: j.result,
      status: j.status,
      stage: j.stage,
      progress: j.progress ?? 0,
      created_at: j.created_at,
      updated_at: j.updated_at || j.created_at,
    })),
    ...runs.map((r) => ({
      key: `run:${r.id}`,
      id: r.id,
      kind: 'run',
      runProvider: r.provider || 'github',
      title: `${r.workflow} @ ${r.revision.slice(0, 7)}`,
      targetId: r.target,
      targetLabel: r.target,
      provider:
        r.provider === 'kaggle'
          ? `Kaggle${r.accelerator ? ` (${r.accelerator.toUpperCase()})` : ''}`
          : 'GitHub Actions',
      status: r.status,
      stage: r.external_id ? `run #${r.external_id}` : r.correlation_id,
      progress: null,
      created_at: r.created_at,
      updated_at: r.updated_at || r.created_at,
      external_url: r.external_url || '',
      output_files: Array.isArray(r.output_files) ? r.output_files : [],
      wandb_project: r.wandb_project || '',
      wandb_run_id: r.wandb_run_id || '',
      wandb_artifact_version: r.wandb_artifact_version || '',
      wandb_url: r.wandb_url || '',
      wandb_status: r.wandb_status || 'none',
    })),
  ].sort((a, b) => new Date(b.created_at) - new Date(a.created_at)));

  const targets = $derived(
    Array.from(new Set(allItems.map((item) => item.targetId))).sort()
  );

  const visibleItems = $derived(
    allItems.filter((item) => {
      if (statusFilter !== 'all' && item.status !== statusFilter) return false;
      if (targetFilter !== 'all' && item.targetId !== targetFilter) return false;
      return true;
    })
  );

  const activeFilterCount = $derived(
    (statusFilter !== 'all' ? 1 : 0) + (targetFilter !== 'all' ? 1 : 0)
  );

  const selectedItem = $derived(
    openJobKey ? allItems.find((item) => item.key === openJobKey) || null : null
  );

  function readUrlState() {
    const params = new URLSearchParams(window.location.search);
    statusFilter = params.get('status') || 'all';
    targetFilter = params.get('target') || 'all';
    openJobKey = params.get('job') || '';
  }

  function writeUrlState(push = false) {
    const params = new URLSearchParams(window.location.search);
    params.set('tab', 'jobs');
    if (statusFilter !== 'all') params.set('status', statusFilter);
    else params.delete('status');
    if (targetFilter !== 'all') params.set('target', targetFilter);
    else params.delete('target');
    if (openJobKey) params.set('job', openJobKey);
    else params.delete('job');
    const qs = params.toString();
    const next = qs ? `${window.location.pathname}?${qs}` : window.location.pathname;
    if (window.location.pathname + window.location.search !== next) {
      if (push) window.history.pushState({}, '', next);
      else window.history.replaceState({}, '', next);
    }
  }

  async function load(signal) {
    try {
      const headers = { Authorization: `Bearer ${token}` };
      const [jobsRes, runsRes] = await Promise.all([
        fetch('/api/jobs', { headers, signal }),
        fetch('/api/runs', { headers, signal }),
      ]);
      if (!jobsRes.ok) throw new Error('Could not load jobs.');
      const jobsData = await jobsRes.json();
      const runsData = runsRes.ok ? await runsRes.json() : { runs: [] };
      if (!signal?.aborted) {
        jobs = jobsData.jobs || [];
        runs = runsData.runs || [];
        error = '';
      }
    } catch (exception) {
      if (!signal?.aborted && error !== exception.message) {
        error = exception.message;
        notify(error, 'error');
      }
    } finally {
      if (!signal?.aborted) loading = false;
    }
  }

  async function fetchRunEvents(id) {
    loadingDetail = id;
    try {
      const res = await fetch(`/api/runs/${encodeURIComponent(id)}`, {
        headers: { Authorization: `Bearer ${token}` },
      });
      if (res.ok) {
        const data = await res.json();
        runEvents = { ...runEvents, [id]: data.events || [] };
      }
    } catch {
      // Keep existing events if refresh fails
    } finally {
      if (loadingDetail === id) loadingDetail = '';
    }
  }

  async function openDetail(item) {
    openJobKey = item.key;
    writeUrlState(true);
    if (item.kind === 'run') {
      await fetchRunEvents(item.id);
    }
  }

  function closeDetail() {
    openJobKey = '';
    writeUrlState(true);
  }

  function clearFilters() {
    statusFilter = 'all';
    targetFilter = 'all';
    writeUrlState(false);
  }

  async function cancel(item) {
    cancelling = item.key;
    error = '';
    const path =
      item.kind === 'run'
        ? `/api/runs/${encodeURIComponent(item.id)}/cancel`
        : `/api/jobs/${encodeURIComponent(item.id)}/cancel`;
    try {
      const response = await fetch(path, {
        method: 'POST',
        headers: { Authorization: `Bearer ${token}` },
      });
      const result = await response.json();
      if (!response.ok) throw new Error(result.error || 'Could not cancel.');
    } catch (exception) {
      notify(exception.message, 'error');
    } finally {
      await load();
      if (item.kind === 'run' && openJobKey === item.key) {
        await fetchRunEvents(item.id);
      }
      cancelling = '';
    }
  }

  onMount(() => {
    readUrlState();
    if (openJobKey.startsWith('run:')) {
      fetchRunEvents(openJobKey.slice(4));
    }
    const onPop = () => {
      readUrlState();
      if (openJobKey.startsWith('run:')) {
        fetchRunEvents(openJobKey.slice(4));
      }
    };
    window.addEventListener('popstate', onPop);
    return () => window.removeEventListener('popstate', onPop);
  });

  $effect(() => {
    const controller = new AbortController();
    load(controller.signal);
    const interval = setInterval(() => load(controller.signal), 3500);
    return () => {
      clearInterval(interval);
      controller.abort();
    };
  });
</script>

<Dialog
  open={!!selectedItem}
  title={selectedItem ? selectedItem.title : 'Job details'}
  maxWidth="680px"
  onClose={closeDetail}
>
  {#if selectedItem}
    {@const meta = statusMeta(selectedItem.status)}
    <div class="jobs-detail-card">
      <div class="jobs-detail-head">
        <div class="jobs-detail-kicker">{selectedItem.provider} · {selectedItem.targetLabel}</div>
        <div class="jobs-detail-actions">
          {#if ['queued', 'retrying', 'dispatching', 'running'].includes(selectedItem.status)}
            <button
              type="button"
              class="btn btn-sm"
              onclick={() => cancel(selectedItem)}
              disabled={cancelling !== ''}
            >
              Cancel
            </button>
          {/if}
          <button
            type="button"
            class="icon-btn"
            onclick={() => {
              load();
              if (selectedItem.kind === 'run') fetchRunEvents(selectedItem.id);
            }}
            aria-label="Refresh job"
            title="Refresh job"
          >
            <RefreshCw size={15} strokeWidth={2} aria-hidden="true" />
          </button>
        </div>
      </div>

      <div class="jobs-detail-summary">
        <span class="job-status job-status-{selectedItem.status}" class:job-status-attention={meta.attention}>
          {#if selectedItem.status === 'completed'}
            <CheckCircle2 size={15} strokeWidth={2.2} aria-hidden="true" />
          {:else if selectedItem.status === 'failed'}
            <XCircle size={15} strokeWidth={2.2} aria-hidden="true" />
          {:else if ['unknown', 'interrupted', 'retrying'].includes(selectedItem.status)}
            <AlertTriangle size={15} strokeWidth={2.2} aria-hidden="true" />
          {:else if ['cancelled', 'cancelling'].includes(selectedItem.status)}
            <Ban size={15} strokeWidth={2.2} aria-hidden="true" />
          {:else if ['running', 'dispatching'].includes(selectedItem.status)}
            <LoaderCircle size={15} strokeWidth={2.2} class="spin" aria-hidden="true" />
          {:else}
            <Clock size={15} strokeWidth={2.2} aria-hidden="true" />
          {/if}
          <span>{meta.label}</span>
          {#if selectedItem.stage && selectedItem.stage !== selectedItem.status}
            <span class="job-stage">
              · {selectedItem.stage}{selectedItem.progress !== null ? ` (${selectedItem.progress}%)` : ''}
            </span>
          {/if}
        </span>
      </div>

    <div class="jobs-detail-meta">
      <div>
        <span class="field-label">Started</span>
        <time datetime={selectedItem.created_at}>
          {new Date(selectedItem.created_at).toLocaleString()}
        </time>
      </div>
      <div>
        <span class="field-label">Updated</span>
        <time datetime={selectedItem.updated_at}>
          {new Date(selectedItem.updated_at).toLocaleString()}
        </time>
      </div>
    </div>


    {#if selectedItem.kind === 'device' && selectedItem.status === 'completed'}
      <div class="jobs-detail-section">
        <h3>Inspection result</h3>
        {#if selectedItem.result}
          <dl class="inspection-result">
            <div><dt>Operating system</dt><dd>{selectedItem.result.os || 'Unavailable'}</dd></div>
            <div><dt>Architecture</dt><dd>{selectedItem.result.arch || 'Unavailable'}</dd></div>
            <div><dt>Access mode</dt><dd>{selectedItem.result.mode || 'Unavailable'}</dd></div>
            {#if selectedItem.result.entries != null}
              <div><dt>Workspace entries</dt><dd>{selectedItem.result.entries}</dd></div>
            {/if}
          </dl>
        {:else}
          <p class="jobs-muted">This inspection completed without a saved summary.</p>
        {/if}
      </div>
    {/if}

    <details class="job-reference">
      <summary>Job reference</summary>
      <code>{selectedItem.id}</code>
    </details>

    <div class="jobs-detail-section">
      <h3>Run history</h3>
      {#if selectedItem.kind === 'run'}
        {#if loadingDetail === selectedItem.id && !(runEvents[selectedItem.id]?.length)}
          <p class="jobs-muted">Loading run history…</p>
        {:else if (runEvents[selectedItem.id] || []).length === 0}
          <p class="jobs-muted">No status transitions recorded yet.</p>
        {:else}
          <ul class="run-events">
            {#each runEvents[selectedItem.id] || [] as ev (ev.id)}
              {@const evMeta = statusMeta(ev.status)}
              <li>
                <time datetime={ev.created_at}>{new Date(ev.created_at).toLocaleString()}</time>
                <strong>{evMeta.label}</strong>
                <span>{ev.detail}</span>
              </li>
            {/each}
          </ul>
        {/if}
      {:else}
        <ul class="run-events">
          <li>
            <time datetime={selectedItem.created_at}>{new Date(selectedItem.created_at).toLocaleString()}</time>
            <strong>{meta.label}</strong>
            <span>{selectedItem.stage || 'Device job recorded'}</span>
          </li>
        </ul>
      {/if}
    </div>

    <div class="jobs-detail-section">
      <h3>Artifacts &amp; Outputs</h3>
      {#if selectedItem.kind === 'device'}
        <Artifacts {token} jobId={selectedItem.id} />
      {:else if selectedItem.runProvider === 'kaggle'}
        {#if selectedItem.wandb_status && selectedItem.wandb_status !== 'none'}
          <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;font-size:13px">
            <span class="badge">W&amp;B: {selectedItem.wandb_status}</span>
            <span class="mono">{selectedItem.wandb_project}/{selectedItem.wandb_run_id}</span>
            {#if selectedItem.wandb_artifact_version}
              <span class="mono">({selectedItem.wandb_artifact_version})</span>
            {/if}
            {#if selectedItem.wandb_url}
              <a href={selectedItem.wandb_url} target="_blank" rel="noreferrer">Open in W&amp;B</a>
            {/if}
          </div>
        {/if}
        {#if selectedItem.output_files && selectedItem.output_files.length > 0}
          <ul class="run-events">
            {#each selectedItem.output_files as f, i (i)}
              {@const fname = f.fileName || f.name || 'output'}
              <li class="job-output-row">
                <span class="job-output-meta">
                  <strong class="mono">{fname}</strong>
                  {#if f.totalBytes !== undefined}
                    <span class="mono">{f.totalBytes} bytes</span>
                  {/if}
                </span>
                {#if f.url}
                  <a
                    class="icon-btn job-download-btn"
                    href={f.url}
                    download={fname}
                    target="_blank"
                    rel="noreferrer"
                    aria-label={`Download ${fname}`}
                    title={`Download ${fname}`}
                  >
                    <Download size={14} aria-hidden="true" />
                  </a>
                {/if}
              </li>
            {/each}
          </ul>
        {:else}
          <p class="jobs-muted">No Kaggle output files recorded yet.</p>
        {/if}
      {:else}
        <p class="jobs-muted">
          Artifacts for GitHub Actions runs are stored on the workflow run.
        </p>
      {/if}
    </div>
    </div>
  {/if}
</Dialog>

<PageCard labelledBy="jobs-heading" className="fleet-card">
    <div class="jobs-toolbar">
      <div class="jobs-toolbar-top">
        <h2 id="jobs-heading">Jobs</h2>
        <div class="jobs-toolbar-actions">
          {#if allItems.length > 0}
            <div class="jobs-desktop-filters">
              <select
                class="select"
                bind:value={statusFilter}
                onchange={() => writeUrlState(false)}
                aria-label="Filter jobs by status"
              >
                <option value="all">All statuses</option>
                <option value="queued">Queued</option>
                <option value="dispatching">Dispatching</option>
                <option value="running">Running</option>
                <option value="retrying">Retrying</option>
                <option value="cancelling">Cancelling</option>
                <option value="completed">Completed</option>
                <option value="cancelled">Cancelled</option>
                <option value="interrupted">Interrupted</option>
                <option value="unknown">Unknown</option>
                <option value="failed">Failed</option>
              </select>
              <select
                class="select"
                bind:value={targetFilter}
                onchange={() => writeUrlState(false)}
                aria-label="Filter jobs by target"
              >
                <option value="all">All targets</option>
                {#each targets as id (id)}
                  <option value={id}>{machineNames[id] || id}</option>
                {/each}
              </select>
              {#if activeFilterCount > 0}
                <button type="button" class="btn btn-sm" onclick={clearFilters}>
                  Clear filters
                </button>
              {/if}
            </div>
            <button
              type="button"
              class="btn btn-sm jobs-filter-toggle"
              aria-expanded={filtersOpen}
              onclick={() => (filtersOpen = !filtersOpen)}
            >
              <SlidersHorizontal size={14} strokeWidth={2} aria-hidden="true" />
              <span>Filter</span>
              {#if activeFilterCount > 0}
                <span class="jobs-filter-badge" aria-label={`${activeFilterCount} active filters`}>
                  {activeFilterCount}
                </span>
              {/if}
            </button>
          {/if}
          <button
            type="button"
            class="icon-btn jobs-refresh"
            onclick={() => load()}
            aria-label="Refresh jobs"
            title="Refresh jobs"
          >
            <RefreshCw size={15} strokeWidth={2} aria-hidden="true" />
          </button>
        </div>
      </div>

      {#if allItems.length > 0 && filtersOpen}
        <div class="jobs-filter-drawer">
          <select
            class="select"
            bind:value={statusFilter}
            onchange={() => writeUrlState(false)}
            aria-label="Filter jobs by status"
          >
            <option value="all">All statuses</option>
            <option value="queued">Queued</option>
            <option value="dispatching">Dispatching</option>
            <option value="running">Running</option>
            <option value="retrying">Retrying</option>
            <option value="cancelling">Cancelling</option>
            <option value="completed">Completed</option>
            <option value="cancelled">Cancelled</option>
            <option value="interrupted">Interrupted</option>
            <option value="unknown">Unknown</option>
            <option value="failed">Failed</option>
          </select>
          <select
            class="select"
            bind:value={targetFilter}
            onchange={() => writeUrlState(false)}
            aria-label="Filter jobs by target"
          >
            <option value="all">All targets</option>
            {#each targets as id (id)}
              <option value={id}>{machineNames[id] || id}</option>
            {/each}
          </select>
          {#if activeFilterCount > 0}
            <button type="button" class="btn btn-sm" onclick={clearFilters}>
              Clear filters
            </button>
          {/if}
        </div>
      {/if}
    </div>


    {#if loading}
      <div class="empty-state">
        <LoaderCircle size={24} strokeWidth={1.8} class="spin" color="var(--text-muted)" aria-hidden="true" />
        <strong>Loading jobs…</strong>
      </div>
    {:else if allItems.length === 0}
      <div class="empty-state">
        <ListChecks size={28} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
        <strong>No jobs yet</strong>
        <span>Run a job from a machine workspace or submit a workflow run.</span>
      </div>
    {:else if visibleItems.length === 0}
      <div class="empty-state">
        <strong>No matching jobs</strong>
        <button type="button" class="btn btn-sm" onclick={clearFilters}>
          Clear filters
        </button>
      </div>
    {:else}
      <div class="jobs-wrap">
        <table class="jobs-table">
          <thead>
            <tr>
              <th>Job</th>
              <th>Target</th>
              <th>Status</th>
              <th>Actions</th>
            </tr>
          </thead>
          <tbody>
            {#each visibleItems as item (item.key)}
              {@const meta = statusMeta(item.status)}
              <tr>
                <td>
                  <div class="job-mobile-head">
                    <div class="job-mobile-id">
                      <button type="button" class="job-title-btn" onclick={() => openDetail(item)}>
                        {item.title}
                      </button>
                      <span class="job-mobile-target">{item.targetLabel}</span>
                    </div>
                    <div class="job-mobile-right">
                      <span
                        class="job-status-icon job-status-{item.status}"
                        title={meta.label}
                        aria-label={meta.label}
                      >
                        {#if item.status === 'completed'}
                          <CheckCircle2 size={16} strokeWidth={2.2} aria-hidden="true" />
                        {:else if item.status === 'failed'}
                          <XCircle size={16} strokeWidth={2.2} aria-hidden="true" />
                        {:else if ['unknown', 'interrupted', 'retrying'].includes(item.status)}
                          <AlertTriangle size={16} strokeWidth={2.2} aria-hidden="true" />
                        {:else if ['cancelled', 'cancelling'].includes(item.status)}
                          <Ban size={16} strokeWidth={2.2} aria-hidden="true" />
                        {:else if ['running', 'dispatching'].includes(item.status)}
                          <LoaderCircle size={16} strokeWidth={2.2} class="spin" aria-hidden="true" />
                        {:else}
                          <Clock size={16} strokeWidth={2.2} aria-hidden="true" />
                        {/if}
                      </span>
                      {#if ['queued', 'retrying', 'dispatching', 'running'].includes(item.status)}
                        <button
                          type="button"
                          class="icon-btn job-mobile-action"
                          aria-label="Cancel job"
                          title="Cancel job"
                          onclick={() => cancel(item)}
                          disabled={cancelling !== ''}
                        >
                          <Ban size={15} strokeWidth={2} aria-hidden="true" />
                        </button>
                      {/if}
                      <button
                        type="button"
                        class="icon-btn job-mobile-action"
                        aria-label="Details"
                        title="Details"
                        onclick={() => openDetail(item)}
                      >
                        <File size={15} strokeWidth={2} aria-hidden="true" />
                      </button>
                    </div>
                  </div>
                </td>
                <td class="job-target-cell">
                  <span>{item.targetLabel}</span>
                  <span class="job-provider">{item.provider}</span>
                </td>
                <td class="job-status-cell">
                  <span
                    class="job-status-icon job-status-{item.status}"
                    title={meta.label}
                    aria-label={meta.label}
                  >
                    {#if item.status === 'completed'}
                      <CheckCircle2 size={16} strokeWidth={2.2} aria-hidden="true" />
                    {:else if item.status === 'failed'}
                      <XCircle size={16} strokeWidth={2.2} aria-hidden="true" />
                    {:else if ['unknown', 'interrupted', 'retrying'].includes(item.status)}
                      <AlertTriangle size={16} strokeWidth={2.2} aria-hidden="true" />
                    {:else if ['cancelled', 'cancelling'].includes(item.status)}
                      <Ban size={16} strokeWidth={2.2} aria-hidden="true" />
                    {:else if ['running', 'dispatching'].includes(item.status)}
                      <LoaderCircle size={16} strokeWidth={2.2} class="spin" aria-hidden="true" />
                    {:else}
                      <Clock size={16} strokeWidth={2.2} aria-hidden="true" />
                    {/if}
                  </span>
                </td>
                <td class="job-actions-cell">
                  {#if ['queued', 'retrying', 'dispatching', 'running'].includes(item.status)}
                    <button
                      type="button"
                      class="icon-btn"
                      aria-label="Cancel job"
                      title="Cancel job"
                      onclick={() => cancel(item)}
                      disabled={cancelling !== ''}
                    >
                      <Ban size={15} strokeWidth={2} aria-hidden="true" />
                    </button>
                  {/if}
                  <button
                    type="button"
                    class="icon-btn"
                    aria-label="Details"
                    title="Details"
                    onclick={() => openDetail(item)}
                  >
                    <File size={15} strokeWidth={2} aria-hidden="true" />
                  </button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
</PageCard>

<style>
  .jobs-toolbar {
    padding: 16px 20px;
    display: grid;
    gap: 12px;
  }
  .jobs-toolbar-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-width: 0;
  }
  .jobs-toolbar-top h2 {
    margin: 0;
    font-size: 1rem;
    font-weight: 600;
  }
  .jobs-toolbar :is(.select, .btn, .jobs-refresh) {
    box-sizing: border-box;
    height: var(--console-control-size, 36px);
    min-height: var(--console-control-size, 36px);
  }
  .jobs-refresh { width: var(--console-control-size, 36px); }
  .jobs-desktop-filters .select { max-width: min(200px, 26vw); }
  .jobs-toolbar-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }
  .jobs-desktop-filters {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .jobs-filter-toggle {
    display: none;
    align-items: center;
    gap: 6px;
  }
  .jobs-filter-badge {
    display: inline-grid;
    place-items: center;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    border-radius: 999px;
    background: var(--accent);
    color: var(--bg);
    font-size: 0.72rem;
    font-weight: 700;
  }
  .jobs-filter-drawer {
    display: none;
    gap: 8px;
    padding-top: 4px;
  }
  .jobs-wrap {
    overflow-x: auto;
  }
  .jobs-table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.9rem;
  }
  .jobs-table th,
  .jobs-table td {
    padding: 12px 16px;
    text-align: left;
    border-top: 1px solid var(--border);
    vertical-align: middle;
  }
  .jobs-table th {
    font-size: 0.78rem;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-muted);
    font-weight: 600;
  }
  .job-title-btn {
    background: transparent;
    border: 0;
    padding: 0;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    text-align: left;
    cursor: pointer;
  }
  .job-title-btn:hover {
    text-decoration: underline;
  }
  .job-mobile-meta {
    display: none;
    font-size: 0.82rem;
    color: var(--text-secondary);
    margin-top: 2px;
  }
  .job-status {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-weight: 500;
    flex-wrap: wrap;
  }
  .job-status-attention {
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--surface-hover);
    border: 1px solid var(--border);
  }
  .job-stage {
    color: var(--text-secondary);
    font-weight: 400;
    font-size: 0.84rem;
  }
  .job-status-completed { color: var(--emerald); }
  .job-status-failed,
  .job-status-cancelled { color: var(--rose); }
  .job-status-interrupted,
  .job-status-unknown,
  .job-status-retrying,
  .job-status-cancelling { color: var(--amber, #d97706); }
  .job-status-running,
  .job-status-dispatching { color: var(--accent); }
  .job-provider {
    display: block;
    font-size: 0.78rem;
    color: var(--text-muted);
  }
  .run-events {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 8px;
    font-size: 0.88rem;
  }
  .run-events li {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: baseline;
  }
  .job-actions-cell {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .jobs-detail-card {
    padding: 20px;
    display: grid;
    gap: 18px;
  }
  .jobs-detail-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .jobs-detail-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .jobs-detail-summary {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    padding-bottom: 14px;
    border-bottom: 1px solid var(--border);
  }
  .jobs-detail-kicker {
    font-size: 0.8rem;
    color: var(--text-muted);
    margin-bottom: 4px;
  }
  .jobs-detail-title {
    margin: 0;
    font-size: 1.15rem;
    font-weight: 600;
  }
  .jobs-detail-meta {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    gap: 12px;
    font-size: 0.88rem;
  }
  .jobs-detail-meta .field-label {
    display: block;
    margin-bottom: 2px;
  }
  .jobs-detail-section {
    display: grid;
    gap: 10px;
    padding-top: 12px;
    border-top: 1px solid var(--border);
  }
  .jobs-detail-section h3 {
    margin: 0;
    font-size: 0.92rem;
    font-weight: 600;
  }
  .jobs-muted {
    margin: 0;
    font-size: 0.88rem;
    color: var(--text-muted);
  }
  :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to { transform: rotate(360deg); }
  }
  @media (prefers-reduced-motion: reduce) {
    :global(.spin) { animation: none; }
  }
  .job-status-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    flex: none;
  }
  .job-mobile-head { display: contents; }
  .job-mobile-id { display: contents; }
  .job-mobile-target { display: none; }
  .job-mobile-right { display: none; }
  @media (max-width: 720px) {
    .jobs-toolbar {
      padding: 14px 16px;
    }
    .jobs-desktop-filters {
      display: none;
    }
    .jobs-filter-toggle {
      display: inline-flex;
    }
    .jobs-filter-drawer {
      display: grid;
      grid-template-columns: 1fr;
    }
    .jobs-table thead { display: none; }
    .jobs-table,
    .jobs-table tbody,
    .jobs-table tr,
    .jobs-table td {
      display: block;
      width: 100%;
    }
    .jobs-table tr {
      border-top: 1px solid var(--border);
      padding: 10px 16px;
    }
    .jobs-table td {
      border-top: 0;
      padding: 4px 0;
    }
    .jobs-wrap { overflow-x: hidden; }
    .job-mobile-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 10px;
      width: 100%;
      min-width: 0;
    }
    .job-mobile-id {
      display: grid;
      gap: 2px;
      flex: 1;
      min-width: 0;
    }
    .job-title-btn {
      min-width: 0;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    .job-mobile-target {
      display: block;
      font-size: 12px;
      color: var(--text-muted);
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    .job-mobile-right {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      flex: none;
    }
    .job-mobile-action {
      width: 34px;
      height: 34px;
    }
    .jobs-table td.job-target-cell,
    .jobs-table td.job-status-cell,
    .jobs-table td.job-actions-cell {
      display: none;
    }
  }
  .inspection-result { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 130px), 1fr)); gap: 12px; margin: 0; }
  .inspection-result dt { color: var(--text-secondary); font-size: 12px; }
  .inspection-result dd { margin: 3px 0 0; font-weight: 600; }
  .job-reference { margin: 0 20px 12px; color: var(--text-secondary); font-size: 13px; }
  .job-reference summary { width: fit-content; cursor: pointer; }
  .job-reference code { display: block; margin-top: 5px; overflow-wrap: anywhere; }
  .job-output-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .job-output-meta {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .job-download-btn {
    text-decoration: none;
    color: var(--text-secondary);
    flex-shrink: 0;
  }
</style>
