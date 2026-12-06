<script>
  import { notify } from './notifications.js';
  import { onMount } from 'svelte';
  import { GitBranch, Plus, Trash2 } from '@lucide/svelte';

  let { token } = $props();
  let connections = $state([]);
  let loading = $state(true);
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

<section class="card gh-connections" aria-labelledby="gh-heading">
  <div class="card-head">
    <h2 id="gh-heading"><GitBranch size={17} aria-hidden="true" /> GitHub accounts</h2>
    <button
      type="button"
      class="btn btn-sm"
      class:btn-primary={!adding}
      aria-expanded={adding}
      disabled={busy}
      onclick={() => {
        adding = !adding;
        if (!adding) pat = '';
      }}
    >
      {#if !adding}<Plus size={15} aria-hidden="true" />{/if}
      {adding ? 'Close form' : 'Add account'}
    </button>
  </div>

  <div class="card-body">
    <p class="gh-sub">
      Connect GitHub so Pluxa can list your private repositories and resolve exact commit SHAs for Kaggle runs.
    </p>

    {#if adding}
      <form class="gh-form" onsubmit={save}>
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
        <button type="submit" class="btn btn-primary" disabled={busy}>
          {busy ? 'Verifying…' : 'Verify & save'}
        </button>
      </form>
    {/if}

    {#if loading}
      <p role="status">Loading GitHub accounts…</p>
    {:else if connections.length === 0 && !adding}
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
</section>

<style>
  .gh-connections { margin-bottom: 16px; }
  h2 { display: flex; align-items: center; gap: 8px; }
  .gh-sub { margin: 0 0 12px; color: var(--text-secondary); font-size: 13px; }
  .gh-form { display: grid; justify-items: start; gap: 12px; max-width: 400px; margin-bottom: 16px; }
  .gh-form label { display: grid; width: 100%; gap: 5px; font-size: 13px; }
  ul { padding: 0; margin: 0; list-style: none; }
  li { display: flex; justify-content: space-between; align-items: center; gap: 10px; padding-block: 10px; border-bottom: 1px solid var(--border); }
  li:last-child { border-bottom: 0; }
  .gh-info { display: grid; gap: 2px; }
  .gh-info span, p { color: var(--text-secondary); font-size: 13px; }
</style>
