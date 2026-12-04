<script>
  import { onMount } from 'svelte';
  import { BACKEND_URL } from '../api/config.js';
  import SshConnect from '../SshConnect.svelte';
  import { reconnectUnavailableServers } from '../sshRecovery.js';
  import { servers, serverUsernames } from '../stores.js';

  export let onConnected = () => {};
  export let onSessionSelected = () => {};
  export let showConnectForm = false;
  let savedConnections = [];
  let connectionsError = '';
  let reconnecting = false;

  $: displayServers = $servers.flatMap((server) => {
    const serverConnections = savedConnections.filter(
      (connection) =>
        `${connection.host.toLowerCase()}:${Number(connection.port || 22)}` ===
        String(server.id).toLowerCase()
    );
    const connectionUsernames = serverConnections
      .map((connection) => connection.username)
      .filter((username) => typeof username === 'string' && username.trim());
    const usernames = [...new Set([
      ...($serverUsernames[server.id] || []),
      ...connectionUsernames
    ])];
    if (usernames.length === 0) {
      return [{ ...server, displayId: server.id, displayName: '—' }];
    }
    return usernames.map((username) => {
      const connection = serverConnections.find((item) => item.username === username);
      return {
        ...server,
        displayId: `${server.id}:${username}`,
        displayName: connection?.name || `${username}@${server.name}`,
        host: connection ? `${connection.host}:${connection.port || 22}` : server.host
      };
    });
  });

  onMount(() => {
    void loadSavedConnections();
  });

  async function loadSavedConnections() {
    try {
      const response = await fetch(`${BACKEND_URL}/api/connections`);
      const data = await response.json().catch(() => null);
      if (!response.ok) {
        throw new Error(
          typeof data?.detail === 'string' ? data.detail : `Backend returned HTTP ${response.status}.`
        );
      }
      if (
        !Array.isArray(data) ||
        data.some(
          (connection) =>
            typeof connection?.id !== 'string' ||
            typeof connection?.name !== 'string' ||
            typeof connection?.host !== 'string'
        )
      ) {
        throw new Error('Backend returned an invalid saved connection list.');
      }
      savedConnections = data;
      connectionsError = '';
    } catch (error) {
      connectionsError = `Could not load saved server names: ${
        error instanceof Error ? error.message : 'Unexpected backend error.'
      }`;
    }
  }

  async function reconnectUnavailable() {
    reconnecting = true;
    try {
      await reconnectUnavailableServers();
    } finally {
      reconnecting = false;
    }
  }

  function meterWidth(value) {
    return typeof value === 'number' && Number.isFinite(value)
      ? Math.max(0, Math.min(100, value))
      : 0;
  }

  function meterLabel(value) {
    return typeof value === 'number' && Number.isFinite(value) ? `${Math.round(value)}%` : '—';
  }
</script>
<!-- Rename objects in coloumn NAME to server name -->
<div class="page-servers">
  {#if showConnectForm}
    <SshConnect
      onClose={() => (showConnectForm = false)}
      {onConnected}
      {onSessionSelected}
    />
  {:else}
    <section class="panel">
      <header class="panel-head">
        <span class="panel-title">ALL SERVERS</span>
        <div class="panel-actions">
          <button
            type="button"
            class="refresh-servers"
            on:click={reconnectUnavailable}
            disabled={reconnecting}
          >{reconnecting ? 'Reconnecting…' : 'Reconnect unavailable'}</button>
          <button type="button" class="add-server" on:click={() => (showConnectForm = true)}>
            Add new server
          </button>
        </div>
      </header>

      <div class="table">
        {#if connectionsError}
          <div class="connections-error" role="status">{connectionsError}</div>
        {/if}
        <div class="table-row table-row--head">
          <span class="cell cell-name">NAME</span>
          <span class="cell cell-host">HOST</span>
          <span class="cell cell-meter">CPU</span>
          <span class="cell cell-meter">RAM</span>
          <span class="cell cell-meter">DISK</span>
          <span class="cell cell-status">STATUS</span>
        </div>

        {#each displayServers as server (server.displayId)}
          <div class="table-row">
            <span class="cell cell-name">{server.displayName}</span>
            <span class="cell cell-host">{server.host}</span>
            <span class="cell cell-meter">
              <span class="bar">
                <span class="bar-fill" style="width: {meterWidth(server.cpu)}%"></span>
              </span>
              <span class="bar-value">{meterLabel(server.cpu)}</span>
            </span>
            <span class="cell cell-meter">
              <span class="bar">
                <span class="bar-fill" style="width: {meterWidth(server.ram)}%"></span>
              </span>
              <span class="bar-value">{meterLabel(server.ram)}</span>
            </span>
            <span class="cell cell-meter">
              <span class="bar">
                <span class="bar-fill" style="width: {meterWidth(server.disk)}%"></span>
              </span>
              <span class="bar-value">{meterLabel(server.disk)}</span>
            </span>
            <span class="cell cell-status">
              <span class="status-dot" data-status={server.status}></span>
              <span class="status-text" data-status={server.status}>{server.status}</span>
            </span>
          </div>
        {/each}
      </div>
    </section>
  {/if}
</div>

<style>
  .page-servers {
    font-family: var(--font-host);
  }

  .panel {
    padding: var(--synex-space-6);
    background: var(--synex-bg-surface);
    border: 1px solid var(--synex-border-subtle);
    border-radius: var(--synex-radius-md);
  }

  .panel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-bottom: var(--synex-space-4);
    border-bottom: 1px solid var(--synex-border-subtle);
  }

  .panel-actions {
    display: flex;
    align-items: center;
    gap: var(--synex-space-3);
  }

  .panel-title {
    font-size: var(--font-size-15);
    font-weight: 700;
    letter-spacing: 0.05em;
    color: var(--synex-text-muted);
  }

  .add-server {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--synex-space-2) var(--synex-space-5);
    border-radius: var(--synex-radius-lg);
    background: var(--synex-accent);
    color: var(--synex-text-primary);
    font-size: var(--font-size-14);
    font-family: var(--font-host);
    font-weight: 600;
    width: 150px;
    height: 30px;
  }

  .add-server:hover {
    background: var(--synex-accent-hover);
  }

  .refresh-servers {
    min-height: 30px;
    padding: var(--synex-space-2) var(--synex-space-4);
    border: 1px solid var(--synex-border-strong);
    border-radius: var(--synex-radius-lg);
    color: var(--synex-text-secondary);
    font-family: var(--font-host);
    font-size: var(--font-size-12);
    font-weight: 600;
    white-space: nowrap;
  }

  .refresh-servers:hover:not(:disabled) {
    border-color: var(--synex-accent);
    color: var(--synex-accent);
  }

  .refresh-servers:disabled {
    cursor: wait;
    opacity: .7;
  }

  .table {
    display: flex;
    flex-direction: column;
  }

  .connections-error {
    padding: var(--synex-space-3) 0;
    color: var(--synex-warning);
  }

  .table-row {
    display: grid;
    grid-template-columns: 1.1fr 1.3fr 1fr 1fr 1fr 1fr;
    align-items: center;
    gap: var(--synex-space-4);
    padding: var(--synex-space-3) 0;
    transition: background-color var(--synex-motion-fast) var(--synex-motion-ease);
  }

  .table-row:not(.table-row--head):hover {
    background: var(--synex-bg-hover);
  }

  .table-row--head {
    padding: var(--synex-space-4) 0 var(--synex-space-3);
    border-bottom: 1px solid var(--synex-border-subtle);
  }

  .table-row--head .cell {
    font-size: var(--font-size-14);
    font-family: var(--font-host);
    letter-spacing: 0.06em;
    font-weight: 700;
    color: var(--synex-text-muted);
  }

  .cell-name {
    font-size: var(--font-size-15);
    color: var(--synex-text-primary);
  }

  .cell-host {
    font-size: var(--font-size-13);
    color: var(--synex-text-secondary);
  }

  .cell-meter {
    display: flex;
    align-items: center;
    gap: var(--synex-space-2);
  }

  .bar {
    width: 72px;
    height: 4px;
    border-radius: var(--synex-radius-full);
    background: #d9d9d9;
    overflow: hidden;
  }

  .bar-fill {
    display: block;
    height: 100%;
    border-radius: var(--synex-radius-full);
    background: var(--synex-accent);
  }

  .bar-value {
    font-size: var(--font-size-12);
    color: var(--synex-accent);
  }

  .cell-status {
    display: flex;
    align-items: center;
    gap: var(--synex-space-2);
  }

  .status-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    transition: background-color var(--synex-motion-standard) var(--synex-motion-ease);
  }

  .status-text {
    font-size: var(--font-size-12);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    transition: color var(--synex-motion-standard) var(--synex-motion-ease);
  }

  .status-dot[data-status='online'] {
    background: var(--synex-ok);
  }

  .status-text[data-status='online'] {
    color: var(--synex-ok);
  }

  .status-dot[data-status='warning'] {
    background: var(--synex-warning);
  }

  .status-text[data-status='warning'] {
    color: var(--synex-warning);
  }

  .status-dot[data-status='critical'] {
    background: var(--synex-danger-fg);
  }

  .status-text[data-status='critical'] {
    color: var(--synex-danger-fg);
  }

  .status-dot[data-status='offline'] {
    background: var(--synex-offline);
  }

  .status-text[data-status='offline'] {
    color: var(--synex-offline);
  }

  @media (max-width: 700px) {
    .panel-head,
    .panel-actions {
      align-items: flex-start;
      flex-direction: column;
    }
  }
</style>