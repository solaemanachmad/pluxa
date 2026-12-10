<script>
  import { notify } from './notifications.js';
  import { onMount } from 'svelte';
  import Dialog from './Dialog.svelte';
  import ConnectionSection from './ui/ConnectionSection.svelte';
  import RowMenu from './ui/RowMenu.svelte';

  let { token, initialExpanded = false, embedded = false, bare = false } = $props();
  let available = $state(false);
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
  let notebook = $state('');
  let credential = $state('');

  function notebookReference(value) {
    const trimmed = value.trim();
    if (!trimmed) return '';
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
      notify(error.message, 'error');
    } finally {
      loading = false;
    }
  }

  async function perform(action) {
    if (busy) return;
    busy = true;
    try {
      notify(await action());
      await load();
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      busy = false;
    }
  }

  function openForm(connection) {
    if (!available) {
      notify('Kaggle connections are unavailable in this environment.', 'error');
      return;
    }
    adding = true;
    editingId = connection?.id ?? '';
    label = connection?.label ?? '';
    notebook = connection?.notebook ?? '';
    credential = '';
  }

  export function openAdd() {
    openForm();
  }

  function save(event) {
    event.preventDefault();
    perform(async () => {
      try {
        const tokenVal = credential.trim();
        const updating = Boolean(editingId);
        const data = { label, notebook: notebookReference(notebook), verify: !updating || Boolean(tokenVal) };
        if (tokenVal) data.token = tokenVal;
        const res = await request(updating ? '/' + encodeURIComponent(editingId) : '', updating ? 'PATCH' : 'POST', data);
        label = '';
        notebook = '';
        adding = false;
        editingId = '';
        if (updating) {
          return res.kaggle_username
            ? `Updated Kaggle @${res.kaggle_username}.`
            : 'Connection updated.';
        }
        return res.kaggle_username
          ? `Connected Kaggle @${res.kaggle_username}.`
          : 'Connection saved.';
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

  function verifyIdentity(id) {
    perform(async () => {
      const res = await request('/' + encodeURIComponent(id) + '/verify', 'POST');
      return res.kaggle_username
        ? `Verified Kaggle identity @${res.kaggle_username}.`
        : 'Kaggle account verified.';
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

{#snippet kaggleIcon()}
  <svg viewBox="0 0 24 24" width="17" height="17" fill="#20BEFF" aria-hidden="true">
    <path d="M18.825 23.859c-.022.092-.117.141-.281.141h-3.139c-.187 0-.351-.082-.492-.248l-5.178-6.589-1.448 1.374v5.111c0 .235-.117.352-.351.352H5.505c-.236 0-.354-.117-.354-.352V.353c0-.233.118-.353.354-.353h2.431c.234 0 .351.12.351.353v14.343l6.203-6.272c.165-.165.33-.246.495-.246h3.239c.144 0 .236.06.281.18.046.149.034.255-.036.315l-6.555 6.344 6.836 8.507c.095.104.117.208.075.339"/>
  </svg>
{/snippet}

{#snippet content()}
  {#if loading}
    <p class="conn-muted" role="status">Loading Kaggle accounts…</p>
  {:else if !available}
    <p class="conn-muted">Kaggle connections are unavailable in this environment.</p>
  {:else if connections.length === 0}
    <div class="conn-empty">
      <p class="conn-muted">No Kaggle accounts connected. Connect one to launch GPU/TPU notebook runs in Compute.</p>
      <button type="button" class="btn btn-sm btn-primary" disabled={busy} onclick={() => openForm()}>
        Connect Kaggle
      </button>
    </div>
  {:else}
    <ul class="conn-list">
      {#each connections as connection (connection.id)}
        <li class="conn-row">
          <div class="conn-info">
            <div class="conn-title">
              <strong>{connection.label}</strong>
              {#if connection.kaggle_username}
                <span class="mono conn-handle">@{connection.kaggle_username}</span>
              {/if}
            </div>
            <div class="conn-meta">
              {#if connection.notebook}
                <a href={'https://www.kaggle.com/code/' + connection.notebook} target="_blank" rel="noreferrer">{connection.notebook}</a>
                <span aria-hidden="true">·</span>
              {/if}
              {#if connection.checked_at}
                <span>Verified <time datetime={connection.checked_at}>{new Date(connection.checked_at).toLocaleDateString()}</time></span>
              {:else}
                <span>Awaiting verification</span>
              {/if}
            </div>
          </div>
          <RowMenu
            className="conn-row-menu"
            label={'Actions for ' + connection.label}
            items={[
              ...(!connection.checked_at ? [{ label: 'Verify', disabled: busy, onclick: () => verifyIdentity(connection.id) }] : []),
              { label: 'Edit', disabled: busy || !available, onclick: () => openForm(connection) },
              ...(connection.notebook ? [{ label: 'Test notebook', disabled: busy || !available, onclick: () => test(connection.id) }] : []),
              { label: 'Disconnect', danger: true, disabled: busy, onclick: () => disconnect(connection) },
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
    headingId="kaggle-heading"
    title="Kaggle accounts"
    count={connections.length}
    bind:expanded
    {embedded}
    canAdd={available}
    addDisabled={busy}
    onAdd={() => openForm()}
    icon={kaggleIcon}
  >
    {@render content()}
  </ConnectionSection>
{/if}

<Dialog open={adding} title={editingId ? 'Edit Kaggle account' : 'Add Kaggle account'} maxWidth="460px" closeOnBackdrop={false} onClose={() => { if (!busy) { adding = false; credential = ''; } }}>
  <form class="modal-form" onsubmit={save}>
    <div class="field">
      <label class="field-label" for="kg-label">Connection name</label>
      <input id="kg-label" class="input" bind:value={label} placeholder={editingId ? 'Main / Research' : 'Auto from Kaggle username'} maxlength="64" required={Boolean(editingId)} />
    </div>
    <div class="field">
      <label class="field-label" for="kg-nb">Default notebook</label>
      <input id="kg-nb" class="input" bind:value={notebook} placeholder="Optional Kaggle notebook URL or owner/slug" maxlength="512" />
    </div>
    <div class="field">
      <label class="field-label" for="kg-tok">API token</label>
      <input
        id="kg-tok"
        class="input mono"
        type="password"
        bind:value={credential}
        placeholder={editingId ? 'Leave blank to keep saved token' : 'KGAT_...'}
        maxlength="512"
        autocomplete="off"
        aria-describedby="kaggle-token-help"
        required={!editingId}
      />
    </div>
    <p id="kaggle-token-help" class="conn-help">{editingId ? 'Leave blank to keep the saved token. New tokens are verified automatically.' : 'Paste a Kaggle API token — verified automatically on save.'}</p>
    <a class="conn-link" href="https://www.kaggle.com/settings/api" target="_blank" rel="noreferrer">Open Kaggle API settings</a>
    <div class="dialog-actions">
      <button type="button" class="btn btn-sm" disabled={busy} onclick={() => { adding = false; credential = ''; }}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={busy}>
        {busy ? (editingId && !credential.trim() ? 'Saving…' : 'Verifying…') : (editingId ? 'Save changes' : 'Verify & save')}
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
  .conn-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    font-size: 12.5px;
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }
  .conn-meta a { color: var(--text-secondary); }
  .conn-muted, .conn-help { margin: 0; color: var(--text-secondary); font-size: 13px; }
  .conn-link { color: var(--text-secondary); font-size: 12.5px; }
</style>
