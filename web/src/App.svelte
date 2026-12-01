<script>
  import { onMount } from 'svelte';
  import Home from './Home.svelte';
  import Auth from './Auth.svelte';
  import Console from './Console.svelte';

  let route = $state(window.location.pathname || '/');
  let theme = $state('dark');
  let authenticated = $state(false);
  let sessionToken = $state('');
  let currentUser = $state(null);
  let openSignup = $state(false);
  let hubOnline = $state(true);

  let mcpEndpoint = $state('https://pluxa.tech/mcp');
  let routerUrl = $state('https://router.pluxa.tech/v1');
  let researchUrl = $state('https://research.pluxa.tech');
  let devices = $state([]);
  let pairedDevices = $state([]);
  let pendingPairs = $state([]);

  function applyTheme(next) {
    theme = next;
    document.documentElement.setAttribute('data-theme', next);
    localStorage.setItem('pluxa_theme', next);
  }

  function toggleTheme() {
    applyTheme(theme === 'dark' ? 'light' : 'dark');
  }

  function navigate(path) {
    if (window.location.pathname !== path) {
      window.history.pushState({}, '', path);
    }
    route = path;
  }

  async function refreshStatus(tokOverride) {
    const tok = (tokOverride !== undefined ? tokOverride : sessionToken).trim();
    const headers = tok ? { Authorization: `Bearer ${tok}` } : {};
    try {
      const r = await fetch('/api/status', { cache: 'no-store', headers });
      const j = await r.json();
      if (!r.ok || !j.ok) throw new Error('Offline');
      hubOnline = true;
      if (j.mcp_endpoint) mcpEndpoint = j.mcp_endpoint;
      if (j.nine_router_url) routerUrl = j.nine_router_url;
      if (j.research_url) researchUrl = j.research_url;
      if (typeof j.open_signup === 'boolean') openSignup = j.open_signup;

      if (j.authenticated) {
        authenticated = true;
        currentUser = j.user || null;
        devices = j.online_devices || [];
        pairedDevices = j.paired_devices || [];
        pendingPairs = j.pending_pairs || [];
        return true;
      } else {
        authenticated = false;
        currentUser = null;
        devices = [];
        pairedDevices = [];
        pendingPairs = [];
        return false;
      }
    } catch {
      hubOnline = false;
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
    if (sessionToken) {
      try {
        await fetch('/api/auth/logout', {
          method: 'POST',
          headers: { Authorization: `Bearer ${sessionToken}` }
        });
      } catch {}
    }
    sessionToken = '';
    authenticated = false;
    currentUser = null;
    devices = [];
    pairedDevices = [];
    pendingPairs = [];
    localStorage.removeItem('pluxa_session');
    navigate('/login');
  }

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
  <Console
    {theme}
    {toggleTheme}
    {sessionToken}
    {currentUser}
    {mcpEndpoint}
    {routerUrl}
    {researchUrl}
    {devices}
    {pairedDevices}
    {pendingPairs}
    {refreshStatus}
    {onSignOut}
    {navigate}
  />
{:else if route === '/login' || route === '/signup' || route === '/forgot' || (route === '/console' && !authenticated)}
  <Auth
    initialMode={route === '/signup' ? 'register' : route === '/forgot' ? 'forgot' : 'login'}
    {theme}
    {toggleTheme}
    {openSignup}
    {navigate}
    {onAuthenticated}
  />
{:else}
  <Home
    {theme}
    {toggleTheme}
    {authenticated}
    {openSignup}
    {hubOnline}
    {mcpEndpoint}
    {navigate}
  />
{/if}
