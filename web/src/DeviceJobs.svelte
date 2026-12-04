<script>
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
      if (!signal?.aborted) jobs = data.jobs;
    } catch (exception) {
      if (!signal?.aborted) error = exception.message;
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
      error = exception.message;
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
      error = exception.message;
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

<section class="card">
  <div class="card-body">
    <label>
      Inspection
      <select class="input" bind:value={kind} disabled={submitting} onchange={() => requestKey = ''}>
        <option value="inspect">Standard</option><option value="deep">Deep</option>
      </select>
    </label>
    <label>
      Priority
      <select class="input" bind:value={priority} disabled={!online || submitting} onchange={() => requestKey = ''}>
        <option value={-1}>Low</option><option value={0}>Normal</option><option value={1}>High</option>
      </select>
    </label>
    <label>
      Delay (seconds)
      <input class="input" type="number" min="0" max="300" bind:value={delay} disabled={!online || submitting}
             oninput={() => requestKey = ''} />
    </label>
    <button class="btn btn-primary" onclick={submit} disabled={!online || submitting}>
      {submitting ? 'Submitting…' : 'Inspect device'}
    </button>
    {#if !online}<p>Connect this device to start a new inspection.</p>{/if}
    {#if error}<p role="alert">{error}</p>{/if}
    {#if loading}
      <p role="status">Loading jobs…</p>
    {:else if !jobs.some(job => job.device_id === device)}
      <p>No device jobs yet.</p>
    {:else}
      <ul>
        {#each jobs.filter(job => job.device_id === device) as job (job.id)}
          <li>
            <time datetime={job.created_at}>{new Date(job.created_at).toLocaleString()}</time>
            <span class="status-dot" data-state={job.status} role="img" aria-label={job.status} title={job.status}></span>
            <span> · {job.stage} ({job.progress}%){job.attempt ? ` · Attempt ${job.attempt}` : ''}</span>
            {#if job.status === 'retrying' || (job.status === 'queued' && job.delay_seconds)}
              <span> · Eligible <time datetime={job.available_at}>{new Date(job.available_at).toLocaleString()}</time></span>
            {/if}
            {#if job.finished_at}
              <span> · Finished <time datetime={job.finished_at}>{new Date(job.finished_at).toLocaleString()}</time></span>
            {/if}
            {#if job.result?.os}
              <span> · {job.result.os} / {job.result.arch}{job.result.entries !== undefined && job.result.entries !== null ? ` · ${job.result.entries} entries` : ''}</span>
            {/if}
            {#if ['queued', 'retrying', 'running'].includes(job.status)}
              <button class="btn btn-sm" onclick={() => cancel(job.id)} disabled={cancelling !== ''}>Cancel</button>
            {/if}
            <button class="btn btn-sm" aria-expanded={artifactJob === job.id}
                    onclick={() => artifactJob = artifactJob === job.id ? '' : job.id}>Artifacts</button>
            {#if artifactJob === job.id}
              <Artifacts {token} jobId={job.id} />
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</section>
