<script>
  import Notifications from './Notifications.svelte';
  import { onMount } from 'svelte';
  import Home from './Home.svelte';
  import Auth from './Auth.svelte';

  let consoleModPromise;
  let docsModPromise;
  const loadConsole = () => (consoleModPromise ??= import('./Console.svelte'));
  const loadDocs = () => (docsModPromise ??= import('./Docs.svelte'));

  let route = $state(window.location.pathname || '/');
  let theme = $state('dark');
  let authenticated = $state(false);
  let sessionToken = $state('');
  let currentUser = $state(null);
  let openSignup = $state(false);
  let hubOnline = $state(null);

  let mcpEndpoint = $state(`${window.location.origin}/mcp`);
  let routerUrl = $state('https://router.pluxa.tech/v1');
  let researchUrl = $state('https://research.pluxa.tech');
  let devices = $state([]);
  let pairedDevices = $state([]);

  function applyTheme(next) {
    theme = next;
    document.documentElement.setAttribute('data-theme', next);
    localStorage.setItem('pluxa_theme', next);
  }

  function toggleTheme() {
    applyTheme(theme === 'dark' ? 'light' : 'dark');
  }

  function navigate(path) {
    const pair = new URLSearchParams(window.location.hash.slice(1)).get('pair') ??
      new URLSearchParams(window.location.search).get('pair');
    const preservePair = /^PLX-[A-F0-9]{12}$/i.test(pair ?? '') &&
      ['/console', '/login', '/signup', '/forgot'].includes(path);
    const target = preservePair ? `${path}#pair=${encodeURIComponent(pair)}` : path;
    if (window.location.pathname + window.location.search + window.location.hash !== target) {
      window.history.pushState({}, '', target);
    }
    route = path;
  }

  let lastUserSig = '';
  let lastDevicesSig = '';
  let lastPairedSig = '';

  async function refreshStatus(tokOverride) {
    const tok = (tokOverride !== undefined ? tokOverride : sessionToken).trim();
    const headers = tok ? { Authorization: `Bearer ${tok}` } : {};
    try {
      const r = await fetch('/api/status', { cache: 'no-store', headers });
      const j = await r.json();
      if (tok !== sessionToken.trim()) return false;
      if (!r.ok || !j.ok) throw new Error('Offline');
      hubOnline = true;
      if (j.mcp_endpoint && j.mcp_endpoint !== mcpEndpoint) mcpEndpoint = j.mcp_endpoint;
      if (j.nine_router_url && j.nine_router_url !== routerUrl) routerUrl = j.nine_router_url;
      if (j.research_url && j.research_url !== researchUrl) researchUrl = j.research_url;
      if (typeof j.open_signup === 'boolean' && j.open_signup !== openSignup) openSignup = j.open_signup;

      if (j.authenticated) {
        if (!authenticated) authenticated = true;
        const nextUser = j.user || null;
        const nextUserSig = JSON.stringify(nextUser);
        if (nextUserSig !== lastUserSig) {
          lastUserSig = nextUserSig;
          currentUser = nextUser;
        }
        const nextDevices = j.online_devices || [];
        const nextDevicesSig = JSON.stringify(nextDevices);
        if (nextDevicesSig !== lastDevicesSig) {
          lastDevicesSig = nextDevicesSig;
          devices = nextDevices;
        }
        const nextPaired = j.paired_devices || [];
        const nextPairedSig = JSON.stringify(nextPaired);
        if (nextPairedSig !== lastPairedSig) {
          lastPairedSig = nextPairedSig;
          pairedDevices = nextPaired;
        }
        return true;
      } else {
        if (authenticated) authenticated = false;
        if (lastUserSig !== '') {
          lastUserSig = '';
          currentUser = null;
        }
        if (lastDevicesSig !== '') {
          lastDevicesSig = '';
          devices = [];
        }
        if (lastPairedSig !== '') {
          lastPairedSig = '';
          pairedDevices = [];
        }
        return false;
      }
    } catch {
      if (tok === sessionToken.trim()) hubOnline = false;
      return false;
    }
  }

  async function onAuthenticated(token) {
    sessionToken = token;
    localStorage.setItem('pluxa_session', token);
    await refreshStatus(token);
    navigate('/console');
  }

  async function onSignOut() {
    const token = sessionToken;
    sessionToken = '';
    authenticated = false;
    lastUserSig = '';
    lastDevicesSig = '';
    lastPairedSig = '';
    currentUser = null;
    devices = [];
    pairedDevices = [];
    localStorage.removeItem('pluxa_session');
    window.history.replaceState({}, '', '/login');
    route = '/login';
    if (token) {
      try {
        await fetch('/api/auth/logout', {
          method: 'POST',
          headers: { Authorization: `Bearer ${token}` }
        });
      } catch {}
    }
  }

  let ConsoleComp = $state(null);
  let DocsComp = $state(null);

  $effect(() => {
    if (route === '/console' && authenticated && !ConsoleComp) {
      loadConsole().then(({ default: Comp }) => {
        ConsoleComp = Comp;
      });
    } else if (route === '/docs' && !DocsComp) {
      loadDocs().then(({ default: Comp }) => {
        DocsComp = Comp;
      });
    }
  });

  onMount(() => {
    const savedTheme = localStorage.getItem('pluxa_theme') || 'dark';
    applyTheme(savedTheme);

    const onPop = () => {
      route = window.location.pathname || '/';
    };
    window.addEventListener('popstate', onPop);

    const savedTok = localStorage.getItem('pluxa_session') || '';
    if (savedTok) sessionToken = savedTok;

    refreshStatus(savedTok).then(ok => {
      if (!ok && route === '/console') {
        navigate('/login');
      } else if (ok && (route === '/login' || route === '/signup' || route === '/forgot')) {
        navigate('/console');
      }
    });

    const timer = setInterval(() => refreshStatus(), 3500);
    return () => {
      clearInterval(timer);
      window.removeEventListener('popstate', onPop);
    };
  });
</script>

{#if route === '/console' && authenticated}
  {#if ConsoleComp}
    <ConsoleComp
      {theme}
      {toggleTheme}
      {sessionToken}
      {currentUser}
      {mcpEndpoint}
      {routerUrl}
      {researchUrl}
      {devices}
      {pairedDevices}
      {refreshStatus}
      {onSignOut}
      {navigate}
    />
  {:else}
    <div style="min-height:100vh;display:grid;place-items:center;color:var(--text-muted);font-size:13.5px">Loading console…</div>
  {/if}
{:else if route === '/login' || route === '/signup' || route === '/forgot' || (route === '/console' && !authenticated)}
  <Auth
    initialMode={route === '/signup' ? 'register' : route === '/forgot' ? 'forgot' : 'login'}
    {theme}
    {toggleTheme}
    {openSignup}
    {navigate}
    {onAuthenticated}
  />
{:else if route === '/docs'}
  {#if DocsComp}
    <DocsComp {theme} {toggleTheme} {authenticated} />
  {:else}
    <div style="min-height:100vh;display:grid;place-items:center;color:var(--text-muted);font-size:13.5px">Loading docs…</div>
  {/if}
{:else}
  <Home
    {theme}
    {toggleTheme}
    {authenticated}
    {openSignup}
    {hubOnline}
    {currentUser}
    {onSignOut}
    {navigate}
  />
{/if}

<Notifications />
