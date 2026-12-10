<script>
  import { onMount } from 'svelte';
  import { notify } from './notifications.js';
  import {
    BookOpen,
    Check,
    Copy,
    Database,
    Download,
    ExternalLink,
    FileText,
    FileUp,
    FolderKanban,
    GitBranch,
    Pencil,
    Plus,
    RefreshCw,
    Search,
    Sparkles,
    StickyNote,
    Trash2,
  } from '@lucide/svelte';
  import Dialog from './Dialog.svelte';
  import PageCard from './ui/PageCard.svelte';
  import SegmentedTabs from './ui/SegmentedTabs.svelte';
  import IconButton from './ui/IconButton.svelte';
  import RowMenu from './ui/RowMenu.svelte';

  let { token, onOpenIntegrations, onOpenCompute } = $props();

  let subTab = $state('papers'); // 'papers' | 'refs' | 'notes' | 'write'
  let statusLoading = $state(true);
  let status = $state(null);

  let projects = $state([]);
  let counts = $state({ projects: 0, papers: 0, refs: 0, notes: 0, datasets: 0 });
  let selectedProject = $state('all');
  let loading = $state(false);

  // Papers & Knowledge Base
  let paperView = $state('library'); // 'library' | 'discover' | 'kb'
  let papers = $state([]);
  let paperFilter = $state('');
  let discoverQuery = $state('');
  let discoverSource = $state('all'); // 'all' | 'openalex' | 'semantic' | 'arxiv' | 'doi'
  let discoverBusy = $state(false);
  let discoverResults = $state([]);
  let ingestingKey = $state('');

  let kbQuery = $state('');
  let kbBusy = $state(false);
  let kbResults = $state([]);

  // Paper Detail / Review Matrix Modal
  let detailPaper = $state(null);
  let detailRefs = $state([]);
  let detailLoading = $state(false);
  let detailSaving = $state(false);
  let reviewDraft = $state({ method: '', dataset_used: '', key_metrics: '', limitations: '', summary: '' });

  // Ingest / Upload Paper Modal
  let showAddPaper = $state(false);
  let ingestMode = $state('url'); // 'url' | 'upload'
  let ingestBusy = $state(false);
  let ingestForm = $state({
    project: 'general',
    source: '',
    title: '',
    authors: '',
    year: '',
    doi: '',
    method: '',
    dataset_used: '',
    key_metrics: '',
    limitations: '',
  });
  let uploadFile = $state(null);

  // Refs & Datasets
  let refView = $state('refs'); // 'refs' | 'datasets'
  let refs = $state([]);
  let refKindFilter = $state('');
  let refFilter = $state('');
  let datasets = $state([]);

  let showAddRef = $state(false);
  let refBusy = $state(false);
  let refForm = $state({
    project: 'general',
    kind: 'github',
    title: '',
    repo_or_url: '',
    git_ref: '',
    file_path: '',
    paper_id: '',
    notes: '',
    tags: '',
  });

  // Core Integrations pickers (GitHub repos & Kaggle datasets)
  let ghConns = $state([]);
  let ghConnId = $state('');
  let ghRepos = $state([]);
  let ghReposLoading = $state(false);
  let kaggleConns = $state([]);
  let kaggleConnId = $state('');
  let kaggleDatasets = $state([]);
  let kaggleDsLoading = $state(false);

  // Add Dataset Modal
  let showAddDataset = $state(false);
  let dsBusy = $state(false);
  let dsForm = $state({
    project: 'general',
    slug: '',
    name: '',
    location: 'kaggle',
    kaggle_ref: '',
    mount_path: '',
    fmt: 'csv',
    description: '',
  });

  // Notes
  let notes = $state([]);
  let noteFilter = $state('');
  let showNoteDialog = $state(false);
  let noteBusy = $state(false);
  let editingNoteId = $state(null);
  let noteForm = $state({ project: 'general', title: '', content: '', tags: '' });

  // Writer, Manuscripts & Experiments
  let studioModPromise;
  const loadLaTeXStudio = () => (studioModPromise ??= import('./LaTeXStudio.svelte'));
  let activeManuscriptId = $state(null);
  let writeView = $state('manuscripts'); // 'manuscripts' | 'experiments' | 'exports'

  let manuscripts = $state([]);
  let showAddManuscript = $state(false);
  let msBusy = $state(false);
  let msForm = $state({
    project: 'general',
    title: '',
    venue: '',
    template: 'ieee',
    authors: '',
    repo_ref: '',
  });

  let experiments = $state([]);
  let showAddExp = $state(false);
  let expBusy = $state(false);
  let expForm = $state({
    project: 'general',
    name: '',
    dataset_slug: '',
    target_node: 'kaggle',
    metrics_text: '{"accuracy": 0.942, "f1": 0.938}',
    artifact_url: '',
  });

  let writeKind = $state('matrix'); // 'matrix' | 'bibtex' | 'table' | 'manuscript' | 'check'
  let writeFmt = $state('markdown');
  let writeTemplate = $state('ieee');
  let writeTitle = $state('');
  let writeAuthors = $state('');
  let writeTexInput = $state('');
  let writeBusy = $state(false);
  let writeOutput = $state('');
  let writeCheckResult = $state(null);

  const MS_STATUS_LABELS = {
    drafting: 'Drafting',
    submitted: 'Submitted',
    major_revision: 'Major revision',
    minor_revision: 'Minor revision',
    accepted: 'Accepted',
  };

  // Projects Modal
  let showProjectsDialog = $state(false);
  let projBusy = $state(false);
  let projForm = $state({ slug: '', name: '', category: 'research', status: 'active', description: '' });

  const defaultProject = $derived(selectedProject === 'all' ? 'general' : selectedProject);

  function authHeaders(extra = {}) {
    return { Authorization: `Bearer ${token}`, ...extra };
  }

  async function apiJson(path, options = {}) {
    const res = await fetch(`/api/research/${path}`, {
      ...options,
      headers: authHeaders({
        ...(options.body && !(options.body instanceof FormData) ? { 'Content-Type': 'application/json' } : {}),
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
    if (!res.ok) {
      throw new Error(data.detail || data.error || `Request failed (${res.status})`);
    }
    return data;
  }

  async function copyText(text, label = 'Copied') {
    try {
      await navigator.clipboard.writeText(text);
      notify(label);
    } catch {
      notify('Copy failed.', 'error');
    }
  }

  function downloadText(content, filename, mime = 'text/plain;charset=utf-8') {
    const blob = new Blob([content], { type: mime });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  }

  function formatDate(iso) {
    if (!iso) return '';
    try {
      return new Date(iso).toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' });
    } catch {
      return '';
    }
  }

  function externalUrlForRef(ref) {
    const v = (ref.repo_or_url || '').trim();
    if (!v) return '';
    if (/^https?:\/\//i.test(v)) return v;
    if (ref.kind === 'github' && /^[^/\s]+\/[^/\s]+$/.test(v)) return `https://github.com/${v}`;
    if (ref.kind === 'kaggle' && /^[^/\s]+\/[^/\s]+$/.test(v)) return `https://www.kaggle.com/datasets/${v}`;
    if (ref.kind === 'huggingface' && /^[^/\s]+\/[^/\s]+$/.test(v)) return `https://huggingface.co/${v}`;
    return '';
  }

  async function loadStatus() {
    statusLoading = true;
    try {
      const res = await fetch('/api/research/status', { headers: authHeaders(), cache: 'no-store' });
      const data = await res.json();
      status = data;
      if (data.configured && data.enabled && data.online) {
        await refreshAll();
      }
    } catch {
      status = { ok: false, configured: false, enabled: false, online: false };
    } finally {
      statusLoading = false;
    }
  }

  async function loadOverview() {
    const data = await apiJson('overview');
    projects = data.projects || [];
    counts = data.counts || counts;
    if (selectedProject !== 'all' && !projects.some((p) => p.slug === selectedProject)) {
      selectedProject = 'all';
    }
  }

  async function loadPapers() {
    const params = new URLSearchParams({ project: selectedProject, limit: '100' });
    if (paperFilter.trim()) params.set('q', paperFilter.trim());
    const data = await apiJson(`papers?${params}`);
    papers = data.papers || [];
  }

  async function loadRefs() {
    const params = new URLSearchParams({ project: selectedProject, limit: '100' });
    if (refKindFilter) params.set('kind', refKindFilter);
    if (refFilter.trim()) params.set('q', refFilter.trim());
    const data = await apiJson(`refs?${params}`);
    refs = data.references || [];
  }

  async function loadDatasets() {
    const params = new URLSearchParams({ project: selectedProject });
    const data = await apiJson(`datasets?${params}`);
    datasets = data.datasets || [];
  }

  async function loadNotes() {
    const params = new URLSearchParams({ project: selectedProject, limit: '100' });
    if (noteFilter.trim()) params.set('q', noteFilter.trim());
    const data = await apiJson(`notes?${params}`);
    notes = data.notes || [];
  }

  async function loadManuscripts() {
    const params = new URLSearchParams({ project: selectedProject });
    const data = await apiJson(`manuscripts?${params}`);
    manuscripts = data.manuscripts || [];
  }

  async function loadExperiments() {
    const params = new URLSearchParams({ project: selectedProject, limit: '50' });
    const data = await apiJson(`experiments?${params}`);
    experiments = data.experiments || [];
  }

  async function loadTabData() {
    if (!status?.online) return;
    loading = true;
    try {
      if (subTab === 'papers') await loadPapers();
      else if (subTab === 'refs') await Promise.all([loadRefs(), loadDatasets()]);
      else if (subTab === 'notes') await loadNotes();
      else if (subTab === 'write') await Promise.all([loadManuscripts(), loadExperiments()]);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      loading = false;
    }
  }

  async function refreshAll() {
    loading = true;
    try {
      await loadOverview();
      await loadTabData();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      loading = false;
    }
  }

  // Core Integrations loaders for Reference / Dataset pickers
  async function loadCoreConnections() {
    try {
      const [ghRes, kgRes] = await Promise.all([
        fetch('/api/github/connections', { headers: authHeaders() }),
        fetch('/api/kaggle/connections', { headers: authHeaders() }),
      ]);
      if (ghRes.ok) {
        const j = await ghRes.json();
        ghConns = j.connections || [];
        if (ghConns.length && !ghConnId) {
          ghConnId = ghConns[0].id;
          loadCoreGitHubRepos(ghConnId);
        }
      }
      if (kgRes.ok) {
        const j = await kgRes.json();
        kaggleConns = j.connections || [];
        if (kaggleConns.length && !kaggleConnId) {
          kaggleConnId = kaggleConns[0].id;
          loadCoreKaggleDatasets(kaggleConnId);
        }
      }
    } catch {}
  }

  async function loadCoreGitHubRepos(connId) {
    if (!connId) { ghRepos = []; return; }
    ghReposLoading = true;
    try {
      const res = await fetch(`/api/github/connections/${encodeURIComponent(connId)}/repos`, { headers: authHeaders() });
      if (res.ok) {
        const j = await res.json();
        ghRepos = j.repos || [];
      }
    } catch {
      ghRepos = [];
    } finally {
      ghReposLoading = false;
    }
  }

  async function loadCoreKaggleDatasets(connId) {
    if (!connId) { kaggleDatasets = []; return; }
    kaggleDsLoading = true;
    try {
      const res = await fetch(`/api/kaggle/connections/${encodeURIComponent(connId)}/datasets?group=my`, { headers: authHeaders() });
      if (res.ok) {
        const j = await res.json();
        kaggleDatasets = j.datasets || [];
      }
    } catch {
      kaggleDatasets = [];
    } finally {
      kaggleDsLoading = false;
    }
  }

  // Live Academic Paper Search
  async function runDiscover(e) {
    e?.preventDefault?.();
    const q = discoverQuery.trim();
    if (!q) return;
    discoverBusy = true;
    try {
      const body = discoverSource === 'doi'
        ? { doi: q }
        : { query: q, source: discoverSource, limit: 10 };
      const data = await apiJson('papers/search', { method: 'POST', body: JSON.stringify(body) });
      discoverResults = data.results || data.papers || [];
      if (discoverResults.length === 0) notify('No matching papers found.');
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      discoverBusy = false;
    }
  }

  async function quickIngestDiscovered(item) {
    const src = item.arxiv_id || item.pdf_url || '';
    if (!src) {
      notify('No arXiv ID or open-access PDF available for this paper.', 'error');
      return;
    }
    const key = item.doi || item.arxiv_id || item.title;
    ingestingKey = key;
    try {
      const res = await apiJson('papers/ingest', {
        method: 'POST',
        body: JSON.stringify({
          project: defaultProject,
          source: src,
          title: item.title || '',
          authors: item.authors || '',
          year: item.year || null,
          doi: item.doi || '',
        }),
      });
      notify(`Ingested "${res.title || item.title}" (${res.chunks_stored ?? 0} chunks).`);
      await Promise.all([loadOverview(), loadPapers()]);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      ingestingKey = '';
    }
  }

  // Knowledge Base Search
  async function runKbSearch(e) {
    e?.preventDefault?.();
    const q = kbQuery.trim();
    if (!q) return;
    kbBusy = true;
    try {
      const data = await apiJson('kb/search', {
        method: 'POST',
        body: JSON.stringify({ query: q, project: selectedProject, top_k: 10 }),
      });
      kbResults = data.hits || data.matches || data.results || [];
      if (kbResults.length === 0) notify('No matching excerpts in the knowledge base.');
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      kbBusy = false;
    }
  }

  // Open Paper Detail / Review Matrix
  async function openPaperDetail(paper) {
    detailPaper = paper;
    detailRefs = [];
    reviewDraft = {
      method: paper.method || '',
      dataset_used: paper.dataset_used || '',
      key_metrics: paper.key_metrics || '',
      limitations: paper.limitations || '',
      summary: paper.summary || '',
    };
    detailLoading = true;
    try {
      const data = await apiJson(`papers/${paper.id}`);
      if (data.paper) {
        detailPaper = data.paper;
        reviewDraft = {
          method: data.paper.method || '',
          dataset_used: data.paper.dataset_used || '',
          key_metrics: data.paper.key_metrics || '',
          limitations: data.paper.limitations || '',
          summary: data.paper.summary || '',
        };
      }
      detailRefs = data.references || [];
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      detailLoading = false;
    }
  }

  async function savePaperReview(e) {
    e?.preventDefault?.();
    if (!detailPaper) return;
    detailSaving = true;
    try {
      const data = await apiJson(`papers/${detailPaper.id}`, {
        method: 'PATCH',
        body: JSON.stringify(reviewDraft),
      });
      detailPaper = data.paper || detailPaper;
      notify('Paper review saved.');
      await loadPapers();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      detailSaving = false;
    }
  }

  async function copyPaperBibtex(paperId) {
    try {
      const data = await apiJson(`papers/${paperId}/bibtex`);
      if (data.bibtex) await copyText(data.bibtex, 'BibTeX copied.');
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  async function deletePaper(paper) {
    if (!confirm(`Delete paper "${paper.title}"?`)) return;
    try {
      await apiJson(`papers/${paper.id}`, { method: 'DELETE' });
      if (detailPaper?.id === paper.id) detailPaper = null;
      notify('Paper deleted.');
      await Promise.all([loadOverview(), loadPapers()]);
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  // Add / Upload Paper
  function openAddPaper() {
    ingestMode = 'url';
    uploadFile = null;
    ingestForm = {
      project: defaultProject,
      source: '',
      title: '',
      authors: '',
      year: '',
      doi: '',
      method: '',
      dataset_used: '',
      key_metrics: '',
      limitations: '',
    };
    showAddPaper = true;
  }

  async function submitPaperIngest(e) {
    e.preventDefault();
    ingestBusy = true;
    try {
      if (ingestMode === 'upload') {
        if (!uploadFile) {
          notify('Choose a PDF file to upload.', 'error');
          ingestBusy = false;
          return;
        }
        const fd = new FormData();
        fd.append('file', uploadFile);
        fd.append('project', ingestForm.project || 'general');
        fd.append('title', ingestForm.title);
        fd.append('authors', ingestForm.authors);
        fd.append('year', ingestForm.year);
        fd.append('doi', ingestForm.doi);
        fd.append('method', ingestForm.method);
        fd.append('dataset_used', ingestForm.dataset_used);
        fd.append('key_metrics', ingestForm.key_metrics);
        fd.append('limitations', ingestForm.limitations);
        const res = await apiJson('papers/upload', { method: 'POST', body: fd });
        notify(`Uploaded "${res.title}" (${res.chunks_stored ?? 0} chunks).`);
      } else {
        const res = await apiJson('papers/ingest', {
          method: 'POST',
          body: JSON.stringify({
            project: ingestForm.project || 'general',
            source: ingestForm.source.trim(),
            title: ingestForm.title.trim(),
            authors: ingestForm.authors.trim(),
            year: ingestForm.year.trim() ? Number(ingestForm.year) : null,
            doi: ingestForm.doi.trim(),
            method: ingestForm.method.trim(),
            dataset_used: ingestForm.dataset_used.trim(),
            key_metrics: ingestForm.key_metrics.trim(),
            limitations: ingestForm.limitations.trim(),
          }),
        });
        notify(`Ingested "${res.title}" (${res.chunks_stored ?? 0} chunks).`);
      }
      showAddPaper = false;
      paperView = 'library';
      await Promise.all([loadOverview(), loadPapers()]);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      ingestBusy = false;
    }
  }

  // References & Datasets CRUD
  function openAddRef() {
    refForm = {
      project: defaultProject,
      kind: 'github',
      title: '',
      repo_or_url: '',
      git_ref: '',
      file_path: '',
      paper_id: '',
      notes: '',
      tags: '',
    };
    showAddRef = true;
    loadCoreConnections();
  }

  async function submitRef(e) {
    e.preventDefault();
    refBusy = true;
    try {
      const tags = refForm.tags.split(',').map((t) => t.trim()).filter(Boolean);
      await apiJson('refs', {
        method: 'POST',
        body: JSON.stringify({
          project: refForm.project || 'general',
          kind: refForm.kind,
          title: refForm.title.trim(),
          repo_or_url: refForm.repo_or_url.trim(),
          git_ref: refForm.git_ref.trim(),
          file_path: refForm.file_path.trim(),
          paper_id: refForm.paper_id ? Number(refForm.paper_id) : null,
          notes: refForm.notes.trim(),
          tags,
        }),
      });
      showAddRef = false;
      notify('Reference saved.');
      await Promise.all([loadOverview(), loadRefs()]);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      refBusy = false;
    }
  }

  async function deleteRef(ref) {
    if (!confirm(`Remove reference "${ref.title}"?`)) return;
    try {
      await apiJson(`refs/${ref.id}`, { method: 'DELETE' });
      notify('Reference removed.');
      await Promise.all([loadOverview(), loadRefs()]);
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  function openAddDataset() {
    dsForm = {
      project: defaultProject,
      slug: '',
      name: '',
      location: 'kaggle',
      kaggle_ref: '',
      mount_path: '',
      fmt: 'csv',
      description: '',
    };
    showAddDataset = true;
    loadCoreConnections();
  }

  async function submitDataset(e) {
    e.preventDefault();
    dsBusy = true;
    try {
      const cleanSlug = (dsForm.slug || dsForm.name).trim().toLowerCase().replace(/[^a-z0-9_-]+/g, '_');
      await apiJson('datasets', {
        method: 'POST',
        body: JSON.stringify({
          project: dsForm.project || 'general',
          slug: cleanSlug,
          name: dsForm.name.trim(),
          location: dsForm.location,
          kaggle_ref: dsForm.kaggle_ref.trim(),
          mount_path: dsForm.mount_path.trim(),
          fmt: dsForm.fmt.trim() || 'csv',
          description: dsForm.description.trim(),
        }),
      });
      showAddDataset = false;
      notify('Dataset registered.');
      await Promise.all([loadOverview(), loadDatasets()]);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      dsBusy = false;
    }
  }

  async function deleteDataset(ds) {
    if (!confirm(`Remove dataset "${ds.name}" from catalog?`)) return;
    try {
      await apiJson(`datasets/${encodeURIComponent(ds.slug)}`, { method: 'DELETE' });
      notify('Dataset removed.');
      await Promise.all([loadOverview(), loadDatasets()]);
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  // Notes CRUD
  function openNewNote() {
    editingNoteId = null;
    noteForm = { project: defaultProject, title: '', content: '', tags: '' };
    showNoteDialog = true;
  }

  function openEditNote(note) {
    editingNoteId = note.id;
    noteForm = {
      project: note.project_slug || 'general',
      title: note.title || '',
      content: note.content || '',
      tags: Array.isArray(note.tags) ? note.tags.join(', ') : '',
    };
    showNoteDialog = true;
  }

  async function submitNote(e) {
    e.preventDefault();
    noteBusy = true;
    try {
      const tags = noteForm.tags.split(',').map((t) => t.trim()).filter(Boolean);
      if (editingNoteId) {
        await apiJson(`notes/${editingNoteId}`, {
          method: 'PATCH',
          body: JSON.stringify({
            title: noteForm.title.trim(),
            content: noteForm.content.trim(),
            tags,
          }),
        });
        notify('Note updated.');
      } else {
        await apiJson('notes', {
          method: 'POST',
          body: JSON.stringify({
            project: noteForm.project || 'general',
            title: noteForm.title.trim(),
            content: noteForm.content.trim(),
            author_ai: 'console',
            tags,
          }),
        });
        notify('Note saved.');
      }
      showNoteDialog = false;
      await Promise.all([loadOverview(), loadNotes()]);
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      noteBusy = false;
    }
  }

  async function deleteNote(note) {
    if (!confirm(`Delete note "${note.title}"?`)) return;
    try {
      await apiJson(`notes/${note.id}`, { method: 'DELETE' });
      notify('Note deleted.');
      await Promise.all([loadOverview(), loadNotes()]);
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  // Academic Writer
  async function runWriter(e) {
    e?.preventDefault?.();
    writeBusy = true;
    writeCheckResult = null;
    try {
      const data = await apiJson('write', {
        method: 'POST',
        body: JSON.stringify({
          kind: writeKind,
          project: selectedProject,
          fmt: writeFmt,
          template: writeTemplate,
          title: writeTitle.trim(),
          authors: writeAuthors.trim() || 'Author Name',
          tex_source: writeTexInput,
        }),
      });
      if (writeKind === 'check') {
        writeCheckResult = data;
        writeOutput = '';
      } else {
        writeOutput = data.content || '';
        if (!writeOutput.trim()) notify('No items available for this export.');
      }
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      writeBusy = false;
    }
  }

  // Projects CRUD
  async function submitProject(e) {
    e.preventDefault();
    projBusy = true;
    try {
      const slug = (projForm.slug || projForm.name).trim().toLowerCase().replace(/[^a-z0-9_-]+/g, '_');
      if (!slug) throw new Error('Project slug is required.');
      await apiJson('projects', {
        method: 'POST',
        body: JSON.stringify({
          slug,
          name: projForm.name.trim() || slug,
          category: projForm.category,
          status: projForm.status,
          description: projForm.description.trim(),
        }),
      });
      projForm = { slug: '', name: '', category: 'research', status: 'active', description: '' };
      notify(`Project "${slug}" saved.`);
      await loadOverview();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      projBusy = false;
    }
  }

  async function deleteProject(proj) {
    if (!confirm(`Delete project "${proj.name}" and its papers, notes, and references?`)) return;
    try {
      await apiJson(`projects/${encodeURIComponent(proj.slug)}`, { method: 'DELETE' });
      if (selectedProject === proj.slug) selectedProject = 'all';
      notify(`Project "${proj.slug}" deleted.`);
      await refreshAll();
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  // Manuscripts & Experiments CRUD
  function openNewManuscript() {
    msForm = {
      project: defaultProject,
      title: '',
      venue: '',
      template: 'ieee',
      authors: '',
      repo_ref: '',
    };
    showAddManuscript = true;
    loadCoreConnections();
  }

  async function submitManuscript(e) {
    e.preventDefault();
    msBusy = true;
    try {
      const data = await apiJson('manuscripts', {
        method: 'POST',
        body: JSON.stringify({
          project: msForm.project || 'general',
          title: msForm.title.trim(),
          venue: msForm.venue.trim(),
          template: msForm.template,
          authors: msForm.authors.trim() || 'Author Name',
          repo_ref: msForm.repo_ref.trim(),
          auto_scaffold: true,
        }),
      });
      showAddManuscript = false;
      notify('Manuscript created.');
      await loadManuscripts();
      if (data.manuscript?.id) {
        activeManuscriptId = data.manuscript.id;
      }
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      msBusy = false;
    }
  }

  async function deleteManuscript(ms) {
    if (!confirm(`Delete manuscript "${ms.title}"?`)) return;
    try {
      await apiJson(`manuscripts/${ms.id}`, { method: 'DELETE' });
      notify('Manuscript deleted.');
      await loadManuscripts();
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  function openAddExperiment() {
    expForm = {
      project: defaultProject,
      name: '',
      dataset_slug: '',
      target_node: 'kaggle',
      metrics_text: '{"accuracy": 0.942, "f1": 0.938}',
      artifact_url: '',
    };
    showAddExp = true;
  }

  async function submitExperiment(e) {
    e.preventDefault();
    expBusy = true;
    try {
      let metrics = {};
      if (expForm.metrics_text.trim()) {
        metrics = JSON.parse(expForm.metrics_text);
      }
      await apiJson('experiments', {
        method: 'POST',
        body: JSON.stringify({
          project: expForm.project || 'general',
          name: expForm.name.trim(),
          dataset_slug: expForm.dataset_slug.trim(),
          target_node: expForm.target_node.trim() || 'kaggle',
          metrics,
          artifact_url: expForm.artifact_url.trim(),
        }),
      });
      showAddExp = false;
      notify('Experiment result recorded.');
      await loadExperiments();
    } catch (err) {
      notify(err.message, 'error');
    } finally {
      expBusy = false;
    }
  }

  async function deleteExperiment(exp) {
    if (!confirm(`Remove experiment "${exp.name}"?`)) return;
    try {
      await apiJson(`experiments/${encodeURIComponent(exp.id)}`, { method: 'DELETE' });
      notify('Experiment removed.');
      await loadExperiments();
    } catch (err) {
      notify(err.message, 'error');
    }
  }

  function handlePrimaryAdd() {
    if (subTab === 'papers') openAddPaper();
    else if (subTab === 'refs') (refView === 'datasets' ? openAddDataset() : openAddRef());
    else if (subTab === 'notes') openNewNote();
    else if (subTab === 'write') (writeView === 'experiments' ? openAddExperiment() : openNewManuscript());
  }

  function handleProjectChange() {
    loadTabData();
  }

  function handleTabChange(next) {
    subTab = next;
    loadTabData();
  }

  onMount(() => {
    loadStatus();
  });
</script>

{#if activeManuscriptId}
  {#await loadLaTeXStudio()}
    <PageCard label="LaTeX Studio"><div class="empty-state"><strong>Loading LaTeX Studio…</strong></div></PageCard>
  {:then { default: LaTeXStudio }}
    <LaTeXStudio
      {token}
      manuscriptId={activeManuscriptId}
      onBack={() => {
        activeManuscriptId = null;
        loadManuscripts();
      }}
      onDeleted={() => {
        activeManuscriptId = null;
        loadManuscripts();
      }}
    />
  {/await}
{:else}
<PageCard label="Research" className="research-page" headerClass="research-toolbar">
  {#snippet header()}
    <SegmentedTabs
      ariaLabel="Research sections"
      className="research-subtabs"
      maxWidth="360px"
      value={subTab}
      onChange={handleTabChange}
      items={[
        { id: 'papers', label: 'Papers' },
        { id: 'refs', label: 'Refs' },
        { id: 'notes', label: 'Notes' },
        { id: 'write', label: 'Write' },
      ]}
    />

    {#if status?.online}
      <div class="header-actions research-header-actions">
        <div class="provider-picker research-project-picker">
          <span class="provider-picker-icon" aria-hidden="true">
            <BookOpen size={14} />
          </span>
          <select
            class="select provider-picker-select"
            aria-label="Research project"
            bind:value={selectedProject}
            onchange={handleProjectChange}
          >
            <option value="all">All projects</option>
            {#each projects as proj (proj.slug)}
              <option value={proj.slug}>{proj.name}</option>
            {/each}
          </select>
        </div>

        <IconButton label="Manage projects" onclick={() => (showProjectsDialog = true)}>
          <FolderKanban size={15} aria-hidden="true" />
        </IconButton>

        <IconButton label="Refresh research" className="toolbar-refresh" disabled={loading} onclick={refreshAll}>
          <RefreshCw size={15} aria-hidden="true" />
        </IconButton>

        {#if subTab !== 'write' || writeView !== 'exports'}
          <IconButton
            label={subTab === 'papers' ? 'Add paper' : subTab === 'notes' ? 'New note' : subTab === 'write' ? (writeView === 'experiments' ? 'Log experiment' : 'New manuscript') : refView === 'datasets' ? 'Add dataset' : 'Add reference'}
            variant="primary"
            onclick={handlePrimaryAdd}
          >
            <Plus size={16} aria-hidden="true" />
          </IconButton>
        {/if}
      </div>
    {:else}
      <div class="header-actions">
        <IconButton label="Check status" className="toolbar-refresh" disabled={statusLoading} onclick={loadStatus}>
          <RefreshCw size={15} aria-hidden="true" />
        </IconButton>
      </div>
    {/if}
  {/snippet}

  {#if statusLoading}
    <div class="empty-state"><strong>Connecting to Research…</strong></div>
  {:else if !status?.configured || !status?.enabled || !status?.online}
    <div class="empty-state research-offline">
      <BookOpen size={26} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
      <strong>
        {#if !status?.configured}
          Research extension is not connected
        {:else if !status?.enabled}
          Research extension is disabled
        {:else}
          Research service is unreachable
        {/if}
      </strong>
      <p>
        {#if !status?.configured}
          Register the Pluxa Research MCP service in Integrations to manage papers, knowledge base, references, and notes here.
        {:else if !status?.enabled}
          Enable the Research extension in Integrations to resume syncing with Pluxa Console and AI clients.
        {:else}
          Verify the Research container and bearer token in Integrations.
        {/if}
      </p>
      <div class="research-offline-actions">
        <button type="button" class="btn btn-sm btn-primary" onclick={() => onOpenIntegrations?.()}>
          Open Integrations
        </button>
        <button type="button" class="btn btn-sm" onclick={loadStatus}>Retry</button>
      </div>
    </div>
  {:else if subTab === 'papers'}
    <div class="research-subbar">
      <div class="research-pills" role="tablist" aria-label="Paper views">
        <button type="button" class="research-pill" class:active={paperView === 'library'} onclick={() => (paperView = 'library')}>
          Library <span class="pill-n">{papers.length}</span>
        </button>
        <button type="button" class="research-pill" class:active={paperView === 'discover'} onclick={() => (paperView = 'discover')}>
          Discover
        </button>
        <button type="button" class="research-pill" class:active={paperView === 'kb'} onclick={() => (paperView = 'kb')}>
          Knowledge base
        </button>
      </div>

      {#if paperView === 'library'}
        <form class="research-search" onsubmit={(e) => { e.preventDefault(); loadPapers(); }}>
          <Search size={14} class="search-ic" aria-hidden="true" />
          <input
            class="input research-search-input"
            type="search"
            placeholder="Filter title, author, method, DOI…"
            bind:value={paperFilter}
            oninput={() => loadPapers()}
          />
        </form>
      {/if}
    </div>

    {#if paperView === 'library'}
      {#if loading && papers.length === 0}
        <div class="empty-state"><strong>Loading papers…</strong></div>
      {:else if papers.length === 0}
        <div class="empty-state">
          <FileText size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
          <span>No papers stored yet.</span>
          <div class="research-offline-actions">
            <button type="button" class="btn btn-sm btn-primary" onclick={() => (paperView = 'discover')}>Discover papers</button>
            <button type="button" class="btn btn-sm" onclick={openAddPaper}>Ingest arXiv / PDF</button>
          </div>
        </div>
      {:else}
        <div class="machine-table research-list">
          {#each papers as p (p.id)}
            <div class="research-row">
              <button type="button" class="research-row-main" onclick={() => openPaperDetail(p)}>
                <div class="research-row-top">
                  <span class="m-name">{p.title}</span>
                  {#if p.year}<span class="badge mono">{p.year}</span>{/if}
                  {#if selectedProject === 'all'}<span class="badge">{p.project_slug}</span>{/if}
                  {#if p.chunk_count > 0}<span class="badge emerald">{p.chunk_count} chunks</span>{/if}
                </div>
                <div class="research-row-sub">
                  {#if p.authors}<span>{p.authors}</span>{/if}
                  {#if p.method}<span class="research-meta-tag">Method: {p.method}</span>{/if}
                  {#if p.key_metrics}<span class="research-meta-tag">Metrics: {p.key_metrics}</span>{/if}
                </div>
              </button>
              <div class="research-row-actions">
                <RowMenu
                  label={`Actions for ${p.title}`}
                  items={[
                    { label: 'Inspect & review', icon: Pencil, onclick: () => openPaperDetail(p) },
                    { label: 'Copy BibTeX', icon: Copy, onclick: () => copyPaperBibtex(p.id) },
                    ...(p.url || p.doi ? [{
                      label: 'Open source',
                      icon: ExternalLink,
                      onclick: () => window.open(p.url || `https://doi.org/${p.doi}`, '_blank', 'noopener'),
                    }] : []),
                    { label: 'Delete', icon: Trash2, danger: true, onclick: () => deletePaper(p) },
                  ]}
                />
              </div>
            </div>
          {/each}
        </div>
      {/if}
    {:else if paperView === 'discover'}
      <div class="card-body research-panel">
        <form class="research-discover-bar" onsubmit={runDiscover}>
          <select class="select research-source-select" aria-label="Search source" bind:value={discoverSource}>
            <option value="all">All sources</option>
            <option value="openalex">OpenAlex</option>
            <option value="semantic_scholar">Semantic Scholar</option>
            <option value="arxiv">arXiv</option>
            <option value="doi">DOI lookup</option>
          </select>
          <input
            class="input"
            type="text"
            placeholder={discoverSource === 'doi' ? '10.48550/arXiv.1706.03762' : 'Search academic papers…'}
            bind:value={discoverQuery}
            required
          />
          <button type="submit" class="btn btn-sm btn-primary" disabled={discoverBusy}>
            {discoverBusy ? 'Searching…' : 'Search'}
          </button>
        </form>

        {#if discoverResults.length === 0}
          <div class="empty-state compact">
            <Search size={22} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
            <span>Search OpenAlex, Semantic Scholar, arXiv, or verify a DOI. Ingest open-access papers directly into <code>{defaultProject}</code>.</span>
          </div>
        {:else}
          <div class="machine-table research-list boxed">
            {#each discoverResults as item, idx (item.doi || item.arxiv_id || idx)}
              {@const itemKey = item.doi || item.arxiv_id || item.title}
              {@const canIngest = Boolean(item.arxiv_id || item.pdf_url)}
              <div class="research-row">
                <div class="research-row-main static">
                  <div class="research-row-top">
                    <span class="m-name">{item.title}</span>
                    {#if item.year}<span class="badge mono">{item.year}</span>{/if}
                    {#if item.source}<span class="badge">{item.source}</span>{/if}
                    {#if item.citations > 0}<span class="badge mono">{item.citations} cites</span>{/if}
                  </div>
                  <div class="research-row-sub">
                    {#if item.authors}<span>{item.authors}</span>{/if}
                    {#if item.venue}<span>{item.venue}</span>{/if}
                  </div>
                  {#if item.abstract}
                    <p class="research-excerpt">{item.abstract}</p>
                  {/if}
                </div>
                <div class="research-row-actions">
                  {#if item.url}
                    <IconButton label="Open paper" onclick={() => window.open(item.url, '_blank', 'noopener')}>
                      <ExternalLink size={14} aria-hidden="true" />
                    </IconButton>
                  {/if}
                  <button
                    type="button"
                    class="btn btn-sm btn-primary"
                    disabled={!canIngest || ingestingKey === itemKey}
                    title={canIngest ? `Ingest into ${defaultProject}` : 'No open-access PDF or arXiv ID'}
                    onclick={() => quickIngestDiscovered(item)}
                  >
                    {ingestingKey === itemKey ? 'Ingesting…' : 'Ingest'}
                  </button>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {:else}
      <div class="card-body research-panel">
        <form class="research-discover-bar" onsubmit={runKbSearch}>
          <input
            class="input"
            type="text"
            placeholder="Search across ingested PDF chunks…"
            bind:value={kbQuery}
            required
          />
          <button type="submit" class="btn btn-sm btn-primary" disabled={kbBusy}>
            {kbBusy ? 'Searching…' : 'Search KB'}
          </button>
        </form>

        {#if kbResults.length === 0}
          <div class="empty-state compact">
            <Sparkles size={22} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
            <span>Query semantic and keyword excerpts across all ingested PDFs.</span>
          </div>
        {:else}
          <div class="machine-table research-list boxed">
            {#each kbResults as hit, idx (`${hit.paper_id}-${idx}`)}
              <div class="research-kb-item">
                <div class="research-row-top">
                  <span class="m-name">{hit.title || hit.paper_title || `Paper #${hit.paper_id}`}</span>
                  {#if hit.year}<span class="badge mono">{hit.year}</span>{/if}
                  <span class="badge">{hit.project || hit.project_slug}</span>
                  {#if typeof hit.score === 'number'}
                    <span class="badge emerald mono">{(hit.score * 100).toFixed(0)}%</span>
                  {/if}
                </div>
                <p class="research-kb-text">{hit.excerpt || hit.content}</p>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  {:else if subTab === 'refs'}
    <div class="research-subbar">
      <div class="research-pills" role="tablist" aria-label="Reference views">
        <button type="button" class="research-pill" class:active={refView === 'refs'} onclick={() => (refView = 'refs')}>
          References <span class="pill-n">{refs.length}</span>
        </button>
        <button type="button" class="research-pill" class:active={refView === 'datasets'} onclick={() => (refView = 'datasets')}>
          Datasets <span class="pill-n">{datasets.length}</span>
        </button>
      </div>

      {#if refView === 'refs'}
        <div class="research-filter-row">
          <select class="select research-kind-select" aria-label="Reference type" bind:value={refKindFilter} onchange={loadRefs}>
            <option value="">All types</option>
            <option value="github">GitHub</option>
            <option value="kaggle">Kaggle</option>
            <option value="huggingface">HuggingFace</option>
            <option value="docs">Docs</option>
          </select>
          <form class="research-search" onsubmit={(e) => { e.preventDefault(); loadRefs(); }}>
            <Search size={14} class="search-ic" aria-hidden="true" />
            <input
              class="input research-search-input"
              type="search"
              placeholder="Filter references…"
              bind:value={refFilter}
              oninput={() => loadRefs()}
            />
          </form>
        </div>
      {/if}
    </div>

    {#if refView === 'refs'}
      {#if refs.length === 0}
        <div class="empty-state">
          <GitBranch size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
          <span>No code or model references saved yet.</span>
          <button type="button" class="btn btn-sm btn-primary" onclick={openAddRef}>Add reference</button>
        </div>
      {:else}
        <div class="machine-table research-list">
          {#each refs as r (r.id)}
            {@const extUrl = externalUrlForRef(r)}
            <div class="research-row">
              <div class="research-row-main static">
                <div class="research-row-top">
                  <span class="m-name">{r.title}</span>
                  <span class="badge">{r.kind}</span>
                  {#if selectedProject === 'all'}<span class="badge">{r.project_slug}</span>{/if}
                  {#if r.git_ref}<span class="badge mono">{r.git_ref}</span>{/if}
                </div>
                <div class="research-row-sub">
                  <span class="mono">{r.repo_or_url}{r.file_path ? ` · ${r.file_path}` : ''}</span>
                  {#if r.paper_title}<span class="research-meta-tag">Paper: {r.paper_title}</span>{/if}
                </div>
                {#if r.notes}<p class="research-excerpt">{r.notes}</p>{/if}
              </div>
              <div class="research-row-actions">
                <RowMenu
                  label={`Actions for ${r.title}`}
                  items={[
                    { label: 'Copy reference', icon: Copy, onclick: () => copyText(r.repo_or_url, 'Reference copied.') },
                    ...(extUrl ? [{ label: 'Open link', icon: ExternalLink, onclick: () => window.open(extUrl, '_blank', 'noopener') }] : []),
                    ...(r.kind === 'kaggle' && onOpenCompute ? [{ label: 'Open Compute', icon: Database, onclick: () => onOpenCompute() }] : []),
                    { label: 'Delete', icon: Trash2, danger: true, onclick: () => deleteRef(r) },
                  ]}
                />
              </div>
            </div>
          {/each}
        </div>
      {/if}
    {:else}
      {#if datasets.length === 0}
        <div class="empty-state">
          <Database size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
          <span>No research datasets cataloged yet.</span>
          <button type="button" class="btn btn-sm btn-primary" onclick={openAddDataset}>Add dataset</button>
        </div>
      {:else}
        <div class="machine-table research-list">
          {#each datasets as d (d.slug)}
            <div class="research-row">
              <div class="research-row-main static">
                <div class="research-row-top">
                  <span class="m-name">{d.name}</span>
                  <span class="badge">{d.location}</span>
                  <span class="badge mono">{d.format}</span>
                  {#if selectedProject === 'all'}<span class="badge">{d.project_slug}</span>{/if}
                </div>
                <div class="research-row-sub">
                  {#if d.kaggle_ref}<span class="mono">{d.kaggle_ref}</span>{/if}
                  {#if d.mount_path}<span class="mono">{d.mount_path}</span>{/if}
                </div>
                {#if d.description}<p class="research-excerpt">{d.description}</p>{/if}
              </div>
              <div class="research-row-actions">
                <RowMenu
                  label={`Actions for ${d.name}`}
                  items={[
                    { label: 'Copy mount path', icon: Copy, onclick: () => copyText(d.mount_path || d.kaggle_ref || d.slug, 'Copied.') },
                    ...(d.location === 'kaggle' && onOpenCompute ? [{ label: 'Open Compute', icon: Database, onclick: () => onOpenCompute() }] : []),
                    { label: 'Delete', icon: Trash2, danger: true, onclick: () => deleteDataset(d) },
                  ]}
                />
              </div>
            </div>
          {/each}
        </div>
      {/if}
    {/if}
  {:else if subTab === 'notes'}
    <div class="research-subbar">
      <div class="research-subbar-label">
        Shared notes across Pluxa Console and connected AI clients
      </div>
      <form class="research-search" onsubmit={(e) => { e.preventDefault(); loadNotes(); }}>
        <Search size={14} class="search-ic" aria-hidden="true" />
        <input
          class="input research-search-input"
          type="search"
          placeholder="Filter notes…"
          bind:value={noteFilter}
          oninput={() => loadNotes()}
        />
      </form>
    </div>

    {#if notes.length === 0}
      <div class="empty-state">
        <StickyNote size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
        <span>No shared notes yet.</span>
        <button type="button" class="btn btn-sm btn-primary" onclick={openNewNote}>New note</button>
      </div>
    {:else}
      <div class="machine-table research-list">
        {#each notes as n (n.id)}
          <div class="research-row">
            <button type="button" class="research-row-main" onclick={() => openEditNote(n)}>
              <div class="research-row-top">
                <span class="m-name">{n.title}</span>
                {#if n.author_ai}<span class="badge mono">{n.author_ai}</span>{/if}
                {#if selectedProject === 'all'}<span class="badge">{n.project_slug}</span>{/if}
                {#if n.updated_at || n.created_at}
                  <span class="research-date">{formatDate(n.updated_at || n.created_at)}</span>
                {/if}
              </div>
              <p class="research-excerpt">{n.content}</p>
              {#if Array.isArray(n.tags) && n.tags.length > 0}
                <div class="research-tag-row">
                  {#each n.tags as tag}
                    <span class="badge mono">#{tag}</span>
                  {/each}
                </div>
              {/if}
            </button>
            <div class="research-row-actions">
              <RowMenu
                label={`Actions for ${n.title}`}
                items={[
                  { label: 'Edit', icon: Pencil, onclick: () => openEditNote(n) },
                  { label: 'Copy content', icon: Copy, onclick: () => copyText(n.content, 'Note copied.') },
                  { label: 'Delete', icon: Trash2, danger: true, onclick: () => deleteNote(n) },
                ]}
              />
            </div>
          </div>
        {/each}
      </div>
    {/if}
  {:else}
    <div class="research-subbar">
      <div class="research-pills" role="tablist" aria-label="Write views">
        <button type="button" class="research-pill" class:active={writeView === 'manuscripts'} onclick={() => (writeView = 'manuscripts')}>
          Manuscripts <span class="pill-n">{manuscripts.length}</span>
        </button>
        <button type="button" class="research-pill" class:active={writeView === 'experiments'} onclick={() => (writeView = 'experiments')}>
          Experiments <span class="pill-n">{experiments.length}</span>
        </button>
        <button type="button" class="research-pill" class:active={writeView === 'exports'} onclick={() => (writeView = 'exports')}>
          Exports
        </button>
      </div>
    </div>

    {#if writeView === 'manuscripts'}
      {#if manuscripts.length === 0}
        <div class="empty-state">
          <FileText size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
          <span>No LaTeX manuscripts yet.</span>
          <button type="button" class="btn btn-sm btn-primary" onclick={openNewManuscript}>New manuscript</button>
        </div>
      {:else}
        <div class="machine-table research-list">
          {#each manuscripts as m (m.id)}
            <div class="research-row">
              <button type="button" class="research-row-main" onclick={() => (activeManuscriptId = m.id)}>
                <div class="research-row-top">
                  <span class="m-name">{m.title}</span>
                  <span class="badge mono">{m.template}</span>
                  <span class="badge mono">{m.round}</span>
                  <span class="badge">{MS_STATUS_LABELS[m.status] || m.status}</span>
                  {#if m.open_reviews > 0}
                    <span class="badge danger">{m.open_reviews} open review{m.open_reviews === 1 ? '' : 's'}</span>
                  {/if}
                  {#if selectedProject === 'all'}<span class="badge">{m.project_slug}</span>{/if}
                </div>
                <div class="research-row-sub">
                  {#if m.venue}<span>{m.venue}</span>{/if}
                  {#if m.deadline}<span class="mono">Due {m.deadline}</span>{/if}
                  {#if m.repo_ref}<span class="mono">{m.repo_ref}</span>{/if}
                </div>
              </button>
              <div class="research-row-actions">
                <RowMenu
                  label={`Actions for ${m.title}`}
                  items={[
                    { label: 'Open LaTeX Studio', icon: Pencil, onclick: () => (activeManuscriptId = m.id) },
                    { label: 'Delete', icon: Trash2, danger: true, onclick: () => deleteManuscript(m) },
                  ]}
                />
              </div>
            </div>
          {/each}
        </div>
      {/if}
    {:else if writeView === 'experiments'}
      {#if experiments.length === 0}
        <div class="empty-state">
          <Sparkles size={24} strokeWidth={1.6} color="var(--text-muted)" aria-hidden="true" />
          <span>No experiment results logged for LaTeX tables yet.</span>
          <button type="button" class="btn btn-sm btn-primary" onclick={openAddExperiment}>Log experiment</button>
        </div>
      {:else}
        <div class="machine-table research-list">
          {#each experiments as exp (exp.id)}
            <div class="research-row">
              <div class="research-row-main static">
                <div class="research-row-top">
                  <span class="m-name">{exp.name}</span>
                  <span class="badge mono">{exp.target_node}</span>
                  {#if exp.dataset_slug}<span class="badge">{exp.dataset_slug}</span>{/if}
                  {#if selectedProject === 'all'}<span class="badge">{exp.project_slug}</span>{/if}
                </div>
                <div class="research-row-sub mono">
                  {#each Object.entries(exp.metrics || {}) as [k, v]}
                    <span>{k}={v}</span>
                  {/each}
                </div>
              </div>
              <div class="research-row-actions">
                <IconButton label={`Remove ${exp.name}`} variant="danger" onclick={() => deleteExperiment(exp)}>
                  <Trash2 size={14} aria-hidden="true" />
                </IconButton>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    {:else}
      <div class="card-body research-panel">
        <form class="research-writer-controls" onsubmit={runWriter}>
          <div class="research-writer-grid">
            <div class="field">
              <label class="field-label" for="rw-kind">Output</label>
              <select id="rw-kind" class="select" bind:value={writeKind}>
                <option value="matrix">Literature review matrix</option>
                <option value="bibtex">BibTeX bibliography</option>
                <option value="table">Experiment table</option>
                <option value="manuscript">LaTeX manuscript</option>
                <option value="check">LaTeX syntax check</option>
              </select>
            </div>

            {#if writeKind === 'matrix' || writeKind === 'table'}
              <div class="field">
                <label class="field-label" for="rw-fmt">Format</label>
                <select id="rw-fmt" class="select" bind:value={writeFmt}>
                  <option value="markdown">Markdown</option>
                  <option value="latex">LaTeX</option>
                </select>
              </div>
            {:else if writeKind === 'manuscript'}
              <div class="field">
                <label class="field-label" for="rw-tpl">Template</label>
                <select id="rw-tpl" class="select" bind:value={writeTemplate}>
                  <option value="ieee">IEEE</option>
                  <option value="springer">Springer</option>
                  <option value="elsevier">Elsevier</option>
                </select>
              </div>
            {/if}

            <div class="field research-writer-submit">
              <button type="submit" class="btn btn-sm btn-primary" disabled={writeBusy}>
                {writeBusy ? 'Generating…' : writeKind === 'check' ? 'Validate' : 'Generate'}
              </button>
            </div>
          </div>

          {#if writeKind === 'manuscript'}
            <div class="research-writer-grid two">
              <div class="field">
                <label class="field-label" for="rw-title">Title</label>
                <input id="rw-title" class="input" type="text" bind:value={writeTitle} placeholder="Paper title" />
              </div>
              <div class="field">
                <label class="field-label" for="rw-authors">Authors</label>
                <input id="rw-authors" class="input" type="text" bind:value={writeAuthors} placeholder="First Author, Second Author" />
              </div>
            </div>
          {:else if writeKind === 'check'}
            <div class="field">
              <label class="field-label" for="rw-tex">LaTeX source</label>
              <textarea
                id="rw-tex"
                class="input mono research-textarea"
                rows="7"
                bind:value={writeTexInput}
                placeholder="Paste LaTeX source to check environments, citations, and labels…"
                required
              ></textarea>
            </div>
          {/if}
        </form>

        {#if writeCheckResult}
          {@const checkIssues = writeCheckResult.issues || writeCheckResult.errors || []}
          <div class="research-output-box">
            <div class="research-output-head">
              <span class="badge {writeCheckResult.valid ? 'emerald' : 'danger'}">
                {writeCheckResult.valid ? 'Valid LaTeX' : `${checkIssues.length} issue${checkIssues.length === 1 ? '' : 's'} found`}
              </span>
            </div>
            <div class="research-check-body">
              {#if checkIssues.length}
                <p class="research-check-heading">Issues</p>
                <ul>
                  {#each checkIssues as issue}<li>{issue}</li>{/each}
                </ul>
              {:else}
                <p class="research-excerpt">No syntax or structure issues detected.</p>
              {/if}
            </div>
          </div>
        {:else if writeOutput}
          <div class="research-output-box">
            <div class="research-output-head">
              <span class="mono">{writeKind} · {selectedProject}</span>
              <div class="header-actions">
                <IconButton label="Copy output" onclick={() => copyText(writeOutput, 'Output copied.')}>
                  <Copy size={14} aria-hidden="true" />
                </IconButton>
                <IconButton
                  label="Download output"
                  onclick={() => {
                    const ext = writeKind === 'bibtex' ? 'bib' : (writeKind === 'manuscript' || writeFmt === 'latex') ? 'tex' : 'md';
                    downloadText(writeOutput, `${selectedProject}-${writeKind}.${ext}`);
                  }}
                >
                  <Download size={14} aria-hidden="true" />
                </IconButton>
              </div>
            </div>
            <pre class="research-code-pre">{writeOutput}</pre>
          </div>
        {/if}
      </div>
    {/if}
  {/if}
</PageCard>
{/if}

<!-- New Manuscript Dialog -->
<Dialog open={showAddManuscript} title="New LaTeX manuscript" maxWidth="540px" closeOnBackdrop={false} onClose={() => (showAddManuscript = false)}>
  <form class="modal-form" onsubmit={submitManuscript}>
    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="nms-proj">Project</label>
        <select id="nms-proj" class="select" bind:value={msForm.project}>
          {#each projects as p (p.slug)}
            <option value={p.slug}>{p.name}</option>
          {/each}
        </select>
      </div>
      <div class="field">
        <label class="field-label" for="nms-tpl">Template</label>
        <select id="nms-tpl" class="select" bind:value={msForm.template}>
          <option value="ieee">IEEE</option>
          <option value="springer">Springer LNCS</option>
          <option value="elsevier">Elsevier</option>
        </select>
      </div>
    </div>
    <div class="field">
      <label class="field-label" for="nms-title">Title</label>
      <input id="nms-title" class="input" type="text" required bind:value={msForm.title} placeholder="Manuscript title" />
    </div>
    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="nms-venue">Target venue</label>
        <input id="nms-venue" class="input" type="text" bind:value={msForm.venue} placeholder="IEEE TNNLS, CVPR…" />
      </div>
      <div class="field">
        <label class="field-label" for="nms-auth">Authors</label>
        <input id="nms-auth" class="input" type="text" bind:value={msForm.authors} placeholder="First Author, Second Author" />
      </div>
    </div>
    <div class="field">
      <label class="field-label" for="nms-repo">Linked GitHub repo</label>
      <input id="nms-repo" class="input mono" type="text" bind:value={msForm.repo_ref} placeholder="owner/repo (optional)" />
    </div>
    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showAddManuscript = false)}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={msBusy}>
        {msBusy ? 'Creating…' : 'Create & open Studio'}
      </button>
    </div>
  </form>
</Dialog>

<!-- Log Experiment Result Dialog -->
<Dialog open={showAddExp} title="Log experiment result" maxWidth="520px" closeOnBackdrop={false} onClose={() => (showAddExp = false)}>
  <form class="modal-form" onsubmit={submitExperiment}>
    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="exp-proj">Project</label>
        <select id="exp-proj" class="select" bind:value={expForm.project}>
          {#each projects as p (p.slug)}
            <option value={p.slug}>{p.name}</option>
          {/each}
        </select>
      </div>
      <div class="field">
        <label class="field-label" for="exp-node">Compute target</label>
        <input id="exp-node" class="input mono" type="text" bind:value={expForm.target_node} placeholder="kaggle / desktop" />
      </div>
    </div>
    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="exp-name">Model / run name</label>
        <input id="exp-name" class="input" type="text" required bind:value={expForm.name} placeholder="TimesNet + MHA (8 heads)" />
      </div>
      <div class="field">
        <label class="field-label" for="exp-ds">Dataset</label>
        <input id="exp-ds" class="input mono" type="text" bind:value={expForm.dataset_slug} placeholder="gazecom" />
      </div>
    </div>
    <div class="field">
      <label class="field-label" for="exp-met">Metrics JSON</label>
      <textarea id="exp-met" class="input mono research-textarea" rows="3" bind:value={expForm.metrics_text} required></textarea>
    </div>
    <div class="field">
      <label class="field-label" for="exp-art">Artifact or run URL</label>
      <input id="exp-art" class="input mono" type="text" bind:value={expForm.artifact_url} placeholder="Optional link" />
    </div>
    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showAddExp = false)}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={expBusy}>
        {expBusy ? 'Saving…' : 'Save experiment'}
      </button>
    </div>
  </form>
</Dialog>

<!-- Paper Detail & Literature Review Matrix Dialog -->
<Dialog open={Boolean(detailPaper)} title={detailPaper?.title || 'Paper'} maxWidth="640px" closeOnBackdrop={false} onClose={() => (detailPaper = null)}>
  {#if detailPaper}
    <form class="modal-form" onsubmit={savePaperReview}>
      <div class="research-detail-meta">
        {#if detailPaper.authors}<div>{detailPaper.authors}</div>{/if}
        <div class="research-tag-row">
          {#if detailPaper.year}<span class="badge mono">{detailPaper.year}</span>{/if}
          <span class="badge">{detailPaper.project_slug}</span>
          {#if detailPaper.doi}<span class="badge mono">{detailPaper.doi}</span>{/if}
          {#if detailPaper.chunk_count > 0}<span class="badge emerald">{detailPaper.chunk_count} chunks</span>{/if}
        </div>
      </div>

      {#if detailPaper.abstract}
        <div class="field">
          <span class="field-label">Abstract</span>
          <p class="research-abstract">{detailPaper.abstract}</p>
        </div>
      {/if}

      <div class="research-form-grid">
        <div class="field">
          <label class="field-label" for="rev-method">Method</label>
          <input id="rev-method" class="input" type="text" bind:value={reviewDraft.method} placeholder="Architecture or approach" />
        </div>
        <div class="field">
          <label class="field-label" for="rev-ds">Dataset used</label>
          <input id="rev-ds" class="input" type="text" bind:value={reviewDraft.dataset_used} placeholder="Benchmarks or datasets" />
        </div>
      </div>

      <div class="field">
        <label class="field-label" for="rev-metrics">Key metrics</label>
        <input id="rev-metrics" class="input" type="text" bind:value={reviewDraft.key_metrics} placeholder="Accuracy, F1, latency…" />
      </div>

      <div class="field">
        <label class="field-label" for="rev-lim">Limitations & research gap</label>
        <textarea id="rev-lim" class="input research-textarea" rows="3" bind:value={reviewDraft.limitations} placeholder="Open questions or weaknesses"></textarea>
      </div>

      <div class="field">
        <label class="field-label" for="rev-sum">Summary</label>
        <textarea id="rev-sum" class="input research-textarea" rows="3" bind:value={reviewDraft.summary} placeholder="Concise synthesis"></textarea>
      </div>

      {#if detailRefs.length > 0}
        <div class="field">
          <span class="field-label">Linked references</span>
          <div class="research-linked-refs">
            {#each detailRefs as lr (lr.id)}
              <div class="research-linked-ref">
                <span class="badge">{lr.kind}</span>
                <span>{lr.title}</span>
                <span class="mono">{lr.repo_or_url}</span>
              </div>
            {/each}
          </div>
        </div>
      {/if}

      <div class="modal-actions">
        <button type="button" class="btn btn-sm" onclick={() => copyPaperBibtex(detailPaper.id)}>Copy BibTeX</button>
        {#if detailPaper.url || detailPaper.doi}
          <button
            type="button"
            class="btn btn-sm"
            onclick={() => window.open(detailPaper.url || `https://doi.org/${detailPaper.doi}`, '_blank', 'noopener')}
          >
            Open source
          </button>
        {/if}
        <div style="flex:1"></div>
        <button type="button" class="btn btn-sm" onclick={() => (detailPaper = null)}>Close</button>
        <button type="submit" class="btn btn-sm btn-primary" disabled={detailSaving || detailLoading}>
          {detailSaving ? 'Saving…' : 'Save review'}
        </button>
      </div>
    </form>
  {/if}
</Dialog>

<!-- Ingest / Upload Paper Dialog -->
<Dialog open={showAddPaper} title="Add paper" maxWidth="540px" closeOnBackdrop={false} onClose={() => (showAddPaper = false)}>
  <form class="modal-form" onsubmit={submitPaperIngest}>
    <SegmentedTabs
      ariaLabel="Ingest source type"
      value={ingestMode}
      onChange={(next) => (ingestMode = next)}
      items={[
        { id: 'url', label: 'arXiv / PDF URL' },
        { id: 'upload', label: 'Upload PDF' },
      ]}
    />

    <div class="field">
      <label class="field-label" for="ing-proj">Project</label>
      <select id="ing-proj" class="select" bind:value={ingestForm.project}>
        {#each projects as p (p.slug)}
          <option value={p.slug}>{p.name}</option>
        {/each}
      </select>
    </div>

    {#if ingestMode === 'url'}
      <div class="field">
        <label class="field-label" for="ing-src">arXiv ID or PDF URL</label>
        <input id="ing-src" class="input mono" type="text" required bind:value={ingestForm.source} placeholder="2401.12345 or https://arxiv.org/pdf/2401.12345.pdf" />
      </div>
    {:else}
      <div class="field">
        <label class="field-label" for="ing-file">PDF file</label>
        <input
          id="ing-file"
          class="input"
          type="file"
          accept=".pdf,application/pdf"
          required
          onchange={(e) => { uploadFile = e.currentTarget.files?.[0] || null; }}
        />
      </div>
    {/if}

    <div class="field">
      <label class="field-label" for="ing-title">Title</label>
      <input id="ing-title" class="input" type="text" bind:value={ingestForm.title} placeholder="Optional for arXiv IDs" />
    </div>

    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="ing-authors">Authors</label>
        <input id="ing-authors" class="input" type="text" bind:value={ingestForm.authors} placeholder="Comma-separated" />
      </div>
      <div class="field">
        <label class="field-label" for="ing-year">Year</label>
        <input id="ing-year" class="input mono" type="text" bind:value={ingestForm.year} placeholder="2025" />
      </div>
    </div>

    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="ing-method">Method</label>
        <input id="ing-method" class="input" type="text" bind:value={ingestForm.method} placeholder="Optional" />
      </div>
      <div class="field">
        <label class="field-label" for="ing-ds">Dataset</label>
        <input id="ing-ds" class="input" type="text" bind:value={ingestForm.dataset_used} placeholder="Optional" />
      </div>
    </div>

    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showAddPaper = false)}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={ingestBusy}>
        {ingestBusy ? 'Processing…' : ingestMode === 'upload' ? 'Upload & ingest' : 'Ingest paper'}
      </button>
    </div>
  </form>
</Dialog>

<!-- Add Reference Dialog (Synced with Core GitHub & Kaggle) -->
<Dialog open={showAddRef} title="Add reference" maxWidth="540px" closeOnBackdrop={false} onClose={() => (showAddRef = false)}>
  <form class="modal-form" onsubmit={submitRef}>
    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="ref-proj">Project</label>
        <select id="ref-proj" class="select" bind:value={refForm.project}>
          {#each projects as p (p.slug)}
            <option value={p.slug}>{p.name}</option>
          {/each}
        </select>
      </div>
      <div class="field">
        <label class="field-label" for="ref-kind">Type</label>
        <select id="ref-kind" class="select" bind:value={refForm.kind}>
          <option value="github">GitHub</option>
          <option value="kaggle">Kaggle</option>
          <option value="huggingface">HuggingFace</option>
          <option value="docs">Docs</option>
        </select>
      </div>
    </div>

    {#if refForm.kind === 'github' && ghConns.length > 0}
      <div class="research-sync-box">
        <span class="field-label">Pick from connected GitHub</span>
        <div class="research-form-grid">
          <select
            class="select"
            aria-label="GitHub account"
            bind:value={ghConnId}
            onchange={() => loadCoreGitHubRepos(ghConnId)}
          >
            {#each ghConns as c (c.id)}
              <option value={c.id}>{c.label || c.username}</option>
            {/each}
          </select>
          <select
            class="select"
            aria-label="GitHub repository"
            disabled={ghReposLoading}
            onchange={(e) => {
              const full = e.currentTarget.value;
              if (!full) return;
              refForm.repo_or_url = full;
              if (!refForm.title) refForm.title = full.split('/')[1] || full;
            }}
          >
            <option value="">{ghReposLoading ? 'Loading repos…' : 'Select repository…'}</option>
            {#each ghRepos as repo (repo.full_name)}
              <option value={repo.full_name}>{repo.full_name}</option>
            {/each}
          </select>
        </div>
      </div>
    {:else if refForm.kind === 'kaggle' && kaggleConns.length > 0}
      <div class="research-sync-box">
        <span class="field-label">Pick from connected Kaggle</span>
        <div class="research-form-grid">
          <select
            class="select"
            aria-label="Kaggle account"
            bind:value={kaggleConnId}
            onchange={() => loadCoreKaggleDatasets(kaggleConnId)}
          >
            {#each kaggleConns as c (c.id)}
              <option value={c.id}>{c.label || c.username}</option>
            {/each}
          </select>
          <select
            class="select"
            aria-label="Kaggle dataset"
            disabled={kaggleDsLoading}
            onchange={(e) => {
              const slug = e.currentTarget.value;
              if (!slug) return;
              const picked = kaggleDatasets.find((d) => d.ref === slug);
              refForm.repo_or_url = slug;
              if (!refForm.title) refForm.title = picked?.title || slug.split('/')[1] || slug;
            }}
          >
            <option value="">{kaggleDsLoading ? 'Loading datasets…' : 'Select dataset…'}</option>
            {#each kaggleDatasets as ds (ds.ref)}
              <option value={ds.ref}>{ds.title || ds.ref}</option>
            {/each}
          </select>
        </div>
      </div>
    {/if}

    <div class="field">
      <label class="field-label" for="ref-title">Title</label>
      <input id="ref-title" class="input" type="text" required bind:value={refForm.title} placeholder="Reference title" />
    </div>

    <div class="field">
      <label class="field-label" for="ref-url">Repository or URL</label>
      <input id="ref-url" class="input mono" type="text" required bind:value={refForm.repo_or_url} placeholder="owner/repo or https://…" />
    </div>

    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="ref-git">Branch or tag</label>
        <input id="ref-git" class="input mono" type="text" bind:value={refForm.git_ref} placeholder="main" />
      </div>
      <div class="field">
        <label class="field-label" for="ref-paper">Linked paper</label>
        <select id="ref-paper" class="select" bind:value={refForm.paper_id}>
          <option value="">None</option>
          {#each papers as p (p.id)}
            <option value={String(p.id)}>{p.title}</option>
          {/each}
        </select>
      </div>
    </div>

    <div class="field">
      <label class="field-label" for="ref-notes">Notes</label>
      <textarea id="ref-notes" class="input research-textarea" rows="2" bind:value={refForm.notes} placeholder="Optional context"></textarea>
    </div>

    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showAddRef = false)}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={refBusy}>
        {refBusy ? 'Saving…' : 'Save reference'}
      </button>
    </div>
  </form>
</Dialog>

<!-- Add Dataset Dialog -->
<Dialog open={showAddDataset} title="Register dataset" maxWidth="520px" closeOnBackdrop={false} onClose={() => (showAddDataset = false)}>
  <form class="modal-form" onsubmit={submitDataset}>
    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="ds-proj">Project</label>
        <select id="ds-proj" class="select" bind:value={dsForm.project}>
          {#each projects as p (p.slug)}
            <option value={p.slug}>{p.name}</option>
          {/each}
        </select>
      </div>
      <div class="field">
        <label class="field-label" for="ds-loc">Location</label>
        <select id="ds-loc" class="select" bind:value={dsForm.location}>
          <option value="kaggle">Kaggle</option>
          <option value="local">Local machine</option>
          <option value="cloud">Cloud storage</option>
        </select>
      </div>
    </div>

    {#if dsForm.location === 'kaggle' && kaggleConns.length > 0}
      <div class="research-sync-box">
        <span class="field-label">Pick from connected Kaggle</span>
        <div class="research-form-grid">
          <select
            class="select"
            aria-label="Kaggle account"
            bind:value={kaggleConnId}
            onchange={() => loadCoreKaggleDatasets(kaggleConnId)}
          >
            {#each kaggleConns as c (c.id)}
              <option value={c.id}>{c.label || c.username}</option>
            {/each}
          </select>
          <select
            class="select"
            aria-label="Kaggle dataset"
            disabled={kaggleDsLoading}
            onchange={(e) => {
              const slug = e.currentTarget.value;
              if (!slug) return;
              const picked = kaggleDatasets.find((d) => d.ref === slug);
              dsForm.kaggle_ref = slug;
              dsForm.name = picked?.title || slug.split('/')[1] || slug;
              dsForm.slug = (slug.split('/')[1] || slug).toLowerCase().replace(/[^a-z0-9_-]+/g, '_');
            }}
          >
            <option value="">{kaggleDsLoading ? 'Loading…' : 'Select dataset…'}</option>
            {#each kaggleDatasets as ds (ds.ref)}
              <option value={ds.ref}>{ds.title || ds.ref}</option>
            {/each}
          </select>
        </div>
      </div>
    {/if}

    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="ds-name">Name</label>
        <input id="ds-name" class="input" type="text" required bind:value={dsForm.name} placeholder="Dataset name" />
      </div>
      <div class="field">
        <label class="field-label" for="ds-slug">Slug</label>
        <input id="ds-slug" class="input mono" type="text" bind:value={dsForm.slug} placeholder="auto-generated" />
      </div>
    </div>

    <div class="research-form-grid">
      <div class="field">
        <label class="field-label" for="ds-kref">Kaggle ref</label>
        <input id="ds-kref" class="input mono" type="text" bind:value={dsForm.kaggle_ref} placeholder="owner/dataset-slug" />
      </div>
      <div class="field">
        <label class="field-label" for="ds-fmt">Format</label>
        <input id="ds-fmt" class="input mono" type="text" bind:value={dsForm.fmt} placeholder="csv, parquet, images" />
      </div>
    </div>

    <div class="field">
      <label class="field-label" for="ds-desc">Description</label>
      <textarea id="ds-desc" class="input research-textarea" rows="2" bind:value={dsForm.description} placeholder="Optional notes"></textarea>
    </div>

    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showAddDataset = false)}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={dsBusy}>
        {dsBusy ? 'Saving…' : 'Save dataset'}
      </button>
    </div>
  </form>
</Dialog>

<!-- Create / Edit Note Dialog -->
<Dialog open={showNoteDialog} title={editingNoteId ? 'Edit note' : 'New note'} maxWidth="560px" closeOnBackdrop={false} onClose={() => (showNoteDialog = false)}>
  <form class="modal-form" onsubmit={submitNote}>
    {#if !editingNoteId}
      <div class="field">
        <label class="field-label" for="note-proj">Project</label>
        <select id="note-proj" class="select" bind:value={noteForm.project}>
          {#each projects as p (p.slug)}
            <option value={p.slug}>{p.name}</option>
          {/each}
        </select>
      </div>
    {/if}

    <div class="field">
      <label class="field-label" for="note-title">Title</label>
      <input id="note-title" class="input" type="text" required bind:value={noteForm.title} placeholder="Note title" />
    </div>

    <div class="field">
      <label class="field-label" for="note-body">Content</label>
      <textarea id="note-body" class="input research-textarea" rows="7" required bind:value={noteForm.content} placeholder="Findings, hypotheses, decisions…"></textarea>
    </div>

    <div class="field">
      <label class="field-label" for="note-tags">Tags</label>
      <input id="note-tags" class="input mono" type="text" bind:value={noteForm.tags} placeholder="ablation, baseline, draft" />
    </div>

    <div class="modal-actions">
      <button type="button" class="btn btn-sm" onclick={() => (showNoteDialog = false)}>Cancel</button>
      <button type="submit" class="btn btn-sm btn-primary" disabled={noteBusy}>
        {noteBusy ? 'Saving…' : editingNoteId ? 'Save changes' : 'Save note'}
      </button>
    </div>
  </form>
</Dialog>

<!-- Manage Projects Dialog -->
<Dialog open={showProjectsDialog} title="Projects" maxWidth="560px" closeOnBackdrop={false} onClose={() => (showProjectsDialog = false)}>
  <div class="modal-form">
    <form class="research-proj-create" onsubmit={submitProject}>
      <div class="research-form-grid">
        <div class="field">
          <label class="field-label" for="pr-name">Name</label>
          <input id="pr-name" class="input" type="text" required bind:value={projForm.name} placeholder="Project name" />
        </div>
        <div class="field">
          <label class="field-label" for="pr-slug">Slug</label>
          <input id="pr-slug" class="input mono" type="text" bind:value={projForm.slug} placeholder="auto" />
        </div>
      </div>
      <div class="research-form-grid">
        <div class="field">
          <label class="field-label" for="pr-cat">Category</label>
          <select id="pr-cat" class="select" bind:value={projForm.category}>
            <option value="research">Research</option>
            <option value="ml">ML</option>
            <option value="software">Software</option>
            <option value="teaching">Teaching</option>
          </select>
        </div>
        <div class="field">
          <label class="field-label" for="pr-status">Status</label>
          <select id="pr-status" class="select" bind:value={projForm.status}>
            <option value="active">Active</option>
            <option value="paused">Paused</option>
            <option value="completed">Completed</option>
            <option value="archived">Archived</option>
          </select>
        </div>
      </div>
      <div class="field">
        <label class="field-label" for="pr-desc">Description</label>
        <input id="pr-desc" class="input" type="text" bind:value={projForm.description} placeholder="Short scope" />
      </div>
      <div class="modal-actions" style="margin-top:4px">
        <button type="submit" class="btn btn-sm btn-primary" disabled={projBusy}>
          {projBusy ? 'Saving…' : 'Save project'}
        </button>
      </div>
    </form>

    <div class="research-proj-list">
      {#each projects as proj (proj.slug)}
        <div class="research-proj-item">
          <div class="research-proj-info">
            <div class="research-row-top">
              <span class="m-name">{proj.name}</span>
              <span class="badge mono">{proj.slug}</span>
              <span class="badge">{proj.category}</span>
            </div>
            <div class="research-row-sub">
              <span>{proj.paper_count || 0} papers</span>
              <span>{proj.ref_count || 0} refs</span>
              <span>{proj.note_count || 0} notes</span>
              <span>{proj.dataset_count || 0} datasets</span>
            </div>
          </div>
          {#if proj.slug !== 'general'}
            <IconButton label={`Delete ${proj.name}`} variant="danger" onclick={() => deleteProject(proj)}>
              <Trash2 size={14} aria-hidden="true" />
            </IconButton>
          {/if}
        </div>
      {/each}
    </div>
  </div>
</Dialog>
