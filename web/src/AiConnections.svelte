<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import { Copy, Check } from '@lucide/svelte';
  import Dialog from './Dialog.svelte';
  import ConnectionSection from './ui/ConnectionSection.svelte';
  import IconButton from './ui/IconButton.svelte';
  import RowMenu from './ui/RowMenu.svelte';

  let { token, initialExpanded = false, embedded = false, bare = false } = $props();

  const FALLBACK_PRESETS = [
    {
      id: 'openrouter',
      name: 'OpenRouter',
      base_url: 'https://openrouter.ai/api/v1',
      default_model: 'openai/gpt-oss-120b',
      embed_model: '',
      default_role: 'chat',
    },
    {
      id: 'groq',
      name: 'Groq',
      base_url: 'https://api.groq.com/openai/v1',
      default_model: 'openai/gpt-oss-120b',
      embed_model: '',
      default_role: 'chat',
    },
    {
      id: 'gemini',
      name: 'Google Gemini',
      base_url: 'https://generativelanguage.googleapis.com/v1beta/openai',
      default_model: 'gemini-2.5-flash',
      embed_model: 'gemini-embedding-001',
      default_role: 'embed',
    },
    {
      id: 'openai',
      name: 'OpenAI',
      base_url: 'https://api.openai.com/v1',
      default_model: 'gpt-4o-mini',
      embed_model: 'text-embedding-3-small',
      default_role: 'both',
    },
    {
      id: 'deepseek',
      name: 'DeepSeek',
      base_url: 'https://api.deepseek.com/v1',
      default_model: 'deepseek-chat',
      embed_model: '',
      default_role: 'chat',
    },
    {
      id: 'qwen',
      name: 'Qwen / DashScope',
      base_url: 'https://dashscope-intl.aliyuncs.com/compatible-mode/v1',
      default_model: 'qwen-plus',
      embed_model: 'text-embedding-v3',
      default_role: 'both',
    },
    {
      id: 'custom',
      name: 'Custom / Router',
      base_url: '',
      default_model: '',
      embed_model: '',
      default_role: 'both',
    },
  ];

  const ROLE_LABELS = {
    chat: 'Chat',
    embed: 'Embed',
    both: 'Chat + Embed',
  };

  let connections = $state([]);
  let presets = $state(FALLBACK_PRESETS);
  let gatewayUrl = $state('');
  let loading = $state(true);
  let expanded = $state(false);
  let copiedGateway = $state(false);

  $effect(() => {
    if (initialExpanded) expanded = true;
  });

  // Modal state
  let adding = $state(false);
  let editingId = $state('');
  let busy = $state(false);
  let testingId = $state('');

  let formProvider = $state('openrouter');
  let formLabel = $state('');
  let formApiKey = $state('');
  let formBaseUrl = $state('https://openrouter.ai/api/v1');
  let formRole = $state('chat');
  let formDefaultModel = $state('openai/gpt-oss-120b');
  let formEmbedModel = $state('');
  let formPriority = $state(1);
  let formEnabled = $state(true);
  let showAdvancedUrl = $state(false);

  const chatPoolCount = $derived(
    connections.filter((c) => c.enabled && c.role !== 'embed' && c.default_model).length
  );
  const embedPoolCount = $derived(
    connections.filter((c) => c.enabled && c.role !== 'chat' && c.embed_model).length
  );

  function providerName(id) {
    return presets.find((p) => p.id === id)?.name || id;
  }

  function applyPreset(providerId) {
    formProvider = providerId;
    const p = presets.find((item) => item.id === providerId);
    if (!p) return;
    formBaseUrl = p.base_url || '';
    formRole = p.default_role || 'both';
    formDefaultModel = p.default_model || '';
    formEmbedModel = p.embed_model || '';
    showAdvancedUrl = providerId === 'custom';
  }

  async function request(suffix = '', method = 'GET', data) {
    const res = await fetch('/api/ai/connections' + suffix, {
      method,
      headers: {
        Authorization: 'Bearer ' + token,
        ...(data ? { 'Content-Type': 'application/json' } : {}),
      },
      body: data ? JSON.stringify(data) : undefined,
    });
    const body = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(body.error || 'Could not update AI providers.');
    return body;
  }

  async function load() {
    try {
      const res = await request();
      connections = res.connections || [];
      if (Array.isArray(res.presets) && res.presets.length > 0) {
        presets = res.presets;
      }
      gatewayUrl = res.gateway_url || `${window.location.origin}/api/ai/v1`;
    } catch (e) {
      notify(e.message, 'error');
    } finally {
      loading = false;
    }
  }

  function openForm(conn = null) {
    if (conn) {
      editingId = conn.id;
      formProvider = conn.provider || 'custom';
      formLabel = conn.label || '';
      formApiKey = '';
      formBaseUrl = conn.base_url || '';
      formRole = conn.role || 'both';
      formDefaultModel = conn.default_model || '';
      formEmbedModel = conn.embed_model || '';
      formPriority = Number(conn.priority) || 1;
      formEnabled = conn.enabled !== false;
      showAdvancedUrl = conn.provider === 'custom';
    } else {
      editingId = '';
      formLabel = '';
      formApiKey = '';
      formPriority = connections.length + 1;
      formEnabled = true;
      applyPreset('openrouter');
    }
    adding = true;
  }

  export function openAdd() {
    openForm(null);
  }

  async function save(e) {
    e.preventDefault();
    if (busy) return;
    busy = true;
    try {
      const payload = {
        label: formLabel.trim(),
        provider: formProvider,
        base_url: formBaseUrl.trim(),
        role: formRole,
        default_model: formRole === 'embed' ? '' : formDefaultModel.trim(),
        embed_model: formRole === 'chat' ? '' : formEmbedModel.trim(),
        priority: Math.max(1, Number(formPriority) || 1),
        enabled: formEnabled,
      };
      if (editingId) {
        if (formApiKey.trim()) payload.api_key = formApiKey.trim();
        await request('/' + encodeURIComponent(editingId), 'PATCH', payload);
        notify('AI provider updated.');
      } else {
        payload.api_key = formApiKey.trim();
        const res = await request('', 'POST', payload);
        notify(`Connected ${res.connection?.label || providerName(formProvider)}.`);
      }
      adding = false;
      editingId = '';
      formApiKey = '';
      await load();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  async function testConn(conn) {
    if (busy || testingId) return;
    testingId = conn.id;
    try {
      const res = await request('/' + encodeURIComponent(conn.id) + '/test', 'POST');
      notify(`${conn.label}: ${res.status || 'verified'}.`);
      await load();
    } catch (err) {
      notify(err.message, 'error');
      await load();
    } finally {
      testingId = '';
    }
  }

  async function toggleEnabled(conn) {
    if (busy) return;
    busy = true;
    try {
      await request('/' + encodeURIComponent(conn.id), 'PATCH', {
        enabled: !conn.enabled,
      });
      notify(`${conn.label} ${conn.enabled ? 'paused' : 'enabled'}.`);
      await load();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  async function disconnect(conn) {
    if (!confirm(`Remove AI provider "${conn.label}"?`)) return;
    busy = true;
    try {
      await request('/' + encodeURIComponent(conn.id), 'DELETE');
      notify('AI provider removed.');
      await load();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  async function copyGateway() {
    if (!gatewayUrl) return;
    try {
      await navigator.clipboard.writeText(gatewayUrl);
      copiedGateway = true;
      notify('AI Gateway URL copied.');
      setTimeout(() => (copiedGateway = false), 1800);
    } catch {
      notify('Copy failed.', 'error');
    }
  }

  onMount(load);
</script>

{#snippet aiIcon()}
  <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M12 3l1.9 4.6L18.5 9.5l-4.6 1.9L12 16l-1.9-4.6L5.5 9.5l4.6-1.9L12 3z" />
    <path d="M19 15l.9 2.1L22 18l-2.1.9L19 21l-.9-2.1L16 18l2.1-.9L19 15z" />
  </svg>
{/snippet}

{#snippet content()}
  {#if loading}
    <p class="conn-muted" role="status">Loading AI providers…</p>
  {:else}
    {#if gatewayUrl}
      <div class="ai-gateway-bar">
        <div class="ai-gateway-meta">
          <div class="ai-pool-pills">
            <span class="badge">Chat pool {chatPoolCount}</span>
            <span class="badge">Embed pool {embedPoolCount}</span>
          </div>
          <span class="ai-gateway-url mono" title={gatewayUrl}>{gatewayUrl}</span>
        </div>
        <IconButton label="Copy OpenAI-compatible gateway URL" onclick={copyGateway}>
          {#if copiedGateway}
            <Check size={14} aria-hidden="true" />
          {:else}
            <Copy size={14} aria-hidden="true" />
          {/if}
        </IconButton>
      </div>
    {/if}

    {#if connections.length === 0}
      <div class="conn-empty">
        <p class="conn-muted">
          No AI providers configured. Add OpenRouter, Google Gemini, OpenAI, or custom router keys with automatic failover across accounts.
        </p>
        <button type="button" class="btn btn-sm btn-primary" disabled={busy} onclick={openAdd}>
          Add AI provider
        </button>
      </div>
    {:else}
      <ul class="conn-list">
        {#each connections as conn (conn.id)}
          <li class="conn-row" class:ai-row-paused={!conn.enabled}>
            <div class="conn-info">
              <div class="conn-title">
                <strong>{conn.label}</strong>
                <span class="badge">{providerName(conn.provider)}</span>
                <span class="badge">{ROLE_LABELS[conn.role] || conn.role}</span>
                <span class="badge mono">#{conn.priority}</span>
                {#if !conn.enabled}
                  <span class="badge">Paused</span>
                {/if}
              </div>
              <div class="conn-meta ai-conn-meta">
                {#if conn.default_model && conn.role !== 'embed'}
                  <span class="mono">{conn.default_model}</span>
                {/if}
                {#if conn.embed_model && conn.role !== 'chat'}
                  <span class="mono">{conn.embed_model}</span>
                {/if}
                {#if testingId === conn.id}
                  <span>Testing…</span>
                {:else if conn.last_status && conn.last_status !== 'verified' && conn.last_status !== 'saved'}
                  <span class="ai-status-warn">{conn.last_status}</span>
                {:else if conn.checked_at}
                  <span>Verified <time datetime={conn.checked_at}>{new Date(conn.checked_at).toLocaleDateString()}</time></span>
                {/if}
              </div>
            </div>
            <RowMenu
              className="conn-row-menu"
              label={`Actions for ${conn.label}`}
              items={[
                { label: 'Test key', disabled: busy || testingId === conn.id, onclick: () => testConn(conn) },
                { label: 'Edit', disabled: busy, onclick: () => openForm(conn) },
                { label: conn.enabled ? 'Pause' : 'Enable', disabled: busy, onclick: () => toggleEnabled(conn) },
                { label: 'Remove', danger: true, disabled: busy, onclick: () => disconnect(conn) },
              ]}
            />
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
{/snippet}

{#if bare}
  <div class="conn-bare">
    {@render content()}
  </div>
{:else}
  <ConnectionSection
    headingId="ai-heading"
    title="AI providers"
    count={connections.length}
    bind:expanded
    {embedded}
    addDisabled={busy}
    onAdd={openAdd}
    icon={aiIcon}
  >
    {@render content()}
  </ConnectionSection>
{/if}

<Dialog
  open={adding}
  title={editingId ? 'Edit AI provider' : 'Add AI provider'}
  maxWidth="480px"
  closeOnBackdrop={false}
  onClose={() => { if (!busy) { adding = false; editingId = ''; formApiKey = ''; } }}
>
  <form class="ai-form modal-form" onsubmit={save}>
    <div class="ai-form-grid">
      <div class="field">
        <label class="field-label" for="ai-provider">Provider</label>
        <select
          id="ai-provider"
          class="select"
          value={formProvider}
          onchange={(e) => {
            if (editingId) {
              formProvider = e.currentTarget.value;
            } else {
              applyPreset(e.currentTarget.value);
            }
          }}
        >
          {#each presets as p (p.id)}
            <option value={p.id}>{p.name}</option>
          {/each}
        </select>
      </div>

      <div class="field">
        <label class="field-label" for="ai-label">Account label</label>
        <input
          id="ai-label"
          class="input"
          bind:value={formLabel}
          placeholder={editingId ? 'OpenRouter 1' : 'Auto from provider'}
          maxlength="64"
          required={Boolean(editingId)}
        />
      </div>
    </div>

    <div class="field">
      <label class="field-label" for="ai-key">API key</label>
      <input
        id="ai-key"
        class="input mono"
        type="password"
        bind:value={formApiKey}
        placeholder={editingId ? 'Leave blank to keep saved key' : 'sk-or-v1-... / gsk_... / AIza...'}
        maxlength="1024"
        autocomplete="off"
        required={!editingId}
      />
    </div>

    <div class="ai-form-grid">
      <div class="field">
        <label class="field-label" for="ai-role">Role</label>
        <select id="ai-role" class="select" bind:value={formRole}>
          <option value="chat">Chat only</option>
          <option value="embed">Embedding only</option>
          <option value="both">Chat + Embedding</option>
        </select>
      </div>

      <div class="field">
        <label class="field-label" for="ai-priority">Failover priority</label>
        <input
          id="ai-priority"
          class="input mono"
          type="number"
          min="1"
          max="9999"
          bind:value={formPriority}
          required
        />
      </div>
    </div>

    {#if formRole !== 'embed'}
      <div class="field">
        <label class="field-label" for="ai-chat-model">Default chat model</label>
        <input
          id="ai-chat-model"
          class="input mono"
          bind:value={formDefaultModel}
          placeholder="openai/gpt-oss-120b"
          required={formRole === 'chat'}
        />
      </div>
    {/if}

    {#if formRole !== 'chat'}
      <div class="field">
        <label class="field-label" for="ai-embed-model">Embedding model</label>
        <input
          id="ai-embed-model"
          class="input mono"
          bind:value={formEmbedModel}
          placeholder="gemini-embedding-001"
          required={formRole === 'embed'}
        />
      </div>
    {/if}

    {#if formProvider === 'custom' || showAdvancedUrl}
      <div class="field">
        <label class="field-label" for="ai-base-url">OpenAI-compatible Base URL</label>
        <input
          id="ai-base-url"
          class="input mono"
          type="url"
          bind:value={formBaseUrl}
          placeholder="https://api.groq.com/openai/v1"
          required
        />
      </div>
    {:else}
      <div class="ai-url-toggle">
        <span class="ai-url-preview mono" title={formBaseUrl}>{formBaseUrl}</span>
        <button type="button" class="btn btn-sm" onclick={() => (showAdvancedUrl = true)}>Edit URL</button>
      </div>
    {/if}

    <div class="dialog-actions">
      <button
        type="button"
        class="btn btn-sm"
        disabled={busy}
        onclick={() => { adding = false; editingId = ''; formApiKey = ''; }}
      >
        Cancel
      </button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={busy}>
        {busy ? (editingId ? 'Saving…' : 'Verifying…') : (editingId ? 'Save changes' : 'Verify & save')}
      </button>
    </div>
  </form>
</Dialog>

<style>
  .conn-bare { min-width: 0; }
  .ai-gateway-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 12px;
    margin-bottom: 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface-raised);
  }
  .ai-gateway-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    min-width: 0;
  }
  .ai-pool-pills {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .ai-gateway-url {
    font-size: 12px;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 280px;
  }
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
    padding: 11px 0;
    border-bottom: 1px solid var(--border);
  }
  .conn-row:first-child { padding-top: 2px; }
  .conn-row:last-child { border-bottom: 0; padding-bottom: 2px; }
  .ai-row-paused { opacity: 0.62; }
  .conn-info { display: grid; gap: 4px; min-width: 0; }
  .conn-title {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    font-size: 13.5px;
  }
  .conn-meta { font-size: 12px; color: var(--text-secondary); }
  .ai-conn-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .ai-status-warn { color: var(--amber); }
  .conn-muted { margin: 0; color: var(--text-secondary); font-size: 13px; }
  .ai-form-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
    width: 100%;
  }
  .ai-url-toggle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface-raised);
    min-width: 0;
  }
  .ai-url-preview {
    min-width: 0;
    flex: 1;
    font-size: 12px;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (max-width: 520px) {
    .ai-form-grid { grid-template-columns: 1fr; }
    .ai-gateway-url { max-width: 200px; }
  }
</style>
