<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import {
    AlertTriangle,
    ArrowDown,
    ArrowUp,
    Bot,
    Check,
    CheckCircle2,
    Cloud,
    Compass,
    Copy,
    Cpu,
    Database,
    GitBranch,
    Globe,
    Layers,
    MessageSquare,
    Pause,
    Pencil,
    Play,
    Plus,
    Server,
    ShieldCheck,
    Sparkles,
    Trash2,
    Zap,
  } from '@lucide/svelte';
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

  const PROVIDER_ICONS = {
    groq: Zap,
    openrouter: GitBranch,
    gemini: Sparkles,
    openai: Bot,
    deepseek: Compass,
    qwen: Cloud,
    custom: Server,
  };

  let connections = $state([]);
  let presets = $state(FALLBACK_PRESETS);
  let gatewayUrl = $state('');
  let loading = $state(true);
  let expanded = $state(false);
  let copiedGateway = $state(false);
  let roleFilter = $state('all'); // 'all' | 'chat' | 'embed'

  $effect(() => {
    if (initialExpanded) expanded = true;
  });

  // Modal state
  let adding = $state(false);
  let editingId = $state('');
  let busy = $state(false);
  let testingId = $state('');

  let formProvider = $state('groq');
  let formLabel = $state('');
  let formApiKey = $state('');
  let formBaseUrl = $state('https://api.groq.com/openai/v1');
  let formRole = $state('chat');
  let formDefaultModel = $state('openai/gpt-oss-120b');
  let formEmbedModel = $state('');
  let formPriority = $state(1);
  let formEnabled = $state(true);
  let showAdvancedUrl = $state(false);

  const sortedConnections = $derived(
    [...connections].sort((a, b) => (a.priority ?? 100) - (b.priority ?? 100))
  );

  const chatList = $derived(
    sortedConnections.filter((c) => c.role !== 'embed')
  );
  const embedList = $derived(
    sortedConnections.filter((c) => c.role !== 'chat')
  );
  const activeChatCount = $derived(
    chatList.filter((c) => c.enabled && c.default_model).length
  );
  const activeEmbedCount = $derived(
    embedList.filter((c) => c.enabled && c.embed_model).length
  );

  const groupedByProvider = $derived.by(() => {
    const groups = new Map();
    for (const conn of sortedConnections) {
      const pid = conn.provider || 'custom';
      if (!groups.has(pid)) {
        groups.set(pid, {
          id: pid,
          name: providerName(pid),
          items: [],
        });
      }
      groups.get(pid).items.push(conn);
    }
    return Array.from(groups.values());
  });

  function providerName(id) {
    return presets.find((p) => p.id === id)?.name || id;
  }

  function providerIcon(id) {
    return PROVIDER_ICONS[id] || Server;
  }

  function rowStatusState(conn) {
    if (!conn.enabled) return 'paused';
    if (conn.last_status && conn.last_status !== 'verified' && conn.last_status !== 'saved') {
      return 'warn';
    }
    return 'ok';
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

  function openForm(conn = null, presetOverride = '') {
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
      const defaultPreset =
        presetOverride ||
        (roleFilter === 'embed' ? 'gemini' : 'groq');
      applyPreset(defaultPreset);
    }
    adding = true;
  }

  export function openAdd(presetOverride = '') {
    openForm(null, presetOverride);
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

  async function moveInList(list, idx, delta) {
    const targetIdx = idx + delta;
    if (busy || targetIdx < 0 || targetIdx >= list.length) return;
    busy = true;
    try {
      const reordered = [...list];
      const [moved] = reordered.splice(idx, 1);
      reordered.splice(targetIdx, 0, moved);
      const updates = [];
      for (let i = 0; i < reordered.length; i++) {
        const nextPriority = i + 1;
        if (reordered[i].priority !== nextPriority) {
          updates.push(
            request('/' + encodeURIComponent(reordered[i].id), 'PATCH', {
              priority: nextPriority,
            })
          );
        }
      }
      await Promise.all(updates);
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

  function rowMenuItems(conn, list = null, idx = -1) {
    const items = [];
    if (list && idx > 0) {
      items.push({
        label: 'Move up',
        icon: ArrowUp,
        disabled: busy,
        onclick: () => moveInList(list, idx, -1),
      });
    }
    if (list && idx >= 0 && idx < list.length - 1) {
      items.push({
        label: 'Move down',
        icon: ArrowDown,
        disabled: busy,
        onclick: () => moveInList(list, idx, 1),
      });
    }
    items.push(
      {
        label: 'Test key',
        icon: ShieldCheck,
        disabled: busy || testingId === conn.id,
        onclick: () => testConn(conn),
      },
      {
        label: 'Edit',
        icon: Pencil,
        disabled: busy,
        onclick: () => openForm(conn),
      },
      {
        label: conn.enabled ? 'Pause' : 'Enable',
        icon: conn.enabled ? Pause : Play,
        disabled: busy,
        onclick: () => toggleEnabled(conn),
      },
      {
        label: 'Remove',
        icon: Trash2,
        danger: true,
        disabled: busy,
        onclick: () => disconnect(conn),
      }
    );
    return items;
  }

  onMount(load);
</script>

{#snippet aiIcon()}
  <Sparkles size={16} aria-hidden="true" />
{/snippet}

{#snippet accountRow(conn, list, idx, showProviderBadge = false, rankNum = 0)}
  {@const st = rowStatusState(conn)}
  {@const PIcon = providerIcon(conn.provider)}
  <li class="conn-row ai-conn-row" class:ai-row-paused={!conn.enabled}>
    <div class="ai-row-left">
      {#if rankNum > 0}
        <span class="ai-rank mono" title={`Failover order #${rankNum}`}>#{rankNum}</span>
      {/if}
      <div class="conn-info">
        <div class="conn-title">
          <span
            class="ai-status-dot"
            data-state={st}
            title={st === 'paused' ? 'Paused' : st === 'warn' ? conn.last_status : 'Active'}
            aria-label={st === 'paused' ? 'Paused' : st === 'warn' ? 'Warning' : 'Active'}
          ></span>
          <strong class="ai-row-name">{conn.label}</strong>
          {#if showProviderBadge}
            <span class="ai-chip" title={providerName(conn.provider)}>
              <PIcon size={12} aria-hidden="true" />
              <span>{providerName(conn.provider)}</span>
            </span>
          {:else}
            <span class="ai-role-icons">
              {#if conn.role !== 'embed'}
                <span class="ai-role-icon" title="Chat">
                  <MessageSquare size={12} aria-hidden="true" />
                </span>
              {/if}
              {#if conn.role !== 'chat'}
                <span class="ai-role-icon" title="Embedding">
                  <Database size={12} aria-hidden="true" />
                </span>
              {/if}
            </span>
          {/if}
        </div>
        <div class="conn-meta ai-conn-meta">
          {#if roleFilter === 'embed'}
            {#if conn.embed_model}
              <span class="ai-meta-item mono">
                <Cpu size={12} aria-hidden="true" />
                <span>{conn.embed_model}</span>
              </span>
            {/if}
          {:else if roleFilter === 'chat'}
            {#if conn.default_model}
              <span class="ai-meta-item mono">
                <Cpu size={12} aria-hidden="true" />
                <span>{conn.default_model}</span>
              </span>
            {/if}
          {:else}
            {#if conn.default_model && conn.role !== 'embed'}
              <span class="ai-meta-item mono">
                <Cpu size={12} aria-hidden="true" />
                <span>{conn.default_model}</span>
              </span>
            {/if}
            {#if conn.embed_model && conn.role !== 'chat'}
              <span class="ai-meta-item mono">
                <Database size={12} aria-hidden="true" />
                <span>{conn.embed_model}</span>
              </span>
            {/if}
          {/if}

          {#if testingId === conn.id}
            <span class="ai-meta-item">Testing…</span>
          {:else if !conn.enabled}
            <span class="ai-meta-item">Paused</span>
          {:else if st === 'warn'}
            <span class="ai-meta-item ai-status-warn">
              <AlertTriangle size={12} aria-hidden="true" />
              <span>{conn.last_status}</span>
            </span>
          {:else if conn.checked_at}
            <span class="ai-meta-item">
              <CheckCircle2 size={12} aria-hidden="true" />
              <time datetime={conn.checked_at}>{new Date(conn.checked_at).toLocaleDateString()}</time>
            </span>
          {/if}
        </div>
      </div>
    </div>
    <RowMenu
      className="conn-row-menu"
      label={`Actions for ${conn.label}`}
      items={rowMenuItems(conn, list, idx)}
    />
  </li>
{/snippet}

{#snippet content()}
  {#if loading}
    <p class="conn-muted" role="status">Loading AI providers…</p>
  {:else}
    <div class="ai-top-bar">
      <div class="ai-filter-pills" role="tablist" aria-label="Filter AI providers by role">
        <button
          type="button"
          role="tab"
          aria-selected={roleFilter === 'all'}
          class="ai-filter-pill"
          class:active={roleFilter === 'all'}
          onclick={() => (roleFilter = 'all')}
        >
          <Layers size={13} aria-hidden="true" />
          <span>All</span>
          <span class="ai-pill-n">{connections.length}</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={roleFilter === 'chat'}
          class="ai-filter-pill"
          class:active={roleFilter === 'chat'}
          onclick={() => (roleFilter = 'chat')}
        >
          <MessageSquare size={13} aria-hidden="true" />
          <span>Chat</span>
          <span class="ai-pill-n">{activeChatCount}</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={roleFilter === 'embed'}
          class="ai-filter-pill"
          class:active={roleFilter === 'embed'}
          onclick={() => (roleFilter = 'embed')}
        >
          <Database size={13} aria-hidden="true" />
          <span>Embed</span>
          <span class="ai-pill-n">{activeEmbedCount}</span>
        </button>
      </div>

      {#if gatewayUrl}
        <div class="ai-gateway-chip" title={`OpenAI-compatible endpoint: ${gatewayUrl}`}>
          <Globe size={13} aria-hidden="true" />
          <span class="ai-gateway-url mono">{gatewayUrl.replace(/^https?:\/\//, '')}</span>
          <IconButton label="Copy AI Gateway URL" onclick={copyGateway}>
            {#if copiedGateway}
              <Check size={13} aria-hidden="true" />
            {:else}
              <Copy size={13} aria-hidden="true" />
            {/if}
          </IconButton>
        </div>
      {/if}
    </div>

    {#if connections.length === 0}
      <div class="conn-empty ai-empty">
        <p class="conn-muted">
          Connect AI accounts with automatic failover across keys. Add Groq or OpenRouter for Chat and Google Gemini for Embeddings.
        </p>
        <div class="ai-quick-actions">
          <button type="button" class="btn btn-sm btn-primary" disabled={busy} onclick={() => openAdd('groq')}>
            <Zap size={13} aria-hidden="true" />
            <span>Add Groq</span>
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onclick={() => openAdd('openrouter')}>
            <GitBranch size={13} aria-hidden="true" />
            <span>Add OpenRouter</span>
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onclick={() => openAdd('gemini')}>
            <Sparkles size={13} aria-hidden="true" />
            <span>Add Gemini</span>
          </button>
        </div>
      </div>
    {:else if roleFilter === 'all'}
      <div class="ai-groups">
        {#each groupedByProvider as group (group.id)}
          {@const GIcon = providerIcon(group.id)}
          <section class="ai-group" aria-label={group.name}>
            <div class="ai-group-head">
              <div class="ai-group-title">
                <span class="ai-group-icon" aria-hidden="true">
                  <GIcon size={14} />
                </span>
                <span>{group.name}</span>
                <span class="ai-group-count">{group.items.length}</span>
              </div>
              <IconButton label={`Add ${group.name} key`} onclick={() => openAdd(group.id)}>
                <Plus size={14} aria-hidden="true" />
              </IconButton>
            </div>
            <ul class="conn-list ai-group-list">
              {#each group.items as conn, i (conn.id)}
                {@render accountRow(conn, group.items, i, false, 0)}
              {/each}
            </ul>
          </section>
        {/each}
      </div>
    {:else if roleFilter === 'chat'}
      {#if chatList.length === 0}
        <div class="conn-empty ai-empty">
          <p class="conn-muted">No chat accounts configured yet. Add Groq or OpenRouter to power summaries and drafting.</p>
          <div class="ai-quick-actions">
            <button type="button" class="btn btn-sm btn-primary" disabled={busy} onclick={() => openAdd('groq')}>
              <Zap size={13} aria-hidden="true" />
              <span>Add Groq</span>
            </button>
            <button type="button" class="btn btn-sm" disabled={busy} onclick={() => openAdd('openrouter')}>
              <GitBranch size={13} aria-hidden="true" />
              <span>Add OpenRouter</span>
            </button>
          </div>
        </div>
      {:else}
        <section class="ai-group" aria-label="Chat failover order">
          <div class="ai-group-head">
            <div class="ai-group-title">
              <span class="ai-group-icon" aria-hidden="true"><MessageSquare size={14} /></span>
              <span>Chat failover order</span>
            </div>
            <span class="ai-group-hint">Auto-switches on 429 / quota</span>
          </div>
          <ul class="conn-list ai-group-list">
            {#each chatList as conn, i (conn.id)}
              {@render accountRow(conn, chatList, i, true, i + 1)}
            {/each}
          </ul>
        </section>
      {/if}
    {:else}
      {#if embedList.length === 0}
        <div class="conn-empty ai-empty">
          <p class="conn-muted">No embedding accounts configured yet. Add Google Gemini for 768-dim semantic RAG search.</p>
          <div class="ai-quick-actions">
            <button type="button" class="btn btn-sm btn-primary" disabled={busy} onclick={() => openAdd('gemini')}>
              <Sparkles size={13} aria-hidden="true" />
              <span>Add Google Gemini</span>
            </button>
          </div>
        </div>
      {:else}
        <section class="ai-group" aria-label="Embedding failover order">
          <div class="ai-group-head">
            <div class="ai-group-title">
              <span class="ai-group-icon" aria-hidden="true"><Database size={14} /></span>
              <span>Embedding failover order</span>
            </div>
            <span class="ai-group-hint">768-dim vector RAG</span>
          </div>
          <ul class="conn-list ai-group-list">
            {#each embedList as conn, i (conn.id)}
              {@render accountRow(conn, embedList, i, true, i + 1)}
            {/each}
          </ul>
        </section>
      {/if}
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
    onAdd={() => openAdd()}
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
          placeholder={editingId ? 'Groq 1' : 'Auto from provider'}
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
        placeholder={editingId ? 'Leave blank to keep saved key' : 'gsk_... / sk-or-v1-... / AIza...'}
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
  .ai-top-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    margin-bottom: 14px;
  }
  .ai-filter-pills {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px;
    border: 1px solid var(--border);
    border-radius: 9px;
    background: var(--surface-raised);
  }
  .ai-filter-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 10px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: 12.5px;
    font-weight: 500;
    cursor: pointer;
    transition: background 0.14s ease, color 0.14s ease;
  }
  .ai-filter-pill:hover {
    color: var(--text);
  }
  .ai-filter-pill.active {
    background: var(--surface);
    color: var(--text);
    box-shadow: var(--shadow-sm);
  }
  .ai-pill-n {
    font-size: 11px;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }
  .ai-filter-pill.active .ai-pill-n {
    color: var(--text-secondary);
  }
  .ai-gateway-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 2px 4px 2px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface-raised);
    color: var(--text-secondary);
    min-width: 0;
    max-width: 100%;
  }
  .ai-gateway-url {
    font-size: 11.5px;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 220px;
  }
  .ai-groups {
    display: grid;
    gap: 12px;
  }
  .ai-group {
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    overflow: hidden;
  }
  .ai-group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 12px;
    background: var(--surface-raised);
    border-bottom: 1px solid var(--border);
  }
  .ai-group-title {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text);
  }
  .ai-group-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
  }
  .ai-group-count {
    font-size: 11px;
    font-weight: 600;
    color: var(--text-muted);
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--surface);
    border: 1px solid var(--border);
  }
  .ai-group-hint {
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .conn-list { padding: 0; margin: 0; list-style: none; }
  .ai-group-list {
    padding: 0 12px;
  }
  .conn-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding: 11px 0;
    border-bottom: 1px solid var(--border);
  }
  .ai-group-list .conn-row:last-child {
    border-bottom: 0;
  }
  .ai-row-left {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    flex: 1;
  }
  .ai-rank {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 26px;
    height: 24px;
    padding: 0 6px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface-raised);
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text-secondary);
    flex-shrink: 0;
  }
  .ai-row-paused { opacity: 0.58; }
  .conn-info { display: grid; gap: 4px; min-width: 0; flex: 1; }
  .conn-title {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 7px;
    font-size: 13.5px;
  }
  .ai-row-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ai-status-dot {
    width: 7px;
    height: 7px;
    border-radius: 999px;
    flex-shrink: 0;
    background: var(--emerald);
  }
  .ai-status-dot[data-state='warn'] {
    background: var(--amber);
  }
  .ai-status-dot[data-state='paused'] {
    background: var(--text-muted);
  }
  .ai-role-icons {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .ai-role-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface-raised);
    color: var(--text-secondary);
  }
  .ai-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 7px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface-raised);
    font-size: 11.5px;
    color: var(--text-secondary);
  }
  .conn-meta { font-size: 12px; color: var(--text-secondary); }
  .ai-conn-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }
  .ai-meta-item {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }
  .ai-status-warn { color: var(--amber); }
  .conn-empty {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    padding: 4px 0;
  }
  .ai-empty {
    padding: 16px;
    border: 1px dashed var(--border-strong);
    border-radius: 10px;
    background: var(--surface-raised);
  }
  .ai-quick-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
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
  @media (max-width: 560px) {
    .ai-top-bar { flex-direction: column; align-items: stretch; }
    .ai-filter-pills { width: 100%; justify-content: space-between; }
    .ai-filter-pill { flex: 1; justify-content: center; }
    .ai-gateway-chip { justify-content: space-between; }
    .ai-gateway-url { max-width: none; flex: 1; }
    .ai-form-grid { grid-template-columns: 1fr; }
    .ai-group-hint { display: none; }
  }
</style>
