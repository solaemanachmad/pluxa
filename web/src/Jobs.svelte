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
  let loading = $state(true);
  let error = $state('');
  let statusFilter = $state('all');
  let targetFilter = $state('all');
  let cancelling = $state('');
  let artifactJob = $state('');

  const machineNames = $derived(
    Object.fromEntries(machines.map((m) => [m.device_id, m.name || m.device_id]))
  );

  const targets = $derived(
    Array.from(new Set(jobs.map((j) => j.device_id))).sort()
  );

  const visibleJobs = $derived(
    jobs.filter((job) => {
      if (statusFilter !== 'all' && job.status !== statusFilter) return false;
      if (targetFilter !== 'all' && job.device_id !== targetFilter) return false;
      return true;
    })
  );

  async function load(signal) {
    try {
      const response = await fetch('/api/jobs', {
        headers: { Authorization: `Bearer ${token}` },
        signal,
      });
      if (!response.ok) throw new Error('Could not load jobs.');
      const data = await response.json();
      if (!signal?.aborted) {
        jobs = data.jobs || [];
        error = '';
      }
    } catch (exception) {
      if (!signal?.aborted) error = exception.message;
    } finally {
      if (!signal?.aborted) loading = false;
    }
  }

  async function cancel(id) {
    cancelling = id;
    error = '';
    try {
      const response = await fetch(`/api/jobs/${encodeURIComponent(id)}/cancel`, {
        method: 'POST',
        headers: { Authorization: `Bearer ${token}` },
      });
      const result = await response.json();
      if (!response.ok) throw new Error(result.error || 'Could not cancel job.');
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
      {#if jobs.length > 0}
        <select class="select" bind:value={statusFilter} aria-label="Filter jobs by status">
          <option value="all">All statuses</option>
          <option value="queued">Queued</option>
          <option value="running">Running</option>
          <option value="retrying">Retrying</option>
          <option value="cancelling">Cancelling</option>
          <option value="completed">Completed</option>
          <option value="cancelled">Cancelled</option>
          <option value="interrupted">Interrupted</option>
          <option value="failed">Failed</option>
        </select>
        <select class="select" bind:value={targetFilter} aria-label="Filter jobs by target">
          <option value="all">All machines</option>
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
  {:else if jobs.length === 0}
    <div class="empty-state">
      <ListChecks size={28} strokeWidth={1.6} aria-hidden="true" />
      <strong>No jobs yet</strong>
      <p>Open a machine to run an inspection job.</p>
    </div>
  {:else if visibleJobs.length === 0}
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
          {#each visibleJobs as job (job.id)}
            <tr>
              <td class="job-title-cell">
                <strong>{job.kind === 'deep' ? 'Deep inspection' : 'Device inspection'}</strong>
                <span class="job-mobile-meta">
                  {machineNames[job.device_id] || job.device_id} · {job.status}
                </span>
              </td>
              <td class="job-target-cell">{machineNames[job.device_id] || job.device_id}</td>
              <td>
                <span class="job-status job-status-{job.status}">
                  {#if job.status === 'completed'}
                    <CircleCheck size={14} strokeWidth={2} aria-hidden="true" />
                  {:else if job.status === 'failed' || job.status === 'cancelled'}
                    <CircleX size={14} strokeWidth={2} aria-hidden="true" />
                  {:else if job.status === 'interrupted'}
                    <CircleAlert size={14} strokeWidth={2} aria-hidden="true" />
                  {:else if job.status === 'running' || job.status === 'cancelling'}
                    <LoaderCircle size={14} strokeWidth={2} class="spin" aria-hidden="true" />
                  {:else}
                    <Clock size={14} strokeWidth={2} aria-hidden="true" />
                  {/if}
                  <span>{job.status}</span>
                  {#if job.stage && job.stage !== job.status}
                    <span>· {job.stage} ({job.progress ?? 0}%)</span>
                  {/if}
                </span>
              </td>
              <td>
                <time datetime={job.created_at}>
                  {new Date(job.created_at).toLocaleString()}
                </time>
              </td>
              <td class="job-actions-cell">
                {#if ['queued', 'retrying', 'running'].includes(job.status)}
                  <button
                    type="button"
                    class="btn btn-sm"
                    onclick={() => cancel(job.id)}
                    disabled={cancelling !== ''}
                  >
                    Cancel
                  </button>
                {/if}
                <button
                  type="button"
                  class="btn btn-sm"
                  aria-expanded={artifactJob === job.id}
                  onclick={() => (artifactJob = artifactJob === job.id ? '' : job.id)}
                >
                  <File size={14} strokeWidth={2} aria-hidden="true" />
                  Artifacts
                </button>
              </td>
            </tr>
            {#if artifactJob === job.id}
              <tr class="job-artifacts-row">
                <td colspan="5">
                  <Artifacts {token} jobId={job.id} />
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
  .job-status-interrupted { color: var(--amber, #d97706); }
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
