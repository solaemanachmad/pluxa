<script>
  import { onMount } from 'svelte';
  import { Check, Pencil, Plug, Plus, Trash2 } from '@lucide/svelte';

  let { token } = $props();
  let available = $state(false);
  let connections = $state([]);
  let loading = $state(true);
  let adding = $state(false);
  let editingId = $state('');
  let busy = $state(false);
  let label = $state('');
  let notebook = $state('');
  let credential = $state('');
  let message = $state('');
  let failure = $state('');

  function notebookReference(value) {
    const trimmed = value.trim();
    const link = trimmed.match(/^https:\/\/(?:www\.)?kaggle\.com\/code\/([^/?#]+)\/([^/?#]+)\/?(?:[?#].*)?$/i);
    return (link ? `${link[1]}/${link[2]}` : trimmed).toLowerCase();
  }

  async function request(suffix = '', method = 'GET', data) {
    const response = await fetch('/api/kaggle/connections' + suffix, {
      method,
      headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
      body: data ? JSON.stringify(data) : undefined,
    });
    const result = await response.json();
    if (!response.ok) {
      if (response.status === 422 && suffix.endsWith('/check')) {
        throw new Error('Kaggle could not verify access. Open the notebook link and confirm it exists and has a saved run. Use Edit to correct the link or replace the token.');
      }
      throw new Error(result.error || 'Could not update Kaggle connections.');
    }
    return result;
  }

  async function load() {
    try {
      const result = await request();
      available = result.available;
      connections = result.connections;
    } catch (error) {
      failure = error.message;
    } finally {
      loading = false;
    }
  }

  async function perform(action) {
    if (busy) return;
    busy = true;
    message = '';
    failure = '';
    try {
      message = await action();
      await load();
    } catch (error) {
      failure = error.message;
    } finally {
      busy = false;
    }
  }

  function openForm(connection) {
    adding = true;
    editingId = connection?.id ?? '';
    label = connection?.label ?? '';
    notebook = connection?.notebook ?? '';
    credential = message = failure = '';
  }

  function save(event) {
    event.preventDefault();
    perform(async () => {
      try {
        const token = credential.trim();
        const data = { label, notebook: notebookReference(notebook) };
        if (token) data.token = token;
        const updating = Boolean(editingId);
        await request(updating ? '/' + encodeURIComponent(editingId) : '', updating ? 'PATCH' : 'POST', data);
        label = '';
        notebook = '';
        adding = false;
        editingId = '';
        return updating ? 'Connection updated.' : 'Connection saved. Test it to verify notebook access.';
      } finally {
        credential = '';
      }
    });
  }

  function test(id) {
    perform(async () => {
      await request('/' + encodeURIComponent(id) + '/check', 'POST');
      return 'Kaggle notebook access verified.';
    });
  }

  function disconnect(connection) {
    if (!confirm('Disconnect ' + connection.label + ' from Pluxa?')) return;
    perform(async () => {
      await request('/' + encodeURIComponent(connection.id), 'DELETE');
      return 'Connection removed.';
    });
  }

  onMount(load);
</script>

<section class="card kaggle-connections" aria-labelledby="kaggle-heading">
  <div class="card-head">
    <h2 id="kaggle-heading"><Plug size={17} aria-hidden="true" /> Kaggle accounts</h2>
    {#if available}
      <button type="button" class="btn btn-sm" class:btn-primary={!adding} aria-expanded={adding}
              disabled={busy} onclick={() => { if (adding) { adding = false; credential = ''; } else { openForm(); } }}>
        {#if !adding}<Plus size={15} aria-hidden="true" />{/if}
        {adding ? 'Close form' : 'Add account'}
      </button>
    {/if}
  </div>
  <div class="card-body">
    {#if loading}
      <p role="status">Loading accounts…</p>
    {:else if !available}
      <p>Kaggle connection tests are unavailable in this environment.</p>
    {/if}
    {#if adding}
      <form class="connection-form" onsubmit={save}>
        {#if editingId}<h3>Edit connection</h3>{/if}
        <label>Connection name <input class="input" bind:value={label} maxlength="64" required /></label>
        <label>Notebook <input class="input" bind:value={notebook} placeholder="Kaggle notebook URL or owner/slug" maxlength="512" required /></label>
        <label>API token <input class="input" type="password" bind:value={credential}
                                maxlength="512" autocomplete="off" aria-describedby="kaggle-token-help" required={!editingId} /></label>
        <p id="kaggle-token-help">{editingId ? 'Leave the token field blank to keep the saved token.' : 'Generate a new API token from the Kaggle account that can access this notebook.'}</p>
        <a href="https://www.kaggle.com/settings/api" target="_blank" rel="noreferrer">Open Kaggle API settings</a>
        <button type="submit" class="btn btn-primary" disabled={busy}>{editingId ? 'Save changes' : 'Save connection'}</button>
      </form>
    {/if}
    {#if failure}<p class="connection-error" role="alert">{failure}</p>{/if}
    {#if message}<p role="status">{message}</p>{/if}
    {#if connections.length}
      <ul>
        {#each connections as connection (connection.id)}
          <li>
            <div class="connection-info">
              <strong>{connection.label}</strong>
              <a href={'https://www.kaggle.com/code/' + connection.notebook} target="_blank" rel="noreferrer">{connection.notebook}</a>
              {#if connection.checked_at}
                <span>Last verified <time datetime={connection.checked_at}>{new Date(connection.checked_at).toLocaleString()}</time></span>
              {:else}
                <span>Awaiting verification</span>
              {/if}
            </div>
            <div class="connection-actions">
              <button type="button" class="btn btn-sm" onclick={() => openForm(connection)} disabled={busy || !available}>
                <Pencil size={15} aria-hidden="true" /> Edit
              </button>
              <button type="button" class="btn btn-sm" onclick={() => test(connection.id)} disabled={busy || !available}>
                <Check size={15} aria-hidden="true" /> Test connection
              </button>
              <button type="button" class="icon-btn" aria-label={'Disconnect ' + connection.label}
                      title="Disconnect" onclick={() => disconnect(connection)} disabled={busy}>
                <Trash2 size={15} aria-hidden="true" />
              </button>
            </div>
          </li>
        {/each}
      </ul>
    {:else if available && !adding}
      <p>No Kaggle accounts connected.</p>
    {/if}
  </div>
</section>

<style>
  .kaggle-connections { margin-bottom: 16px; }
  h2, .connection-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
  .connection-form { display: grid; justify-items: start; gap: 12px; max-width: 400px; margin-bottom: 16px; }
  .connection-form label { display: grid; width: 100%; gap: 5px; font-size: 13px; }
  .connection-form a { color: var(--text-secondary); }
  ul { padding: 0; margin: 0; list-style: none; }
  li { display: flex; justify-content: space-between; flex-wrap: wrap; gap: 10px; padding-block: 12px; border-bottom: 1px solid var(--border); }
  li:last-child { border-bottom: 0; }
  .connection-info { display: grid; gap: 3px; min-width: 0; overflow-wrap: anywhere; }
  .connection-info span, .connection-info a, p { color: var(--text-secondary); font-size: 13px; }
  .connection-actions :is(.btn, .icon-btn) { min-height: 36px; }
  .connection-error { color: var(--red); }
  @media (max-width: 720px) { .connection-actions :is(.btn, .icon-btn) { min-height: 44px; } }
</style>
