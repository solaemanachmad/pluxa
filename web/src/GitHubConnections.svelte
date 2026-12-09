<script>
  import { notify } from './notifications.js';
  import { onMount } from 'svelte';
  import Dialog from './Dialog.svelte';
  import ConnectionSection from './ui/ConnectionSection.svelte';
  import RowMenu from './ui/RowMenu.svelte';

  let { token, initialExpanded = false, embedded = false, bare = false } = $props();
  let connections = $state([]);
  let loading = $state(true);
  let expanded = $state(false);

  $effect(() => {
    if (initialExpanded) expanded = true;
  });
  let adding = $state(false);
  let editingId = $state('');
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
      if (editingId) {
        const data = { label: label.trim() };
        if (pat.trim()) data.token = pat.trim();
        await request('/' + encodeURIComponent(editingId), 'PATCH', data);
        notify('GitHub connection updated.');
      } else {
        const res = await request('', 'POST', { label: label.trim(), token: pat.trim() });
        notify(`Connected GitHub @${res.connection.github_username}.`);
      }
      label = '';
      pat = '';
      editingId = '';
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

  function openForm(conn) {
    editingId = conn?.id ?? '';
    label = conn?.label ?? '';
    pat = '';
    adding = true;
  }

  export function openAdd() {
    openForm();
  }

  onMount(load);
</script>

{#snippet githubIcon()}
  <svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor" aria-hidden="true">
    <path d="M12 .5C5.65.5.5 5.65.5 12a11.5 11.5 0 0 0 7.86 10.91c.58.11.79-.25.79-.55 0-.27-.01-1-.02-1.96-3.2.7-3.88-1.54-3.88-1.54-.52-1.33-1.28-1.69-1.28-1.69-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.24-1.28-5.24-5.68 0-1.25.45-2.28 1.19-3.08-.12-.29-.52-1.46.11-3.04 0 0 .97-.31 3.16 1.18a10.9 10.9 0 0 1 5.76 0c2.19-1.49 3.16-1.18 3.16-1.18.63 1.58.23 2.75.11 3.04.74.8 1.19 1.83 1.19 3.08 0 4.41-2.69 5.39-5.25 5.67.41.36.78 1.07.78 2.15 0 1.55-.01 2.8-.01 3.18 0 .31.21.67.8.55A11.5 11.5 0 0 0 23.5 12C23.5 5.65 18.35.5 12 .5z"/>
  </svg>
{/snippet}

{#snippet content()}
  {#if loading}
    <p class="conn-muted" role="status">Loading GitHub accounts…</p>
  {:else if connections.length === 0}
    <div class="conn-empty">
      <p class="conn-muted">No GitHub accounts connected. Connect one to browse private repositories and resolve commit SHAs for Compute runs.</p>
      <button type="button" class="btn btn-sm btn-primary" disabled={busy} onclick={openAdd}>
        Connect GitHub
      </button>
    </div>
  {:else}
    <ul class="conn-list">
      {#each connections as conn (conn.id)}
        <li class="conn-row">
          <div class="conn-info">
            <div class="conn-title">
              <strong>{conn.label}</strong>
              <span class="mono conn-handle">@{conn.github_username}</span>
            </div>
            {#if conn.checked_at}
              <div class="conn-meta">
                <span>Verified <time datetime={conn.checked_at}>{new Date(conn.checked_at).toLocaleDateString()}</time></span>
              </div>
            {/if}
          </div>
          <RowMenu
            className="conn-row-menu"
            label={`Actions for ${conn.label}`}
            items={[
              { label: 'Edit', disabled: busy, onclick: () => openForm(conn) },
              { label: 'Disconnect', danger: true, disabled: busy, onclick: () => disconnect(conn) },
            ]}
          />
        </li>
      {/each}
    </ul>
  {/if}
{/snippet}

{#if bare}
  <div class="conn-bare">
    {@render content()}
  </div>
{:else}
  <ConnectionSection
    headingId="gh-heading"
    title="GitHub accounts"
    count={connections.length}
    bind:expanded
    {embedded}
    addDisabled={busy}
    onAdd={openAdd}
    icon={githubIcon}
  >
    {@render content()}
  </ConnectionSection>
{/if}

<Dialog open={adding} title={editingId ? 'Edit GitHub account' : 'Add GitHub account'} maxWidth="440px" closeOnBackdrop={false} onClose={() => { if (!busy) { adding = false; editingId = ''; pat = ''; } }}>
  <form class="gh-form modal-form" onsubmit={save}>
    <label>
      {editingId ? 'Connection name' : 'Connection name (optional)'}
      <input class="input" bind:value={label} placeholder={editingId ? 'Personal / Work' : 'Auto from GitHub username'} maxlength="64" required={Boolean(editingId)} />
    </label>
    <label>
      {editingId ? 'Personal Access Token (optional)' : 'Personal Access Token'}
      <input
        class="input"
        type="password"
        bind:value={pat}
        placeholder={editingId ? 'Leave blank to keep saved token' : 'github_pat_... or ghp_...'}
        maxlength="512"
        autocomplete="off"
        required={!editingId}
      />
    </label>
    <div class="dialog-actions">
      <button type="button" class="btn btn-sm" disabled={busy} onclick={() => { adding = false; editingId = ''; pat = ''; }}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={busy}>
        {busy ? (editingId ? 'Saving…' : 'Verifying…') : (editingId ? 'Save changes' : 'Verify & save')}
      </button>
    </div>
  </form>
</Dialog>

<style>
  .conn-bare { min-width: 0; }
  .conn-empty {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    padding: 4px 0;
  }
  .conn-list { padding: 0; margin: 0; list-style: none; }
  .conn-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding: 10px 0;
    border-bottom: 1px solid var(--border);
  }
  .conn-row:first-child { padding-top: 2px; }
  .conn-row:last-child { border-bottom: 0; padding-bottom: 2px; }
  .conn-info { display: grid; gap: 3px; min-width: 0; }
  .conn-title {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px;
    font-size: 13.5px;
  }
  .conn-handle { font-weight: 400; font-size: 12.5px; color: var(--emerald); }
  .conn-meta { font-size: 12.5px; color: var(--text-secondary); }
  .conn-muted { margin: 0; color: var(--text-secondary); font-size: 13px; }
  .gh-form { display: grid; justify-items: start; gap: 12px; }
  .gh-form label { display: grid; width: 100%; gap: 5px; font-size: 13px; }
</style>
