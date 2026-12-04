<script>
  import { onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import { BACKEND_URL } from './api/config.js';
  import { sshConnectionName, sshTargetKey, uniqueSshServers } from './sshIdentity.js';
  import { motionDuration } from './motion.js';

  export let onClose = () => {};
  /** @type {(session: { session_id: string }) => void} */
  export let onConnected = () => {};
  /** @type {(session: { session_id: string, host: string, port: number }) => void} */
  export let onSessionSelected = () => {};

  let host = '';
  let port = '22';  
  let username = '';
  let password = '';
  let passphrase = '';
  let keyInput = '';
  let selectedKeyFile = null;
  let selectedKeyPath = '';
  let keyFileInput;
  let authMode = 'password';
  let search = '';
  let activeSessions = [];
  let savedConnections = [];
  let keys = [];
  let sessionsError = '';
  let connectionsError = '';
  let keysError = '';
  let requestError = '';
  let requestMessage = '';
  let pendingHostKey = null;
  let pendingAttempt = null;
  let working = false;
  let removingSessionId = '';
  let deletingConnectionId = '';

  $: visibleSessions = uniqueSshServers(activeSessions);
  $: visibleSavedConnections = uniqueSshServers(savedConnections);
  $: filtered = visibleSessions.filter((session) =>
    `${session.username}@${session.host}:${session.port}`.toLowerCase().includes(search.toLowerCase())
  );

  function selectSession(session) {
    onSessionSelected(session);
    onClose();
  }

  function startNew() {
    host = '';
    port = '22';
    username = '';
    password = '';
    passphrase = '';
    authMode = 'password';
    keyInput = '';
    selectedKeyFile = null;
    selectedKeyPath = '';
    requestError = '';
    requestMessage = '';
    pendingHostKey = null;
    pendingAttempt = null;
  }

  function errorMessage(error) {
    return error instanceof Error ? error.message : 'Unexpected backend error.';
  }

  class BackendRequestError extends Error {
    constructor(message, status, data) {
      super(message);
      this.name = 'BackendRequestError';
      this.status = status;
      this.data = data;
    }
  }

  async function backendRequest(path, options = {}) {
    let response;
    try {
      response = await fetch(`${BACKEND_URL}${path}`, options);
    } catch (error) {
      throw new Error(`Could not reach backend at ${BACKEND_URL}: ${errorMessage(error)}`);
    }

    const data = await response.json().catch(() => null);
    if (!response.ok) {
      const detail = typeof data?.detail === 'string'
        ? data.detail
        : Array.isArray(data?.detail)
          ? data.detail.map((item) => item.msg).join('; ')
          : `Backend returned HTTP ${response.status}.`;
      throw new BackendRequestError(detail, response.status, data);
    }
    return data;
  }

  async function loadSessions() {
    sessionsError = '';
    try {
      const sessions = await backendRequest('/api/ssh/sessions');
      if (!Array.isArray(sessions) || sessions.some((session) => typeof session?.session_id !== 'string')) {
        throw new Error('Backend returned an invalid SSH session list.');
      }
      activeSessions = sessions;
    } catch (error) {
      sessionsError = errorMessage(error);
    }
  }

  async function loadConnections() {
    connectionsError = '';
    try {
      const connections = await backendRequest('/api/connections');
      if (!Array.isArray(connections) || connections.some((connection) => typeof connection?.id !== 'string')) {
        throw new Error('Backend returned an invalid saved connection list.');
      }
      savedConnections = connections;
    } catch (error) {
      connectionsError = errorMessage(error);
    }
  }

  async function closeSession(session) {
    if (removingSessionId) return;
    removingSessionId = session.session_id;
    sessionsError = '';
    try {
      await backendRequest(`/api/ssh/sessions/${encodeURIComponent(session.session_id)}`, {
        method: 'DELETE'
      });
      activeSessions = activeSessions.filter((item) => item.session_id !== session.session_id);
    } catch (error) {
      sessionsError = `Could not close SSH session: ${errorMessage(error)}`;
    } finally {
      removingSessionId = '';
    }
  }

  async function deleteSavedConnection(connection) {
    if (deletingConnectionId) return;
    deletingConnectionId = connection.id;
    connectionsError = '';
    try {
      await backendRequest(`/api/connections/${encodeURIComponent(connection.id)}`, {
        method: 'DELETE'
      });
      savedConnections = savedConnections.filter((item) => item.id !== connection.id);
    } catch (error) {
      connectionsError = `Could not delete saved server: ${errorMessage(error)}`;
    } finally {
      deletingConnectionId = '';
    }
  }

  function savedKeyOption(key) {
    return `${key.name} · ${key.fingerprint}`;
  }

  async function loadKeys() {
    keysError = '';
    try {
      const savedKeys = await backendRequest('/api/keys');
      if (!Array.isArray(savedKeys) || savedKeys.some((key) => typeof key?.id !== 'string')) {
        throw new Error('Backend returned an invalid SSH key list.');
      }
      keys = savedKeys;
    } catch (error) {
      keysError = errorMessage(error);
    }
  }

  async function connectionPayload() {
    const numericPort = Number(port);
    if (!host.trim() || !username.trim()) {
      throw new Error('Host and username are required.');
    }
    if (!Number.isInteger(numericPort) || numericPort < 1 || numericPort > 65535) {
      throw new Error('Port must be a number between 1 and 65535.');
    }

    const payload = { host: host.trim(), port: numericPort, username: username.trim() };
    if (authMode === 'password') {
      if (!password) throw new Error('Password is required.');
      payload.password = password;
    } else if (selectedKeyFile && selectedKeyPath) {
      payload.key_path = selectedKeyPath;
      if (passphrase) payload.passphrase = passphrase;
    } else if (selectedKeyFile) {
      const privateKey = await selectedKeyFile.text();
      const keyName = `${selectedKeyFile.name.replace(/\.[^.]+$/, '').slice(0, 40) || 'ssh-key'}-${Date.now()}`;
      let key;
      try {
        key = await backendRequest('/api/keys', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            name: keyName,
            private_key: privateKey,
            ...(passphrase ? { passphrase } : {})
          })
        });
      } catch (error) {
        if (error instanceof BackendRequestError && error.status === 409) {
          await loadKeys();
          selectedKeyFile = null;
          keyInput = '';
          throw new Error(`${errorMessage(error)} Select the existing key from the key store.`);
        }
        throw error;
      }
      if (typeof key?.id !== 'string') {
        throw new Error('Backend imported the SSH key but returned no key ID.');
      }
      keys = [...keys, key];
      selectedKeyFile = null;
      keyInput = savedKeyOption(key);
      passphrase = '';
      payload.key_id = key.id;
    } else {
      const savedKey = keys.find((key) => savedKeyOption(key) === keyInput.trim());
      if (savedKey) {
        if (passphrase) {
          throw new Error('A passphrase can only be used with a private key file path or a selected key file.');
        }
        payload.key_id = savedKey.id;
      } else {
        if (!keyInput.trim()) throw new Error('Select a saved SSH key or enter a key file path.');
        payload.key_path = keyInput.trim();
        if (passphrase) payload.passphrase = passphrase;
      }
    }
    return payload;
  }

  async function saveConnectionProfile(payload, existingConnections) {
    const profile = {
      name: sshConnectionName(payload, existingConnections),
      host: payload.host,
      port: payload.port,
      username: payload.username
    };
    if (typeof payload.password === 'string') {
      profile.auth = 'password';
      profile.password = payload.password;
    } else if (typeof payload.key_id === 'string') {
      profile.auth = 'key_id';
      profile.key_id = payload.key_id;
    } else if (typeof payload.key_path === 'string') {
      profile.auth = 'key_path';
      profile.key_path = payload.key_path;
      if (typeof payload.passphrase === 'string') profile.passphrase = payload.passphrase;
    } else {
      throw new Error('Cannot save a server profile without valid SSH credentials.');
    }

    const saved = await backendRequest('/api/connections', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(profile)
    });
    if (
      typeof saved?.id !== 'string' ||
      typeof saved.name !== 'string' ||
      typeof saved.host !== 'string' ||
      !Number.isInteger(saved.port) ||
      typeof saved.username !== 'string'
    ) {
      throw new Error('Backend saved the server but returned invalid connection details.');
    }
    return saved;
  }

  function handleKeyFileChange(event) {
    const file = event.currentTarget.files?.[0] || null;
    if (file && file.size > 64 * 1024) {
      selectedKeyFile = null;
      event.currentTarget.value = '';
      requestError = 'SSH key files must be 64 KB or smaller.';
      return;
    }
    selectedKeyFile = file;
    const filePath = file ? Reflect.get(file, 'path') : '';
    selectedKeyPath = typeof filePath === 'string' && /^(?:[A-Za-z]:[\\/]|\\\\|\/)/.test(filePath)
      ? filePath
      : '';
    keyInput = selectedKeyPath || file?.name || '';
    requestError = '';
  }

  function handleKeyInput() {
    selectedKeyFile = null;
    selectedKeyPath = '';
    if (keyFileInput) keyFileInput.value = '';
  }

  async function openSession(payload) {
    const session = await backendRequest('/api/ssh/connect', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload)
    });
    if (typeof session?.session_id !== 'string') {
      throw new Error('Backend connected but returned no SSH session ID.');
    }
    return session;
  }

  async function connectWithHostKey(requestFn, attempt) {
    try {
      return await requestFn();
    } catch (error) {
      if (showHostKeyPrompt(error, attempt)) return null;
      throw error;
    }
  }

  async function performConnectionAttempt(attempt) {
    const requestFn = () => attempt.connectionId
      ? backendRequest(`/api/connections/${encodeURIComponent(attempt.connectionId)}/connect`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(attempt.credentials || {})
        })
      : openSession(attempt.payload);
    const session = await connectWithHostKey(requestFn, attempt);
    if (!session) return;
    if (attempt.action === 'test') {
      try {
        await backendRequest(`/api/ssh/sessions/${encodeURIComponent(session.session_id)}`, {
          method: 'DELETE'
        });
      } catch (error) {
        await loadSessions();
        throw new Error(
          `Connected, but could not close test session ${session.session_id}: ${errorMessage(error)}`
        );
      }
      requestMessage = 'SSH connection succeeded and the test session was closed.';
      await loadSessions();
      return;
    }

    await loadSessions();
    onConnected(session);
    onClose();
  }

  function showHostKeyPrompt(error, attempt) {
    const data = error instanceof BackendRequestError ? error.data : null;
    const key = data?.host_key;
    const expectedHost = attempt?.payload?.host || attempt?.connection?.host;
    const expectedPort = attempt?.payload?.port || attempt?.connection?.port;
    const kind = data?.error === 'ssh_host_key_unknown'
      ? 'unknown'
      : data?.error === 'ssh_host_key_mismatch'
        ? 'mismatch'
        : '';
    if (
      !(error instanceof BackendRequestError) ||
      error.status !== 409 ||
      !kind ||
      !attempt ||
      !key ||
      typeof key.host !== 'string' ||
      typeof expectedHost !== 'string' ||
      key.host.toLowerCase() !== expectedHost.toLowerCase() ||
      key.port !== expectedPort ||
      typeof key.fingerprint !== 'string' ||
      !/^SHA256:[A-Za-z0-9+/]{43}$/.test(key.fingerprint) ||
      (kind === 'mismatch' &&
        (typeof key.expected_fingerprint !== 'string' ||
          !/^SHA256:[A-Za-z0-9+/]{43}$/.test(key.expected_fingerprint)))
    ) {
      return false;
    }

    pendingHostKey = {
      kind,
      host: key.host,
      port: key.port,
      fingerprint: key.fingerprint,
      expectedFingerprint: key.expected_fingerprint || '',
      keyType: typeof key.key_type === 'string' ? key.key_type : ''
    };
    pendingAttempt = attempt;
    requestError = '';
    requestMessage = '';
    return true;
  }

  async function runConnection(action, connection = null, credentials = {}) {
    working = true;
    requestError = '';
    requestMessage = '';
    pendingHostKey = null;
    pendingAttempt = null;
    let attempt = null;
    let createdConnection = null;
    try {
      if (action === 'connect' && !connection) {
        const [sessions, connections] = await Promise.all([
          backendRequest('/api/ssh/sessions'),
          backendRequest('/api/connections')
        ]);
        if (
          !Array.isArray(sessions) ||
          sessions.some(
            (session) =>
              typeof session?.session_id !== 'string' ||
              typeof session.host !== 'string' ||
              !Number.isInteger(session.port)
          ) ||
          !Array.isArray(connections) ||
          connections.some(
            (saved) =>
              typeof saved?.id !== 'string' ||
              typeof saved.name !== 'string' ||
              typeof saved.host !== 'string' ||
              !Number.isInteger(saved.port)
          )
        ) {
          throw new Error('Backend returned an invalid server list.');
        }
        activeSessions = sessions;
        savedConnections = connections;
        const target = { host, port: Number(port), username };
        const targetKey = sshTargetKey(target);
        if (targetKey && [...sessions, ...connections].some((item) => sshTargetKey(item) === targetKey)) {
          throw new Error(
            'This server already exists for that username. Select it from the server list instead of adding it again.'
          );
        }
        const payload = await connectionPayload();
        createdConnection = await saveConnectionProfile(payload, connections);
        savedConnections = [...connections, createdConnection];
        attempt = {
          action,
          connectionId: createdConnection.id,
          connection: createdConnection
        };
      } else {
        attempt = connection
          ? { action, connectionId: connection.id, connection, credentials }
          : { action, payload: await connectionPayload() };
      }
      await performConnectionAttempt(attempt);
    } catch (error) {
      if (error instanceof BackendRequestError && error.data?.error === 'ssh_host_key_revoked') {
        requestError = `The SSH host key was revoked by OpenSSH. Check the server's trusted keys. ${errorMessage(error)}`;
      } else {
        requestError = createdConnection
          ? `Saved ${createdConnection.name}, but could not connect: ${errorMessage(error)}`
          : errorMessage(error);
      }
    } finally {
      working = false;
    }
  }

  async function acceptHostKey(replace = false) {
    if (working || !pendingHostKey || !pendingAttempt) return;
    const hostKey = pendingHostKey;
    const attempt = pendingAttempt;
    if (hostKey.kind === 'mismatch' && !replace) return;
    if (replace && !window.confirm('Replace the saved SSH host key? Verify the new fingerprint before continuing.')) {
      return;
    }
    working = true;
    requestError = '';
    requestMessage = '';
    try {
      await backendRequest('/api/ssh/known-hosts', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          host: hostKey.host,
          port: hostKey.port,
          fingerprint: hostKey.fingerprint,
          key_type: hostKey.keyType || null,
          ...(replace ? { replace: true } : {})
        })
      });
      pendingHostKey = null;
      pendingAttempt = null;
      await performConnectionAttempt(attempt);
    } catch (error) {
      if (!showHostKeyPrompt(error, attempt)) {
        pendingHostKey = null;
        pendingAttempt = null;
        requestError = errorMessage(error);
      }
    } finally {
      working = false;
    }
  }

  async function connectSavedConnection(connection) {
    if (working) return;
    const credentials = {};
    if (connection.auth === 'password' && !connection.has_password) {
      const password = window.prompt(`Password for ${connection.name}`);
      if (password === null) return;
      credentials.password = password;
    } else if (connection.auth === 'key_path' && !connection.has_passphrase) {
      const passphrase = window.prompt(`Passphrase for ${connection.name} (leave empty if none)`);
      if (passphrase === null) return;
      if (passphrase) credentials.passphrase = passphrase;
    }
    await runConnection('connect', connection, credentials);
  }

  function rejectHostKey() {
    pendingHostKey = null;
    pendingAttempt = null;
    requestMessage = 'Host key was not accepted. No connection was made.';
  }

  async function connect() {
    await runConnection('connect');
  }

  async function testConnection() {
    await runConnection('test');
  }

  onMount(() => {
    void loadSessions();
    void loadConnections();
    void loadKeys();
  });
</script>

<div class="screen" transition:fade={{ duration: motionDuration(150) }}>
  <!-- левая панель -->

  <section class="panel saved">
    <header class="saved__head">
      <span class="saved__title">ACTIVE SSH SESSIONS</span>
      <button type="button" class="saved__add" on:click={startNew}>+ Add</button>
    </header>

    <input
      class="search"
      type="text"
      placeholder="Active sessions"
      bind:value={search}
    />

    {#if sessionsError}
      <div class="sessions-error" role="alert">{sessionsError}</div>
    {/if}

    <ul class="saved__list">
      {#each filtered as session (session.session_id)}
        <li class="srv-row">
          <button
            type="button"
            class="srv"
            on:click={() => selectSession(session)}
          >
            <span class="dot" data-status="online" aria-hidden="true"></span>
            <span class="srv__body">
              <span class="srv__name">{session.username}@{session.host}</span>
              <span class="srv__sub">Port {session.port}</span>
            </span>
          </button>
          <button
            type="button"
            class="srv__remove"
            aria-label="Close SSH session for {session.username}@{session.host}"
            title="Close SSH session"
            disabled={working || removingSessionId === session.session_id}
            on:click={() => closeSession(session)}
          >
            <svg viewBox="0 0 22 21" aria-hidden="true" focusable="false">
              <path d="m1.5 1.5 18.429 17.571m-17.345 0L19.929 1.5" />
            </svg>
          </button>
        </li>
      {/each}
    </ul>
    {#if !sessionsError && filtered.length === 0}
      <p class="sessions-empty">No active SSH sessions.</p>
    {/if}

    <header class="saved__head saved__head--connections">
      <span class="saved__title">SAVED SERVERS</span>
    </header>
    {#if connectionsError}
      <div class="sessions-error" role="alert">{connectionsError}</div>
    {:else if savedConnections.length === 0}
      <p class="sessions-empty">No saved servers.</p>
    {:else}
      <ul class="saved__list">
        {#each visibleSavedConnections as connection (connection.id)}
          <li class="srv-row">
            <button
              type="button"
              class="srv"
              on:click={() => connectSavedConnection(connection)}
              disabled={working}
            >
              <span class="dot" data-status="online" aria-hidden="true"></span>
              <span class="srv__body">
                <span class="srv__name">{connection.name}</span>
                <span class="srv__sub">{connection.username}@{connection.host}:{connection.port}</span>
              </span>
            </button>
            <button
              type="button"
              class="srv__remove"
              aria-label="Delete saved server {connection.name}"
              title="Delete saved server"
              disabled={working || deletingConnectionId === connection.id}
              on:click={() => deleteSavedConnection(connection)}
            >
              <svg viewBox="0 0 22 21" aria-hidden="true" focusable="false">
                <path d="m1.5 1.5 18.429 17.571m-17.345 0L19.929 1.5" />
              </svg>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

   <!-- правая панель -->
  <section class="panel form">
    <h2 class="form__title">New connection</h2>
    <p class="form__sub">
      Connect to add a protected server profile for future independent Terminal tabs. Test connection does not save it.
    </p>

    {#if pendingHostKey}
      <div class:host-key-prompt--mismatch={pendingHostKey.kind === 'mismatch'} class="host-key-prompt" role="alert">
        <strong>
          {pendingHostKey.kind === 'mismatch' ? 'SSH host key changed' : 'Unknown SSH host key'}
        </strong>
        <p>
          {#if pendingHostKey.kind === 'mismatch'}
            The server key has changed. This may indicate server impersonation or a reinstall.
            Verify the new fingerprint before replacing the saved key.
          {:else}
            Verify this fingerprint with the server administrator or another trusted source before
            accepting. Compare it with the output of
            <code>ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub</code>. Synex will remember it
            for this host and port.
          {/if}
        </p>
        <dl class="host-key-details">
          <div>
            <dt>Server</dt>
            <dd>{pendingHostKey.host}:{pendingHostKey.port}</dd>
          </div>
          {#if pendingHostKey.keyType}
            <div>
              <dt>Key type</dt>
              <dd>{pendingHostKey.keyType}</dd>
            </div>
          {/if}
          {#if pendingHostKey.expectedFingerprint}
            <div>
              <dt>Previously trusted fingerprint</dt>
              <dd><code>{pendingHostKey.expectedFingerprint}</code></dd>
            </div>
          {/if}
          <div>
            <dt>{pendingHostKey.kind === 'mismatch' ? 'New fingerprint' : 'Fingerprint'}</dt>
            <dd><code>{pendingHostKey.fingerprint}</code></dd>
          </div>
        </dl>
        <div class="host-key-actions">
          {#if pendingHostKey.kind === 'mismatch'}
            <button
              type="button"
              class="btn btn--primary"
              on:click={() => acceptHostKey(true)}
              disabled={working}
            >{working ? 'Replacing…' : 'Replace key'}</button>
          {:else}
            <button type="button" class="btn btn--primary" on:click={() => acceptHostKey()} disabled={working}>
              {working ? 'Connecting…' : 'Trust and connect'}
            </button>
          {/if}
          <button type="button" class="btn btn--ghost" on:click={rejectHostKey} disabled={working}>
            Cancel
          </button>
        </div>
      </div>
    {:else if requestError}
      <div class="banner" role="alert">

        <svg width="34" height="30" viewBox="0 0 65 57" fill="none" xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
        <path d="M10 0.5H54.8395C60.0862 0.5 64.3395 4.75329 64.3395 10V46.175C64.3395 51.4217 60.0862 55.675 54.8395 55.675H10C4.75329 55.675 0.5 51.4217 0.5 46.175V10C0.5 4.75329 4.75329 0.5 10 0.5Z" fill="#AA2E2E" fill-opacity="0.49" stroke="#AA2E2E"/>
        <path d="M28.8233 13.923L15.4258 36.7342C14.2512 38.7342 15.6933 41.2535 18.0126 41.2535H45.672C48.0285 41.2535 49.465 38.6613 48.2157 36.6632L33.9539 13.852C32.7595 11.9417 29.9643 11.9804 28.8233 13.923Z" fill="#AA2E2E" stroke-width="4" stroke-linecap="round" stroke="#AA2E2E"/>
        <use xlink:href="#stroke0_79_134" fill="white"/>
        <mask id="stroke1_79_134" fill="white">
        <use xlink:href="#stroke0_79_134"/>
        </mask>
        <path d="M34.3847 38.6203C34.3847 40.0746 33.0652 41.2535 31.4375 41.2535C29.8098 41.2535 28.4902 40.0746 28.4902 38.6203C28.4902 37.166 29.8098 35.9871 31.4375 35.9871C33.0652 35.9871 34.3847 37.166 34.3847 38.6203Z" stroke-width="2" stroke="#AA2E2E" mask="url(#stroke1_79_134)"/>
        <path d="M31.3296 22.8923V33.5674" stroke-width="4" stroke-linecap="round" stroke="white"/>
        <defs>
        <path id="stroke0_79_134" d="M34.3847 38.6203C34.3847 40.0746 33.0652 41.2535 31.4375 41.2535C29.8098 41.2535 28.4902 40.0746 28.4902 38.6203C28.4902 37.166 29.8098 35.9871 31.4375 35.9871C33.0652 35.9871 34.3847 37.166 34.3847 38.6203Z"/>
        </defs>
        </svg>

        <!-- Текст ошибки -->
        <span class="banner__text">{requestError}</span>
      </div>
    {/if}
    {#if requestMessage}
      <div class="success-message" role="status">{requestMessage}</div>
    {/if}

    <div class="row row--split">
      <label class="field">
        <span class="field__label">Host</span>
        <input class="input" type="text" bind:value={host} />
      </label>
      <label class="field field--port">
        <span class="field__label">Port</span>
        <input class="input" type="number" min="1" max="65535" bind:value={port} />
      </label>
    </div>

    <label class="field">
      <span class="field__label">Username</span>
      <input class="input" type="text" bind:value={username} />
    </label>

    <div class="field">
      <span class="field__label">Authentication</span>
      <div class="tabs">
        <button
          type="button"
          class="tab"
          class:tab--active={authMode === 'password'}
          on:click={() => (authMode = 'password')}
        >
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 30" width="14" height="21" fill="none">
        <path d="M2 13.104h16v13.923H2V13.104zM11.087 20.674c.123.231.405.335.63.202.454-.267.82-.637 1.06-1.073.306-.562.38-1.2.21-1.804-.17-.605-.575-1.14-1.145-1.513a3.39 3.39 0 0 0-1.981-.533 3.322 3.322 0 0 0-1.919.688c-.529.416-.877.98-.984 1.596a2.415 2.415 0 0 0 .396 1.78c.296.435.723.786 1.231 1.017.178.08.367-.058.367-.253a.77.77 0 0 0-.314-.293c-.312-.178-.494-.491-.696-.788-.242-.356-.321-1.018-.25-1.428.072-.41.417-.877.77-1.154.352-.277.925-.459 1.399-.477.474-.02 1.297.228 1.677.477.38.249.656.716.77 1.12.113.402-.053.946-.257 1.32-.188.344-.424.768-.793.971a.502.502 0 0 0-.171.145l.292 2.915a1.447 1.447 0 1 1-2.87-.088l.443-2.72" stroke="#ADB4BF"/>
        <path d="M2.969 12.445c0-14.983 14.482-13.614 13.474-1.765m0 0c-.035.41-.088.831-.161 1.265m.16-1.265C17.175.313 2.284-1.5 3.546 12.445m12.898-1.765c-.03.409-.082.83-.161 1.265m0 0c-.03.165-.064.331-.102.5" stroke="#ADB4BF" stroke-width="3" stroke-linecap="round"/>
        </svg>
        Password
        </button>
        <button
          type="button"
          class="tab"
          class:tab--active={authMode === 'key'}
          on:click={() => (authMode = 'key')}
        >
        <svg width="18" height="27" viewBox="0 0 28 28" fill="none" xmlns="http://www.w3.org/2000/svg">
        <path d="M9.93646 13.4143C10.0133 13.5926 10.2642 13.5649 10.3093 13.3761L10.5225 12.485C10.5527 12.3588 10.5359 12.2259 10.4805 12.1086C9.75372 10.5687 10.1389 9.77623 10.5693 8.03371C11.0161 6.22423 12.0991 4.63594 13.6204 3.55908C15.1417 2.48221 16.9996 1.98866 18.8547 2.16862C20.7099 2.34858 22.4383 3.19003 23.7242 4.53921C25.0102 5.8884 25.7677 7.65523 25.8584 9.51686C25.9492 11.3785 25.367 13.2106 24.2184 14.6785C23.0698 16.1463 21.4314 17.1518 19.6025 17.5114C17.8831 17.8494 15.6073 18.1673 13.9959 17.4364C13.8594 17.3745 13.6965 17.4701 13.6965 17.62C15.5514 18.6786 17.7253 19.0344 19.8209 18.6224C21.9166 18.2105 23.794 17.0583 25.1102 15.3763C26.4264 13.6943 27.0934 11.5949 26.9894 9.46174C26.8855 7.32854 26.0174 5.30397 24.5439 3.75797C23.0704 2.21197 21.0898 1.24777 18.9641 1.04156C16.8383 0.83535 14.7093 1.40089 12.9662 2.63485C11.223 3.86881 9.98198 5.68879 9.46994 7.76223C9.00336 9.65161 9.17044 11.6365 9.93646 13.4143ZM13.6965 17.62L11.9377 19.7544C11.7332 20.0026 11.4082 20.1175 11.0931 20.0529C10.5193 19.9353 9.99602 20.4078 10.0546 20.9906L10.0886 21.3283C10.1326 21.7655 9.73944 22.1198 9.3091 22.0306L9.26498 22.0215C8.88384 21.9425 8.52632 22.2335 8.52632 22.6228C8.52632 22.9619 8.25139 23.2368 7.91225 23.2368H7.50001C6.93319 23.2368 6.47369 23.6963 6.47369 24.2632V24.9302C6.47369 25.3793 6.29529 25.81 5.97772 26.1275L5.78948 26.3158C5.35139 26.7539 4.75721 27 4.13765 27H3.39474C2.07216 27 1 25.9278 1 24.6053M9.93646 13.4143L2.70667 20.5306C1.61484 21.6053 1 23.0733 1 24.6053M1 24.6053L9.46994 17.2838" stroke-width="2" stroke="#ADB4BF"/>
        <path d="M20.7762 6.47368C20.7762 7.19311 20.193 7.77631 19.4735 7.77631C18.7541 7.77631 18.1709 7.19311 18.1709 6.47368C18.1709 5.75426 18.7541 5.17105 19.4735 5.17105C20.193 5.17105 20.7762 5.75426 20.7762 6.47368Z" stroke-width="1.5" stroke="#ADB4BF"/>
        </svg>
          SSH Key
        </button>
      </div>
    </div>

    {#if authMode === 'password'}
      <label class="field">
        <span class="field__label">Password</span>
        <input class="input" type="password" bind:value={password} />
      </label>
    {:else}
      <label class="field">
        <span class="field__label">Passphrase (optional)</span>
        <input class="input" type="password" bind:value={passphrase} autocomplete="off" />
      </label>
      <label class="field">
        <span class="field__label">SSH Key</span>
        <div class="key-path-control">
          <input
            class="input"
            type="text"
            list="saved-ssh-keys"
            placeholder="Enter key path or select a saved key"
            bind:value={keyInput}
            on:input={handleKeyInput}
          />
          <datalist id="saved-ssh-keys">
            {#each keys as key (key.id)}
              <option value={savedKeyOption(key)}></option>
            {/each}
          </datalist>
          <button type="button" class="browse-key" on:click={() => keyFileInput?.click()}>
            Browse
          </button>
          <input
            class="file-input"
            type="file"
            bind:this={keyFileInput}
            aria-label="Choose SSH private key file"
            on:change={handleKeyFileChange}
          />
        </div>
        {#if selectedKeyFile}
          <span class="selected-key-file">Selected file: {selectedKeyPath || selectedKeyFile.name}</span>
        {/if}
      </label>
      {#if keysError}
        <div class="sessions-error" role="alert">{keysError}</div>
      {/if}
    {/if}

    <div class="actions">
      <button type="button" class="btn btn--primary" on:click={connect} disabled={working}>
        {working ? 'Connecting…' : 'Connect'}
      </button>
      <button type="button" class="btn btn--outline" on:click={testConnection} disabled={working}>
        Test connection
      </button>
      <button type="button" class="btn btn--ghost" on:click={onClose}>Cancel</button>
    </div>
  </section>
</div>

<style>
  .screen {
    display: flex;
    gap: var(--synex-space-6);
    align-items: flex-start;
  }

  .panel {
    background: var(--synex-bg-app);
    border: 1px solid var(--synex-border-subtle);
    border-radius: var(--synex-radius-md);
    padding: var(--synex-space-6);
  }

  /* левая панель */
  .saved { 
    width: 320px;
    flex: 0 0 auto;
    padding: var(--synex-space-4);
}

  .saved__head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: var(--synex-space-4);
  }

  .saved__head--connections {
    margin-top: var(--synex-space-6);
  }
  .saved__title {
    font-family: var(--font-host);
    font-weight: 700;
    font-size: var(--font-size-14);
    color: var(--synex-text-muted);
  }

  .saved__add { 
    padding: 2px var(--synex-space-3);
    border: 1px solid var(--synex-accent);
    border-radius: var(--synex-radius-lg);
    color: var(--synex-accent);
    font-size: var(--font-size-13);
    font-weight: 700; 
}
  .saved__add:hover {
    background: var(--synex-ring-off);
  }

  .search {
    font-family: var(--font-host);
    width: 100%;
    font-size: var(--font-size-14);
    font-weight: 500;
    height: var(--synex-space-10);
    margin-bottom: var(--synex-space-5);
    padding: var(--synex-space-3);
    border: none;
    border-radius: var(--synex-radius-md);
    background: #d9d9d9;    
    color: #11131a;
  }
  .search::placeholder { color: #5b6472; }

  .saved__list {
    list-style: none;
    margin: var(--synex-space-4) 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--synex-space-4);
  }

  .srv-row {
    position: relative;
  }

  .sessions-error,
  .sessions-empty {
    margin: var(--synex-space-3) 0;
    color: var(--synex-text-muted);
    font-size: var(--font-size-12);
  }

  .sessions-error {
    color: var(--synex-danger-fg);
  }

  .srv {
    width: 100%;
    height: 80px;
    display: flex;
    align-items: center;
    gap: var(--synex-space-3);
    padding: var(--synex-space-4);
    border: 1px solid var(--synex-border-subtle);
    border-radius: var(--synex-radius-md);
    background: transparent;
    text-align: left;
    color: var(--synex-text-primary);
    font-family: var(--font-host);
    padding-right: 52px;
  }
  .srv:hover { background: var(--synex-bg-hover); }

  .srv__remove {
    position: absolute;
    top: 50%;
    right: var(--synex-space-2);
    display: flex;
    width: 32px;
    height: 32px;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--synex-text-muted);
    transform: translateY(-50%);
    cursor: pointer;
  }

  .srv__remove:hover,
  .srv__remove:focus-visible {
    background: var(--synex-bg-hover);
    color: #aa2e2e;
  }

  .srv__remove:focus-visible {
    outline: 2px solid var(--synex-accent);
    outline-offset: 1px;
  }

  .srv__remove:disabled {
    cursor: wait;
    opacity: 0.6;
  }

  .srv__remove svg {
    width: 16px;
    height: 16px;
    overflow: visible;
  }

  .srv__remove path {
    fill: none;
    stroke: currentColor;
    stroke-linecap: round;
    stroke-width: 3;
  }

  .dot {
    flex: 0 0 auto;
    width: 8px; height: 8px;
    border-radius: 50%;
    background: var(--synex-offline);
  }
  .dot[data-status='online']   { background: var(--synex-ok); }

  .srv__body { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .srv__name { font-size: var(--font-size-16); font-weight: 400; justify-content: center; }
  .srv__sub  { font-family: var(--font-mono); font-size: var(--font-size-9); color: var(--synex-text-muted); }

  /* ---- правая панель ---- */
  .form { flex: 1 1 auto; max-width: 400px; padding: var(--synex-space-4) }
  .form__title { margin: 0; font-size: var(--font-size-13); font-weight: 600; color: var(--synex-text-primary); font-family: var(--font-host); }
  .form__sub   { margin: 0 0 var(--synex-space-4); font-size: var(--font-size-12); color: var(--synex-text-secondary); font-family: var(--font-host);}

  .banner {
    display: flex;
    align-items: flex-start;
    gap: var(--synex-space-3);
    padding: var(--synex-space-3) var(--synex-space-4);
    margin-bottom: var(--synex-space-4);
    border: 1px solid var(--synex-danger);
    border-radius: var(--synex-radius-sm);
    background: var(--synex-danger-bg);
    color: var(--synex-danger-fg);
  }

  .banner svg {
    flex: 0 0 auto;
  }

  .banner__text {
    min-width: 0;
    font-size: 12px;
    overflow-wrap: anywhere;
  }

  .host-key-prompt {
    min-width: 0;
    padding: var(--synex-space-3) var(--synex-space-4);
    margin-bottom: var(--synex-space-4);
    border: 1px solid var(--synex-warning);
    border-radius: var(--synex-radius-sm);
    background: var(--synex-bg-surface);
    color: var(--synex-text-primary);
  }

  .host-key-prompt > strong {
    color: var(--synex-warning);
  }

  .host-key-prompt--mismatch {
    border-color: var(--synex-danger);
    background: var(--synex-danger-bg);
  }

  .host-key-prompt--mismatch > strong {
    color: var(--synex-danger-fg);
  }

  .host-key-prompt p {
    margin: var(--synex-space-2) 0;
    color: var(--synex-text-secondary);
    font-size: var(--font-size-12);
  }

  .host-key-details {
    display: grid;
    gap: var(--synex-space-2);
    margin: var(--synex-space-3) 0;
    font-size: var(--font-size-12);
  }

  .host-key-details > div {
    min-width: 0;
  }

  .host-key-details dt {
    color: var(--synex-text-muted);
  }

  .host-key-details dd {
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
  }

  .host-key-details code {
    font-family: var(--font-mono);
    overflow-wrap: anywhere;
  }

  .host-key-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--synex-space-2);
  }

  .success-message {
    overflow-wrap: anywhere;
    margin-bottom: var(--synex-space-4);
    color: var(--synex-ok);
    font-size: var(--font-size-12);
  }

  .row { display: flex; flex-direction: column; gap: var(--synex-space-2); }
  .row--split { flex-direction: row; gap: var(--synex-space-4); }
  .row--split .field { flex: 1 1 auto; }
  .field--port { flex: 0 0 120px !important; }

  .field { display: flex; flex-direction: column; gap: 2px; margin-bottom: var(--synex-space-4); }
  .field__label { font-size: 10px; color: var(--synex-text-secondary); font-family: var(--font-host);}

  .input {
    width: 100%;
    padding: var(--synex-space-3);
    border: none;
    border-radius: var(--synex-radius-sm);
    background: #d9d9d9;      
    color: #11131a;
    font: inherit;
  }

  .tabs { display: flex; gap: var(--synex-space-3); }
  .key-path-control {
    display: flex;
    gap: var(--synex-space-2);
  }
  .key-path-control .input {
    min-width: 0;
  }
  .browse-key {
    flex: 0 0 auto;
    padding: 0 var(--synex-space-3);
    border: 1px solid var(--synex-border-default);
    border-radius: var(--synex-radius-sm);
    color: var(--synex-text-primary);
    font-family: var(--font-host);
  }
  .browse-key:hover {
    background: var(--synex-bg-hover);
  }
  .file-input {
    display: none;
  }
  .selected-key-file {
    color: var(--synex-text-secondary);
    font-size: var(--font-size-12);
    overflow-wrap: anywhere;
  }
  .tab {
    flex: 1 1 0;
    font-size: var(--font-size-13);
    display: flex;
    align-items: center;
    /* justify-content: center; */
    gap: var(--synex-space-5);
    padding: var(--synex-space-4);
    border: 1px solid var(--synex-border-strong);
    border-radius: var(--synex-radius-sm);
    background: var(--synex-bg-hover);
    color: var(--synex-text-primary);
    font-weight: 600;
    height: 50px;
  }
  .tab--active {
    background: var(--synex-bg-active);
    border-color: var(--synex-accent);
  }
  .tab--active svg path {
    stroke:#FF7B00;
  }

.actions {
  display: flex;
  gap: var(--synex-space-2);

}

.btn {
  display: flex;
  align-items: center;
  justify-content: center;
  padding: var(--synex-space-3) var(--synex-space-5);
  border-radius: var(--synex-radius-sm);
  font-weight: 600;
  font-size: var(--font-size-13);
  height: 40px;
  
}

.btn--primary {
  flex-grow: 1;
  background: var(--synex-accent);
  color: var(--synex-accent-on);
  font-family: var(--font-host);
}

.btn--primary:hover {
  background: var(--synex-accent-hover);
}

.btn--outline {
  flex-grow: 1.5;
  border: 1px solid var(--synex-border-default);
  color: var(--synex-text-primary);
  font-family: var(--font-host);
  background: rgba(80.66, 95.77, 119.51, 0.07);
}

.btn--outline:hover {
  background: var(--synex-bg-hover);
}

.btn--ghost {
  flex-grow: 1;
  color: var(--synex-text-primary);
  font-family: var(--font-host);
  border: 1px rgba(80.66, 95.77, 119.51, 0.15) solid;
}

.btn--ghost:hover {
  background: var(--synex-bg-hover);
}

</style>