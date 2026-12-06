<script>
  import { notify } from './notifications.js';
  import { Play } from '@lucide/svelte';
  import Artifacts from './Artifacts.svelte';

  let { token, device, online } = $props();
  let jobs = $state([]);
  let error = $state('');
  let loading = $state(true);
  let submitting = $state(false);
  let cancelling = $state('');
  let artifactJob = $state('');
  let requestKey = $state('');
  let kind = $state('inspect');
  let priority = $state(0);
  let delay = $state(0);

  async function load(signal) {
    try {
      const response = await fetch('/api/jobs', {
        headers: { Authorization: `Bearer ${token}` },
        signal
      });
      if (!response.ok) throw new Error('Could not load device jobs.');
      const data = await response.json();
      if (!signal?.aborted) {
        jobs = data.jobs;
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

  async function change(path, data) {
    const response = await fetch(path, {
      method: 'POST',
      headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
      body: data === undefined ? undefined : JSON.stringify(data)
    });
    const result = await response.json();
    if (!response.ok) throw new Error(result.error || 'Could not update the job.');
  }

  async function submit() {
    if (!online || submitting) return;
    submitting = true;
    error = '';
    requestKey ||= crypto.randomUUID();
    try {
      await change('/api/jobs', { device, idempotency_key: requestKey, kind, priority, delay_seconds: delay ?? 0 });
      requestKey = '';
      await load();
    } catch (exception) {
      notify(exception.message, 'error');
    } finally {
      submitting = false;
    }
  }

  async function cancel(id) {
    cancelling = id;
    error = '';
    try {
      await change(`/api/jobs/${encodeURIComponent(id)}/cancel`);
    } catch (exception) {
      notify(exception.message, 'error');
    } finally {
      await load();
      cancelling = '';
    }
  }

  $effect(() => {
    const controller = new AbortController();
    load(controller.signal);
    const interval = setInterval(() => load(controller.signal), 3000);
    return () => {
      clearInterval(interval);
      controller.abort();
    };
  });
</script>

<section class="device-job-workspace" aria-label="Device jobs">
  <form class="job-create" onsubmit={(event) => { event.preventDefault(); submit(); }}>
    <div class="job-create-main">
      <label>
        Inspection type
        <select class="input" bind:value={kind} disabled={!online || submitting} onchange={() => requestKey = ''}>
          <option value="inspect">Standard</option><option value="deep">Deep</option>
        </select>
      </label>
      <button
        class="icon-btn btn-primary job-start-btn"
        type="submit"
        disabled={!online || submitting}
        title={submitting ? 'Starting inspection…' : 'Start inspection'}
        aria-label={submitting ? 'Starting inspection…' : 'Start inspection'}
      >
        <Play size={16} aria-hidden="true" />
      </button>
    </div>
    <details class="job-advanced">
      <summary>Scheduling options</summary>
      <div>
        <label>
          Priority
          <select class="input" bind:value={priority} disabled={!online || submitting} onchange={() => requestKey = ''}>
            <option value={-1}>Low</option><option value={0}>Normal</option><option value={1}>High</option>
          </select>
        </label>
        <label>
          Delay in seconds
          <input class="input" type="number" min="0" max="300" bind:value={delay} disabled={!online || submitting}
                 oninput={() => requestKey = ''} />
        </label>
      </div>
    </details>
    {#if !online}<p>Connect this device to start an inspection.</p>{/if}
  </form>

  <div class="device-job-history">
    <h2>Inspection history</h2>
    {#if loading}
      <p role="status">Loading jobs…</p>
    {:else if !jobs.some(job => job.device_id === device)}
      <p>No device jobs yet.</p>
    {:else}
      <ul class="device-job-list">
        {#each jobs.filter(job => job.device_id === device) as job (job.id)}
          <li>
            <div class="device-job-row">
              <div class="device-job-summary">
                <div class="device-job-title">
                  <span class="status-dot" data-state={job.status} aria-hidden="true"></span>
                  <strong>{job.kind === 'deep' ? 'Deep inspection' : 'Standard inspection'}</strong>
                  <span class="device-job-state">{job.status}</span>
                </div>
                <div class="device-job-meta">
                  <time datetime={job.created_at}>{new Date(job.created_at).toLocaleString()}</time>
                  {#if ['queued', 'retrying', 'running'].includes(job.status)}
                    <span>{job.stage} · {job.progress}%</span>
                  {/if}
                  {#if job.status === 'retrying' || (job.status === 'queued' && job.delay_seconds)}
                    <span>Eligible <time datetime={job.available_at}>{new Date(job.available_at).toLocaleString()}</time></span>
                  {/if}
                  {#if job.attempt > 1}<span>Attempt {job.attempt}</span>{/if}
                  {#if job.finished_at}
                    <span>Finished <time datetime={job.finished_at}>{new Date(job.finished_at).toLocaleString()}</time></span>
                  {/if}
                  {#if job.result?.os}
                    <span>{job.result.os} / {job.result.arch}{job.result.entries != null ? ' · ' + job.result.entries + ' entries' : ''}</span>
                  {/if}
                </div>
              </div>
              <div class="device-job-actions">
                <button class="btn btn-sm" aria-expanded={artifactJob === job.id}
                        onclick={() => artifactJob = artifactJob === job.id ? '' : job.id}>Artifacts</button>
                {#if ['queued', 'retrying', 'running'].includes(job.status)}
                  <button class="btn btn-sm" onclick={() => cancel(job.id)} disabled={cancelling !== ''}>Cancel job</button>
                {/if}
              </div>
            </div>
            {#if artifactJob === job.id}
              <Artifacts {token} jobId={job.id} />
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</section>

<style>
  .device-job-workspace { display: grid; gap: 22px; padding: clamp(12px, 3vw, 24px); }
  .job-create { display: grid; gap: 12px; padding-bottom: 18px; border-bottom: 1px solid var(--border); }
  .job-create-main { display: flex; flex-wrap: wrap; align-items: end; gap: 10px; }
  label { display: grid; gap: 5px; color: var(--text-secondary); font-size: 13px; }
  .job-create-main label, .job-advanced label { min-width: 130px; }
  .job-create-main :is(select, button), .job-advanced .input { height: 38px; min-height: 38px; box-sizing: border-box; }
  .job-start-btn {
    width: 38px;
    flex: none;
    background: var(--primary);
    border-color: var(--primary);
    color: var(--primary-text);
  }
  .job-start-btn:hover:not(:disabled) {
    background: var(--primary);
    border-color: var(--primary);
    color: var(--primary-text);
    opacity: 0.9;
  }
  .job-advanced summary { cursor: pointer; width: fit-content; color: var(--text-secondary); font-size: 13px; }
  .job-advanced > div { display: flex; flex-wrap: wrap; gap: 10px; margin-top: 10px; }
  .job-create p, .device-job-history > p { margin: 0; color: var(--text-secondary); }
  .device-job-history h2 { margin: 0 0 12px; font-size: 16px; }
  .device-job-list { list-style: none; padding: 0; margin: 0; }
  .device-job-list li { border-top: 1px solid var(--border); padding-block: 12px; }
  .device-job-row { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 10px; }
  .device-job-summary { min-width: 0; }
  .device-job-title, .device-job-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 9px; }
  .device-job-state { color: var(--text-secondary); text-transform: capitalize; }
  .device-job-meta { display: flex; flex-wrap: wrap; gap: 5px 12px; margin-top: 5px; color: var(--text-secondary); font-size: 12px; }
  @media (max-width: 680px) {
    .job-create-main label { flex: 1 1 125px; min-width: 0; }
    .job-create-main :is(select, button), .device-job-actions button { height: 44px; min-height: 44px; }
    .job-start-btn { width: 44px; }
  }
</style>
