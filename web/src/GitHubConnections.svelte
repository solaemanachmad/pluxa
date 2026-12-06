<script>
  import { notify } from './notifications.js';
  import { onMount } from 'svelte';
  import { ChevronDown, ChevronRight, Plus, Trash2 } from '@lucide/svelte';
  import Dialog from './Dialog.svelte';

  let { token, embedded = false } = $props();
  let connections = $state([]);
  let loading = $state(true);
  let expanded = $state(false);
  let adding = $state(false);
  let busy = $state(false);
  let label = $state('');
  let pat = $state('');

  async function request(suffix = '', method = 'GET', data) {
    const res = await fetch('/api/github/connections' + suffix, {
      method,
      headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
      body: data ? JSON.stringify(data) : undefined,
    });
    const body = await res.json();
    if (!res.ok) throw new Error(body.error || 'Could not update GitHub connections.');
    return body;
  }

  async function load() {
    try {
      const res = await request();
      connections = res.connections || [];
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      loading = false;
    }
  }

  async function save(e) {
    e.preventDefault();
    if (busy) return;
    busy = true;
    try {
      const res = await request('', 'POST', { label: label.trim(), token: pat.trim() });
      notify(`Connected GitHub @${res.connection.github_username}.`);
      label = '';
      pat = '';
      adding = false;
      await load();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  async function disconnect(conn) {
    if (!confirm(`Disconnect GitHub account "${conn.label}"?`)) return;
    busy = true;
    try {
      await request('/' + encodeURIComponent(conn.id), 'DELETE');
      notify('GitHub connection removed.');
      await load();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  onMount(load);
</script>

<section class={embedded ? 'gh-connections embedded-conn' : 'card gh-connections'} aria-labelledby="gh-heading">
  <div class="card-head">
    <button
      type="button"
      class="collapse-head-btn"
      aria-expanded={expanded}
      onclick={() => (expanded = !expanded)}
    >
      {#if expanded}
        <ChevronDown size={15} aria-hidden="true" />
      {:else}
        <ChevronRight size={15} aria-hidden="true" />
      {/if}
      <svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor" aria-hidden="true">
        <path d="M12 .5C5.65.5.5 5.65.5 12a11.5 11.5 0 0 0 7.86 10.91c.58.11.79-.25.79-.55 0-.27-.01-1-.02-1.96-3.2.7-3.88-1.54-3.88-1.54-.52-1.33-1.28-1.69-1.28-1.69-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.24-1.28-5.24-5.68 0-1.25.45-2.28 1.19-3.08-.12-.29-.52-1.46.11-3.04 0 0 .97-.31 3.16 1.18a10.9 10.9 0 0 1 5.76 0c2.19-1.49 3.16-1.18 3.16-1.18.63 1.58.23 2.75.11 3.04.74.8 1.19 1.83 1.19 3.08 0 4.41-2.69 5.39-5.25 5.67.41.36.78 1.07.78 2.15 0 1.55-.01 2.8-.01 3.18 0 .31.21.67.8.55A11.5 11.5 0 0 0 23.5 12C23.5 5.65 18.35.5 12 .5z"/>
      </svg>
      <span id="gh-heading">GitHub accounts</span>
      <span class="badge">{connections.length}</span>
    </button>
    <button
      type="button"
      class="icon-btn btn-primary"
      disabled={busy}
      aria-label="Add account"
      title="Add account"
      onclick={() => {
        label = '';
        pat = '';
        adding = true;
      }}
    >
      <Plus size={16} aria-hidden="true" />
    </button>
  </div>

  <Dialog open={adding} title="Add GitHub account" maxWidth="440px" onClose={() => { if (!busy) { adding = false; pat = ''; } }}>
    <form class="gh-form modal-form" onsubmit={save}>
      <label>
        Connection name
        <input class="input" bind:value={label} placeholder="Personal / Work" maxlength="64" required />
      </label>
      <label>
        Personal Access Token
        <input
          class="input"
          type="password"
          bind:value={pat}
          placeholder="github_pat_... or ghp_..."
          maxlength="512"
          autocomplete="off"
          required
        />
      </label>
      <div class="dialog-actions">
        <button type="button" class="btn btn-sm" disabled={busy} onclick={() => { adding = false; pat = ''; }}>Cancel</button>
        <button type="submit" class="btn btn-sm btn-primary" disabled={busy}>
          {busy ? 'Verifying…' : 'Verify & save'}
        </button>
      </div>
    </form>
  </Dialog>

  {#if expanded}
  <div class="card-body">
    <p class="gh-sub">
      Connect GitHub so Pluxa can list your private repositories and resolve exact commit SHAs for Kaggle runs.
    </p>

    {#if loading}
      <p role="status">Loading GitHub accounts…</p>
    {:else if connections.length === 0}
      <p>No GitHub accounts connected.</p>
    {:else if connections.length > 0}
      <ul>
        {#each connections as conn (conn.id)}
          <li>
            <div class="gh-info">
              <strong>
                {conn.label}
                <span class="mono" style="font-weight:400;color:var(--emerald)">@{conn.github_username}</span>
              </strong>
              {#if conn.checked_at}
                <span>Verified <time datetime={conn.checked_at}>{new Date(conn.checked_at).toLocaleString()}</time></span>
              {/if}
            </div>
            <button
              type="button"
              class="icon-btn"
              aria-label={`Disconnect ${conn.label}`}
              title="Disconnect"
              onclick={() => disconnect(conn)}
              disabled={busy}
            >
              <Trash2 size={15} aria-hidden="true" />
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  {/if}
</section>

<style>
  .gh-connections { margin-bottom: 16px; }
  .collapse-head-btn { display: inline-flex; align-items: center; gap: 8px; background: transparent; border: 0; padding: 0; color: inherit; font: inherit; font-weight: 600; font-size: 14px; cursor: pointer; }
  .gh-sub { margin: 0 0 12px; color: var(--text-secondary); font-size: 13px; }
  .gh-form { display: grid; justify-items: start; gap: 12px; max-width: 400px; margin-bottom: 16px; }
  .gh-form label { display: grid; width: 100%; gap: 5px; font-size: 13px; }
  ul { padding: 0; margin: 0; list-style: none; }
  li { display: flex; justify-content: space-between; align-items: center; gap: 10px; padding-block: 10px; border-bottom: 1px solid var(--border); }
  li:last-child { border-bottom: 0; }
  .gh-info { display: grid; gap: 2px; }
  .gh-info span, p { color: var(--text-secondary); font-size: 13px; }
</style>
