<script>
  import {
    CircleAlert,
    CircleCheck,
    CircleX,
    Clock,
    File,
    ListChecks,
    LoaderCircle,
    RefreshCw,
  } from '@lucide/svelte';
  import Artifacts from './Artifacts.svelte';

  let { token, machines = [] } = $props();

  let jobs = $state([]);
  let runs = $state([]);
  let loading = $state(true);
  let error = $state('');
  let statusFilter = $state('all');
  let targetFilter = $state('all');
  let cancelling = $state('');
  let artifactJob = $state('');
  let runEvents = $state({});
  let openRun = $state('');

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
      status: j.status,
      stage: j.stage,
      progress: j.progress ?? 0,
      created_at: j.created_at,
    })),
    ...runs.map((r) => ({
      key: `run:${r.id}`,
      id: r.id,
      kind: 'run',
      title: `${r.workflow} @ ${r.revision.slice(0, 7)}`,
      targetId: r.target,
      targetLabel: r.target,
      provider: 'GitHub Actions',
      status: r.status,
      stage: r.external_id ? `run #${r.external_id}` : r.correlation_id,
      progress: null,
      created_at: r.created_at,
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
      if (!signal?.aborted) error = exception.message;
    } finally {
      if (!signal?.aborted) loading = false;
    }
  }

  async function toggleRunDetail(id) {
    if (openRun === id) {
      openRun = '';
      return;
    }
    openRun = id;
    try {
      const res = await fetch(`/api/runs/${encodeURIComponent(id)}`, {
        headers: { Authorization: `Bearer ${token}` },
      });
      if (res.ok) {
        const data = await res.json();
        runEvents = { ...runEvents, [id]: data.events || [] };
      }
    } catch {}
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
      error = exception.message;
    } finally {
      await load();
      cancelling = '';
    }
  }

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

<section class="card fleet-card" aria-labelledby="jobs-heading">
  <div class="fleet-toolbar">
    <h2 id="jobs-heading">Jobs</h2>
    <div class="fleet-tools">
      {#if allItems.length > 0}
        <select class="select" bind:value={statusFilter} aria-label="Filter jobs by status">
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
        <select class="select" bind:value={targetFilter} aria-label="Filter jobs by target">
          <option value="all">All targets</option>
          {#each targets as id (id)}
            <option value={id}>{machineNames[id] || id}</option>
          {/each}
        </select>
        {#if statusFilter !== 'all' || targetFilter !== 'all'}
          <button
            type="button"
            class="btn btn-sm"
            onclick={() => {
              statusFilter = 'all';
              targetFilter = 'all';
            }}
          >
            Clear filters
          </button>
        {/if}
      {/if}
      <button
        type="button"
        class="btn btn-sm fleet-refresh"
        onclick={() => load()}
        aria-label="Refresh jobs"
        title="Refresh jobs"
      >
        <RefreshCw size={15} strokeWidth={2} aria-hidden="true" />
      </button>
    </div>
  </div>

  {#if error}
    <p class="jobs-error" role="alert">{error}</p>
  {/if}

  {#if loading}
    <div class="empty-state" role="status">
      <LoaderCircle size={24} strokeWidth={1.8} class="spin" aria-hidden="true" />
      <strong>Loading jobs…</strong>
    </div>
  {:else if allItems.length === 0}
    <div class="empty-state">
      <ListChecks size={28} strokeWidth={1.6} aria-hidden="true" />
      <strong>No jobs yet</strong>
      <p>Open a machine to run an inspection job.</p>
    </div>
  {:else if visibleItems.length === 0}
    <div class="empty-state">
      <strong>No jobs match your filters</strong>
      <button
        type="button"
        class="btn btn-sm"
        onclick={() => {
          statusFilter = 'all';
          targetFilter = 'all';
        }}
      >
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
            <th>Started</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each visibleItems as item (item.key)}
            <tr>
              <td class="job-title-cell">
                <strong>{item.title}</strong>
                <span class="job-mobile-meta">
                  {item.provider} · {item.targetLabel} · {item.status}
                </span>
              </td>
              <td class="job-target-cell">
                <span>{item.targetLabel}</span>
                <small class="job-provider">{item.provider}</small>
              </td>
              <td>
                <span class="job-status job-status-{item.status}">
                  {#if item.status === 'completed'}
                    <CircleCheck size={14} strokeWidth={2} aria-hidden="true" />
                  {:else if item.status === 'failed' || item.status === 'cancelled'}
                    <CircleX size={14} strokeWidth={2} aria-hidden="true" />
                  {:else if item.status === 'interrupted' || item.status === 'unknown'}
                    <CircleAlert size={14} strokeWidth={2} aria-hidden="true" />
                  {:else if item.status === 'running' || item.status === 'dispatching' || item.status === 'cancelling'}
                    <LoaderCircle size={14} strokeWidth={2} class="spin" aria-hidden="true" />
                  {:else}
                    <Clock size={14} strokeWidth={2} aria-hidden="true" />
                  {/if}
                  <span>{item.status}</span>
                  {#if item.stage && item.stage !== item.status}
                    <span>
                      · {item.stage}{item.progress !== null ? ` (${item.progress}%)` : ''}
                    </span>
                  {/if}
                </span>
              </td>
              <td>
                <time datetime={item.created_at}>
                  {new Date(item.created_at).toLocaleString()}
                </time>
              </td>
              <td class="job-actions-cell">
                {#if ['queued', 'retrying', 'dispatching', 'running'].includes(item.status)}
                  <button
                    type="button"
                    class="btn btn-sm"
                    onclick={() => cancel(item)}
                    disabled={cancelling !== ''}
                  >
                    Cancel
                  </button>
                {/if}
                {#if item.kind === 'device'}
                  <button
                    type="button"
                    class="btn btn-sm"
                    aria-expanded={artifactJob === item.id}
                    onclick={() => (artifactJob = artifactJob === item.id ? '' : item.id)}
                  >
                    <File size={14} strokeWidth={2} aria-hidden="true" />
                    Artifacts
                  </button>
                {:else}
                  <button
                    type="button"
                    class="btn btn-sm"
                    aria-expanded={openRun === item.id}
                    onclick={() => toggleRunDetail(item.id)}
                  >
                    History
                  </button>
                {/if}
              </td>
            </tr>
            {#if item.kind === 'device' && artifactJob === item.id}
              <tr class="job-artifacts-row">
                <td colspan="5">
                  <Artifacts {token} jobId={item.id} />
                </td>
              </tr>
            {:else if item.kind === 'run' && openRun === item.id}
              <tr class="job-artifacts-row">
                <td colspan="5">
                  <ul class="run-events">
                    {#each runEvents[item.id] || [] as ev (ev.id)}
                      <li>
                        <time datetime={ev.created_at}>{new Date(ev.created_at).toLocaleTimeString()}</time>
                        <strong>{ev.status}</strong>
                        <span>{ev.detail}</span>
                      </li>
                    {/each}
                  </ul>
                </td>
              </tr>
            {/if}
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>

<style>
  .jobs-error {
    margin: 0 20px 12px;
    color: var(--rose);
    font-size: 0.9rem;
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
    text-transform: capitalize;
  }
  .job-status-completed { color: var(--emerald); }
  .job-status-failed,
  .job-status-cancelled { color: var(--rose); }
  .job-status-interrupted,
  .job-status-unknown { color: var(--amber, #d97706); }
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
    gap: 6px;
    font-size: 0.85rem;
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
  .job-artifacts-row td {
    background: var(--bg-subtle, rgba(128, 128, 128, 0.04));
    padding: 14px 20px;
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
  @media (max-width: 720px) {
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
      padding: 12px 16px;
    }
    .jobs-table td {
      border-top: 0;
      padding: 4px 0;
    }
    .job-target-cell { display: none; }
    .job-mobile-meta { display: block; }
  }
</style>
