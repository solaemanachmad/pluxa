<script>
  import PluxaLogo from './PluxaLogo.svelte';

  let {
    initialMode = 'login',
    theme,
    toggleTheme,
    openSignup,
    navigate,
    onAuthenticated
  } = $props();

  let mode = $state('login'); // 'login' | 'register' | 'verify' | 'forgot' | 'reset'
  let email = $state('');
  let password = $state('');
  let emailOtp = $state('');
  let totpCode = $state('');
  let totpRequired = $state(false);
  let error = $state('');
  let notice = $state('');
  let loading = $state(false);

  $effect(() => {
    mode = initialMode;
    error = '';
    notice = '';
    totpRequired = false;
  });

  function switchMode(next) {
    mode = next;
    error = '';
    notice = '';
    if (next === 'login') navigate('/login');
    else if (next === 'register') navigate('/signup');
    else if (next === 'forgot') navigate('/forgot');
  }

  async function submitForm(e) {
    e.preventDefault();
    error = '';
    notice = '';

    if (mode === 'verify') {
      loading = true;
      try {
        const r = await fetch('/api/auth/verify', {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ email: email.trim(), otp: emailOtp.trim() })
        });
        const j = await r.json();
        if (r.ok && j.ok && j.token) {
          await onAuthenticated(j.token);
        } else {
          error = j.error || 'Invalid or expired code.';
        }
      } catch (err) {
        error = `Network error: ${err.message}`;
      } finally {
        loading = false;
      }
      return;
    }

    if (mode === 'forgot') {
      loading = true;
      try {
        const r = await fetch('/api/auth/forgot', {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ email: email.trim() })
        });
        const j = await r.json();
        if (r.ok && j.ok) {
          notice = j.message || 'Check your inbox for the 6-digit code.';
          mode = 'reset';
        } else {
          error = j.error || 'Could not send reset code.';
        }
      } catch (err) {
        error = `Network error: ${err.message}`;
      } finally {
        loading = false;
      }
      return;
    }

    if (mode === 'reset') {
      loading = true;
      try {
        const r = await fetch('/api/auth/reset', {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ email: email.trim(), otp: emailOtp.trim(), password })
        });
        const j = await r.json();
        if (r.ok && j.ok) {
          notice = j.message || 'Password updated. You can now sign in.';
          emailOtp = '';
          password = '';
          mode = 'login';
          navigate('/login');
        } else {
          error = j.error || 'Password reset failed.';
        }
      } catch (err) {
        error = `Network error: ${err.message}`;
      } finally {
        loading = false;
      }
      return;
    }

    loading = true;
    const url = mode === 'register' ? '/api/auth/register' : '/api/auth/login';
    try {
      const r = await fetch(url, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ email: email.trim(), password, code: totpCode.trim() })
      });
      const j = await r.json();
      if (j.verify_required) {
        mode = 'verify';
        notice = j.message || j.error || 'Enter the 6-digit verification code sent to your email.';
      } else if (j.totp_required && !j.ok) {
        totpRequired = true;
        error = j.error || 'Enter the 6-digit code from your authenticator app.';
      } else if (r.ok && j.ok && j.token) {
        await onAuthenticated(j.token);
      } else {
        error = j.error || 'Authentication failed.';
      }
    } catch (err) {
      error = `Network error: ${err.message}`;
    } finally {
      loading = false;
    }
  }
</script>

<div class="auth-page">
  <div class="auth-topbar">
    <button class="brand" onclick={() => navigate('/')}>
      <PluxaLogo size={22} />
      <span>pluxa</span>
    </button>

    <button class="icon-btn" onclick={toggleTheme} title="Toggle Theme" aria-label="Toggle Theme">
      {#if theme === 'dark'}
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.93 4.93l1.41 1.41m11.32 11.32l1.41 1.41M2 12h2m16 0h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
      {:else}
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>
      {/if}
    </button>
  </div>

  <div class="auth-center">
    <div class="auth-box">
      {#if mode === 'register' && !openSignup}
        <h1>Private Workspace</h1>
        <p class="sub">New registrations are currently locked by the workspace administrator.</p>
        <button class="btn btn-primary" style="width:100%;padding:10px" onclick={() => switchMode('login')}>
          Sign In Instead →
        </button>
      {:else}
        <h1>
          {#if mode === 'register'}Create your account
          {:else if mode === 'verify'}Check your email
          {:else if mode === 'forgot'}Reset your password
          {:else if mode === 'reset'}Choose a new password
          {:else}Sign in to Pluxa{/if}
        </h1>
        <p class="sub">
          {#if mode === 'register'}Enter your email and password to set up your workspace.
          {:else if mode === 'verify'}We sent a 6-digit code to <strong>{email}</strong>.
          {:else if mode === 'forgot'}Enter your email address and we will send a 6-digit reset code.
          {:else if mode === 'reset'}Enter the code from your email along with your new password.
          {:else}Access your connected machines, pairing queue, and console.{/if}
        </p>

        <form onsubmit={submitForm}>
          <div class="field">
            <label class="field-label" for="a-email">Email</label>
            <input
              id="a-email"
              class="input"
              type="email"
              required
              bind:value={email}
              placeholder="you@example.com"
              autocomplete="email"
            />
          </div>

          {#if mode === 'verify' || mode === 'reset'}
            <div class="field">
              <label class="field-label" for="a-otp">6-Digit Code</label>
              <input
                id="a-otp"
                class="input mono"
                type="text"
                inputmode="numeric"
                maxlength="6"
                required
                bind:value={emailOtp}
                placeholder="000000"
                autocomplete="one-time-code"
              />
            </div>
          {/if}

          {#if mode === 'login' || mode === 'register' || mode === 'reset'}
            <div class="field">
              <label class="field-label" for="a-pass">
                {mode === 'reset' ? 'New Password' : 'Password'}
              </label>
              <input
                id="a-pass"
                class="input"
                type="password"
                required
                bind:value={password}
                placeholder={mode === 'login' ? '••••••••' : 'Minimum 8 characters'}
                autocomplete={mode === 'login' ? 'current-password' : 'new-password'}
              />
            </div>
          {/if}

          {#if totpRequired && mode === 'login'}
            <div class="field">
              <label class="field-label" for="a-totp">2FA Authenticator Code</label>
              <input
                id="a-totp"
                class="input mono"
                type="text"
                inputmode="numeric"
                maxlength="6"
                required
                bind:value={totpCode}
                placeholder="123456"
                autocomplete="one-time-code"
              />
            </div>
          {/if}

          {#if notice}
            <p style="color:var(--emerald);font-size:12.5px;margin:0 0 12px">{notice}</p>
          {/if}
          {#if error}
            <p style="color:var(--red);font-size:12.5px;margin:0 0 12px">{error}</p>
          {/if}

          <button class="btn btn-primary" type="submit" style="width:100%;padding:10px" disabled={loading}>
            {#if loading}Please wait…
            {:else if mode === 'register'}Create Account
            {:else if mode === 'verify'}Verify &amp; Continue
            {:else if mode === 'forgot'}Send Reset Code
            {:else if mode === 'reset'}Update Password
            {:else}Continue{/if}
          </button>
        </form>

        <div class="auth-footer-links">
          {#if mode === 'login'}
            <button class="link-btn" onclick={() => switchMode('forgot')}>Forgot password?</button>
            {#if openSignup}
              <button class="link-btn" onclick={() => switchMode('register')}>Create account →</button>
            {/if}
          {:else}
            <button class="link-btn" onclick={() => switchMode('login')}>← Back to Sign In</button>
          {/if}
        </div>
      {/if}
    </div>
  </div>
</div>
