<script>
  import { onDestroy, onMount } from 'svelte';
  import {
    Activity,
    ArrowLeft,
    Cpu,
    HardDrive,
    MemoryStick,
    RefreshCw,
    Server,
  } from '@lucide/svelte';
  import PageCard from './ui/PageCard.svelte';
  import IconButton from './ui/IconButton.svelte';

  let { token, initialData = null, onBack } = $props();

  let data = $state(null);
  let loading = $state(false);
  let error = $state('');
  let autoRefresh = $state(true);
  let timer = null;

  function formatBytes(bytes) {
    const n = Number(bytes);
    if (!Number.isFinite(n) || n <= 0) return '0 B';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let i = 0;
    let val = n;
    while (val >= 1024 && i < units.length - 1) {
      val /= 1024;
      i++;
    }
    return `${val >= 100 || i === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[i]}`;
  }

  function formatUptime(secs) {
    const s = Math.max(0, Number(secs) || 0);
    const d = Math.floor(s / 86400);
    const h = Math.floor((s % 86400) / 3600);
    const m = Math.floor((s % 3600) / 60);
    if (d > 0) return `${d}d ${h}h ${m}m`;
    if (h > 0) return `${h}h ${m}m`;
    return `${m}m`;
  }

  function meterLevel(pct) {
    const n = Number(pct) || 0;
    if (n >= 88) return 'danger';
    if (n >= 70) return 'warn';
    return 'ok';
  }

  async function refresh() {
    if (!token) return;
    loading = true;
    try {
      const res = await fetch('/api/server/health', {
        headers: { Authorization: `Bearer ${token}` },
        cache: 'no-store',
      });
      const j = await res.json();
      if (!res.ok || !j.ok) throw new Error(j.error || `HTTP ${res.status}`);
      data = j;
      error = '';
    } catch (err) {
      error = err.message || 'Failed to load server health.';
    } finally {
      loading = false;
    }
  }

  function syncTimer() {
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
    if (autoRefresh) {
      timer = setInterval(refresh, 5000);
    }
  }

  $effect(() => {
    autoRefresh;
    syncTimer();
  });

  onMount(() => {
    if (initialData) data = initialData;
    refresh();
  });

  onDestroy(() => {
    if (timer) clearInterval(timer);
  });
</script>

<PageCard label="Server Health" className="server-health-page" headerClass="server-health-head">
  {#snippet header()}
    <div class="server-health-title">
      <IconButton label="Back to machines" onclick={() => onBack?.()}>
        <ArrowLeft size={16} aria-hidden="true" />
      </IconButton>
      <div class="server-health-ident">
        <div class="research-row-top">
          <span class="m-name">{data?.host?.name || 'Oracle Server'}</span>
          <span class="badge mono">{data?.host?.arch || 'linux'}</span>
          <span class="status-dot status-online" title="Online"></span>
        </div>
        {#if data?.host}
          <div class="m-host">{data.host.hostname} · {data.host.os} · Up {formatUptime(data.host.uptime_secs)}</div>
        {/if}
      </div>
    </div>

    <div class="header-actions">
      <button
        type="button"
        class="btn btn-sm"
        class:btn-primary={autoRefresh}
        onclick={() => (autoRefresh = !autoRefresh)}
        title="Toggle 5-second auto refresh"
      >
        <Activity size={13} aria-hidden="true" />
        <span>{autoRefresh ? 'Live' : 'Paused'}</span>
      </button>
      <IconButton label="Refresh health" className="toolbar-refresh" disabled={loading} onclick={refresh}>
        <RefreshCw size={15} aria-hidden="true" />
      </IconButton>
    </div>
  {/snippet}

  {#if error && !data}
    <div class="empty-state">
      <Server size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
      <strong>{error}</strong>
      <button type="button" class="btn btn-sm btn-primary" onclick={refresh}>Retry</button>
    </div>
  {:else if !data}
    <div class="empty-state"><strong>Reading server telemetry…</strong></div>
  {:else}
    <div class="card-body server-health-body">
      <div class="health-grid">
        <!-- CPU -->
        <div class="health-card">
          <div class="health-card-top">
            <span class="health-label"><Cpu size={14} aria-hidden="true" /> Processor</span>
            <span class="health-pct mono">{data.cpu?.used_percent?.toFixed?.(1) ?? 0}%</span>
          </div>
          <div class="health-bar">
            <div
              class={`health-fill ${meterLevel(data.cpu?.used_percent)}`}
              style:width={`${Math.min(100, Math.max(0, data.cpu?.used_percent || 0))}%`}
            ></div>
          </div>
          <div class="health-meta">
            <span>{data.cpu?.cores || 1} vCPU · {data.cpu?.model || data.host?.arch}</span>
            <span class="mono">Load {data.cpu?.load_1m} / {data.cpu?.load_5m} / {data.cpu?.load_15m}</span>
          </div>
        </div>

        <!-- Memory -->
        <div class="health-card">
          <div class="health-card-top">
            <span class="health-label"><MemoryStick size={14} aria-hidden="true" /> Memory</span>
            <span class="health-pct mono">{data.memory?.used_percent?.toFixed?.(1) ?? 0}%</span>
          </div>
          <div class="health-bar">
            <div
              class={`health-fill ${meterLevel(data.memory?.used_percent)}`}
              style:width={`${Math.min(100, Math.max(0, data.memory?.used_percent || 0))}%`}
            ></div>
          </div>
          <div class="health-meta">
            <span class="mono">{formatBytes(data.memory?.used_bytes)} / {formatBytes(data.memory?.total_bytes)}</span>
            <span>Available {formatBytes(data.memory?.available_bytes)}</span>
            {#if data.memory?.swap_total_bytes > 0}
              <span class="mono">Swap {formatBytes(data.memory.swap_used_bytes)} / {formatBytes(data.memory.swap_total_bytes)}</span>
            {/if}
          </div>
        </div>

        <!-- Disk -->
        <div class="health-card">
          <div class="health-card-top">
            <span class="health-label"><HardDrive size={14} aria-hidden="true" /> Storage</span>
            <span class="health-pct mono">{data.disk?.used_percent?.toFixed?.(1) ?? 0}%</span>
          </div>
          <div class="health-bar">
            <div
              class={`health-fill ${meterLevel(data.disk?.used_percent)}`}
              style:width={`${Math.min(100, Math.max(0, data.disk?.used_percent || 0))}%`}
            ></div>
          </div>
          <div class="health-meta">
            <span class="mono">{formatBytes(data.disk?.used_bytes)} / {formatBytes(data.disk?.total_bytes)}</span>
            <span>Free {formatBytes(data.disk?.available_bytes)} · Mount <code>{data.disk?.mount || '/'}</code></span>
          </div>
        </div>
      </div>

      <!-- Services Health -->
      {#if Array.isArray(data.services) && data.services.length > 0}
        <div class="health-services">
          <div class="health-section-title">Services</div>
          <div class="machine-table research-list boxed">
            {#each data.services as svc (svc.name)}
              <div class="health-svc-row">
                <div class="health-svc-left">
                  <span
                    class="status-dot"
                    class:status-online={svc.status === 'online'}
                    class:status-pending={svc.status === 'idle'}
                    aria-hidden="true"
                  ></span>
                  <span class="m-name">{svc.name}</span>
                </div>
                <div class="health-svc-right">
                  <span class="mono">{svc.detail}</span>
                  <span class="badge">{svc.status}</span>
                </div>
              </div>
            {/each}
          </div>
        </div>
      {/if}
    </div>
  {/if}
</PageCard>
