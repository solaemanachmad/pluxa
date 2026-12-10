<script>
  import { onDestroy, onMount } from 'svelte';
  import { notify } from './notifications.js';
  import {
    AlertTriangle,
    ArrowLeft,
    BookOpen,
    Check,
    Copy,
    Download,
    FileCode2,
    FileText,
    Mail,
    MessageSquareText,
    Play,
    Plus,
    Save,
    Settings,
    Sparkles,
    Trash2,
    Upload,
  } from '@lucide/svelte';
  import CodeMirrorEditor from './ui/CodeMirrorEditor.svelte';
  import Dialog from './Dialog.svelte';
  import IconButton from './ui/IconButton.svelte';
  import PageCard from './ui/PageCard.svelte';
  import RowMenu from './ui/RowMenu.svelte';
  import SegmentedTabs from './ui/SegmentedTabs.svelte';

  let {
    token,
    manuscriptId,
    onBack,
    onDeleted,
  } = $props();

  let loading = $state(true);
  let studioTab = $state('studio'); // 'studio' | 'reviews' | 'settings'
  let mobilePane = $state('editor'); // 'editor' | 'pdf'

  let manuscript = $state(null);
  let texSource = $state('');
  let savedTex = $state('');
  let metaForm = $state({
    title: '',
    venue: '',
    template: 'ieee',
    status: 'drafting',
    round: 'R0',
    deadline: '',
    authors: '',
    repo_ref: '',
  });
  let saving = $state(false);

  // Compiler & PDF preview
  let compilerInfo = $state(null);
  let compiling = $state(false);
  let pdfUrl = $state('');
  let compileErrors = $state([]);
  let compileLog = $state('');
  let showFullLog = $state(false);

  // Reviews & Rebuttal
  let reviews = $state([]);
  let reviewStatusFilter = $state('');
  let showAddReview = $state(false);
  let reviewBusy = $state(false);
  let reviewForm = $state({
    reviewer: 'Reviewer 1',
    round: 'R1',
    category: 'methodology',
    severity: 'major',
    comment: '',
  });
  let showImportEmail = $state(false);
  let importBusy = $state(false);
  let importEmailText = $state('');
  let importRound = $state('R1');
  let savingReviewId = $state(null);

  // Rebuttal export modal
  let showRebuttal = $state(false);
  let rebuttalFmt = $state('markdown');
  let rebuttalText = $state('');
  let rebuttalBusy = $state(false);

  // Email reminder
  let remindBusy = $state(false);

  // Citation picker
  let showCitePicker = $state(false);
  let citeLoading = $state(false);
  let citePapers = $state([]);
  let citeFilter = $state('');

  // Discard guard
  let showDiscard = $state(false);

  const dirty = $derived(texSource !== savedTex);
  const openReviewCount = $derived(reviews.filter((r) => r.status !== 'addressed').length);
  const filteredReviews = $derived(
    reviewStatusFilter ? reviews.filter((r) => r.status === reviewStatusFilter) : reviews
  );
  const filteredCitePapers = $derived.by(() => {
    const q = citeFilter.trim().toLowerCase();
    if (!q) return citePapers;
    return citePapers.filter((p) =>
      `${p.title || ''} ${p.authors || ''} ${p.year || ''} ${p.cite_key || ''}`.toLowerCase().includes(q)
    );
  });

  const STATUS_LABELS = {
    drafting: 'Drafting',
    submitted: 'Submitted',
    major_revision: 'Major revision',
    minor_revision: 'Minor revision',
    accepted: 'Accepted',
  };

  function authHeaders(extra = {}) {
    return { Authorization: `Bearer ${token}`, ...extra };
  }

  async function apiJson(path, options = {}) {
    const res = await fetch(`/api/research/${path}`, {
      ...options,
      headers: authHeaders({
        ...(options.body ? { 'Content-Type': 'application/json' } : {}),
        ...(options.headers || {}),
      }),
    });
    const text = await res.text();
    let data = {};
    try {
      data = text ? JSON.parse(text) : {};
    } catch {
      data = { error: text || `HTTP ${res.status}` };
    }
    if (!res.ok) throw new Error(data.detail || data.error || `Request failed (${res.status})`);
    return data;
  }

  function revokePdfUrl() {
    if (pdfUrl) {
      URL.revokeObjectURL(pdfUrl);
      pdfUrl = '';
    }
  }

  async function copyText(text, label = 'Copied') {
    try {
      await navigator.clipboard.writeText(text);
      notify(label);
    } catch {
      notify('Copy failed.', 'error');
    }
  }

  function downloadBlob(content, filename, mime = 'text/plain;charset=utf-8') {
    const blob = content instanceof Blob ? content : new Blob([content], { type: mime });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  }

  async function loadStudio() {
    loading = true;
    try {
      const [msData, compData] = await Promise.all([
        apiJson(`manuscripts/${manuscriptId}`),
        apiJson('latex/status').catch(() => ({ available: false })),
      ]);
      manuscript = msData.manuscript;
      reviews = msData.reviews || [];
      compilerInfo = compData;
      texSource = manuscript?.tex_source || '';
      savedTex = texSource;
      metaForm = {
        title: manuscript?.title || '',
        venue: manuscript?.venue || '',
        template: manuscript?.template || 'ieee',
        status: manuscript?.status || 'drafting',
        round: manuscript?.round || 'R0',
        deadline: manuscript?.deadline || '',
        authors: manuscript?.authors || '',
        repo_ref: manuscript?.repo_ref || '',
      };
      importRound = manuscript?.round && manuscript.round !== 'R0' ? manuscript.round : 'R1';
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      loading = false;
    }
  }

  async function saveTex(silent = false) {
    if (!manuscript) return;
    saving = true;
    try {
      const data = await apiJson(`manuscripts/${manuscript.id}`, {
        method: 'PATCH',
        body: JSON.stringify({ tex_source: texSource }),
      });
      manuscript = { ...manuscript, ...(data.manuscript || {}) };
      savedTex = texSource;
      if (!silent) notify('Manuscript saved.');
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      saving = false;
    }
  }

  async function saveSettings(e) {
    e?.preventDefault?.();
    if (!manuscript) return;
    saving = true;
    try {
      const data = await apiJson(`manuscripts/${manuscript.id}`, {
        method: 'PATCH',
        body: JSON.stringify({
          title: metaForm.title.trim() || manuscript.title,
          venue: metaForm.venue.trim(),
          template: metaForm.template,
          status: metaForm.status,
          round: metaForm.round.trim() || 'R0',
          deadline: metaForm.deadline.trim(),
          authors: metaForm.authors.trim(),
          repo_ref: metaForm.repo_ref.trim(),
        }),
      });
      manuscript = { ...manuscript, ...(data.manuscript || {}) };
      notify('Manuscript settings saved.');
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      saving = false;
    }
  }

  async function compilePdf() {
    if (!manuscript) return;
    compiling = true;
    compileErrors = [];
    compileLog = '';
    showFullLog = false;
    try {
      if (dirty) await saveTex(true);
      const res = await fetch(`/api/research/manuscripts/${manuscript.id}/compile`, {
        method: 'POST',
        headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({ tex_source: texSource }),
      });
      const ct = res.headers.get('content-type') || '';
      if (res.ok && ct.includes('application/pdf')) {
        const blob = await res.blob();
        revokePdfUrl();
        pdfUrl = URL.createObjectURL(blob);
        mobilePane = 'pdf';
        notify('PDF compiled.');
      } else {
        const errData = await res.json().catch(() => ({}));
        compileErrors = errData.errors?.length ? errData.errors : [errData.error || `Compile failed (${res.status})`];
        compileLog = errData.log || '';
        mobilePane = 'pdf';
        notify(compileErrors[0] || 'LaTeX compile failed.', 'error');
      }
    } catch (err) {
      compileErrors = [err.message];
      notify(err.message, 'error');
    } finally {
      compiling = false;
    }
  }

  async function insertGenerated(kind) {
    if (!manuscript) return;
    try {
      const data = await apiJson('write', {
        method: 'POST',
        body: JSON.stringify({
          kind,
          project: manuscript.project_slug,
          fmt: 'latex',
        }),
      });
      const snippet = (data.content || '').trim();
      if (!snippet) {
        notify(`No ${kind} data available in project "${manuscript.project_slug}".`);
        return;
      }
      const endTag = '\\end{document}';
      const idx = texSource.lastIndexOf(endTag);
      if (idx !== -1) {
        texSource = `${texSource.slice(0, idx).trimEnd()}\n\n${snippet}\n\n${texSource.slice(idx)}`;
      } else {
        texSource = `${texSource.trimEnd()}\n\n${snippet}\n`;
      }
      notify(`Inserted ${kind} into manuscript.`);
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  async function openCitePicker() {
    if (!manuscript) return;
    citeFilter = '';
    showCitePicker = true;
    citeLoading = true;
    try {
      const slug = manuscript.project_slug || 'general';
      const data = await apiJson(`papers?project=${encodeURIComponent(slug)}`);
      citePapers = data.papers || [];
    } catch (err) {
      notify(err.message, 'error');
      citePapers = [];
    } finally {
      citeLoading = false;
    }
  }

  function insertCitation(citeKey) {
    const cmd = `\\cite{${citeKey}}`;
    const endTag = '\\end{document}';
    const idx = texSource.lastIndexOf(endTag);
    if (idx !== -1) {
      const before = texSource.slice(0, idx).trimEnd();
      texSource = `${before} ${cmd}\n\n${texSource.slice(idx)}`;
    } else {
      texSource = `${texSource.trimEnd()} ${cmd}\n`;
    }
    showCitePicker = false;
    notify(`Inserted ${cmd}`);
  }

  async function runSyntaxCheck() {
    try {
      const data = await apiJson('write', {
        method: 'POST',
        body: JSON.stringify({ kind: 'check', tex_source: texSource }),
      });
      if (data.valid) {
        compileErrors = [];
        notify('LaTeX syntax looks valid.');
      } else {
        compileErrors = data.issues || ['Syntax issues detected.'];
        mobilePane = 'pdf';
        notify(`${compileErrors.length} syntax issue${compileErrors.length === 1 ? '' : 's'} found.`, 'error');
      }
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  async function downloadBibtex() {
    if (!manuscript) return;
    try {
      const data = await apiJson('write', {
        method: 'POST',
        body: JSON.stringify({ kind: 'bibtex', project: manuscript.project_slug }),
      });
      if (!data.content?.trim()) {
        notify('No papers stored in this project for BibTeX export.');
        return;
      }
      downloadBlob(data.content, 'references.bib');
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  async function downloadPdf() {
    if (!pdfUrl) {
      await compilePdf();
    }
    if (!pdfUrl || !manuscript) return;
    const res = await fetch(pdfUrl);
    const blob = await res.blob();
    const safe = (manuscript.title || 'manuscript').replace(/[^a-zA-Z0-9_-]+/g, '_');
    downloadBlob(blob, `${safe}.pdf`, 'application/pdf');
  }

  // Reviews CRUD
  async function reloadReviews() {
    if (!manuscript) return;
    const data = await apiJson(`manuscripts/${manuscript.id}/reviews`);
    reviews = data.reviews || [];
  }

  async function submitReview(e) {
    e.preventDefault();
    if (!manuscript) return;
    reviewBusy = true;
    try {
      await apiJson(`manuscripts/${manuscript.id}/reviews`, {
        method: 'POST',
        body: JSON.stringify(reviewForm),
      });
      reviewForm = { ...reviewForm, comment: '' };
      showAddReview = false;
      notify('Reviewer comment added.');
      await reloadReviews();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      reviewBusy = false;
    }
  }

  async function submitImportEmail(e) {
    e.preventDefault();
    if (!manuscript) return;
    importBusy = true;
    try {
      const data = await apiJson(`manuscripts/${manuscript.id}/reviews/import`, {
        method: 'POST',
        body: JSON.stringify({
          raw_email: importEmailText,
          round: importRound || 'R1',
          apply_deadline: true,
        }),
      });
      showImportEmail = false;
      importEmailText = '';
      if (data.deadline) {
        metaForm.deadline = data.deadline;
        metaForm.round = importRound || 'R1';
        manuscript = { ...manuscript, deadline: data.deadline, round: importRound || 'R1' };
      }
      notify(`Imported ${data.imported} reviewer comment${data.imported === 1 ? '' : 's'}.`);
      await reloadReviews();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      importBusy = false;
    }
  }

  async function saveReviewRow(item) {
    savingReviewId = item.id;
    try {
      await apiJson(`reviews/${item.id}`, {
        method: 'PATCH',
        body: JSON.stringify({
          status: item.status,
          response: item.response || '',
          changes_made: item.changes_made || '',
          evidence_ref: item.evidence_ref || '',
        }),
      });
      notify('Review item updated.');
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      savingReviewId = null;
    }
  }

  async function deleteReviewRow(item) {
    if (!confirm('Remove this reviewer comment?')) return;
    try {
      await apiJson(`reviews/${item.id}`, { method: 'DELETE' });
      reviews = reviews.filter((r) => r.id !== item.id);
      notify('Comment removed.');
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  async function openRebuttal(fmt = rebuttalFmt) {
    if (!manuscript) return;
    rebuttalFmt = fmt;
    showRebuttal = true;
    rebuttalBusy = true;
    try {
      const data = await apiJson(`manuscripts/${manuscript.id}/rebuttal?fmt=${encodeURIComponent(fmt)}`);
      rebuttalText = data.content || '';
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      rebuttalBusy = false;
    }
  }

  async function sendEmailReminder() {
    if (!manuscript) return;
    remindBusy = true;
    try {
      const res = await fetch('/api/research/remind', {
        method: 'POST',
        headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          title: manuscript.title,
          venue: metaForm.venue,
          round: metaForm.round,
          deadline: metaForm.deadline,
          open_reviews: openReviewCount,
          total_reviews: reviews.length,
        }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) throw new Error(data.error || `Failed (${res.status})`);
      notify(`Reminder email sent to ${data.sent_to}.`);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      remindBusy = false;
    }
  }

  async function handleDeleteManuscript() {
    if (!manuscript) return;
    if (!confirm(`Delete manuscript "${manuscript.title}" and all its reviewer comments?`)) return;
    try {
      await apiJson(`manuscripts/${manuscript.id}`, { method: 'DELETE' });
      notify('Manuscript deleted.');
      onDeleted?.();
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  function requestBack() {
    if (dirty) showDiscard = true;
    else onBack?.();
  }

  onMount(() => {
    loadStudio();
  });

  onDestroy(() => {
    revokePdfUrl();
  });
</script>

<PageCard label="LaTeX Studio" className="latex-studio-page" headerClass="latex-studio-head">
  {#snippet header()}
    <div class="latex-studio-title">
      <IconButton label="Back to manuscripts" onclick={requestBack}>
        <ArrowLeft size={16} aria-hidden="true" />
      </IconButton>
      <div class="latex-studio-ident">
        <div class="research-row-top">
          <span class="m-name">{manuscript?.title || 'Manuscript'}</span>
          {#if manuscript}
            <span class="badge mono">{manuscript.round}</span>
            <span class="badge">{STATUS_LABELS[manuscript.status] || manuscript.status}</span>
          {/if}
          {#if dirty}<span class="badge">Unsaved</span>{/if}
        </div>
      </div>
    </div>

    <div class="header-actions latex-studio-controls">
      <SegmentedTabs
        ariaLabel="Manuscript studio views"
        className="latex-studio-tabs"
        maxWidth="310px"
        value={studioTab}
        onChange={(next) => (studioTab = next)}
        items={[
          { id: 'studio', label: 'Editor' },
          { id: 'reviews', label: 'Reviews', badge: openReviewCount },
          { id: 'settings', label: 'Details' },
        ]}
      />

      {#if studioTab === 'studio'}
        <IconButton label="Save manuscript" disabled={saving || !dirty} onclick={() => saveTex(false)}>
          <Save size={15} aria-hidden="true" />
        </IconButton>
        <button type="button" class="btn btn-sm btn-primary" disabled={compiling || loading} onclick={compilePdf}>
          <Play size={13} aria-hidden="true" />
          <span>{compiling ? 'Compiling…' : 'Compile PDF'}</span>
        </button>
        <RowMenu
          label="Export manuscript"
          items={[
            { label: 'Download .pdf', icon: Download, onclick: downloadPdf },
            {
              label: 'Download .tex',
              icon: FileCode2,
              onclick: () => downloadBlob(texSource, `${(manuscript?.title || 'manuscript').replace(/[^a-zA-Z0-9_-]+/g, '_')}.tex`),
            },
            { label: 'Download references.bib', icon: BookOpen, onclick: downloadBibtex },
            { label: 'Delete manuscript', icon: Trash2, danger: true, onclick: handleDeleteManuscript },
          ]}
        />
      {/if}
    </div>
  {/snippet}

  {#if loading}
    <div class="empty-state"><strong>Loading manuscript…</strong></div>
  {:else if !manuscript}
    <div class="empty-state"><strong>Manuscript not found.</strong></div>
  {:else if studioTab === 'studio'}
    <div class="latex-subbar">
      <div class="latex-insert-bar">
        <button type="button" class="btn btn-sm" onclick={openCitePicker}>+ Cite</button>
        <button type="button" class="btn btn-sm" onclick={() => insertGenerated('matrix')}>+ Lit matrix</button>
        <button type="button" class="btn btn-sm" onclick={() => insertGenerated('table')}>+ Exp table</button>
        <button type="button" class="btn btn-sm" onclick={runSyntaxCheck}>Check syntax</button>
      </div>
      <div class="latex-mobile-switch">
        <div class="research-pills">
          <button type="button" class="research-pill" class:active={mobilePane === 'editor'} onclick={() => (mobilePane = 'editor')}>Source</button>
          <button type="button" class="research-pill" class:active={mobilePane === 'pdf'} onclick={() => (mobilePane = 'pdf')}>Preview</button>
        </div>
      </div>
    </div>

    <div class="latex-split" class:show-pdf={mobilePane === 'pdf'}>
      <div class="latex-editor-pane">
        <CodeMirrorEditor
          value={texSource}
          language="latex"
          minHeight="520px"
          maxHeight="72vh"
          ariaLabel="LaTeX manuscript source"
          onChange={(next) => (texSource = next)}
          onSave={() => saveTex(false)}
        />
      </div>

      <div class="latex-preview-pane">
        {#if compileErrors.length > 0}
          <div class="latex-error-panel">
            <div class="latex-error-head">
              <AlertTriangle size={15} aria-hidden="true" />
              <strong>Compilation issues ({compileErrors.length})</strong>
            </div>
            <ul>
              {#each compileErrors as err}
                <li class="mono">{err}</li>
              {/each}
            </ul>
            {#if compileLog}
              <button type="button" class="btn btn-sm" onclick={() => (showFullLog = !showFullLog)}>
                {showFullLog ? 'Hide compiler log' : 'Show compiler log'}
              </button>
              {#if showFullLog}
                <pre class="research-code-pre">{compileLog}</pre>
              {/if}
            {/if}
          </div>
        {:else if pdfUrl}
          <iframe class="latex-pdf-frame" title="Compiled PDF preview" src={pdfUrl}></iframe>
        {:else}
          <div class="empty-state compact latex-preview-empty">
            <FileText size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
            <strong>Live PDF Preview</strong>
            <p>
              {#if compilerInfo && !compilerInfo.available}
                LaTeX compiler is initializing on the server.
              {:else}
                Click <strong>Compile PDF</strong> to render your IEEE, Springer, or Elsevier manuscript with project BibTeX references.
              {/if}
            </p>
            <button type="button" class="btn btn-sm btn-primary" disabled={compiling} onclick={compilePdf}>
              {compiling ? 'Compiling…' : 'Compile PDF'}
            </button>
          </div>
        {/if}
      </div>
    </div>
  {:else if studioTab === 'reviews'}
    <div class="research-subbar">
      <div class="research-pills">
        <button type="button" class="research-pill" class:active={reviewStatusFilter === ''} onclick={() => (reviewStatusFilter = '')}>
          All <span class="pill-n">{reviews.length}</span>
        </button>
        <button type="button" class="research-pill" class:active={reviewStatusFilter === 'open'} onclick={() => (reviewStatusFilter = 'open')}>
          Open <span class="pill-n">{reviews.filter((r) => r.status === 'open').length}</span>
        </button>
        <button type="button" class="research-pill" class:active={reviewStatusFilter === 'in_progress'} onclick={() => (reviewStatusFilter = 'in_progress')}>
          In progress <span class="pill-n">{reviews.filter((r) => r.status === 'in_progress').length}</span>
        </button>
        <button type="button" class="research-pill" class:active={reviewStatusFilter === 'addressed'} onclick={() => (reviewStatusFilter = 'addressed')}>
          Addressed <span class="pill-n">{reviews.filter((r) => r.status === 'addressed').length}</span>
        </button>
      </div>

      <div class="header-actions">
        <button type="button" class="btn btn-sm" onclick={() => (showImportEmail = true)}>
          <Upload size={13} aria-hidden="true" />
          <span>Import email</span>
        </button>
        <button type="button" class="btn btn-sm" disabled={reviews.length === 0} onclick={() => openRebuttal('markdown')}>
          <FileText size={13} aria-hidden="true" />
          <span>Export rebuttal</span>
        </button>
        <IconButton label="Add reviewer comment" variant="primary" onclick={() => (showAddReview = true)}>
          <Plus size={15} aria-hidden="true" />
        </IconButton>
      </div>
    </div>

    {#if filteredReviews.length === 0}
      <div class="empty-state">
        <MessageSquareText size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
        <span>No reviewer comments in this view.</span>
        <div class="research-offline-actions">
          <button type="button" class="btn btn-sm btn-primary" onclick={() => (showImportEmail = true)}>Import decision email</button>
          <button type="button" class="btn btn-sm" onclick={() => (showAddReview = true)}>Add manually</button>
        </div>
      </div>
    {:else}
      <div class="card-body review-list">
        {#each filteredReviews as item (item.id)}
          <div class="review-card">
            <div class="review-card-head">
              <div class="research-row-top">
                <span class="m-name">{item.reviewer}</span>
                <span class="badge mono">{item.round}</span>
                <span class="badge">{item.category}</span>
                <span class="badge">{item.severity}</span>
              </div>
              <div class="header-actions">
                <select
                  class="select review-status-select"
                  aria-label="Review comment status"
                  bind:value={item.status}
                  onchange={() => saveReviewRow(item)}
                >
                  <option value="open">Open</option>
                  <option value="in_progress">In progress</option>
                  <option value="addressed">Addressed</option>
                </select>
                <IconButton label="Delete comment" variant="danger" onclick={() => deleteReviewRow(item)}>
                  <Trash2 size={14} aria-hidden="true" />
                </IconButton>
              </div>
            </div>

            <blockquote class="review-quote">{item.comment}</blockquote>

            <div class="field">
              <label class="field-label" for={`resp-${item.id}`}>Author response</label>
              <textarea
                id={`resp-${item.id}`}
                class="input research-textarea"
                rows="2"
                bind:value={item.response}
                placeholder="Write point-by-point response for the rebuttal letter…"
              ></textarea>
            </div>

            <div class="research-form-grid">
              <div class="field">
                <label class="field-label" for={`chg-${item.id}`}>Changes in manuscript</label>
                <input
                  id={`chg-${item.id}`}
                  class="input"
                  type="text"
                  bind:value={item.changes_made}
                  placeholder="Section IV-B, Table III…"
                />
              </div>
              <div class="field">
                <label class="field-label" for={`ev-${item.id}`}>Evidence (commit / Kaggle run)</label>
                <input
                  id={`ev-${item.id}`}
                  class="input mono"
                  type="text"
                  bind:value={item.evidence_ref}
                  placeholder="commit hash, PR URL, or job ID"
                />
              </div>
            </div>

            <div class="review-card-foot">
              <button
                type="button"
                class="btn btn-sm btn-primary"
                disabled={savingReviewId === item.id}
                onclick={() => saveReviewRow(item)}
              >
                {savingReviewId === item.id ? 'Saving…' : 'Save response'}
              </button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  {:else}
    <form class="card-body research-panel" onsubmit={saveSettings}>
      <div class="research-form-grid">
        <div class="field">
          <label class="field-label" for="ms-title">Title</label>
          <input id="ms-title" class="input" type="text" required bind:value={metaForm.title} />
        </div>
        <div class="field">
          <label class="field-label" for="ms-venue">Target venue</label>
          <input id="ms-venue" class="input" type="text" bind:value={metaForm.venue} placeholder="IEEE TNNLS, CVPR, Elsevier…" />
        </div>
      </div>

      <div class="research-form-grid">
        <div class="field">
          <label class="field-label" for="ms-status">Submission status</label>
          <select id="ms-status" class="select" bind:value={metaForm.status}>
            <option value="drafting">Drafting</option>
            <option value="submitted">Submitted</option>
            <option value="major_revision">Major revision</option>
            <option value="minor_revision">Minor revision</option>
            <option value="accepted">Accepted</option>
          </select>
        </div>
        <div class="field">
          <label class="field-label" for="ms-round">Revision round</label>
          <input id="ms-round" class="input mono" type="text" bind:value={metaForm.round} placeholder="R0, R1, R2" />
        </div>
      </div>

      <div class="research-form-grid">
        <div class="field">
          <label class="field-label" for="ms-deadline">Revision deadline</label>
          <input id="ms-deadline" class="input mono" type="date" bind:value={metaForm.deadline} />
        </div>
        <div class="field">
          <label class="field-label" for="ms-tpl">LaTeX template</label>
          <select id="ms-tpl" class="select" bind:value={metaForm.template}>
            <option value="ieee">IEEE</option>
            <option value="springer">Springer</option>
            <option value="elsevier">Elsevier</option>
          </select>
        </div>
      </div>

      <div class="research-form-grid">
        <div class="field">
          <label class="field-label" for="ms-authors">Authors</label>
          <input id="ms-authors" class="input" type="text" bind:value={metaForm.authors} />
        </div>
        <div class="field">
          <label class="field-label" for="ms-repo">Linked GitHub repository</label>
          <input id="ms-repo" class="input mono" type="text" bind:value={metaForm.repo_ref} placeholder="owner/repo" />
        </div>
      </div>

      <div class="modal-actions">
        <button type="button" class="btn btn-sm" disabled={remindBusy} onclick={sendEmailReminder}>
          <Mail size={14} aria-hidden="true" />
          <span>{remindBusy ? 'Sending…' : 'Email deadline reminder'}</span>
        </button>
        <div style="flex:1"></div>
        <button type="button" class="btn btn-sm btn-danger" onclick={handleDeleteManuscript}>Delete</button>
        <button type="submit" class="btn btn-sm btn-primary" disabled={saving}>
          {saving ? 'Saving…' : 'Save details'}
        </button>
      </div>
    </form>
  {/if}
</PageCard>

<!-- Add Reviewer Comment Dialog -->
<Dialog open={showAddReview} title="Add reviewer comment" maxWidth="520px" closeOnBackdrop={false} onClose={() => (showAddReview = false)}>
  <form class="modal-form" onsubmit={submitReview}>
    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="rv-who">Reviewer</label>
        <input id="rv-who" class="input" type="text" required bind:value={reviewForm.reviewer} placeholder="Reviewer 1 / Editor" />
      </div>
      <div class="field">
        <label class="field-label" for="rv-rnd">Round</label>
        <input id="rv-rnd" class="input mono" type="text" bind:value={reviewForm.round} placeholder="R1" />
      </div>
    </div>
    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="rv-cat">Category</label>
        <select id="rv-cat" class="select" bind:value={reviewForm.category}>
          <option value="methodology">Methodology</option>
          <option value="experiment">Experiment</option>
          <option value="writing">Writing</option>
          <option value="baseline">Baseline</option>
          <option value="other">Other</option>
        </select>
      </div>
      <div class="field">
        <label class="field-label" for="rv-sev">Severity</label>
        <select id="rv-sev" class="select" bind:value={reviewForm.severity}>
          <option value="major">Major</option>
          <option value="minor">Minor</option>
          <option value="suggestion">Suggestion</option>
        </select>
      </div>
    </div>
    <div class="field">
      <label class="field-label" for="rv-txt">Comment</label>
      <textarea id="rv-txt" class="input research-textarea" rows="4" required bind:value={reviewForm.comment} placeholder="Paste reviewer comment…"></textarea>
    </div>
    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showAddReview = false)}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={reviewBusy}>
        {reviewBusy ? 'Saving…' : 'Add comment'}
      </button>
    </div>
  </form>
</Dialog>

<!-- Import Reviewer Decision Email Dialog -->
<Dialog open={showImportEmail} title="Import reviewer email" maxWidth="580px" closeOnBackdrop={false} onClose={() => (showImportEmail = false)}>
  <form class="modal-form" onsubmit={submitImportEmail}>
    <div class="field">
      <label class="field-label" for="imp-rnd">Revision round</label>
      <input id="imp-rnd" class="input mono" type="text" bind:value={importRound} placeholder="R1" />
    </div>
    <div class="field">
      <label class="field-label" for="imp-email">Decision email text</label>
      <textarea
        id="imp-email"
        class="input research-textarea"
        rows="9"
        required
        bind:value={importEmailText}
        placeholder="Paste the decision letter from OJS, ScholarOne, Editorial Manager, or OpenReview. Reviewer sections, numbered points, and deadlines are extracted automatically."
      ></textarea>
    </div>
    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showImportEmail = false)}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={importBusy}>
        {importBusy ? 'Parsing…' : 'Parse & import'}
      </button>
    </div>
  </form>
</Dialog>

<!-- Export Rebuttal Dialog -->
<Dialog open={showRebuttal} title="Response to reviewers" maxWidth="680px" closeOnBackdrop={false} onClose={() => (showRebuttal = false)}>
  <div class="modal-form">
    <div class="research-subbar" style="padding:0 0 10px;border-bottom:1px solid var(--border)">
      <div class="research-pills">
        <button type="button" class="research-pill" class:active={rebuttalFmt === 'markdown'} onclick={() => openRebuttal('markdown')}>Markdown</button>
        <button type="button" class="research-pill" class:active={rebuttalFmt === 'latex'} onclick={() => openRebuttal('latex')}>LaTeX</button>
      </div>
      <div class="header-actions">
        <IconButton label="Copy rebuttal" onclick={() => copyText(rebuttalText, 'Rebuttal copied.')}>
          <Copy size={14} aria-hidden="true" />
        </IconButton>
        <IconButton
          label="Download rebuttal"
          onclick={() => downloadBlob(rebuttalText, `Response_to_Reviewers_${manuscript?.round || 'R1'}.${rebuttalFmt === 'latex' ? 'tex' : 'md'}`)}
        >
          <Download size={14} aria-hidden="true" />
        </IconButton>
      </div>
    </div>
    {#if rebuttalBusy}
      <div class="empty-state compact"><strong>Generating rebuttal…</strong></div>
    {:else}
      <pre class="research-code-pre">{rebuttalText}</pre>
    {/if}
  </div>
</Dialog>

<!-- Unsaved Changes Guard -->
<Dialog open={showDiscard} title="Discard unsaved changes?" maxWidth="420px" closeOnBackdrop={false} onClose={() => (showDiscard = false)}>
  <div class="modal-form">
    <p class="research-excerpt" style="-webkit-line-clamp:unset;margin:0">
      Your LaTeX manuscript has unsaved edits. Save before leaving or discard them?
    </p>
    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showDiscard = false)}>Stay</button>
      <button type="button" class="btn btn-sm btn-danger" onclick={() => { showDiscard = false; onBack?.(); }}>Discard</button>
      <button type="button" class="btn btn-sm btn-primary" onclick={async () => { await saveTex(true); showDiscard = false; onBack?.(); }}>Save & close</button>
    </div>
  </div>
</Dialog>

<!-- Paper Citation Picker -->
<Dialog open={showCitePicker} title="Insert citation" maxWidth="560px" onClose={() => (showCitePicker = false)}>
  <div class="modal-form">
    <div class="field">
      <input
        class="input"
        type="search"
        bind:value={citeFilter}
        placeholder="Filter project papers by title, author, year, or cite key…"
        aria-label="Filter papers to cite"
      />
    </div>
    {#if citeLoading}
      <div class="empty-state compact"><strong>Loading project papers…</strong></div>
    {:else if filteredCitePapers.length === 0}
      <div class="empty-state compact">
        <BookOpen size={20} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
        <span>{citePapers.length === 0 ? 'No papers saved in this project yet.' : 'No matching papers.'}</span>
      </div>
    {:else}
      <div class="list" style="max-height:360px;overflow-y:auto;border:1px solid var(--border);border-radius:10px">
        {#each filteredCitePapers as paper (paper.id)}
          {@const key = paper.cite_key || `paper${paper.id}`}
          <div class="list-row" style="gap:10px">
            <div style="min-width:0;flex:1">
              <div class="research-row-top">
                <span class="m-name" style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">{paper.title}</span>
              </div>
              <div class="research-row-meta" style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;margin-top:3px">
                <span class="badge mono">{`\\cite{${key}}`}</span>
                {#if paper.year}<span class="badge mono">{paper.year}</span>{/if}
                {#if paper.authors}<span class="m-sub" style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;max-width:240px">{paper.authors}</span>{/if}
              </div>
            </div>
            <div class="header-actions" style="flex-shrink:0">
              <IconButton label="Copy citation command" onclick={() => copyText(`\\cite{${key}}`, `Copied \\cite{${key}}`)}>
                <Copy size={14} aria-hidden="true" />
              </IconButton>
              <button type="button" class="btn btn-sm btn-primary" onclick={() => insertCitation(key)}>Insert</button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showCitePicker = false)}>Close</button>
    </div>
  </div>
</Dialog>
