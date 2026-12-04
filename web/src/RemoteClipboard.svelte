<script>
  let { device, schema, callTool } = $props();
  const canRead = $derived(!schema?.required?.includes('text'));
  const canWrite = $derived(Boolean(schema?.properties?.text));
  let received = $state(null);
  let draft = $state('');
  let notice = $state('');
  let busy = $state(false);

  async function access(write) {
    busy = true;
    notice = '';
    received = null;
    try {
      const result = await callTool('clip', write ? { device, text: draft } : { device });
      const content = result.result?.content?.[0]?.text;
      if (result.error || result.result?.isError || typeof content !== 'string') {
        throw new Error('Clipboard request failed.');
      }
      if (write) {
        draft = '';
        notice = 'Remote clipboard updated.';
      } else {
        received = JSON.parse(content).text;
        if (typeof received !== 'string') throw new Error('Unexpected clipboard response.');
        notice = received ? 'Remote clipboard read.' : 'Remote clipboard is empty.';
      }
    } catch (error) {
      received = null;
      notice = error.message;
    } finally {
      busy = false;
    }
  }
</script>

<details class="card">
  <summary>Remote clipboard</summary>
  <div class="card-body">
    {#if canRead}
      <button class="btn btn-sm" disabled={busy} onclick={() => access(false)}>Read clipboard</button>
      {#if received}
        <textarea class="input" aria-label="Remote clipboard text" readonly value={received}></textarea>
        <button class="btn btn-sm" onclick={() => received = null}>Hide text</button>
      {/if}
    {/if}
    {#if canWrite}
      <label>
        Replacement text
        <textarea class="input" maxlength={schema.properties.text.maxLength} bind:value={draft}
                  autocomplete="off" spellcheck="false" disabled={busy}></textarea>
      </label>
      <button class="btn btn-sm" disabled={busy} onclick={() => access(true)}>Replace clipboard</button>
    {/if}
    {#if notice}<p role="status">{notice}</p>{/if}
  </div>
</details>
