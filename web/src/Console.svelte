<script>
  import { onMount } from 'svelte';
  import InteractiveTerminal from './InteractiveTerminal.svelte';
  import Artifacts from './Artifacts.svelte';
  import RemoteClipboard from './RemoteClipboard.svelte';
  import { deviceCapabilities } from './deviceCapabilities.js';
  import DeviceJobs from './DeviceJobs.svelte';
  import PluxaLogo from './PluxaLogo.svelte';

  let {
    theme,
    toggleTheme,
    sessionToken,
    currentUser,
    mcpEndpoint,
    routerUrl,
    researchUrl,
    devices,
    pairedDevices,
    refreshStatus,
    onSignOut,
    navigate
  } = $props();

  let activeTab = $state('fleet');
  let sidebarCollapsed = $state(false);
  let showConnectModal = $state(false);
  let auditLogs = $state([]);
  let activeSessions = $state([]);
  let extensions = $state([]);
  let extLoading = $state(false);
  let showAddExt = $state(false);
  let newExtName = $state('');
  let newExtSlug = $state('');
  let newExtEndpoint = $state('');
  let newExtHealth = $state('');
  let newExtToken = $state('');
  let newExtAdminOnly = $state(true);
  let extNotice = $state('');
  let editingExtTokenSlug = $state('');
  let extTokenDraft = $state('');

  // Inline rename state
  let renamingId = $state('');
  let renameDraft = $state('');
  let renameBusy = $state(false);

  // Slide-over Drawer Inspector state
  let selectedDeviceId = $state(null);
  let inspectorTab = $state('files');
  let explorerPath = $state('.');
  let explorerEntries = $state([]);
  let explorerFilePath = $state('');
  let explorerFileContent = $state('');
  let explorerFileBinary = $state(false);
  let editingFile = $state(false);
  let editFileDraft = $state('');
  let saveFileBusy = $state(false);
  let saveFileNotice = $state('');
  let explorerLoading = $state(false);
  let fileClipboard = $state(null);
  let pasteBusy = $state(false);
  let pasteNotice = $state('');
  let quickCmd = $state('');
  let termLines = $state([]);
  let termHistory = $state([]);
  let termHistIdx = $state(-1);
  let termInputEl = $state(null);
  let termBodyEl = $state(null);
  let quickShellLoading = $state(false);
  let terminalJobs = $state([]);
  let terminalHistoryError = $state("");

  // Cloud Files Drive state
  let driveDevice = $state('');
  let drivePath = $state('.');
  let driveDirectoryRequest = 0;
  let driveEntries = $state([]);
  let driveLoading = $state(false);
  let driveView = $state('grid');
  let driveSearch = $state('');
  let driveNotice = $state('');
  let driveUploadBusy = $state(false);
  let driveUploadInput = $state(null);
  let driveOpenFile = $state(null);
  let driveEditing = $state(false);
  let driveEditDraft = $state('');
  let driveSaveBusy = $state(false);

  // Live Screen state
  let screenImg = $state('');
  let screenMeta = $state({ width: 1920, height: 1080 });
  let screenLoading = $state(false);
  let screenAuto = $state(false);
  let screenError = $state('');
  let screenInputMode = $state('desktop'); // 'desktop' | 'touch'
  let screenClickMode = $state('left');
  let screenTypeText = $state('');
  let screenBusy = $state(false);
  let screenStageEl = $state(null);
  let screenFocused = $state(false);
  let screenFullscreen = $state(false);
  let screenKeyBuf = '';
  let screenKeyTimer = null;

  // Enroll & Pairing state
  let enrollOs = $state('windows');
  let showEnrollOptions = $state(false);
  let pairCode = $state('');
  let pairNotice = $state('');
  let builderName = $state('');
  let builderMode = $state('workspace');
  let builderDir = $state('');
  let builderEphemeral = $state(false);
  let qrModalTitle = $state('');
  let qrModalUrl = $state('');
  let qrModalDataUri = $state('');
  let qrModalLoading = $state(false);

  // Tool Console state
  let playDevice = $state('');
  let playTool = $state('info');
  let playPath = $state('.');
  let playCommand = $state('whoami');
  let playContent = $state('');
  let playOutput = $state('// Ready.');
  let playLoading = $state(false);
  let playLatency = $state(null);
  let srcDevice = $state('');
  let srcPath = $state('');
  let srcEntries = $state([]);
  let dstDevice = $state('');
  let dstPath = $state('');
  let dstEntries = $state([]);

  // Account tabs & state
  let accountTab = $state('profile');
  let editUsername = $state('');
  let profileNotice = $state('');
  let currentPass = $state('');
  let nextPass = $state('');
  let passNotice = $state('');
  let totpQr = $state('');
  let totpSecret = $state('');
  let totpVerifyCode = $state('');
  let totpDisablePass = $state('');
  let totpDisableCode = $state('');
  let totpNotice = $state('');

  let copiedKey = $state('');

  function toggleSidebar() {
    sidebarCollapsed = !sidebarCollapsed;
    localStorage.setItem('pluxa_sidebar', sidebarCollapsed ? '1' : '0');
  }

  // Merge online devices + paired offline devices into ONE unified list (zero duplicates)
  let allMachines = $derived.by(() => {
    const map = new Map();
    for (const d of devices) {
      map.set(d.device_id, {
        device_id: d.device_id,
        name: d.name || d.device_id,
        hostname: d.hostname || d.device_id,
        os: d.os,
        arch: d.arch,
        mode: d.mode,
        workspace: d.workspace,
        container: Boolean(d.container),
        online: true,
        paired: false,
        last_seen: null,
        awaitingConnection: false,
        raw: d
      });
    }
    for (const pd of pairedDevices) {
      const existing = map.get(pd.device_id);
      if (existing?.paired) continue;
      if (existing) {
        existing.paired = true;
        existing.last_seen = pd.last_seen;
        if (pd.name) existing.name = pd.name;
      } else {
        map.set(pd.device_id, {
          device_id: pd.device_id,
          name: pd.name || pd.device_id,
          hostname: pd.device_id,
          os: pd.os,
          arch: '',
          mode: pd.mode,
          workspace: '',
          container: false,
          online: false,
          paired: true,
          last_seen: pd.last_seen,
          awaitingConnection: pd.created_at === pd.last_seen,
          raw: null
        });
      }
    }
    return Array.from(map.values()).sort((a, b) => Number(b.online) - Number(a.online));
  });
  let machineQuery = $state('');
  let machineFilter = $state('all');
  const machineStates = [
    { id: 'all', label: 'All machines' },
    { id: 'online', label: 'Online' },
    { id: 'pending', label: 'Waiting for agent' },
    { id: 'offline', label: 'Offline' }
  ];

  function machineState(machine) {
    if (machine.online) return 'online';
    return machine.awaitingConnection ? 'pending' : 'offline';
  }

  let machineCounts = $derived.by(() => {
    const counts = { all: allMachines.length, online: 0, pending: 0, offline: 0 };
    for (const machine of allMachines) counts[machineState(machine)] += 1;
    return counts;
  });
  let visibleMachines = $derived.by(() => {
    const query = machineQuery.trim().toLowerCase();
    return allMachines.filter(machine =>
      (machineFilter === 'all' || machineState(machine) === machineFilter) &&
      (!query || [machine.name, machine.device_id, machine.hostname, machine.os]
        .some(value => value?.toLowerCase().includes(query)))
    );
  });

  let selectedMachine = $derived(allMachines.find(machine => machine.device_id === selectedDeviceId));
  let selectedDevice = $derived(selectedMachine?.raw ?? selectedMachine);

  $effect(() => {
    if (currentUser && !editUsername) {
      editUsername = currentUser.username || '';
    }
    if (!playDevice && devices.length > 0) {
      playDevice = devices[0].device_id;
    }
    if (!driveDevice && devices.length > 0) {
      driveDevice = devices[0].device_id;
    }
    if (!srcDevice && devices.length > 0) {
      srcDevice = devices[0].device_id;
    }
    if (!dstDevice && devices.length > 0) {
      dstDevice = (devices[1] || devices[0]).device_id;
    }
  });

  let baseUrl = $derived(mcpEndpoint.replace(/\/mcp$/, ''));

  let customCli = $derived.by(() => {
    const params = new URLSearchParams();
    const n = builderName.trim();
    const d = builderDir.trim();
    if (n) params.set('name', n);
    if (builderMode && builderMode !== 'workspace') params.set('mode', builderMode);
    if (d) params.set('dir', d);
    if (builderEphemeral) params.set('ephemeral', '1');
    const qs = params.toString();
    const path = enrollOs === 'windows' ? '/win' : '/sh';
    const url = qs ? `${baseUrl}${path}?${qs}` : `${baseUrl}${path}`;
    if (enrollOs === 'windows') {
      return qs ? `irm "${url}" | iex` : `irm ${url} | iex`;
    }
    return qs ? `curl -fsSL "${url}" | sh` : `curl -fsSL ${url} | sh`;
  });

  let mcpConfigSnippet = $derived(
    JSON.stringify(
      {
        mcpServers: {
          pluxa: {
            url: mcpEndpoint,
            headers: {
              Authorization: `Bearer ${sessionToken || '<YOUR_TOKEN>'}`
            }
          }
        }
      },
      null,
      2
    )
  );

  const tabTitles = {
    fleet: 'Machines',
    files: 'Files',
    enroll: 'Enroll Machine',
    extensions: 'Modules',
    console: 'Console',
    audit: 'Activity',
    account: 'Account'
  };

  function modeLabel(mode) {
    if (mode === 'readonly') return 'Read Only';
    if (mode === 'full') return 'Full';
    return 'Workspace';
  }

  function formatRelative(ts) {
    if (!ts) return 'Offline';
    const diffSec = Math.max(0, Math.floor((Date.now() - new Date(ts).getTime()) / 1000));
    if (diffSec < 60) return 'just now';
    if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m ago`;
    if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h ago`;
    return `${Math.floor(diffSec / 86400)}d ago`;
  }

  async function copyText(text, key) {
    try {
      await navigator.clipboard.writeText(text);
      copiedKey = key;
      setTimeout(() => {
        if (copiedKey === key) copiedKey = '';
      }, 1500);
    } catch {}
  }

  async function callMcpTool(toolName, args) {
    const r = await fetch('/mcp', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        Authorization: `Bearer ${sessionToken}`
      },
      body: JSON.stringify({
        jsonrpc: '2.0',
        id: Date.now(),
        method: 'tools/call',
        params: { name: toolName, arguments: args }
      })
    });
    return await r.json();
  }

  async function fetchAuditLogs() {
    try {
      const r = await fetch('/api/audit', {
        cache: 'no-store',
        headers: { Authorization: `Bearer ${sessionToken}` }
      });
      const j = await r.json();
      if (r.ok && j.ok) auditLogs = j.logs || [];
    } catch {}
  }

  async function fetchSessions() {
    try {
      const r = await fetch('/api/account/sessions', {
        cache: 'no-store',
        headers: { Authorization: `Bearer ${sessionToken}` }
      });
      const j = await r.json();
      if (r.ok && j.ok) activeSessions = j.sessions || [];
    } catch {}
  }

  async function fetchExtensions() {
    extLoading = true;
    try {
      const r = await fetch('/api/extensions', {
        cache: 'no-store',
        headers: { Authorization: `Bearer ${sessionToken}` }
      });
      const j = await r.json();
      if (r.ok && j.ok) extensions = j.extensions || [];
    } catch {} finally {
      extLoading = false;
    }
  }

  async function addExtension(e) {
    e.preventDefault();
    extNotice = '';
    const r = await fetch('/api/extensions', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({
        name: newExtName.trim(),
        slug: newExtSlug.trim(),
        endpoint: newExtEndpoint.trim(),
        health_url: newExtHealth.trim(),
        token: newExtToken.trim(),
        admin_only: newExtAdminOnly
      })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      newExtName = '';
      newExtSlug = '';
      newExtEndpoint = '';
      newExtHealth = '';
      newExtToken = '';
      newExtAdminOnly = true;
      showAddExt = false;
      extNotice = `Added extension "${j.slug}".`;
      await fetchExtensions();
    } else {
      extNotice = j.error || 'Failed to add extension.';
    }
  }

  async function toggleExtension(slug, enabled) {
    await fetch('/api/extensions/toggle', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ slug, enabled })
    });
    await fetchExtensions();
  }

  async function saveExtToken(slug, e) {
    e.preventDefault();
    await fetch('/api/extensions/token', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ slug, token: extTokenDraft.trim() })
    });
    editingExtTokenSlug = '';
    extTokenDraft = '';
    await fetchExtensions();
  }

  async function deleteExtension(slug) {
    if (!confirm(`Remove extension "${slug}"?`)) return;
    await fetch('/api/extensions/delete', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ slug })
    });
    await fetchExtensions();
  }

  onMount(() => {
    sidebarCollapsed = localStorage.getItem('pluxa_sidebar') === '1';
    driveView = localStorage.getItem('pluxa_drive_view') || 'grid';
    const savedInput = localStorage.getItem('pluxa_screen_input');
    if (savedInput === 'desktop' || savedInput === 'touch') {
      screenInputMode = savedInput;
    } else if (window.matchMedia?.('(pointer: coarse)').matches) {
      screenInputMode = 'touch';
    }
    const onFsChange = () => {
      screenFullscreen = Boolean(document.fullscreenElement);
    };
    document.addEventListener('fullscreenchange', onFsChange);
    fetchAuditLogs();
    fetchExtensions();
    const pairParam = new URLSearchParams(window.location.search).get('pair');
    if (pairParam) {
      activeTab = 'enroll';
      pairCode = pairParam.trim().toUpperCase();
      pairNotice = `Ready to approve ${pairCode}. Click Approve below.`;
      window.history.replaceState({}, '', '/console');
    }
  });

  async function openQrModal(title, url) {
    qrModalTitle = title;
    qrModalUrl = url;
    qrModalDataUri = '';
    qrModalLoading = true;
    try {
      const r = await fetch(`/api/qr?text=${encodeURIComponent(url)}`, {
        headers: { Authorization: `Bearer ${sessionToken}` }
      });
      const j = await r.json();
      if (r.ok && j.ok) qrModalDataUri = j.qr_data_uri;
    } finally {
      qrModalLoading = false;
    }
  }

  function startRename(m, e) {
    if (e) e.stopPropagation();
    renamingId = m.device_id;
    renameDraft = m.name || m.device_id;
  }

  function cancelRename(e) {
    if (e) e.stopPropagation();
    renamingId = '';
    renameDraft = '';
  }

  async function saveRename(deviceId, e) {
    if (e) {
      e.preventDefault();
      e.stopPropagation();
    }
    const clean = renameDraft.trim();
    if (!clean) return;
    renameBusy = true;
    try {
      const r = await fetch('/api/devices/rename', {
        method: 'POST',
        headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
        body: JSON.stringify({ device_id: deviceId, name: clean })
      });
      const j = await r.json();
      if (r.ok && j.ok) {
        renamingId = '';
        await refreshStatus();
      }
    } finally {
      renameBusy = false;
    }
  }

  async function loadTransferEntries(side, deviceId) {
    if (!deviceId) return;
    try {
      const j = await callMcpTool('files', { device: deviceId, path: '.' });
      if (j.result?.content?.[0]) {
        const parsed = JSON.parse(j.result.content[0].text);
        const list = (parsed.entries || []).filter(e => e.type === 'file').map(e => e.name);
        if (side === 'src') srcEntries = list;
        else dstEntries = list;
      }
    } catch {
      if (side === 'src') srcEntries = [];
      else dstEntries = [];
    }
  }

  $effect(() => {
    if (activeTab === 'console' && playTool === 'transfer') {
      if (srcDevice) loadTransferEntries('src', srcDevice);
      if (dstDevice) loadTransferEntries('dst', dstDevice);
    }
  });

  function termPrompt() {
    if (!selectedDevice) return '$';
    const label = selectedDevice.name || selectedDevice.device_id;
    return selectedDevice.os === 'windows' ? `PS ${label}>` : `${label}$`;
  }

  async function openInspector(machine, tab = 'files', e) {
    if (e) e.stopPropagation();
    const changed = selectedDevice?.device_id !== machine.device_id;
    activeTab = 'fleet';
    selectedDeviceId = machine.device_id;
    driveDevice = machine.device_id;
    inspectorTab = !machine.online && !['jobs', 'artifacts'].includes(tab) ? 'jobs' : tab;
    if (!machine.online) screenAuto = false;
    playDevice = machine.device_id;
    if (changed) {
      termLines = [];
      quickCmd = '';
      screenImg = '';
      screenError = '';
      screenAuto = false;
      drivePath = '.';
      driveEntries = [];
      driveLoading = false;
      driveNotice = '';
      driveOpenFile = null;
      driveEditing = false;
    }
    if (!machine.online) return;
    if (tab === 'files') {
      await loadDriveDir(drivePath || '.', machine.device_id);
    } else if (tab === 'screen') {
      await captureScreenFrame();
      setTimeout(() => screenStageEl?.focus(), 60);
    } else if (tab === 'shell') {
      setTimeout(() => termInputEl?.focus(), 40);
    }
  }

  async function switchWorkspaceMachine(deviceId) {
    const machine = allMachines.find(item => item.device_id === deviceId);
    if (machine) await openInspector(machine, inspectorTab);
  }

  function setScreenInputMode(mode) {
    screenInputMode = mode;
    localStorage.setItem('pluxa_screen_input', mode);
    if (mode === 'desktop') {
      setTimeout(() => screenStageEl?.focus(), 30);
    }
  }

  async function toggleScreenFullscreen() {
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else if (screenStageEl?.requestFullscreen) {
        await screenStageEl.requestFullscreen();
        setTimeout(() => screenStageEl?.focus(), 60);
      }
    } catch {}
  }

  async function loadDirectory(path) {
    if (!selectedDevice) return;
    explorerLoading = true;
    explorerFilePath = '';
    explorerFileContent = '';
    explorerFileBinary = false;
    editingFile = false;
    saveFileNotice = '';
    try {
      const j = await callMcpTool('files', { device: selectedDevice.device_id, path });
      if (j.result?.content?.[0]) {
        const parsed = JSON.parse(j.result.content[0].text);
        explorerPath = parsed.path || path;
        explorerEntries = parsed.entries || [];
      }
    } catch {
      explorerEntries = [];
    } finally {
      explorerLoading = false;
    }
  }

  function parentDirectory() {
    if (!explorerPath || explorerPath === '.' || explorerPath === '/') {
      loadDirectory('.');
      return;
    }
    const parts = explorerPath.replace(/\\/g, '/').split('/').filter(Boolean);
    parts.pop();
    loadDirectory(parts.length ? parts.join('/') : '.');
  }

  function entryFullPath(name) {
    if (!explorerPath || explorerPath === '.') return name;
    const sep = explorerPath.includes('\\') ? '\\' : '/';
    const trimmed = explorerPath.endsWith('/') || explorerPath.endsWith('\\')
      ? explorerPath.slice(0, -1)
      : explorerPath;
    return `${trimmed}${sep}${name}`;
  }

  function copyFileToClipboard(entry, e) {
    if (e) e.stopPropagation();
    if (!selectedDevice || entry.type === 'dir') return;
    fileClipboard = {
      deviceId: selectedDevice.device_id,
      deviceName: selectedDevice.name || selectedDevice.device_id,
      path: entryFullPath(entry.name),
      fileName: entry.name
    };
    pasteNotice = '';
  }

  async function pasteClipboardHere() {
    if (!selectedDevice || !fileClipboard || pasteBusy) return;
    pasteBusy = true;
    pasteNotice = '';
    try {
      const targetPath = entryFullPath(fileClipboard.fileName);
      const j = await callMcpTool('transfer', {
        from: fileClipboard.deviceId,
        source: fileClipboard.path,
        to: selectedDevice.device_id,
        target: targetPath
      });
      if (j.result?.isError) {
        pasteNotice = j.result.content?.[0]?.text || 'Transfer failed.';
      } else {
        pasteNotice = `Pasted ${fileClipboard.fileName}`;
        await loadDirectory(explorerPath || '.');
      }
    } catch (err) {
      pasteNotice = `Error: ${err.message}`;
    } finally {
      pasteBusy = false;
    }
  }

  async function openEntry(entry) {
    if (!selectedDevice) return;
    const nextPath = explorerPath === '.' ? entry.name : `${explorerPath}/${entry.name}`;
    if (entry.type === 'dir') {
      await loadDirectory(nextPath);
    } else {
      explorerLoading = true;
      editingFile = false;
      saveFileNotice = '';
      try {
        const j = await callMcpTool('read', { device: selectedDevice.device_id, path: nextPath });
        if (j.result?.content?.[0]) {
          const parsed = JSON.parse(j.result.content[0].text);
          explorerFilePath = nextPath;
          if (parsed.encoding === 'base64') {
            const kb = Math.max(1, Math.round((parsed.size || 0) / 1024));
            explorerFileBinary = true;
            explorerFileContent = `[Binary file — ${kb} KB]\nUse the Copy icon on the file row to transfer it to another machine.`;
          } else {
            explorerFileBinary = false;
            explorerFileContent = parsed.content ?? '';
          }
        }
      } catch (e) {
        explorerFilePath = nextPath;
        explorerFileBinary = true;
        explorerFileContent = `Error: ${e.message}`;
      } finally {
        explorerLoading = false;
      }
    }
  }

  function startEditFile() {
    editFileDraft = explorerFileContent;
    editingFile = true;
    saveFileNotice = '';
  }

  async function saveEditedFile() {
    if (!selectedDevice || !explorerFilePath || saveFileBusy) return;
    saveFileBusy = true;
    saveFileNotice = '';
    try {
      const j = await callMcpTool('write', {
        device: selectedDevice.device_id,
        path: explorerFilePath,
        content: editFileDraft
      });
      if (j.result?.isError) {
        saveFileNotice = j.result.content?.[0]?.text || 'Failed to save file.';
      } else {
        explorerFileContent = editFileDraft;
        editingFile = false;
        saveFileNotice = 'Saved';
      }
    } catch (err) {
      saveFileNotice = `Error: ${err.message}`;
    } finally {
      saveFileBusy = false;
    }
  }

  function handleEditorKey(e) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
      e.preventDefault();
      saveEditedFile();
    }
  }

  let desktopWindows = $state([]);
  let capturedWindow = $state(null);
  const activeCapabilities = $derived(deviceCapabilities(selectedMachine?.raw));
  const canSendScreenInput = $derived(activeCapabilities.screenInput);
  let desktopWindowError = $state('');
  let desktopWindowDevice = $state('');

  async function readDesktopWindows() {
    const device = selectedDevice?.device_id;
    if (!device || !activeCapabilities.windows) return;
    desktopWindowError = '';
    desktopWindows = [];
    desktopWindowDevice = device;
    try {
      const response = await callMcpTool('desktop_windows', { device });
      const content = response.result?.content?.[0]?.text;
      if (response.result?.isError) throw new Error(content || 'Window list unavailable.');
      if (selectedDevice?.device_id === device) desktopWindows = JSON.parse(content).windows;
    } catch (error) {
      if (selectedDevice?.device_id === device) desktopWindowError = error.message;
    }
  }

  async function focusDesktopWindow(event) {
    const device = selectedDevice?.device_id;
    const target = desktopWindows.find(item => item.window_id === event.currentTarget.value);
    if (!device || desktopWindowDevice !== device) return;
    if (!target) {
      capturedWindow = null;
      await captureScreenFrame();
      return;
    }
    desktopWindowError = '';
    try {
      const response = await callMcpTool('desktop_focus', {
        device, window_id: target.window_id, process_id: target.process_id
      });
      if (response.result?.isError) throw new Error(response.result.content?.[0]?.text || 'Could not focus window.');
      if (selectedDevice?.device_id === device) {
        if (selectedDevice.os === 'linux') capturedWindow = { device, id: target.window_id };
        await captureScreenFrame();
      }
    } catch (error) {
      if (selectedDevice?.device_id === device) desktopWindowError = error.message;
    }
  }

  async function captureScreenFrame() {
    if (!selectedMachine?.online || screenLoading) return;
    if (!activeCapabilities.screen) {
      screenError = 'This agent does not offer live screen capture.';
      screenAuto = false;
      return;
    }
    screenLoading = true;
    screenError = '';
    try {
      const j = await callMcpTool('screen', {
        device: selectedDevice.device_id,
        width: 1280,
        ...(capturedWindow?.device === selectedDevice.device_id ? { window_id: capturedWindow.id } : {})
      });
      if (j.result?.isError) {
        screenError = j.result.content?.[0]?.text || 'Screen capture failed.';
        screenAuto = false;
        return;
      }
      const items = j.result?.content || [];
      const imgItem = items.find(c => c.type === 'image' && c.data);
      const textItem = items.find(c => c.type === 'text' && c.text);
      if (imgItem) {
        screenImg = `data:${imgItem.mimeType || 'image/jpeg'};base64,${imgItem.data}`;
      }
      if (textItem) {
        try {
          const m = JSON.parse(textItem.text);
          if (m.width && m.height) screenMeta = { width: m.width, height: m.height };
        } catch {}
      }
    } catch (err) {
      screenError = err.message || 'Screen capture failed.';
      screenAuto = false;
    } finally {
      screenLoading = false;
    }
  }

  $effect(() => {
    if (!selectedMachine?.online) {
      screenAuto = false;
      return;
    }
    if (inspectorTab !== 'screen' || !screenAuto) return;
    let active = true;
    let timer = null;
    const tick = async () => {
      if (!active) return;
      await captureScreenFrame();
      if (active && screenAuto) {
        timer = setTimeout(tick, 1100);
      }
    };
    timer = setTimeout(tick, 900);
    return () => {
      active = false;
      if (timer) clearTimeout(timer);
    };
  });

  async function sendScreenClickAt(e, buttonOverride) {
    if (!canSendScreenInput || !selectedDevice || !screenImg || screenBusy) return;
    const rect = e.currentTarget.getBoundingClientRect();
    if (!rect.width || !rect.height) return;
    const x = Math.round(((e.clientX - rect.left) / rect.width) * screenMeta.width);
    const y = Math.round(((e.clientY - rect.top) / rect.height) * screenMeta.height);
    const button = buttonOverride || (screenInputMode === 'desktop' ? 'left' : screenClickMode);
    if (screenInputMode === 'desktop') screenStageEl?.focus();
    screenBusy = true;
    try {
      await callMcpTool('click', {
        device: selectedDevice.device_id,
        x,
        y,
        button
      });
      setTimeout(() => captureScreenFrame(), 220);
    } finally {
      screenBusy = false;
    }
  }

  function handleScreenClick(e) {
    if (screenInputMode === 'desktop') {
      sendScreenClickAt(e, 'left');
    } else {
      sendScreenClickAt(e, screenClickMode);
    }
  }

  function handleScreenDblClick(e) {
    if (screenInputMode !== 'desktop') return;
    e.preventDefault();
    sendScreenClickAt(e, 'double');
  }

  function handleScreenContextMenu(e) {
    e.preventDefault();
    if (screenInputMode === 'desktop') {
      sendScreenClickAt(e, 'right');
    }
  }

  async function flushScreenKeyBuf() {
    if (!screenKeyBuf || !selectedDevice) return;
    const text = screenKeyBuf;
    screenKeyBuf = '';
    screenKeyTimer = null;
    await callMcpTool('type', { device: selectedDevice.device_id, text });
    setTimeout(() => captureScreenFrame(), 220);
  }

  async function handleScreenKeydown(e) {
    if (!canSendScreenInput || screenInputMode !== 'desktop' || !selectedDevice || !screenImg) return;
    if (e.target && (e.target.tagName === 'INPUT' || e.target.tagName === 'TEXTAREA')) return;

    const k = e.key;
    if (e.ctrlKey || e.metaKey) {
      const lower = k.toLowerCase();
      if (['c', 'v', 'a', 's', 'z', 'w', 'l'].includes(lower)) {
        e.preventDefault();
        await flushScreenKeyBuf();
        await sendScreenKey(`ctrl+${lower}`);
      }
      return;
    }

    const specialMap = {
      Enter: 'enter',
      Tab: 'tab',
      Escape: 'esc',
      Backspace: 'backspace',
      Delete: 'delete',
      ArrowUp: 'up',
      ArrowDown: 'down',
      ArrowLeft: 'left',
      ArrowRight: 'right'
    };

    if (specialMap[k]) {
      e.preventDefault();
      await flushScreenKeyBuf();
      await sendScreenKey(specialMap[k]);
      return;
    }

    if (k.length === 1 && !e.altKey) {
      e.preventDefault();
      screenKeyBuf += k;
      if (screenKeyTimer) clearTimeout(screenKeyTimer);
      screenKeyTimer = setTimeout(flushScreenKeyBuf, 180);
    }
  }

  async function sendScreenScroll(delta) {
    if (!canSendScreenInput || !selectedDevice || !screenImg || screenBusy) return;
    screenBusy = true;
    try {
      await callMcpTool('scroll', { device: selectedDevice.device_id, delta });
      setTimeout(() => captureScreenFrame(), 220);
    } finally {
      screenBusy = false;
    }
  }

  async function handleScreenWheel(e) {
    if (!canSendScreenInput || !selectedDevice || !screenImg || screenBusy) return;
    e.preventDefault();
    await sendScreenScroll(e.deltaY > 0 ? -3 : 3);
  }

  async function sendScreenText(e) {
    if (e) e.preventDefault();
    const txt = screenTypeText;
    if (!canSendScreenInput || !selectedDevice || !txt || screenBusy) return;
    screenBusy = true;
    try {
      await callMcpTool('type', { device: selectedDevice.device_id, text: txt });
      screenTypeText = '';
      setTimeout(() => captureScreenFrame(), 250);
    } finally {
      screenBusy = false;
    }
  }

  async function sendScreenKey(key) {
    if (!selectedDevice || screenBusy) return;
    screenBusy = true;
    try {
      await callMcpTool('type', { device: selectedDevice.device_id, key });
      setTimeout(() => captureScreenFrame(), 250);
    } finally {
      screenBusy = false;
    }
  }

  function handleTermKey(e) {
    if (e.key === 'ArrowUp') {
      if (termHistory.length === 0) return;
      e.preventDefault();
      const next = termHistIdx < 0 ? termHistory.length - 1 : Math.max(0, termHistIdx - 1);
      termHistIdx = next;
      quickCmd = termHistory[next];
    } else if (e.key === 'ArrowDown') {
      if (termHistIdx < 0) return;
      e.preventDefault();
      if (termHistIdx >= termHistory.length - 1) {
        termHistIdx = -1;
        quickCmd = '';
      } else {
        termHistIdx += 1;
        quickCmd = termHistory[termHistIdx];
      }
    }
  }

  function terminalJobsUrl(device) {
    return `/api/terminal/${encodeURIComponent(device)}/jobs`;
  }

  async function refreshTerminalJobs(device, signal) {
    try {
      const response = await fetch(terminalJobsUrl(device), {
        headers: { Authorization: `Bearer ${sessionToken}` },
        signal
      });
      if (!response.ok) throw new Error('Could not load terminal history.');
      const { jobs } = await response.json();
      if (selectedDevice?.device_id === device && !signal?.aborted) {
        terminalJobs = jobs;
        terminalHistoryError = '';
      }
    } catch (error) {
      if (!signal?.aborted && selectedDevice?.device_id === device) {
        terminalHistoryError = error.message;
      }
    }
  }

  $effect(() => {
    const device = selectedDevice?.device_id;
    if (!device || inspectorTab !== 'shell') return;
    const controller = new AbortController();
    terminalJobs = [];
    terminalHistoryError = '';
    refreshTerminalJobs(device, controller.signal);
    const interval = setInterval(() => refreshTerminalJobs(device, controller.signal), 5000);
    return () => {
      clearInterval(interval);
      controller.abort();
    };
  });

  async function runQuickShell(e) {
    if (e) e.preventDefault();
    const cmd = quickCmd.trim();
    if (selectedDevice?.mode !== 'full' || !cmd || quickShellLoading) return;

    if (cmd.toLowerCase() === 'clear' || cmd.toLowerCase() === 'cls') {
      termLines = [];
      quickCmd = '';
      return;
    }

    const prompt = termPrompt();
    termHistory = [...termHistory, cmd].slice(-50);
    termHistIdx = -1;
    quickCmd = '';
    quickShellLoading = true;

    const device = selectedDevice.device_id;
    try {
      const response = await fetch(terminalJobsUrl(device), {
        method: 'POST',
        headers: { Authorization: `Bearer ${sessionToken}`, 'Content-Type': 'application/json' },
        body: JSON.stringify({ command: cmd })
      });
      const job = await response.json();
      if (!response.ok) throw new Error(job.error || 'Could not run the command.');
      if (selectedDevice?.device_id === device) {
        const output = job.output || {};
        termLines = [...termLines, {
          prompt, cmd,
          out: (output.stdout || '').trimEnd() + (output.stdout_truncated ? '\n[Output truncated]' : ''),
          err: (output.stderr || '').trimEnd() + (output.stderr_truncated ? '\n[Output truncated]' : ''),
          code: output.exit_code ?? 1
        }];
      }
      await refreshTerminalJobs(device);
    } catch (err) {
      if (selectedDevice?.device_id === device) {
        termLines = [...termLines, { prompt, cmd, out: '', err: err.message, code: 1 }];
      }
    } finally {
      quickShellLoading = false;
      setTimeout(() => {
        if (termBodyEl) termBodyEl.scrollTop = termBodyEl.scrollHeight;
        termInputEl?.focus();
      }, 20);
    }
  }

  async function approveDevice(codeOverride) {
    const code = (codeOverride || pairCode).trim();
    if (!code) {
      pairNotice = 'Enter a PLX-XXXXXXXXXXXX pairing code.';
      return;
    }
    const r = await fetch('/api/pair/approve', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ code })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      pairNotice = `Pairing approved for ${j.device_id}. Keep the agent running until it appears online in Machines.`;
      pairCode = '';
      await refreshStatus();
    } else {
      pairNotice = j.error || 'Failed to approve code.';
    }
  }

  async function revokeDevice(deviceId, e) {
    if (e) e.stopPropagation();
    if (!confirm(`Revoke access for "${deviceId}"?`)) return;
    await fetch('/api/devices/revoke', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ device_id: deviceId })
    });
    if (selectedDevice?.device_id === deviceId) selectedDeviceId = null;
    await refreshStatus();
  }

  async function runConsoleTool() {
    playLoading = true;
    playLatency = null;
    const t0 = performance.now();
    try {
      let args = {};
      if (playTool === 'info') args = { device: playDevice };
      else if (playTool === 'files' || playTool === 'read') args = { device: playDevice, path: playPath };
      else if (playTool === 'write') args = { device: playDevice, path: playPath, content: playContent };
      else if (playTool === 'run') args = { device: playDevice, command: playCommand };
      else if (playTool === 'transfer') {
        args = {
          from: srcDevice,
          source: srcPath,
          to: dstDevice,
          target: dstPath
        };
      }
      const j = await callMcpTool(playTool, args);
      playLatency = Math.round(performance.now() - t0);
      if (j.result?.content?.[0]) {
        const text = j.result.content[0].text;
        try {
          playOutput = JSON.stringify(JSON.parse(text), null, 2);
        } catch {
          playOutput = text;
        }
      } else {
        playOutput = JSON.stringify(j, null, 2);
      }
      fetchAuditLogs();
    } catch (e) {
      playOutput = `Error: ${e.message}`;
    } finally {
      playLoading = false;
    }
  }

  async function handleUpdateProfile(e) {
    e.preventDefault();
    profileNotice = '';
    const r = await fetch('/api/account/profile', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ username: editUsername.trim() })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      profileNotice = `Saved @${j.username}`;
      await refreshStatus();
    } else {
      profileNotice = j.error || 'Failed to update username.';
    }
  }

  async function handleChangePassword(e) {
    e.preventDefault();
    passNotice = '';
    const r = await fetch('/api/account/password', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ current: currentPass, next: nextPass })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      passNotice = 'Password updated.';
      currentPass = '';
      nextPass = '';
    } else {
      passNotice = j.error || 'Failed to change password.';
    }
  }

  async function startTotpSetup() {
    totpNotice = '';
    const r = await fetch('/api/account/totp/setup', {
      method: 'POST',
      headers: { Authorization: `Bearer ${sessionToken}` }
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      totpQr = j.qr_data_uri;
      totpSecret = j.secret;
    } else {
      totpNotice = j.error || 'Unable to generate 2FA secret.';
    }
  }

  async function verifyTotpSetup(e) {
    e.preventDefault();
    totpNotice = '';
    const r = await fetch('/api/account/totp/verify', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ code: totpVerifyCode.trim() })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      totpQr = '';
      totpSecret = '';
      totpVerifyCode = '';
      totpNotice = '2FA enabled.';
      await refreshStatus();
    } else {
      totpNotice = j.error || 'Invalid 6-digit code.';
    }
  }

  async function handleDisableTotp(e) {
    e.preventDefault();
    totpNotice = '';
    const r = await fetch('/api/account/totp/disable', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ password: totpDisablePass, code: totpDisableCode.trim() })
    });
    const j = await r.json();
    if (r.ok && j.ok) {
      totpDisablePass = '';
      totpDisableCode = '';
      totpNotice = '2FA disabled.';
      await refreshStatus();
    } else {
      totpNotice = j.error || 'Verification failed.';
    }
  }

  async function revokeSession(id) {
    await fetch('/api/account/sessions/revoke', {
      method: 'POST',
      headers: { 'content-type': 'application/json', Authorization: `Bearer ${sessionToken}` },
      body: JSON.stringify({ id })
    });
    fetchSessions();
  }

  function setDriveView(mode) {
    driveView = mode;
    localStorage.setItem('pluxa_drive_view', mode);
  }

  function formatBytes(b) {
    if (!b && b !== 0) return '';
    if (b < 1024) return `${b} B`;
    if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
    return `${(b / (1024 * 1024)).toFixed(1)} MB`;
  }

  function fileKind(entry) {
    if (entry.type === 'dir') return 'folder';
    const ext = (entry.name.split('.').pop() || '').toLowerCase();
    if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'bmp'].includes(ext)) return 'image';
    if (['js', 'ts', 'svelte', 'rs', 'py', 'go', 'java', 'c', 'cpp', 'html', 'css', 'json', 'toml', 'yaml', 'yml', 'sh', 'ps1', 'md'].includes(ext)) return 'code';
    if (['zip', 'tar', 'gz', 'rar', '7z'].includes(ext)) return 'archive';
    return 'file';
  }

  let driveBreadcrumbs = $derived.by(() => {
    if (!drivePath || drivePath === '.') return [];
    const parts = drivePath.split('/');
    return parts.map((label, i) => ({
      label,
      path: parts.slice(0, i + 1).join('/')
    }));
  });

  let driveFilteredEntries = $derived.by(() => {
    const q = driveSearch.trim().toLowerCase();
    const list = q ? driveEntries.filter(e => e.name.toLowerCase().includes(q)) : driveEntries;
    return [...list].sort((a, b) => {
      if (a.type !== b.type) return a.type === 'dir' ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
  });

  function driveAgentPath(path, device = driveDevice) {
    return devices.find(item => item.device_id === device)?.os === 'windows'
      ? path.replaceAll('/', '\\')
      : path;
  }

  function driveEntryPath(name) {
    return drivePath === '.' ? name : `${drivePath}/${name}`;
  }

  async function loadDriveDir(path = '.', deviceOverride) {
    const dev = deviceOverride || driveDevice;
    if (!dev) return;
    const request = ++driveDirectoryRequest;
    driveDevice = dev;
    driveLoading = true;
    try {
      const j = await callMcpTool('files', { device: dev, path: driveAgentPath(path, dev) });
      const item = j.result?.content?.[0];
      if (j.error || j.result?.isError || !item) {
        throw new Error(j.error?.message || item?.text || 'Folder is unavailable.');
      }
      const parsed = JSON.parse(item.text);
      if (!Array.isArray(parsed.entries)) throw new Error('Unexpected folder response.');
      if (request !== driveDirectoryRequest || driveDevice !== dev) return;
      // The agent returns a native absolute path. Keep navigation relative to its workspace.
      drivePath = path;
      driveEntries = parsed.entries;
      driveOpenFile = null;
      driveEditing = false;
    } catch (error) {
      if (request === driveDirectoryRequest && driveDevice === dev) {
        driveNotice = `Could not open folder: ${error.message}`;
      }
    } finally {
      if (request === driveDirectoryRequest && driveDevice === dev) driveLoading = false;
    }
  }

  function driveParent() {
    if (drivePath === '.' || driveLoading) return;
    driveNotice = '';
    const separator = drivePath.lastIndexOf('/');
    loadDriveDir(separator < 0 ? '.' : drivePath.slice(0, separator));
  }

  async function openDriveEntry(entry) {
    if (!driveDevice) return;
    const entryPath = driveEntryPath(entry.name);
    if (entry.type === 'dir') {
      driveNotice = '';
      await loadDriveDir(entryPath);
      return;
    }
    const fullPath = driveAgentPath(entryPath);
    driveLoading = true;
    driveEditing = false;
    driveNotice = '';
    const kind = fileKind(entry);
    try {
      const j = await callMcpTool('read', {
        device: driveDevice,
        path: fullPath,
        binary: kind === 'image'
      });
      if (j.result?.content?.[0]) {
        const parsed = JSON.parse(j.result.content[0].text);
        const ext = (entry.name.split('.').pop() || '').toLowerCase();
        const mime = ext === 'png' ? 'image/png' : ext === 'svg' ? 'image/svg+xml' : ext === 'gif' ? 'image/gif' : ext === 'webp' ? 'image/webp' : 'image/jpeg';
        driveOpenFile = {
          name: entry.name,
          path: fullPath,
          kind,
          binary: parsed.encoding === 'base64',
          content: parsed.content ?? '',
          base64: parsed.content_base64 || '',
          mime,
          size: parsed.size || entry.size || 0
        };
      }
    } catch (err) {
      driveNotice = `Error: ${err.message}`;
    } finally {
      driveLoading = false;
    }
  }

  async function saveDriveFile() {
    if (!driveDevice || !driveOpenFile || driveSaveBusy) return;
    driveSaveBusy = true;
    driveNotice = '';
    try {
      const j = await callMcpTool('write', {
        device: driveDevice,
        path: driveOpenFile.path,
        content: driveEditDraft
      });
      if (j.result?.isError) {
        driveNotice = j.result.content?.[0]?.text || 'Save failed.';
      } else {
        driveOpenFile = { ...driveOpenFile, content: driveEditDraft };
        driveEditing = false;
        driveNotice = `Saved ${driveOpenFile.name}`;
      }
    } finally {
      driveSaveBusy = false;
    }
  }

  function copyDriveFile(entry, e) {
    if (e) e.stopPropagation();
    if (!driveDevice || entry.type === 'dir') return;
    const devObj = devices.find(d => d.device_id === driveDevice);
    fileClipboard = {
      deviceId: driveDevice,
      deviceName: devObj?.name || driveDevice,
      path: driveAgentPath(driveEntryPath(entry.name)),
      fileName: entry.name
    };
    driveNotice = `Copied ${entry.name} — switch machine/folder and click Paste.`;
  }

  async function pasteDriveHere() {
    if (!driveDevice || !fileClipboard || pasteBusy) return;
    pasteBusy = true;
    driveNotice = '';
    try {
      const targetPath = driveAgentPath(driveEntryPath(fileClipboard.fileName));
      const j = await callMcpTool('transfer', {
        from: fileClipboard.deviceId,
        source: fileClipboard.path,
        to: driveDevice,
        target: targetPath
      });
      if (j.result?.isError) {
        driveNotice = j.result.content?.[0]?.text || 'Transfer failed.';
      } else {
        driveNotice = `Transferred ${fileClipboard.fileName}`;
        await loadDriveDir(drivePath || '.');
      }
    } finally {
      pasteBusy = false;
    }
  }

  async function downloadDriveFile(entry, e) {
    if (e) e.stopPropagation();
    if (!driveDevice || entry.type === 'dir') return;
    driveNotice = `Downloading ${entry.name}…`;
    try {
      const j = await callMcpTool('read', {
        device: driveDevice,
        path: driveAgentPath(driveEntryPath(entry.name)),
        binary: true
      });
      if (j.result?.content?.[0]) {
        const parsed = JSON.parse(j.result.content[0].text);
        let blob;
        if (parsed.content_base64) {
          const bin = atob(parsed.content_base64);
          const bytes = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
          blob = new Blob([bytes]);
        } else {
          blob = new Blob([parsed.content ?? ''], { type: 'text/plain;charset=utf-8' });
        }
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download = entry.name;
        a.click();
        URL.revokeObjectURL(url);
        driveNotice = `Downloaded ${entry.name}`;
      }
    } catch (err) {
      driveNotice = `Download failed: ${err.message}`;
    }
  }

  async function handleDriveUpload(e) {
    const files = Array.from(e.target.files || []);
    if (!files.length || !driveDevice) return;
    driveUploadBusy = true;
    driveNotice = '';
    let okCount = 0;
    try {
      for (const file of files) {
        const buf = await file.arrayBuffer();
        const bytes = new Uint8Array(buf);
        let binary = '';
        const chunk = 0x8000;
        for (let i = 0; i < bytes.length; i += chunk) {
          binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
        }
        const b64 = btoa(binary);
        const j = await callMcpTool('write', {
          device: driveDevice,
          path: driveAgentPath(driveEntryPath(file.name)),
          content_base64: b64
        });
        if (!j.result?.isError) okCount += 1;
      }
      driveNotice = `Uploaded ${okCount}/${files.length} file(s).`;
      await loadDriveDir(drivePath || '.');
    } catch (err) {
      driveNotice = `Upload error: ${err.message}`;
    } finally {
      driveUploadBusy = false;
      e.target.value = '';
    }
  }

  $effect(() => {
    if (activeTab === 'files' && driveDevice && driveEntries.length === 0 && !driveLoading && !driveOpenFile) {
      loadDriveDir(drivePath || '.');
    }
  });
</script>

<div class="console-shell" class:collapsed={sidebarCollapsed}>
  <!-- Clean Collapsible Desktop Left Sidebar -->
  <aside class="sidebar">
    <div class="sidebar-top">
      <div class="sidebar-brand">
        {#if sidebarCollapsed}
          <button
            class="rail-toggle"
            onclick={toggleSidebar}
            title="Expand sidebar"
            aria-label="Expand sidebar"
          >
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>
          </button>
        {:else}
          <button class="brand" onclick={() => navigate('/')} title="Pluxa Home">
            <PluxaLogo size={22} />
            <span>pluxa</span>
          </button>
          <button
            class="rail-toggle"
            onclick={toggleSidebar}
            title="Collapse sidebar"
            aria-label="Collapse sidebar"
          >
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"/></svg>
          </button>
        {/if}
      </div>

      <nav class="side-nav">
        <button class="side-item" class:active={activeTab === 'fleet'} onclick={() => { activeTab = 'fleet'; selectedDeviceId = null; screenAuto = false; }} title="Machines">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
            {#if !sidebarCollapsed}<span>Machines</span>{/if}
          </span>
          {#if !sidebarCollapsed}<span class="badge">{devices.length}</span>{/if}
        </button>

        <button class="side-item" class:active={activeTab === 'enroll'} onclick={() => { activeTab = 'enroll'; screenAuto = false; }} title="Enroll Machine">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="16"/><line x1="8" y1="12" x2="16" y2="12"/></svg>
            {#if !sidebarCollapsed}<span>Enroll</span>{/if}
          </span>
        </button>

        <button class="side-item" class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')} title="Console">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
            {#if !sidebarCollapsed}<span>Console</span>{/if}
          </span>
        </button>

        <button class="side-item" class:active={activeTab === 'audit'} onclick={() => { activeTab = 'audit'; fetchAuditLogs(); }} title="Activity">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>
            {#if !sidebarCollapsed}<span>Activity</span>{/if}
          </span>
        </button>
      </nav>

      <div class="sidebar-section">
        {#if !sidebarCollapsed}
          <div class="sidebar-label">Integrations</div>
        {/if}
        <button class="side-item" class:active={activeTab === 'extensions'} onclick={() => { activeTab = 'extensions'; fetchExtensions(); }} title="Pluggable Modules">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22v-5"/><path d="M9 8V2"/><path d="M15 8V2"/><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/></svg>
            {#if !sidebarCollapsed}<span>Modules</span>{/if}
          </span>
          {#if !sidebarCollapsed && extensions.filter(e => e.enabled).length > 0}
            <span class="badge emerald">{extensions.filter(e => e.enabled).length}</span>
          {/if}
        </button>
        <a class="sidebar-ext" href={routerUrl.replace(/\/v1$/, '')} target="_blank" rel="noopener noreferrer" title="LLM Router">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><circle cx="18" cy="5" r="3"/><circle cx="6" cy="12" r="3"/><circle cx="18" cy="19" r="3"/><line x1="8.59" y1="13.51" x2="15.42" y2="17.49"/><line x1="15.41" y1="6.51" x2="8.59" y2="10.49"/></svg>
            {#if !sidebarCollapsed}<span>LLM Router</span>{/if}
          </span>
          {#if !sidebarCollapsed}<span>↗</span>{/if}
        </a>
        <a class="sidebar-ext" href={researchUrl} target="_blank" rel="noopener noreferrer" title="Research Hub">
          <span class="side-item-left">
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20"/><path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z"/></svg>
            {#if !sidebarCollapsed}<span>Research Hub</span>{/if}
          </span>
          {#if !sidebarCollapsed}<span>↗</span>{/if}
        </a>
      </div>
    </div>

    <div class="sidebar-bottom">
      {#if !sidebarCollapsed && currentUser}
        <div class="user-chip">
          <button
            class="user-chip-btn"
            class:active={activeTab === 'account'}
            onclick={() => { activeTab = 'account'; fetchSessions(); }}
            title="Account & Security"
          >
            <div class="user-chip-name">@{currentUser.username || 'admin'}</div>
            <div class="user-chip-email">{currentUser.email}</div>
          </button>
          <div style="display:flex;gap:4px">
            <button class="icon-btn" onclick={toggleTheme} title="Toggle Theme">
              {#if theme === 'dark'}
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.93 4.93l1.41 1.41m11.32 11.32l1.41 1.41M2 12h2m16 0h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
              {:else}
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>
              {/if}
            </button>
            <button class="icon-btn" onclick={onSignOut} title="Sign Out">
              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/><polyline points="16 17 21 12 16 7"/><line x1="21" y1="12" x2="9" y2="12"/></svg>
            </button>
          </div>
        </div>
      {:else}
        <div class="sidebar-collapsed-actions">
          <button class="icon-btn" class:active-btn={activeTab === 'account'} onclick={() => { activeTab = 'account'; fetchSessions(); }} title="Account">
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>
          </button>
          <button class="icon-btn" onclick={toggleTheme} title="Toggle Theme">
            {#if theme === 'dark'}
              <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.93 4.93l1.41 1.41m11.32 11.32l1.41 1.41M2 12h2m16 0h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
            {:else}
              <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>
            {/if}
          </button>
          <button class="icon-btn" onclick={onSignOut} title="Sign Out">
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/><polyline points="16 17 21 12 16 7"/><line x1="21" y1="12" x2="9" y2="12"/></svg>
          </button>
        </div>
      {/if}
    </div>
  </aside>

  <!-- Main Workspace Area -->
  <div class="console-content">
    <header class="console-header">
      <h1>{tabTitles[activeTab]}</h1>

      <div class="header-actions">
        <button class="hdr-ctrl mcp-pill" onclick={() => copyText(mcpEndpoint, 'hdr-mcp')} title="Copy MCP Endpoint">
          <span class="mono">{mcpEndpoint.replace(/^https?:\/\//, '')}</span>
          {#if copiedKey === 'hdr-mcp'}
            <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="var(--emerald)" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
          {:else}
            <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
          {/if}
        </button>

        <button class="hdr-ctrl hdr-icon" onclick={() => openQrModal('Mobile Console', `${baseUrl}/console`)} title="Open on Phone (QR)">
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="3" width="7" height="7"/><rect x="14" y="3" width="7" height="7"/><rect x="3" y="14" width="7" height="7"/><path d="M14 14h3v3h-3zM18 18h3v3h-3zM14 20h1M20 14h1"/></svg>
        </button>

        <button class="hdr-ctrl hdr-icon" onclick={() => (showConnectModal = true)} title="Connect AI Client (mcp.json)">
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>
        </button>

        <button class="hdr-ctrl hdr-primary" onclick={() => (activeTab = 'enroll')}>
          <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.5"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
          <span>Add</span>
        </button>
      </div>
    </header>

    <main class="console-body">
      <!-- 1. UNIFIED MACHINES TABLE -->
      {#if activeTab === 'fleet' && !selectedDevice}
        <section class="card fleet-card" aria-labelledby="fleet-devices">
          <div class="fleet-toolbar">
            <h2 id="fleet-devices">Devices</h2>
            <div class="fleet-tools">
              <input class="input fleet-search" type="search" bind:value={machineQuery}
                     aria-label="Search machines" placeholder="Search devices…" />
              <button class="btn btn-sm fleet-refresh" onclick={() => refreshStatus()} aria-label="Refresh devices">
                <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>
                Refresh
              </button>
            </div>
          </div>
          <div class="fleet-filters" role="group" aria-label="Filter devices by status">
            {#each machineStates as state (state.id)}
              <button class="fleet-filter" class:active={machineFilter === state.id}
                      aria-pressed={machineFilter === state.id} onclick={() => machineFilter = state.id}>
                <span>{state.label}</span>
                <strong>{machineCounts[state.id]}</strong>
              </button>
            {/each}
          </div>

          {#if allMachines.length === 0}
            <div class="empty-state">
              <svg viewBox="0 0 24 24" width="28" height="28" fill="none" stroke="var(--text-muted)" stroke-width="1.6"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
              <strong>No machines connected</strong>
              <button class="btn btn-sm btn-primary" onclick={() => (activeTab = 'enroll')}>Add your first machine</button>
            </div>
          {:else if visibleMachines.length === 0}
            <div class="empty-state">
              <strong>No devices match your filters</strong>
              <button class="btn btn-sm" onclick={() => { machineQuery = ''; machineFilter = 'all'; }}>Clear filters</button>
            </div>
          {:else}
            <div class="machine-table">
              {#each visibleMachines as m (m.device_id)}
                {@const capabilities = deviceCapabilities(m.raw)}
                <div
                  class="machine-item"
                  class:offline={!m.online}
                  class:selected={selectedDevice?.device_id === m.device_id}
                  aria-label={`Open ${m.name}`}
                  role="button"
                  tabindex="0"
                  onclick={() => renamingId !== m.device_id && openInspector(m, 'files')}
                  onkeydown={(e) => {
                    if (e.target !== e.currentTarget || !['Enter', ' '].includes(e.key)) return;
                    e.preventDefault();
                    if (renamingId !== m.device_id) openInspector(m, 'files');
                  }}
                >
                  <div class="m-col-id">
                    <span class={m.online ? 'dot-live' : 'dot-off'} title={m.online ? 'Online' : m.awaitingConnection ? 'Waiting for agent' : 'Offline'}></span>

                    <!-- Monochrome OS / Container Icon -->
                    <span class="os-chip" title={m.container ? `Docker (${m.os}/${m.arch})` : `${m.os}${m.arch ? '/' + m.arch : ''}`}>
                      {#if m.container}
                        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z"/><polyline points="3.27 6.96 12 12.01 20.73 6.96"/><line x1="12" y1="22.08" x2="12" y2="12"/></svg>
                      {:else if m.os === 'windows'}
                        <svg viewBox="0 0 24 24" width="14" height="14" fill="currentColor"><path d="M3 5.3v6.35h7.25V4.3L3 5.3zm0 13.4l7.25 1V12.4H3v6.3zm8.1 1.12L21 21.2v-8.8h-9.9v7.42zm0-15.64v7.47H21V2.8l-9.9 1.38z"/></svg>
                      {:else if m.os === 'macos'}
                        <svg viewBox="0 0 24 24" width="14" height="14" fill="currentColor"><path d="M18.71 19.5c-.83 1.24-1.71 2.45-3.05 2.47-1.34.03-1.77-.79-3.29-.79-1.53 0-2 .77-3.27.82-1.31.05-2.3-1.32-3.14-2.53C4.25 17 2.94 12.45 4.7 9.39c.87-1.52 2.43-2.48 4.12-2.51 1.28-.02 2.5.87 3.29.87.78 0 2.26-1.07 3.81-.91.65.03 2.47.26 3.64 1.98-.09.06-2.17 1.28-2.15 3.81.03 3.02 2.65 4.03 2.68 4.04-.03.07-.42 1.44-1.38 2.83zM15.96 6.33c.67-.81 1.12-1.94 1-3.08-.96.04-2.13.64-2.82 1.45-.61.71-1.15 1.86-1 2.97 1.07.08 2.16-.54 2.82-1.34z"/></svg>
                      {:else}
                        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
                      {/if}
                    </span>

                    <div class="m-identity">
                      {#if renamingId === m.device_id}
                        <form class="rename-inline" onsubmit={(e) => saveRename(m.device_id, e)}>
                          <input
                            class="input rename-input"
                            type="text"
                            bind:value={renameDraft}
                            maxlength="64"
                            onkeydown={(e) => e.key === 'Escape' && cancelRename(e)}
                          />
                          <button class="icon-btn" type="submit" disabled={renameBusy} title="Save">
                            <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="var(--emerald)" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
                          </button>
                          <button class="icon-btn" type="button" onclick={cancelRename} title="Cancel">
                            <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
                          </button>
                        </form>
                      {:else}
                        <div class="m-name">{m.name}</div>
                        <div class="m-host">{m.hostname}{#if m.workspace} · {m.workspace}{/if}</div>
                      {/if}
                    </div>
                  </div>

                  <div class="m-col-meta">
                    <span class="mode-chip" class:emerald={m.mode === 'workspace'} class:amber={m.mode === 'full'} title={`Access Mode: ${modeLabel(m.mode)}`}>
                      {#if m.mode === 'readonly'}
                        <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2"><path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/><circle cx="12" cy="12" r="3"/></svg>
                      {:else if m.mode === 'full'}
                        <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>
                      {:else}
                        <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                      {/if}
                      <span>{modeLabel(m.mode)}</span>
                    </span>

                    <span class="m-status-text" class:online={m.online} class:pending={m.awaitingConnection}>
                      {m.online ? 'Online' : m.awaitingConnection ? 'Waiting for agent' : 'Offline'}
                      {#if !m.online && !m.awaitingConnection && m.last_seen}
                        <time datetime={m.last_seen} title={new Date(m.last_seen).toLocaleString()}>
                          Last seen {formatRelative(m.last_seen)}
                        </time>
                      {/if}
                    </span>
                  </div>

                  <div class="m-actions">
                    {#if m.online}
                      <button class="icon-btn" onclick={(e) => openInspector(m, 'files', e)} title="Browse Files">
                        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                      </button>
                      {#if capabilities.terminal}
                        <button class="icon-btn" onclick={(e) => openInspector(m, 'shell', e)} title="Open Terminal">
                          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
                        </button>
                      {/if}
                      {#if capabilities.screen}
                        <button class="icon-btn" onclick={(e) => openInspector(m, 'screen', e)} title="Live Screen">
                          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
                        </button>
                      {/if}
                    {/if}
                    <button class="icon-btn" onclick={(e) => startRename(m, e)} title="Rename Machine">
                      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/><path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/></svg>
                    </button>
                    {#if m.paired}
                      <button class="icon-btn danger" onclick={(e) => revokeDevice(m.device_id, e)} title="Revoke Access">
                        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6M14 11v6"/><path d="M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/></svg>
                      </button>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </section>
      {/if}

      <!-- 1.5 FULL-CANVAS MACHINE WORKSPACE (FILES / TERMINAL / SCREEN) -->
      {#if activeTab === 'fleet' && selectedDevice}
        <div class="card ws-shell">
          <div class="ws-bar">
            <div class="ws-bar-left">
              <button class="btn btn-sm" onclick={() => { screenAuto = false; selectedDeviceId = null; }}>
                ← Machines
              </button>
              <div style="display:flex;align-items:center;gap:8px">
                <span class={selectedMachine.online ? 'dot-live' : 'dot-off'}></span>
                <select
                  class="select toolbar-select"
                  value={selectedDevice.device_id}
                  onchange={(e) => switchWorkspaceMachine(e.currentTarget.value)}
                  aria-label="Switch Machine"
                >
                  {#each allMachines as machine (machine.device_id)}
                    <option value={machine.device_id}>{machine.name}{machine.online ? '' : ' (offline)'}</option>
                  {/each}
                </select>
                <span class="mode-chip" class:emerald={selectedDevice.mode === 'workspace'} class:amber={selectedDevice.mode === 'full'}>
                  {modeLabel(selectedDevice.mode)}
                </span>
              </div>
            </div>

            <div class="ws-tabs" role="tablist">
              <button
                class="ws-tab"
                class:active={inspectorTab === 'files'}
                disabled={!selectedMachine.online}
                onclick={() => { screenAuto = false; inspectorTab = 'files'; loadDriveDir(drivePath || '.', selectedDevice.device_id); }}
              >
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                <span>Files</span>
              </button>
              <button
                class="ws-tab"
                class:active={inspectorTab === 'artifacts'}
                onclick={() => { screenAuto = false; inspectorTab = 'artifacts'; }}
              >Artifacts</button>
              <button
                class="ws-tab"
                class:active={inspectorTab === 'jobs'}
                onclick={() => { screenAuto = false; inspectorTab = 'jobs'; }}
              >Jobs</button>
              <button
                class="ws-tab"
                class:active={inspectorTab === 'shell'}
                disabled={!activeCapabilities.terminal}
                title={activeCapabilities.terminal ? 'Open Terminal' : 'Terminal is unavailable for this agent'}
                onclick={() => { screenAuto = false; inspectorTab = 'shell'; setTimeout(() => termInputEl?.focus(), 30); }}
              >
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
                <span>Terminal</span>
              </button>
              <button
                class="ws-tab"
                class:active={inspectorTab === 'screen'}
                disabled={!activeCapabilities.screen}
                title={activeCapabilities.screen ? 'Open Screen' : 'Screen capture is unavailable for this agent'}
                onclick={() => { inspectorTab = 'screen'; captureScreenFrame(); setTimeout(() => screenStageEl?.focus(), 60); }}
              >
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
                <span>Screen</span>
              </button>
            </div>
          </div>

          {#if !selectedMachine.online}
            <p class="term-welcome" role="status">
              {#if selectedMachine.awaitingConnection}
                Pairing approved. Keep the Pluxa agent running while it connects.
              {:else}
                Device offline. Last seen {formatRelative(selectedMachine.last_seen)}. Start the Pluxa agent to reconnect.
              {/if}
              Files, Terminal, and Screen require an online agent.
            </p>
          {/if}

          {#if !selectedMachine.online && ['files', 'shell', 'screen'].includes(inspectorTab)}
            <div class="term-welcome">Open Jobs or Artifacts to view saved results.</div>
          {:else if inspectorTab === 'files'}
          <div class="cloud-bar">
            <div class="cloud-bar-left">
              <button class="icon-btn" onclick={driveParent} disabled={drivePath === '.' || driveLoading} title="Parent folder" aria-label="Parent folder">
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="18 15 12 9 6 15"/></svg>
              </button>
              <button class="icon-btn" onclick={() => loadDriveDir(drivePath || '.')} disabled={driveLoading} title="Refresh">
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>
              </button>

              <div class="breadcrumbs">
                <button class="crumb" onclick={() => { driveNotice = ''; loadDriveDir('.'); }}>Root</button>
                {#each driveBreadcrumbs as c}
                  <span class="crumb-sep">/</span>
                  <button class="crumb" onclick={() => { driveNotice = ''; loadDriveDir(c.path); }}>{c.label}</button>
                {/each}
              </div>
            </div>

            <div class="cloud-bar-right">
              <input
                class="input cloud-search"
                type="search"
                bind:value={driveSearch}
                placeholder="Filter files…"
              />

              <div class="view-toggle" role="group" aria-label="View mode">
                <button class="icon-btn" class:active-btn={driveView === 'grid'} onclick={() => setDriveView('grid')} title="Grid view">
                  <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/></svg>
                </button>
                <button class="icon-btn" class:active-btn={driveView === 'list'} onclick={() => setDriveView('list')} title="List view">
                  <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/><line x1="3" y1="6" x2="3.01" y2="6"/><line x1="3" y1="12" x2="3.01" y2="12"/><line x1="3" y1="18" x2="3.01" y2="18"/></svg>
                </button>
              </div>

              <input bind:this={driveUploadInput} type="file" multiple hidden onchange={handleDriveUpload} />
              <button class="hdr-ctrl hdr-primary" onclick={() => driveUploadInput?.click()} disabled={driveUploadBusy || !driveDevice}>
                <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><line x1="12" y1="3" x2="12" y2="15"/></svg>
                <span>{driveUploadBusy ? 'Uploading…' : 'Upload'}</span>
              </button>
            </div>
          </div>

          {#if fileClipboard || driveNotice}
            <div class="cloud-subbar">
              {#if fileClipboard}
                <div class="clip-bar" style="margin:0;flex:1">
                  <div class="clip-bar-info">
                    <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="var(--emerald)" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
                    <span class="mono">{fileClipboard.deviceName} / {fileClipboard.fileName}</span>
                  </div>
                  <div style="display:flex;align-items:center;gap:6px">
                    <button class="btn btn-sm btn-emerald" onclick={pasteDriveHere} disabled={pasteBusy}>
                      {pasteBusy ? 'Transferring…' : 'Paste Here'}
                    </button>
                    <button class="icon-btn" style="width:26px;height:26px" onclick={() => (fileClipboard = null)} title="Clear clipboard">
                      <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
                    </button>
                  </div>
                </div>
              {/if}
              {#if driveNotice}
                <div style="font-size:12px;color:var(--emerald)">{driveNotice}</div>
              {/if}
            </div>
          {/if}

          {#if devices.length === 0}
            <div class="empty-state">
              <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="var(--text-muted)" stroke-width="1.6"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
              <span>No online machines to browse.</span>
            </div>
          {:else if driveOpenFile}
            <div class="card-body">
              <div class="file-preview-bar">
                <div style="display:flex;align-items:center;gap:8px;min-width:0">
                  <button class="btn btn-sm" onclick={() => { driveOpenFile = null; driveEditing = false; }}>← Back</button>
                  <span class="mono" style="font-weight:600">{driveOpenFile.name}</span>
                  <span class="badge">{formatBytes(driveOpenFile.size)}</span>
                </div>
                <div style="display:flex;align-items:center;gap:6px">
                  {#if driveEditing}
                    <button class="btn btn-sm btn-emerald" onclick={saveDriveFile} disabled={driveSaveBusy}>
                      {driveSaveBusy ? 'Saving…' : 'Save'}
                    </button>
                    <button class="btn btn-sm" onclick={() => (driveEditing = false)}>Cancel</button>
                  {:else}
                    {#if !driveOpenFile.binary}
                      <button class="btn btn-sm" onclick={() => { driveEditDraft = driveOpenFile.content; driveEditing = true; }}>Edit</button>
                    {/if}
                    <button class="btn btn-sm" onclick={(e) => downloadDriveFile({ name: driveOpenFile.name, type: 'file' }, e)}>Download</button>
                  {/if}
                </div>
              </div>

              {#if driveOpenFile.kind === 'image' && driveOpenFile.base64}
                <div style="text-align:center;padding:16px;background:var(--bg);border:1px solid var(--border);border-radius:8px">
                  <img src={`data:${driveOpenFile.mime};base64,${driveOpenFile.base64}`} alt={driveOpenFile.name} style="max-width:100%;max-height:62vh;border-radius:6px" />
                </div>
              {:else if driveEditing}
                <textarea
                  class="file-editor mono"
                  bind:value={driveEditDraft}
                  onkeydown={(e) => { if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') { e.preventDefault(); saveDriveFile(); } }}
                  spellcheck="false"
                ></textarea>
              {:else if driveOpenFile.binary}
                <div class="empty-state">
                  <span class="mono">{driveOpenFile.name} ({formatBytes(driveOpenFile.size)})</span>
                  <button class="btn btn-sm btn-primary" onclick={(e) => downloadDriveFile({ name: driveOpenFile.name, type: 'file' }, e)}>Download File</button>
                </div>
              {:else}
                <pre class="terminal-box" style="max-height:64vh">{driveOpenFile.content}</pre>
              {/if}
            </div>
          {:else if driveFilteredEntries.length === 0}
            <div class="empty-state">
              <span>{driveLoading ? 'Loading files…' : 'This folder is empty.'}</span>
            </div>
          {:else if driveView === 'grid'}
            <div class="cloud-grid">
              {#each driveFilteredEntries as entry (entry.name)}
                {@const kind = fileKind(entry)}
                <div class="cloud-card" role="button" tabindex="0" onclick={() => openDriveEntry(entry)} onkeydown={(e) => e.key === 'Enter' && openDriveEntry(entry)}>
                  <div class="cloud-card-icon" class:is-folder={kind === 'folder'} class:is-image={kind === 'image'} class:is-code={kind === 'code'}>
                    {#if kind === 'folder'}
                      <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                    {:else if kind === 'image'}
                      <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/></svg>
                    {:else if kind === 'code'}
                      <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="1.8"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>
                    {:else if kind === 'archive'}
                      <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M21 8v13H3V8"/><path d="M1 3h22v5H1z"/><path d="M10 12h4"/></svg>
                    {:else}
                      <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M13 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"/><polyline points="13 2 13 9 20 9"/></svg>
                    {/if}
                  </div>
                  <div class="cloud-card-name" title={entry.name}>{entry.name}</div>
                  <div class="cloud-card-foot">
                    <span class="mono">{entry.type === 'dir' ? 'Folder' : formatBytes(entry.size)}</span>
                    {#if entry.type !== 'dir'}
                      <div class="cloud-card-acts">
                        <button class="file-copy-btn" onclick={(e) => copyDriveFile(entry, e)} title="Copy to transfer">
                          <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
                        </button>
                        <button class="file-copy-btn" onclick={(e) => downloadDriveFile(entry, e)} title="Download">
                          <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
                        </button>
                      </div>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          {:else}
            <div style="overflow-x:auto">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>Name</th>
                    <th>Type</th>
                    <th>Size</th>
                    <th style="text-align:right">Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {#each driveFilteredEntries as entry (entry.name)}
                    {@const kind = fileKind(entry)}
                    <tr class="cloud-list-row" onclick={() => openDriveEntry(entry)}>
                      <td>
                        <span style="display:inline-flex;align-items:center;gap:8px">
                          {#if kind === 'folder'}
                            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="var(--emerald)" stroke-width="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                          {:else}
                            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="var(--text-muted)" stroke-width="2"><path d="M13 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"/><polyline points="13 2 13 9 20 9"/></svg>
                          {/if}
                          <span style="font-weight:500">{entry.name}</span>
                        </span>
                      </td>
                      <td><span class="badge">{kind}</span></td>
                      <td class="mono" style="color:var(--text-secondary)">{entry.type === 'dir' ? '-' : formatBytes(entry.size)}</td>
                      <td style="text-align:right">
                        {#if entry.type !== 'dir'}
                          <div style="display:inline-flex;gap:6px">
                            <button class="icon-btn" onclick={(e) => copyDriveFile(entry, e)} title="Copy to transfer">
                              <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
                            </button>
                            <button class="icon-btn" onclick={(e) => downloadDriveFile(entry, e)} title="Download">
                              <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
                            </button>
                          </div>
                        {/if}
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}
          {:else if inspectorTab === 'artifacts'}
            <Artifacts token={sessionToken} />
          {:else if inspectorTab === 'jobs'}
            {#key selectedDevice.device_id}
              <DeviceJobs token={sessionToken} device={selectedDevice.device_id} online={selectedMachine.online} />
            {/key}
          {:else if inspectorTab === 'shell' && !activeCapabilities.terminal}
            <div class="term-welcome">This agent does not offer terminal access.</div>
          {:else if inspectorTab === 'screen' && !activeCapabilities.screen}
            <div class="term-welcome">This agent does not offer screen capture.</div>
          {:else if inspectorTab === 'shell' && activeCapabilities.interactiveTerminal}
            {#key selectedDevice.device_id}
              <InteractiveTerminal token={sessionToken} device={selectedDevice.device_id} />
            {/key}
          {:else if inspectorTab === 'shell'}
            <details class="term-welcome">
              <summary>Recent terminal jobs</summary>
              {#if terminalHistoryError}
                <p role="status">{terminalHistoryError}</p>
              {:else if terminalJobs.length === 0}
                <p>No terminal jobs yet.</p>
              {:else}
                <ul>
                  {#each terminalJobs as job (job.id)}
                    <li>{new Date(job.started_at).toLocaleString()} · {job.status}{job.exit_code !== null ? ` · Exit ${job.exit_code}` : ''}</li>
                  {/each}
                </ul>
              {/if}
            </details>
            <div class="ws-term-wrap">
              <div class="term-live ws-term" bind:this={termBodyEl} role="presentation" onclick={() => termInputEl?.focus()}>
                {#if termLines.length === 0}
                  <div class="term-welcome">Connected to {selectedDevice.name || selectedDevice.device_id} ({selectedDevice.os}). Type a command and press Enter.</div>
                {/if}
                {#each termLines as entry}
                  <div class="term-entry">
                    <div class="term-cmd-line">
                      <span class="term-prompt">{entry.prompt}</span>
                      <span>{entry.cmd}</span>
                    </div>
                    {#if entry.out}
                      <pre class="term-out">{entry.out}</pre>
                    {/if}
                    {#if entry.err}
                      <pre class="term-err">{entry.err}</pre>
                    {/if}
                  </div>
                {/each}
                <form class="term-input-row" onsubmit={runQuickShell}>
                  <span class="term-prompt">{termPrompt()}</span>
                  <input
                    bind:this={termInputEl}
                    class="term-input"
                    type="text"
                    bind:value={quickCmd}
                    onkeydown={handleTermKey}
                    disabled={quickShellLoading}
                    autocomplete="off"
                    spellcheck="false"
                    placeholder={quickShellLoading ? 'running…' : ''}
                  />
                </form>
              </div>
            </div>
          {:else if inspectorTab === 'screen'}
            <div class="ws-screen-wrap">
              {#if activeCapabilities.clipboard}
                {#key selectedDevice.device_id}
                  <RemoteClipboard device={selectedDevice.device_id} schema={activeCapabilities.clipboard.inputSchema}
                                   callTool={callMcpTool} />
                {/key}
              {/if}
              {#if activeCapabilities.windows}
                <div class="screen-toolbar">
                  <button class="btn btn-sm" onclick={readDesktopWindows}>List windows</button>
                  {#if desktopWindowDevice === selectedDevice.device_id && desktopWindows.length}
                    <select class="input" aria-label="Focus desktop window" onchange={focusDesktopWindow}>
                      <option value="">Entire screen</option>
                      {#each desktopWindows as window (window.window_id)}
                        <option value={window.window_id}>{window.title}</option>
                      {/each}
                    </select>
                  {/if}
                  {#if desktopWindowDevice === selectedDevice.device_id && desktopWindowError}
                    <span role="status">{desktopWindowError}</span>
                  {/if}
                </div>
              {/if}
              <div class="screen-toolbar">
                <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
                  <button class="btn btn-sm" class:btn-emerald={screenAuto} onclick={() => { screenAuto = !screenAuto; if (screenAuto) captureScreenFrame(); }}>
                    <span class={screenAuto ? 'dot-live' : 'dot-off'}></span>
                    <span>{screenAuto ? 'Live' : 'Start Live'}</span>
                  </button>
                  <button class="btn btn-sm" onclick={captureScreenFrame} disabled={screenLoading}>
                    {screenLoading ? 'Capturing…' : 'Refresh'}
                  </button>
                  {#if screenImg}
                    <span class="badge mono">{screenMeta.width}×{screenMeta.height}</span>
                  {/if}
                  {#if screenInputMode === 'desktop' && screenFocused}
                    <span class="badge emerald">Keyboard Active</span>
                  {/if}
                </div>

                <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
                  {#if canSendScreenInput}
                  <div class="mode-segment" style="width:auto" role="radiogroup" aria-label="Control Mode">
                    <button
                      type="button"
                      class="mode-opt"
                      style="padding:4px 10px;font-size:12px"
                      class:active={screenInputMode === 'desktop'}
                      onclick={() => setScreenInputMode('desktop')}
                      title="Direct Mouse & Keyboard (NoMachine style)"
                    >
                      <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="4" width="20" height="16" rx="2"/><path d="M6 8h.01M10 8h.01M14 8h.01M18 8h.01M8 12h.01M12 12h.01M16 12h.01M7 16h10"/></svg>
                      <span>Desktop</span>
                    </button>
                    <button
                      type="button"
                      class="mode-opt"
                      style="padding:4px 10px;font-size:12px"
                      class:active={screenInputMode === 'touch'}
                      onclick={() => setScreenInputMode('touch')}
                      title="Touch & Virtual Controls (Phone / Tablet)"
                    >
                      <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><rect x="5" y="2" width="14" height="20" rx="2"/><line x1="12" y1="18" x2="12.01" y2="18"/></svg>
                      <span>Touch</span>
                    </button>
                  </div>

                  {#if screenInputMode === 'desktop'}
                    <button class="btn btn-sm" type="button" onclick={() => sendScreenKey('win')} disabled={screenBusy} title="Send Windows Key">Win</button>
                    <button class="btn btn-sm" type="button" onclick={() => sendScreenKey('alt+tab')} disabled={screenBusy} title="Send Alt+Tab">Alt+Tab</button>
                  {/if}

                  {/if}
                  <button class="icon-btn" onclick={toggleScreenFullscreen} title={screenFullscreen ? 'Exit Fullscreen' : 'Fullscreen'}>
                    {#if screenFullscreen}
                      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 14 10 14 10 20"/><polyline points="20 10 14 10 14 4"/><line x1="14" y1="10" x2="21" y2="3"/><line x1="3" y1="21" x2="10" y2="14"/></svg>
                    {:else}
                      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" y1="3" x2="14" y2="10"/><line x1="3" y1="21" x2="10" y2="14"/></svg>
                    {/if}
                  </button>
                </div>
              </div>

              {#if screenError}
                <div class="empty-state" style="padding:48px 16px">
                  <svg viewBox="0 0 24 24" width="28" height="28" fill="none" stroke="var(--text-muted)" stroke-width="1.6"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
                  <span style="color:var(--text-secondary);font-size:13px">{screenError}</span>
                </div>
              {:else if screenImg}
                <div
                  bind:this={screenStageEl}
                  class="screen-stage"
                  class:desktop-mode={screenInputMode === 'desktop'}
                  role="application"
                  aria-label="Remote desktop screen"
                  tabindex="0"
                  onfocus={() => (screenFocused = true)}
                  onblur={() => (screenFocused = false)}
                  onkeydown={handleScreenKeydown}
                  onwheel={handleScreenWheel}
                  oncontextmenu={handleScreenContextMenu}
                >
                  <img
                    src={screenImg}
                    alt="Remote screen"
                    class="screen-img"
                    draggable="false"
                    onclick={handleScreenClick}
                    ondblclick={handleScreenDblClick}
                  />
                </div>

                {#if !canSendScreenInput}
                  <div class="screen-hint">View-only screen capture</div>
                {:else if screenInputMode === 'desktop'}
                  <div class="screen-hint">
                    <span>Click screen to focus · Left/Right/Double click · Scroll wheel · Type directly on your keyboard</span>
                  </div>
                {:else}
                  <div class="screen-controls">
                    <div class="touch-bar">
                      <div class="mode-segment" style="width:auto">
                        <button type="button" class="mode-opt" style="padding:4px 10px;font-size:12px" class:active={screenClickMode === 'left'} onclick={() => (screenClickMode = 'left')}>Tap</button>
                        <button type="button" class="mode-opt" style="padding:4px 10px;font-size:12px" class:active={screenClickMode === 'double'} onclick={() => (screenClickMode = 'double')}>Double</button>
                        <button type="button" class="mode-opt" style="padding:4px 10px;font-size:12px" class:active={screenClickMode === 'right'} onclick={() => (screenClickMode = 'right')}>Right</button>
                      </div>
                      <div style="display:flex;gap:6px">
                        <button class="btn btn-sm" type="button" onclick={() => sendScreenScroll(4)} disabled={screenBusy}>Scroll ↑</button>
                        <button class="btn btn-sm" type="button" onclick={() => sendScreenScroll(-4)} disabled={screenBusy}>Scroll ↓</button>
                      </div>
                    </div>
                    <form class="screen-type-row" onsubmit={sendScreenText}>
                      <input
                        class="input mono"
                        type="text"
                        bind:value={screenTypeText}
                        placeholder="Type text to send…"
                        disabled={screenBusy}
                      />
                      <button class="btn btn-sm btn-primary" type="submit" disabled={screenBusy || !screenTypeText}>Send</button>
                    </form>
                    <div class="screen-keys">
                      {#each [['enter', 'Enter'], ['tab', 'Tab'], ['esc', 'Esc'], ['backspace', 'Back'], ['alt+tab', 'Alt+Tab'], ['win', 'Win']] as [k, label]}
                        <button class="btn btn-sm" type="button" onclick={() => sendScreenKey(k)} disabled={screenBusy}>{label}</button>
                      {/each}
                    </div>
                  </div>
                {/if}
              {:else}
                <div class="empty-state" style="padding:64px 16px">
                  <span style="color:var(--text-muted)">{screenLoading ? 'Capturing desktop…' : 'Click Refresh or Start Live to view screen.'}</span>
                </div>
              {/if}
            </div>
          {/if}
        </div>
      {/if}

      <!-- 2. SINGLE-COLUMN FOCUSED ENROLL FLOW -->
      {#if activeTab === 'enroll'}
        <div class="narrow-stack">
          <div class="card">
            <div class="card-head">
              <div style="display:flex;align-items:center;gap:10px">
                <span class="step-num">1</span>
                <h2>Run Agent</h2>
              </div>
              <div class="os-bar">
                <button class="os-logo-btn" class:active={enrollOs === 'windows'} onclick={() => (enrollOs = 'windows')} title="Windows">
                  <svg viewBox="0 0 24 24" width="15" height="15" fill="currentColor"><path d="M3 5.3v6.35h7.25V4.3L3 5.3zm0 13.4l7.25 1V12.4H3v6.3zm8.1 1.12L21 21.2v-8.8h-9.9v7.42zm0-15.64v7.47H21V2.8l-9.9 1.38z"/></svg>
                </button>
                <button class="os-logo-btn" class:active={enrollOs === 'linux'} onclick={() => (enrollOs = 'linux')} title="Linux / macOS">
                  <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
                </button>
              </div>
            </div>

            <div class="card-body">
              <div class="field">
                <div class="mode-segment" role="radiogroup" aria-label="Access Mode">
                  <button type="button" class="mode-opt" class:active={builderMode === 'readonly'} onclick={() => (builderMode = 'readonly')}>
                    <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/><circle cx="12" cy="12" r="3"/></svg>
                    <span>Read Only</span>
                  </button>
                  <button type="button" class="mode-opt" class:active={builderMode === 'workspace'} onclick={() => (builderMode = 'workspace')}>
                    <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                    <span>Workspace</span>
                  </button>
                  <button type="button" class="mode-opt" class:active={builderMode === 'full'} onclick={() => (builderMode = 'full')}>
                    <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>
                    <span>Full</span>
                  </button>
                </div>
              </div>

              <div class="code-line">
                <span>{customCli}</span>
                <button class="icon-btn" onclick={() => copyText(customCli, 'c-cli')} title="Copy Command">
                  {#if copiedKey === 'c-cli'}
                    <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="var(--emerald)" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
                  {:else}
                    <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
                  {/if}
                </button>
              </div>

              <div style="margin-top:12px">
                <button class="options-toggle" type="button" onclick={() => (showEnrollOptions = !showEnrollOptions)}>
                  <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" style={showEnrollOptions ? 'transform:rotate(90deg);transition:transform 0.14s' : 'transition:transform 0.14s'}><polyline points="9 18 15 12 9 6"/></svg>
                  <span>Options</span>
                </button>

                {#if showEnrollOptions}
                  <div class="options-panel">
                    <div class="field-grid-2">
                      <div>
                        <label class="field-label" for="e-name">Name</label>
                        <input id="e-name" class="input mono" type="text" bind:value={builderName} placeholder="Auto (hostname)" />
                      </div>
                      <div>
                        <label class="field-label" for="e-dir">Directory</label>
                        <input id="e-dir" class="input mono" type="text" bind:value={builderDir} placeholder="Auto (workspace)" />
                      </div>
                    </div>
                    <label style="display:flex;align-items:center;gap:8px;cursor:pointer;font-size:12.5px;color:var(--text-secondary)">
                      <input type="checkbox" bind:checked={builderEphemeral} />
                      <span>Ephemeral session</span>
                    </label>
                  </div>
                {/if}
              </div>
            </div>
          </div>

          <div class="card">
            <div class="card-head">
              <div style="display:flex;align-items:center;gap:10px">
                <span class="step-num">2</span>
                <h2>Approve Pairing</h2>
              </div>
            </div>
            <div class="card-body">
              <div style="display:flex;gap:8px">
                <input class="input mono" type="text" bind:value={pairCode} placeholder="PLX-XXXXXXXXXXXX" />
                <button class="btn btn-primary" onclick={() => approveDevice()}>Approve</button>
              </div>
              {#if pairNotice}
                <p style="color:var(--emerald);font-size:12.5px;margin:10px 0 0">{pairNotice}</p>
              {/if}

            </div>
          </div>
        </div>
      {/if}

      <!-- 2.5 PLUGGABLE EXTENSIONS (CABUT-COLOK MCP MODULES) -->
      {#if activeTab === 'extensions'}
        <div class="integrations-page">
          <div class="integration-grid">
            <section class="card integration-card">
              <h2>RustDesk</h2>
              <p>Open a remote desktop session in the RustDesk client.</p>
              <a href="https://rustdesk.com/docs/en/client/" target="_blank" rel="noreferrer">Set up RustDesk</a>
            </section>
            <section class="card integration-card">
              <h2>Hermes</h2>
              <p>Add Pluxa as an MCP server in your Hermes client.</p>
              <div class="integration-links">
                <button class="btn btn-sm" disabled={!mcpEndpoint}
                        onclick={() => copyText(mcpEndpoint, 'hermes-mcp')}>
                  {copiedKey === 'hermes-mcp' ? 'Copied' : 'Copy MCP URL'}
                </button>
                <a href="https://hermes-agent.nousresearch.com/docs/user-guide/features/mcp"
                   target="_blank" rel="noreferrer">Setup guide</a>
              </div>
            </section>
            <section class="card integration-card">
              <h2>Kaggle</h2>
              <p>Read notebook run status and output metadata through the Kaggle extension.</p>
              {#if currentUser?.role === 'admin' && !extensions.some(extension => extension.slug === 'kaggle')}
                <button class="btn btn-sm" disabled={showAddExt} onclick={() => {
                  newExtName = 'Kaggle Research';
                  newExtSlug = 'kaggle';
                  newExtEndpoint = '';
                  newExtHealth = '';
                  newExtToken = '';
                  newExtAdminOnly = true;
                  extNotice = '';
                  showAddExt = true;
                }}>Configure extension</button>
              {/if}
            </section>
          </div>
          <div class="card">
            <div class="card-head">
              <div style="display:flex;align-items:center;gap:10px">
                <h2>MCP extensions</h2>
                <span class="badge">{extensions.filter(e => e.enabled).length} active</span>
              </div>
              <div class="header-actions">
                <button class="hdr-ctrl hdr-icon" onclick={fetchExtensions} disabled={extLoading} title="Refresh">
                  <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>
                </button>
                <button class="hdr-ctrl" class:hdr-primary={!showAddExt} class:hdr-secondary={showAddExt} onclick={() => (showAddExt = !showAddExt)}>
                  {#if showAddExt}
                    <span>Cancel</span>
                  {:else}
                    <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.5"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
                    <span>Add extension</span>
                  {/if}
                </button>
              </div>
            </div>

            {#if showAddExt}
              <form class="card-body" style="border-bottom:1px solid var(--border)" onsubmit={addExtension}>
                <div class="field-grid-2">
                  <div>
                    <label class="field-label" for="ext-name">Name</label>
                    <input id="ext-name" class="input" type="text" required bind:value={newExtName} placeholder="Research" />
                  </div>
                  <div>
                    <label class="field-label" for="ext-slug">Slug</label>
                    <input id="ext-slug" class="input mono" type="text" required bind:value={newExtSlug} placeholder="research" />
                  </div>
                </div>
                <div class="field-grid-2">
                  <div>
                    <label class="field-label" for="ext-ep">MCP Endpoint</label>
                    <input id="ext-ep" class="input mono" type="url" required bind:value={newExtEndpoint} placeholder="https://extension.example/mcp" />
                  </div>
                  <div>
                    <label class="field-label" for="ext-hp">Health URL</label>
                    <input id="ext-hp" class="input mono" type="url" bind:value={newExtHealth} placeholder="https://extension.example/health" />
                  </div>
                </div>
                <div class="field">
                  <label class="field-label" for="ext-tok">Bearer Token</label>
                  <input id="ext-tok" class="input mono" type="password" bind:value={newExtToken} placeholder="Optional" />
                </div>
                <div class="field">
                  <label><input type="checkbox" bind:checked={newExtAdminOnly} disabled={newExtSlug.trim().toLowerCase() === 'kaggle'} /> Administrators only</label>
                </div>
                <button class="hdr-ctrl hdr-primary" type="submit">Add extension</button>
                {#if extNotice}<p style="margin:10px 0 0;font-size:12.5px;color:var(--emerald)">{extNotice}</p>{/if}
              </form>
            {/if}

            {#if extensions.length === 0}
              <div class="empty-state">
                <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="var(--text-muted)" stroke-width="1.6"><path d="M12 22v-5"/><path d="M9 8V2"/><path d="M15 8V2"/><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/></svg>
                <span>No MCP extensions configured. </span>
              </div>
            {:else}
              <div class="machine-table">
                {#each extensions as ex (ex.slug)}
                  <div class="ext-row">
                    <div class="m-col-id">
                      <span class={ex.online ? 'dot-live' : 'dot-off'} title={ex.online ? 'Reachable' : 'Unreachable'}></span>
                      <div class="m-identity">
                        <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
                          <span class="m-name">{ex.name}</span>
                          <span class="badge mono">{ex.slug}{ex.slug.includes('-') ? '__' : '-'}*</span>
                          {#if ex.admin_only}<span class="badge">Admin only</span>{/if}
                          {#if ex.enabled && ex.tool_count > 0}
                            <span class="badge emerald">{ex.tool_count} tools</span>
                          {/if}
                        </div>
                        <div class="m-host">{ex.endpoint}</div>
                      </div>
                    </div>

                    <div class="ext-actions">
                      <button
                        class="hdr-ctrl hdr-icon"
                        class:active-btn={editingExtTokenSlug === ex.slug}
                        onclick={() => { editingExtTokenSlug = editingExtTokenSlug === ex.slug ? '' : ex.slug; extTokenDraft = ''; }}
                        title={ex.has_token ? 'Bearer Token (configured)' : 'Set Bearer Token'}
                      >
                        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke={ex.has_token ? 'var(--emerald)' : 'currentColor'} stroke-width="2"><path d="M21 2l-2 2m-7.61 7.61a5.5 5.5 0 1 1-7.778 7.778 5.5 5.5 0 0 1 7.777-7.777zm0 0L15.5 7.5m0 0l3 3L22 7l-3-3m-3.5 3.5L19 4"/></svg>
                      </button>

                      <button class="hdr-ctrl hdr-icon danger" onclick={() => deleteExtension(ex.slug)} title="Remove Module">
                        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/></svg>
                      </button>

                      <span class="ext-sep" aria-hidden="true"></span>

                      <button
                        type="button"
                        class="toggle-switch"
                        class:on={ex.enabled}
                        onclick={() => toggleExtension(ex.slug, !ex.enabled)}
                        title={ex.enabled ? 'Disable Module' : 'Enable Module'}
                        aria-label={`Toggle ${ex.name}`}
                      >
                        <span class="toggle-knob"></span>
                      </button>
                    </div>
                  </div>

                  {#if editingExtTokenSlug === ex.slug}
                    <form class="ext-token-bar" onsubmit={(e) => saveExtToken(ex.slug, e)}>
                      <input class="input mono ext-token-input" type="password" bind:value={extTokenDraft} placeholder={`Bearer token for ${ex.name} (empty to clear)`} />
                      <button class="hdr-ctrl hdr-primary" type="submit">Save</button>
                      <button class="hdr-ctrl hdr-icon" type="button" onclick={() => (editingExtTokenSlug = '')} title="Cancel">
                        <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
                      </button>
                    </form>
                  {/if}
                {/each}
              </div>
            {/if}
          </div>
        </div>
      {/if}

      <!-- 3. FOCUSED TOOL CONSOLE -->
      {#if activeTab === 'console'}
        <div class="card">
          <div class="console-toolbar">
            {#if playTool !== 'transfer' && playTool !== 'devices'}
              <select class="select toolbar-select" bind:value={playDevice} aria-label="Machine">
                {#each devices as d (d.device_id)}
                  <option value={d.device_id}>{d.name || d.device_id}</option>
                {/each}
              </select>
            {/if}

            <select class="select toolbar-select" bind:value={playTool} aria-label="Tool">
              <option value="info">info</option>
              <option value="files">files</option>
              <option value="read">read</option>
              <option value="write">write</option>
              <option value="run">run</option>
              <option value="transfer">transfer</option>
              <option value="devices">devices</option>
            </select>

            {#if playTool === 'files' || playTool === 'read' || playTool === 'write'}
              <input class="input mono toolbar-arg" type="text" bind:value={playPath} placeholder="Path (e.g. .)" />
            {:else if playTool === 'run'}
              <input class="input mono toolbar-arg" type="text" bind:value={playCommand} placeholder="Command (e.g. whoami)" />
            {/if}

            <button class="btn btn-primary" onclick={runConsoleTool} disabled={playLoading}>
              <svg viewBox="0 0 24 24" width="13" height="13" fill="currentColor"><polygon points="5 3 19 12 5 21 5 3"/></svg>
              <span>{playLoading ? 'Running…' : 'Run'}</span>
            </button>

            {#if playLatency !== null}
              <span class="badge emerald">{playLatency} ms</span>
            {/if}
          </div>

          {#if playTool === 'write'}
            <div style="padding:12px 16px;border-bottom:1px solid var(--border)">
              <textarea class="textarea mono" rows="4" bind:value={playContent} placeholder="File content…"></textarea>
            </div>
          {/if}

          {#if playTool === 'transfer'}
            <div style="padding:12px 16px;border-bottom:1px solid var(--border);display:grid;gap:10px">
              <div class="field-grid-2" style="margin:0">
                <div>
                  <label class="field-label" for="tr-src-dev">From Machine</label>
                  <select id="tr-src-dev" class="select" bind:value={srcDevice}>
                    {#each devices as d (d.device_id)}
                      <option value={d.device_id}>{d.name || d.device_id}</option>
                    {/each}
                  </select>
                </div>
                <div>
                  <label class="field-label" for="tr-src-path">Source File</label>
                  <input
                    id="tr-src-path"
                    class="input mono"
                    type="text"
                    list="src-files-list"
                    bind:value={srcPath}
                    onchange={() => { if (srcPath && !dstPath) dstPath = srcPath.split('/').pop() || srcPath; }}
                    placeholder={srcEntries.length ? `Pick or type (${srcEntries[0]})` : 'notes.txt'}
                  />
                  <datalist id="src-files-list">
                    {#each srcEntries as f}<option value={f}></option>{/each}
                  </datalist>
                </div>
              </div>
              <div class="field-grid-2" style="margin:0">
                <div>
                  <label class="field-label" for="tr-dst-dev">To Machine</label>
                  <select id="tr-dst-dev" class="select" bind:value={dstDevice}>
                    {#each devices as d (d.device_id)}
                      <option value={d.device_id}>{d.name || d.device_id}</option>
                    {/each}
                  </select>
                </div>
                <div>
                  <label class="field-label" for="tr-dst-path">Target Path</label>
                  <input
                    id="tr-dst-path"
                    class="input mono"
                    type="text"
                    list="dst-files-list"
                    bind:value={dstPath}
                    placeholder={srcPath || 'destination.txt'}
                  />
                  <datalist id="dst-files-list">
                    {#each dstEntries as f}<option value={f}></option>{/each}
                  </datalist>
                </div>
              </div>
            </div>
          {/if}

          <div class="card-body">
            <pre class="terminal-box" style="min-height:360px;max-height:540px">{playOutput}</pre>
          </div>
        </div>
      {/if}

      <!-- 4. ACTIVITY LOG -->
      {#if activeTab === 'audit'}
        <div class="card">
          <div class="card-head">
            <h2>Recent Executions</h2>
            <button class="icon-btn" onclick={fetchAuditLogs} title="Refresh">
              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>
            </button>
          </div>
          {#if auditLogs.length === 0}
            <div class="empty-state">
              <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="var(--text-muted)" stroke-width="1.6"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>
              <span>No executions yet.</span>
            </div>
          {:else}
            <div style="overflow-x:auto">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>Status</th>
                    <th>Machine</th>
                    <th>Tool</th>
                    <th>Latency</th>
                    <th>Time</th>
                  </tr>
                </thead>
                <tbody>
                  {#each auditLogs as log (log.id)}
                    <tr>
                      <td>
                        {#if log.ok}
                          <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="var(--emerald)" stroke-width="2.4" title="OK"><polyline points="20 6 9 17 4 12"/></svg>
                        {:else}
                          <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="var(--red)" stroke-width="2.4" title="Error"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
                        {/if}
                      </td>
                      <td class="mono">{log.device_id}</td>
                      <td class="mono">{log.tool}</td>
                      <td class="mono" style="color:var(--text-secondary)">{log.duration_ms} ms</td>
                      <td class="mono" style="color:var(--text-muted)">{new Date(log.created_at).toLocaleString()}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}
        </div>
      {/if}

      <!-- 5. BALANCED TABBED ACCOUNT SETTINGS -->
      {#if activeTab === 'account'}
        <div class="narrow-stack">
          <div class="mode-segment" style="max-width:360px">
            <button type="button" class="mode-opt" class:active={accountTab === 'profile'} onclick={() => (accountTab = 'profile')}>Profile</button>
            <button type="button" class="mode-opt" class:active={accountTab === 'security'} onclick={() => (accountTab = 'security')}>Security</button>
            <button type="button" class="mode-opt" class:active={accountTab === 'sessions'} onclick={() => { accountTab = 'sessions'; fetchSessions(); }}>Sessions</button>
          </div>

          {#if accountTab === 'profile'}
            <div class="card">
              <div class="card-head">
                <h2>Profile</h2>
                {#if currentUser?.role}<span class="badge emerald">{currentUser.role}</span>{/if}
              </div>
              <div class="card-body">
                <div class="field">
                  <span class="field-label">Email</span>
                  <div class="input mono" style="opacity:0.75">{currentUser?.email || ''}</div>
                </div>
                <form onsubmit={handleUpdateProfile}>
                  <label class="field-label" for="prof-user">Username</label>
                  <div style="display:flex;gap:8px">
                    <input id="prof-user" class="input mono" type="text" bind:value={editUsername} />
                    <button class="btn btn-primary" type="submit">Save</button>
                  </div>
                  {#if profileNotice}<p style="margin:10px 0 0;font-size:12.5px;color:var(--emerald)">{profileNotice}</p>{/if}
                </form>
              </div>
            </div>
          {:else if accountTab === 'security'}
            <div class="card">
              <div class="card-head">
                <h2>Two-Factor Authentication</h2>
                {#if currentUser?.totp_enabled}
                  <span class="badge emerald">Active</span>
                {:else}
                  <span class="badge amber">Off</span>
                {/if}
              </div>
              <div class="card-body">
                {#if currentUser?.totp_enabled}
                  <form onsubmit={handleDisableTotp}>
                    <div class="field-grid-2">
                      <div>
                        <label class="field-label" for="dis-pass">Password</label>
                        <input id="dis-pass" class="input" type="password" required bind:value={totpDisablePass} placeholder="••••••••" />
                      </div>
                      <div>
                        <label class="field-label" for="dis-code">2FA Code</label>
                        <input id="dis-code" class="input mono" type="text" maxlength="6" required bind:value={totpDisableCode} placeholder="123456" />
                      </div>
                    </div>
                    <button class="btn btn-danger" type="submit">Disable 2FA</button>
                  </form>
                {:else if totpQr}
                  <div style="text-align:center;margin-bottom:16px">
                    <div style="display:inline-block;background:#ffffff;padding:12px;border-radius:10px;border:1px solid var(--border)">
                      <img src={totpQr} alt="2FA QR Code" width="180" height="180" style="display:block" />
                    </div>
                    <div class="code-line" style="margin-top:12px">
                      <span>{totpSecret}</span>
                      <button class="icon-btn" onclick={() => copyText(totpSecret, 'totp-sec')} title="Copy Secret">
                        {#if copiedKey === 'totp-sec'}
                          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="var(--emerald)" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
                        {:else}
                          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
                        {/if}
                      </button>
                    </div>
                  </div>
                  <form onsubmit={verifyTotpSetup}>
                    <div style="display:flex;gap:8px">
                      <input class="input mono" type="text" maxlength="6" required bind:value={totpVerifyCode} placeholder="6-digit code" />
                      <button class="btn btn-primary" type="submit">Verify</button>
                    </div>
                  </form>
                {:else}
                  <button class="btn btn-primary" onclick={startTotpSetup}>Enable 2FA</button>
                {/if}
                {#if totpNotice}<p style="margin:10px 0 0;font-size:12.5px;color:var(--emerald)">{totpNotice}</p>{/if}
              </div>
            </div>

            <div class="card">
              <div class="card-head">
                <h2>Password</h2>
              </div>
              <div class="card-body">
                <form onsubmit={handleChangePassword}>
                  <div class="field-grid-2">
                    <div>
                      <label class="field-label" for="cp-cur">Current</label>
                      <input id="cp-cur" class="input" type="password" required bind:value={currentPass} placeholder="••••••••" />
                    </div>
                    <div>
                      <label class="field-label" for="cp-new">New (8+ chars)</label>
                      <input id="cp-new" class="input" type="password" required bind:value={nextPass} placeholder="••••••••" />
                    </div>
                  </div>
                  <button class="btn" type="submit">Update Password</button>
                  {#if passNotice}<p style="margin:10px 0 0;font-size:12.5px;color:var(--emerald)">{passNotice}</p>{/if}
                </form>
              </div>
            </div>
          {:else}
            <div class="card">
              <div class="card-head">
                <h2>Active Sessions ({activeSessions.length})</h2>
                <button class="icon-btn" onclick={fetchSessions} title="Refresh">
                  <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>
                </button>
              </div>
              <div class="card-body">
                {#if activeSessions.length === 0}
                  <div style="font-size:12.5px;color:var(--text-muted)">No active sessions.</div>
                {:else}
                  {#each activeSessions as s (s.id)}
                    <div class="pending-row">
                      <div>
                        <span class="mono" style="font-size:12.5px">{s.label}</span>
                        <span style="font-size:11.5px;color:var(--text-muted);margin-left:8px">{new Date(s.created_at).toLocaleDateString()}</span>
                      </div>
                      <button class="icon-btn danger" onclick={() => revokeSession(s.id)} title="Revoke Session">
                        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/></svg>
                      </button>
                    </div>
                  {/each}
                {/if}
              </div>
            </div>
          {/if}
        </div>
      {/if}
    </main>
  </div>
</div>

<!-- CONNECT AI MODAL (OAuth URL + mcp.json) -->
{#if showConnectModal}
  <div class="modal-backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && (showConnectModal = false)}>
    <div class="modal-card">
      <div class="card-head">
        <h2>Connect AI Client</h2>
        <button class="icon-btn" onclick={() => (showConnectModal = false)} title="Close">
          <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
        </button>
      </div>
      <div class="card-body">
        <div class="field">
          <span class="field-label">Remote MCP URL (OAuth 2.0)</span>
          <div class="code-line">
            <span>{mcpEndpoint}</span>
            <button class="icon-btn" onclick={() => copyText(mcpEndpoint, 'm-url')} title="Copy URL">
              {#if copiedKey === 'm-url'}
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="var(--emerald)" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
              {:else}
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
              {/if}
            </button>
          </div>
        </div>
        <div class="field" style="margin-bottom:0">
          <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:6px">
            <span class="field-label" style="margin:0">mcp.json</span>
            <button class="icon-btn" onclick={() => copyText(mcpConfigSnippet, 'm-json')} title="Copy JSON">
              {#if copiedKey === 'm-json'}
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="var(--emerald)" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
              {:else}
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
              {/if}
            </button>
          </div>
          <pre class="terminal-box" style="min-height:140px">{mcpConfigSnippet}</pre>
        </div>
      </div>
    </div>
  </div>
{/if}

<!-- QR QUICK-PAIR & MOBILE ACCESS MODAL -->
{#if qrModalTitle}
  <div class="modal-backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && (qrModalTitle = '')}>
    <div class="modal-card" style="max-width:380px">
      <div class="card-head">
        <h2>{qrModalTitle}</h2>
        <button class="icon-btn" onclick={() => (qrModalTitle = '')} title="Close">
          <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
        </button>
      </div>
      <div class="card-body" style="text-align:center">
        {#if qrModalLoading}
          <div style="padding:40px 0;color:var(--text-muted);font-size:12.5px">Generating QR…</div>
        {:else if qrModalDataUri}
          <div class="qr-frame">
            <img src={qrModalDataUri} alt={qrModalTitle} width="200" height="200" style="display:block" />
          </div>
        {/if}
        <div class="code-line" style="margin-top:14px;text-align:left">
          <span>{qrModalUrl}</span>
          <button class="icon-btn" onclick={() => copyText(qrModalUrl, 'qr-url')} title="Copy URL">
            {#if copiedKey === 'qr-url'}
              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="var(--emerald)" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
            {:else}
              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
            {/if}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}

<!-- Clean Monochrome Mobile Bottom Navigation -->
<nav class="mobile-bar">
  <button class:active={activeTab === 'fleet'} onclick={() => (activeTab = 'fleet')}>
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
    <span>Machines</span>
  </button>
  <button class:active={activeTab === 'enroll'} onclick={() => (activeTab = 'enroll')}>
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="16"/><line x1="8" y1="12" x2="16" y2="12"/></svg>
    <span>Enroll</span>
  </button>
  <button class:active={activeTab === 'console'} onclick={() => (activeTab = 'console')}>
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
    <span>Console</span>
  </button>
  <button class:active={activeTab === 'audit'} onclick={() => { activeTab = 'audit'; fetchAuditLogs(); }}>
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>
    <span>Activity</span>
  </button>
  <button class:active={activeTab === 'account'} onclick={() => { activeTab = 'account'; fetchSessions(); }}>
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>
    <span>Account</span>
  </button>
</nav>
