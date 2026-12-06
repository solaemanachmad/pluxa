<script>
  import { notify } from './notifications.js';
  let { token, jobId = null } = $props();
  const chunkSize = 1024 * 1024;
  const maxSize = 25 * chunkSize;
  let artifacts = $state([]);
  let notice = $state('');
  let busy = $state(false);
  let input = $state();

  async function api(path, options = {}) {
    const response = await fetch(`/api/artifacts${path}`, {
      ...options,
      headers: { Authorization: `Bearer ${token}`, ...options.headers }
    });
    if (!response.ok) {
      const problem = await response.json().catch(() => null);
      throw new Error(problem?.error || 'Artifact request failed.');
    }
    return response;
  }

  async function refresh() {
    const data = await (await api('')).json();
    artifacts = data.artifacts.filter(item => !jobId || item.job_id === jobId);
    return artifacts;
  }

  async function digest(data) {
    const hash = await crypto.subtle.digest('SHA-256', data);
    return Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
  }

  async function upload(event) {
    const file = event.currentTarget.files?.[0];
    if (!file || busy) return;
    event.currentTarget.value = '';
    busy = true;
    notice = 'Checking file integrity…';
    try {
      if (file.size > maxSize) throw new Error('Maximum file size is 25 MiB.');
      const sha256 = await digest(await file.arrayBuffer());
      const current = await refresh();
      let artifact = current.find(item =>
        !item.completed && item.name === file.name && item.size === file.size && item.sha256 === sha256
      );
      if (!artifact) {
        const response = await api('', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ name: file.name, size: file.size, sha256, job_id: jobId })
        });
        ({ artifact } = await response.json());
      }
      while (artifact.received < artifact.size) {
        const position = artifact.received;
        notice = `Uploading ${Math.floor(position * 100 / artifact.size)}%`;
        const response = await api(`/${artifact.id}/chunks/${position}`, {
          method: 'PUT',
          headers: { 'Content-Type': 'application/octet-stream' },
          body: file.slice(position, position + chunkSize)
        });
        ({ artifact } = await response.json());
        if (artifact.received <= position) throw new Error('Upload made no progress.');
      }
      await api(`/${artifact.id}/finalize`, { method: 'POST' });
      await refresh();
      notify('Upload verified.');
    } catch (error) {
      notify(error.message, 'error');
      await refresh().catch(() => {});
    } finally {
      notice = '';
      busy = false;
    }
  }

  async function discard(artifact) {
    if (busy || !window.confirm(`Discard the incomplete upload for ${artifact.name}?`)) return;
    busy = true;
    try {
      await api(`/${artifact.id}`, { method: 'DELETE' });
      await refresh();
      notify('Incomplete upload discarded.');
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      busy = false;
    }
  }

  async function download(artifact) {
    if (busy) return;
    busy = true;
    notice = 'Downloading…';
    try {
      const parts = [];
      for (let offset = 0; offset < artifact.size;) {
        const response = await api(`/${artifact.id}/chunks/${offset}`);
        const part = await response.arrayBuffer();
        if (!part.byteLength || offset + part.byteLength > artifact.size) {
          throw new Error('Unexpected artifact length.');
        }
        parts.push(part);
        offset += part.byteLength;
        notice = `Downloading ${Math.floor(offset * 100 / artifact.size)}%`;
      }
      const file = new Blob(parts, { type: 'application/octet-stream' });
      if (await digest(await file.arrayBuffer()) !== artifact.sha256) {
        throw new Error('Download integrity check failed.');
      }
      const url = URL.createObjectURL(file);
      const link = document.createElement('a');
      link.href = url;
      link.download = artifact.name;
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      notify('Download verified.');
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      notice = '';
      busy = false;
    }
  }

  $effect(() => {
    refresh().catch(error => { notify(error.message, 'error'); });
  });
</script>

<section class="card">
  <div class="card-body">
    <input type="file" bind:this={input} hidden onchange={upload} />
    <button class="btn btn-primary" onclick={() => input?.click()} disabled={busy}>Upload or resume file</button>
    {#if busy && notice}<p role="status">{notice}</p>{/if}
    {#if artifacts.length === 0}
      <p>{jobId ? 'No artifacts attached to this job.' : 'No artifacts yet.'}</p>
    {:else}
      <ul>
        {#each artifacts as artifact (artifact.id)}
          <li>
            <strong>{artifact.name}</strong>
            {#if artifact.completed}
              <button class="btn btn-sm" onclick={() => download(artifact)} disabled={busy}>Download</button>
            {:else}
              <span> · {artifact.received} of {artifact.size} bytes. Select the same file to resume.</span>
              <button class="btn btn-sm" onclick={() => discard(artifact)} disabled={busy}>Discard</button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</section>
