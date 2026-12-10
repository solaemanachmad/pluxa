<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import { Upload } from '@lucide/svelte';
  import Dialog from './Dialog.svelte';
  import RowMenu from './ui/RowMenu.svelte';
  import SegmentedTabs from './ui/SegmentedTabs.svelte';

  let { token, onCountChange = undefined } = $props();

  let skills = $state([]);
  let loading = $state(true);
  let busy = $state(false);

  // Add / Edit / Import dialog state
  let modalOpen = $state(false);
  let editingSlug = $state('');
  let editorMode = $state('form'); // 'form' | 'raw'
  let draftName = $state('');
  let draftSlug = $state('');
  let draftDescription = $state('');
  let draftBody = $state('');
  let draftRawMd = $state('');
  let fileInput = $state(null);

  async function request(suffix = '', method = 'GET', data) {
    const res = await fetch('/api/skills' + suffix, {
      method,
      headers: {
        Authorization: 'Bearer ' + token,
        'Content-Type': 'application/json',
      },
      body: data ? JSON.stringify(data) : undefined,
    });
    const body = await res.json();
    if (!res.ok || body.ok === false) {
      throw new Error(body.error || 'Could not update skills.');
    }
    return body;
  }

  export async function refresh() {
    loading = true;
    try {
      const res = await request();
      skills = res.skills || [];
      onCountChange?.(skills.filter((s) => s.enabled).length);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      loading = false;
    }
  }

  export function openAdd() {
    editingSlug = '';
    editorMode = 'form';
    draftName = '';
    draftSlug = '';
    draftDescription = '';
    draftBody = '';
    draftRawMd = '';
    modalOpen = true;
  }

  function openEdit(skill) {
    editingSlug = skill.slug;
    editorMode = 'raw';
    draftName = skill.name;
    draftSlug = skill.slug;
    draftDescription = skill.description;
    draftBody = skill.body;
    draftRawMd = skill.raw_md;
    modalOpen = true;
  }

  function switchEditorMode(next) {
    if (next === editorMode) return;
    if (next === 'raw' && !draftRawMd.trim() && (draftName.trim() || draftBody.trim())) {
      const safeName = draftName.trim() || 'New Skill';
      const safeDesc = draftDescription.trim() || safeName;
      draftRawMd = `---\nname: ${safeName}\ndescription: ${safeDesc}\n---\n\n${draftBody.trim()}\n`;
    }
    editorMode = next;
  }

  async function handleImportFile(event) {
    const file = event.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      draftRawMd = text;
      editorMode = 'raw';
      if (!editingSlug && !draftSlug.trim()) {
        const base = file.name.replace(/\.md$/i, '').replace(/^skill$/i, '').trim();
        if (base) draftSlug = base.toLowerCase().replace(/[^a-z0-9_-]+/g, '-');
      }
      notify(`Loaded ${file.name}`);
    } catch (err) {
      notify(err.message || 'Could not read file.', 'error');
    } finally {
      event.target.value = '';
    }
  }

  async function save(event) {
    event.preventDefault();
    if (busy) return;
    busy = true;
    try {
      const payload =
        editorMode === 'raw'
          ? {
              slug: editingSlug || draftSlug.trim() || undefined,
              raw_md: draftRawMd,
            }
          : {
              slug: editingSlug || draftSlug.trim() || undefined,
              name: draftName.trim(),
              description: draftDescription.trim(),
              body: draftBody.trim(),
            };

      if (editingSlug) {
        await request('/' + encodeURIComponent(editingSlug), 'PATCH', payload);
        notify(`Saved skill "${editingSlug}".`);
      } else {
        const res = await request('', 'POST', payload);
        notify(`Saved skill "${res.skill?.slug || 'custom'}".`);
      }
      modalOpen = false;
      await refresh();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  async function toggleEnabled(skill) {
    if (busy) return;
    busy = true;
    try {
      await request('/' + encodeURIComponent(skill.slug), 'PATCH', {
        enabled: !skill.enabled,
      });
      await refresh();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  async function resetOrDelete(skill) {
    const isBuiltin = skill.source === 'builtin';
    const msg = isBuiltin
      ? `Reset "${skill.name}" back to the built-in SKILL.md default?`
      : `Delete custom skill "${skill.name}" (${skill.slug})?`;
    if (!confirm(msg)) return;
    busy = true;
    try {
      await request('/' + encodeURIComponent(skill.slug), 'DELETE');
      notify(isBuiltin ? `Reset "${skill.slug}" to default.` : `Deleted "${skill.slug}".`);
      await refresh();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  function downloadSkillMd(skill) {
    const blob = new Blob([skill.raw_md], { type: 'text/markdown;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `${skill.slug}-SKILL.md`;
    a.click();
    URL.revokeObjectURL(url);
  }

  onMount(refresh);
</script>

<div class="skills-wrap">
  <div class="skills-intro">
    <p>
      Standard <code>SKILL.md</code> workflows exposed to AI clients via MCP Prompts and <code>skills_list</code> / <code>skill_read</code>.
    </p>
  </div>

  {#if loading && skills.length === 0}
    <p class="skills-muted" role="status">Loading agent skills…</p>
  {:else if skills.length === 0}
    <div class="empty-state">
      <span>No agent skills configured.</span>
      <button type="button" class="btn btn-sm btn-primary" onclick={openAdd}>Add skill</button>
    </div>
  {:else}
    <ul class="skills-list">
      {#each skills as skill (skill.slug)}
        <li class="skill-row" class:disabled={!skill.enabled}>
          <div class="skill-info">
            <div class="skill-title">
              <strong>{skill.name}</strong>
              <span class="badge mono">{skill.slug}</span>
              {#if skill.source === 'builtin'}
                <span class="badge">{skill.overridden ? 'Modified' : 'Built-in'}</span>
              {:else}
                <span class="badge emerald">Custom</span>
              {/if}
            </div>
            <p class="skill-desc">{skill.description}</p>
          </div>

          <div class="skill-actions">
            <RowMenu
              label={`Actions for ${skill.name}`}
              items={[
                { label: 'Edit SKILL.md', disabled: busy, onclick: () => openEdit(skill) },
                { label: 'Download SKILL.md', onclick: () => downloadSkillMd(skill) },
                ...(skill.source === 'builtin' && skill.overridden
                  ? [{ label: 'Reset to default', danger: true, disabled: busy, onclick: () => resetOrDelete(skill) }]
                  : []),
                ...(skill.source === 'custom'
                  ? [{ label: 'Delete', danger: true, disabled: busy, onclick: () => resetOrDelete(skill) }]
                  : []),
              ]}
            />
            <button
              type="button"
              class="toggle-switch"
              class:on={skill.enabled}
              disabled={busy}
              onclick={() => toggleEnabled(skill)}
              title={skill.enabled ? 'Disable skill' : 'Enable skill'}
              aria-label={`Toggle ${skill.name}`}
              aria-pressed={skill.enabled}
            >
              <span class="toggle-knob"></span>
            </button>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<Dialog
  open={modalOpen}
  title={editingSlug ? `Edit skill: ${editingSlug}` : 'Add or import Agent Skill'}
  maxWidth="620px"
  closeOnBackdrop={false}
  onClose={() => { if (!busy) modalOpen = false; }}
>
  <form class="skill-form modal-form" onsubmit={save}>
    <div class="skill-form-top">
      <SegmentedTabs
        ariaLabel="Skill editor mode"
        maxWidth="240px"
        value={editorMode}
        onChange={switchEditorMode}
        items={[
          { id: 'form', label: 'Form' },
          { id: 'raw', label: 'SKILL.md' },
        ]}
      />
      <input
        bind:this={fileInput}
        type="file"
        accept=".md,text/markdown,text/plain"
        hidden
        onchange={handleImportFile}
      />
      <button type="button" class="btn btn-sm" disabled={busy} onclick={() => fileInput?.click()}>
        <Upload size={13} aria-hidden="true" />
        <span>Import .md</span>
      </button>
    </div>

    {#if editorMode === 'raw'}
      {#if !editingSlug}
        <label>
          Slug (optional — derived from frontmatter name if blank)
          <input class="input mono" bind:value={draftSlug} placeholder="my-research-skill" maxlength="64" />
        </label>
      {/if}
      <label>
        SKILL.md (YAML frontmatter + Markdown instructions)
        <textarea
          class="textarea mono skill-textarea"
          bind:value={draftRawMd}
          rows="13"
          placeholder={`---\nname: My Skill\ndescription: When and why the agent should use this skill\n---\n\n# Workflow\n1. Step one\n2. Step two`}
          required
        ></textarea>
      </label>
    {:else}
      <div class="field-grid-2" style="width:100%">
        <label>
          Name
          <input class="input" bind:value={draftName} placeholder="Paper Summarizer" maxlength="80" required />
        </label>
        <label>
          Slug
          <input
            class="input mono"
            bind:value={draftSlug}
            placeholder="paper-summarizer"
            maxlength="64"
            disabled={Boolean(editingSlug)}
          />
        </label>
      </div>
      <label>
        Description
        <input
          class="input"
          bind:value={draftDescription}
          placeholder="Short trigger description shown to AI clients"
          maxlength="320"
        />
      </label>
      <label>
        Instructions (Markdown)
        <textarea
          class="textarea mono skill-textarea"
          bind:value={draftBody}
          rows="10"
          placeholder="# Workflow\n1. Inspect available tools...\n2. Verify inputs..."
          required
        ></textarea>
      </label>
    {/if}

    <div class="dialog-actions">
      <button type="button" class="btn btn-sm" disabled={busy} onclick={() => (modalOpen = false)}>
        Cancel
      </button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={busy}>
        {busy ? 'Saving…' : 'Save skill'}
      </button>
    </div>
  </form>
</Dialog>

<style>
  .skills-wrap { min-width: 0; }
  .skills-intro {
    margin-bottom: 12px;
    padding-bottom: 10px;
    border-bottom: 1px solid var(--border);
  }
  .skills-intro p, .skills-muted {
    margin: 0;
    font-size: 12.5px;
    color: var(--text-secondary);
  }
  .skills-intro code {
    font-family: var(--font-mono, monospace);
    font-size: 12px;
  }
  .skills-list {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .skill-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding: 11px 0;
    border-bottom: 1px solid var(--border);
  }
  .skill-row:first-child { padding-top: 2px; }
  .skill-row:last-child { border-bottom: 0; padding-bottom: 2px; }
  .skill-row.disabled .skill-info { opacity: 0.6; }
  .skill-info {
    display: grid;
    gap: 4px;
    min-width: 0;
    flex: 1;
  }
  .skill-title {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    font-size: 13.5px;
  }
  .skill-desc {
    margin: 0;
    font-size: 12.5px;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  .skill-actions {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    flex: none;
  }
  .skill-form {
    display: grid;
    gap: 12px;
  }
  .skill-form-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    width: 100%;
  }
  .skill-form label {
    display: grid;
    width: 100%;
    gap: 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-secondary);
  }
  .skill-textarea {
    min-height: 210px;
    resize: vertical;
    font-size: 12.5px;
    line-height: 1.5;
  }
</style>
