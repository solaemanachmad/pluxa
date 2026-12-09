<script>
  import { notify } from './notifications.js';
  import { onMount } from 'svelte';
  import { Terminal } from '@xterm/xterm';
  import { FitAddon } from '@xterm/addon-fit';
  import '@xterm/xterm/css/xterm.css';

  let { token, device } = $props();
  let surface = $state();
  let sessions = $state([]);
  let active = $state('');
  let busy = $state(false);
  let terminal;
  let cursor = 0;
  let inputPending = false;
  let queuedInput = "";
  let inputTimer;
  let disposed = false;

  const url = `/api/pty/${encodeURIComponent(device)}/sessions`;
  const encode = new TextEncoder();

  async function api(id = '', data) {
    const response = await fetch(id ? `${url}/${encodeURIComponent(id)}` : url, {
      method: data === undefined ? 'GET' : 'POST',
      headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
      body: data === undefined ? undefined : JSON.stringify(data)
    });
    const json = await response.json();
    if (!response.ok) throw new Error(json.error || 'Terminal request failed.');
    return json;
  }

  async function refresh() {
    sessions = (await api()).sessions;
  }

  function attach(id) {
    active = id;
    queuedInput = "";
    cursor = 0;
    terminal.reset();
    if (id) terminal.focus();
  }

  async function open() {
    busy = true;
    try {
      const result = await api('', { rows: terminal.rows, cols: terminal.cols });
      await refresh();
      attach(result.id);
      notify(result.notice || '', 'info');
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      busy = false;
    }
  }

  async function close() {
    if (!active) return;
    busy = true;
    try {
      await api(active, { action: 'close' });
      attach('');
      await refresh();
      notify('Terminal session closed.');
    } catch (error) {
      notify(error.message, 'error');
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    terminal = new Terminal({ convertEol: false, scrollback: 1000, allowProposedApi: false });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(surface);
    terminal.parser.registerOscHandler(52, () => true);
    terminal.parser.registerOscHandler(8, () => true);
    fit.fit();
    let lastWidth = surface.clientWidth;
    let lastHeight = surface.clientHeight;
    let fitFrame = 0;
    const observer = new ResizeObserver(() => {
      if (!surface || disposed) return;
      const w = surface.clientWidth;
      const h = surface.clientHeight;
      if (w > 0 && h > 0 && (Math.abs(w - lastWidth) > 2 || Math.abs(h - lastHeight) > 2)) {
        lastWidth = w;
        lastHeight = h;
        cancelAnimationFrame(fitFrame);
        fitFrame = requestAnimationFrame(() => {
          if (!disposed) fit.fit();
        });
      }
    });
    observer.observe(surface);
    const resize = terminal.onResize(({ rows, cols }) => {
      if (active) api(active, { action: 'resize', rows, cols }).catch(error => { notify(error.message, 'error'); });
    });
    async function flushInput() {
      if (!active || busy || inputPending || !queuedInput || disposed) return;
      const id = active;
      let size = 0;
      let end = 0;
      for (const character of queuedInput) {
        const next = encode.encode(character).length;
        if (size + next > 4096) break;
        size += next;
        end += character.length;
      }
      const text = queuedInput.slice(0, end);
      queuedInput = queuedInput.slice(end);
      inputPending = true;
      try {
        const result = await api(id, { action: 'write', text });
        if (active === id && result.accepted !== size) {
          queuedInput = '';
          notify('The terminal accepted only part of the input. Pending input was cleared.');
        }
      } catch (error) {
        if (active === id) {
          queuedInput = '';
          notify(error.message, 'error');
        }
      } finally {
        inputPending = false;
        if (queuedInput && !disposed) inputTimer = setTimeout(flushInput, 20);
      }
    }
    const input = terminal.onData(text => {
      if (!active || busy) return;
      if (encode.encode(queuedInput + text).length > 16384) {
        notify('Terminal input buffer is full.');
        return;
      }
      queuedInput += text;
      clearTimeout(inputTimer);
      inputTimer = setTimeout(flushInput, 20);
    });
    let timer;
    async function poll() {
      const id = active;
      try {
        if (id) {
          const result = await api(id, { action: 'read', cursor });
          if (active === id && !disposed) {
            if (result.truncated) terminal.writeln('\r\n[Earlier output expired]');
            const bytes = Uint8Array.from(atob(result.data_base64), value => value.charCodeAt(0));
            if (bytes.length) terminal.write(bytes);
            cursor = result.next;
            if (result.state === 'closed' && !bytes.length) {
              active = '';
              notify('Shell exited. Select the session to review buffered output or close it.', 'info');
            }
          }
        }
      } catch (error) {
        if (active === id && !disposed) notify(error.message, 'error');
      } finally {
        if (!disposed) timer = setTimeout(poll, 300);
      }
    }
    refresh().catch(error => { notify(error.message, 'error'); });
    poll();
    return () => {
      disposed = true;
      cancelAnimationFrame(fitFrame);
      clearTimeout(timer);
      clearTimeout(inputTimer);
      observer.disconnect();
      input.dispose();
      resize.dispose();
      terminal.dispose();
    };
  });
</script>

<div class="interactive-terminal-wrap">
  <div class="card-body">
    <button class="btn btn-primary" onclick={open} disabled={busy}>Open interactive terminal</button>
    <select aria-label="Terminal session" class="input" value={active} onchange={event => attach(event.currentTarget.value)}>
      <option value="">Select a session</option>
      {#each sessions as id (id)}
        <option value={id}>{id.slice(0, 8)}</option>
      {/each}
    </select>
    <button class="btn" onclick={close} disabled={busy || !active}>Close session</button>
    <div bind:this={surface} class="interactive-terminal" aria-label="Interactive terminal"></div>
  </div>
</div>

<style>
  .interactive-terminal {
    min-height: 18rem;
    height: 48vh;
    max-width: 100%;
    margin-top: 0.75rem;
    overflow: hidden;
  }
</style>
