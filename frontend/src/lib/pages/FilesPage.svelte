<script>
  import { onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import { BACKEND_URL } from '../api/config.js';
  import { selectedServerId } from '../stores.js';
  import { uniqueSshServers } from '../sshIdentity.js';
  import { onEvent } from '../ws.js';
  import { motionDuration } from '../motion.js';

  export let onAddSession = () => {};

  let sessions = [];
  let sessionId = '';
  let sessionMenuOpen = false;
  let plusMenuOpen = false;
  let createFolderOpen = false;
  let newFolderName = '';
  let sessionLoading = true;
  let info = null;
  let listing = null;
  let treeListing = null;
  let currentPath = '';
  let query = '';
  let searchOpen = false;
  let searchResults = null;
  let searchLoading = false;
  let searchNotice = '';
  let selectedPath = '';
  let loading = false;
  let error = '';
  let sessionError = '';
  let sessionRequest = 0;
  let directoryRequest = 0;
  let uploadInput;
  let uploadProgress = null;
  let transfers = [];
  let operationBusy = false;
  let dragMode = '';
  let dragTargetPath = '';
  let draggedEntry = null;
  let moveProgress = null;
  let renamingPath = '';
  let renameValue = '';
  let moveProgressTimer = null;
  const transferExpiryTimers = new Map();
  const SFTP_DRAG_TYPE = 'text/plain';
  const SFTP_DRAG_MARKER = 'synex-sftp-entry';

  $: visibleSessions = uniqueSshServers(sessions);
  $: visibleEntries = searchResults
    ? searchResults.entries
    : (listing?.entries || []).filter((entry) =>
        !query.trim() || entry.name.toLowerCase().includes(query.trim().toLowerCase())
      );
  $: treeFolders = (treeListing?.entries || []).filter((entry) => entry.is_dir);
  $: pathParts = breadcrumbParts(currentPath);
  $: parentFolderPath = parentRemotePath(currentPath);
  $: sessionLabel = selectedSession()
    ? `${selectedSession().username}@${selectedSession().host}:${selectedSession().port}`
    : 'SSH session';
  $: visibleTransfers = transfers.filter((transfer) => transfer.session_id === sessionId).slice(0, 3);

  function isRecord(value) {
    return value !== null && typeof value === 'object' && !Array.isArray(value);
  }

  function errorMessage(requestError) {
    return requestError instanceof Error ? requestError.message : 'Unexpected backend error.';
  }

  async function request(path, options = {}) {
    let response;
    try {
      response = await fetch(`${BACKEND_URL}${path}`, options);
    } catch (requestError) {
      throw new Error(`Could not reach backend at ${BACKEND_URL}: ${errorMessage(requestError)}`);
    }

    const data = response.status === 204 ? null : await response.json().catch(() => null);
    if (!response.ok) {
      throw new Error(
        typeof data?.detail === 'string' ? data.detail : `Backend returned HTTP ${response.status}.`
      );
    }
    return data;
  }

  function isEntry(entry) {
    return (
      isRecord(entry) &&
      typeof entry.name === 'string' &&
      typeof entry.path === 'string' &&
      typeof entry.is_dir === 'boolean' &&
      (entry.size === null || entry.size === undefined || Number.isFinite(entry.size))
    );
  }

  function isListing(value) {
    return (
      isRecord(value) &&
      typeof value.path === 'string' &&
      (value.parent === null || typeof value.parent === 'string') &&
      typeof value.home === 'string' &&
      Array.isArray(value.entries) &&
      value.entries.every(isEntry)
    );
  }

  function selectedSession() {
    return sessions.find((session) => session.session_id === sessionId) || null;
  }

  function listUrl(id, path) {
    const queryParams = new URLSearchParams({ path });
    return `/api/sftp/sessions/${encodeURIComponent(id)}/list?${queryParams}`;
  }

  async function loadSessions() {
    sessionLoading = true;
    sessionError = '';
    try {
      const data = await request('/api/ssh/sessions');
      if (
        !Array.isArray(data) ||
        data.some((session) => !isRecord(session) || typeof session.session_id !== 'string')
      ) {
        throw new Error('Backend returned an invalid SSH session list.');
      }

      sessions = data;
      const currentExists = sessions.some((session) => session.session_id === sessionId);
      const preferred = sessions.find(
        (session) => `${session.host}:${session.port}` === $selectedServerId
      );
      const next = currentExists ? sessionId : preferred?.session_id || sessions[0]?.session_id || '';
      if (next !== sessionId) await selectSession(next);
      else if (!next) {
        info = null;
        listing = null;
        treeListing = null;
        currentPath = '';
      }
    } catch (requestError) {
      sessionError = errorMessage(requestError);
    } finally {
      sessionLoading = false;
    }
  }

  async function selectSession(nextSessionId) {
    sessionId = nextSessionId;
    sessionMenuOpen = false;
    plusMenuOpen = false;
    createFolderOpen = false;
    newFolderName = '';
    info = null;
    listing = null;
    treeListing = null;
    currentPath = '';
    selectedPath = '';
    searchResults = null;
    searchNotice = '';
    error = '';
    const version = ++sessionRequest;
    if (!nextSessionId) return;

    loading = true;
    try {
      const data = await request(`/api/sftp/sessions/${encodeURIComponent(nextSessionId)}/info`);
      if (!isRecord(data) || typeof data.home !== 'string') {
        throw new Error('Backend returned invalid server file information.');
      }
      if (version !== sessionRequest) return;
      info = data;
      const activeSession = sessions.find((session) => session.session_id === nextSessionId);
      await loadDirectory(nextSessionId, activeSession?.cwd || data.home);
    } catch (requestError) {
      if (version === sessionRequest) error = errorMessage(requestError);
    } finally {
      if (version === sessionRequest) loading = false;
    }
  }

  async function loadDirectory(id, path, highlight = '') {
    if (!id || !path) return;
    const version = ++directoryRequest;
    const currentSessionRequest = sessionRequest;
    loading = true;
    error = '';
    searchResults = null;
    searchNotice = '';
    selectedPath = highlight;

    try {
      const data = await request(listUrl(id, path));
      if (!isListing(data)) throw new Error('Backend returned an invalid directory listing.');

      if (version !== directoryRequest || currentSessionRequest !== sessionRequest) return;
      listing = data;
      treeListing = data;
      currentPath = data.path;
    } catch (requestError) {
      if (version === directoryRequest && currentSessionRequest === sessionRequest) {
        error = errorMessage(requestError);
      }
    } finally {
      if (version === directoryRequest && currentSessionRequest === sessionRequest) loading = false;
    }
  }

  async function runSearch() {
    const name = query.trim();
    if (!sessionId || !currentPath || !name || searchLoading) return;

    searchLoading = true;
    searchNotice = '';
    error = '';
    try {
      const params = new URLSearchParams({ path: currentPath, name });
      const data = await request(
        `/api/sftp/sessions/${encodeURIComponent(sessionId)}/search?${params}`
      );
      if (
        !isRecord(data) ||
        !Array.isArray(data.entries) ||
        data.entries.some(
          (entry) => !isRecord(entry) || typeof entry.name !== 'string' || typeof entry.path !== 'string'
        ) ||
        typeof data.truncated !== 'boolean' ||
        typeof data.timed_out !== 'boolean'
      ) {
        throw new Error('Backend returned invalid file search results.');
      }
      searchResults = data;
      searchNotice = data.truncated || data.timed_out
        ? 'Not all results are shown. Narrow the folder or name and search again.'
        : data.denied > 0
          ? `${data.denied} folders could not be searched because access was denied.`
          : '';
    } catch (requestError) {
      error = `Could not search files: ${errorMessage(requestError)}`;
    } finally {
      searchLoading = false;
    }
  }

  async function openSearchResult(entry) {
    const parent = entry.parent || searchResults?.path;
    if (!parent) {
      error = 'This search result has no parent directory.';
      return;
    }
    query = '';
    await loadDirectory(sessionId, parent, entry.path);
  }

  function handleQueryInput() {
    searchResults = null;
    searchNotice = '';
    selectedPath = '';
  }

  function toggleSearch() {
    searchOpen = !searchOpen;
    if (!searchOpen) {
      query = '';
      searchResults = null;
      searchNotice = '';
      selectedPath = '';
    }
  }

  function breadcrumbParts(path) {
    if (!path) return [];
    const normalized = path.replace(/\\/g, '/');
    const parts = normalized.split('/').filter(Boolean);
    const result = [{ name: '/', path: '/' }];
    let current = '';
    for (const part of parts) {
      current += `/${part}`;
      result.push({ name: part, path: current });
    }
    return result;
  }

  function parentRemotePath(path) {
    const trimmed = path.replace(/[\\/]+$/, '');
    if (!trimmed || /^[A-Za-z]:$/.test(trimmed)) return '';

    const separatorIndex = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'));
    if (separatorIndex < 0) return '';
    if (separatorIndex === 0) return trimmed[0];
    if (separatorIndex === 2 && /^[A-Za-z]:[\\/]/.test(trimmed)) {
      return trimmed.slice(0, separatorIndex + 1);
    }
    return trimmed.slice(0, separatorIndex);
  }

  function folderName(path) {
    if (!path || path === '/') return '/';
    return path.replace(/\\/g, '/').replace(/\/+$/, '').split('/').pop() || path;
  }

  function formatSize(size) {
    if (!Number.isFinite(size) || size < 0) return '—';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let value = size;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit += 1;
    }
    return `${Number(value.toFixed(value >= 10 ? 0 : 1))}${units[unit]}`;
  }

  function openEntry(entry) {
    if (entry.is_dir) {
      void loadDirectory(sessionId, entry.path);
    } else {
      selectedPath = entry.path;
    }
  }

  function entryParent(entry) {
    return typeof entry.parent === 'string' && entry.parent ? entry.parent : currentPath;
  }

  function updateTransfer(value) {
    if (
      !isRecord(value) ||
      typeof value.id !== 'string' ||
      typeof value.session_id !== 'string' ||
      typeof value.name !== 'string' ||
      typeof value.status !== 'string' ||
      (value.direction !== 'upload' && value.direction !== 'download')
    ) return;

    transfers = [value, ...transfers.filter((transfer) => transfer.id !== value.id)].slice(0, 10);
    clearTimeout(transferExpiryTimers.get(value.id));
    transferExpiryTimers.delete(value.id);
    if (value.status === 'completed') {
      transferExpiryTimers.set(value.id, setTimeout(() => {
        transfers = transfers.filter((transfer) => transfer.id !== value.id);
        transferExpiryTimers.delete(value.id);
      }, 3000));
    }
  }

  function transferPercent(transfer) {
    if (Number.isFinite(transfer.percent)) return Math.max(0, Math.min(100, transfer.percent));
    return transfer.status === 'completed' ? 100 : null;
  }

  function transferStatus(status) {
    const labels = {
      queued: 'Queued',
      scanning: 'Scanning',
      running: 'Transferring',
      verifying: 'Verifying',
      completed: 'Done',
      failed: 'Failed',
      cancelled: 'Cancelled'
    };
    return labels[status] || status;
  }

  function beginUpload() {
    uploadInput?.click();
  }

  function toggleCreateMenu() {
    plusMenuOpen = !plusMenuOpen;
    if (plusMenuOpen) {
      sessionMenuOpen = false;
      createFolderOpen = false;
    }
  }

  function toggleSessionMenu() {
    sessionMenuOpen = !sessionMenuOpen;
    if (sessionMenuOpen) {
      plusMenuOpen = false;
      createFolderOpen = false;
    }
  }

  function beginFolderCreation() {
    createFolderOpen = true;
    newFolderName = '';
  }

  function cancelFolderCreation() {
    createFolderOpen = false;
    newFolderName = '';
    plusMenuOpen = false;
  }

  async function createFolder() {
    const name = newFolderName.trim();
    if (!name || name === '.' || name === '..' || /[\\/]/.test(name)) {
      error = 'Enter a valid folder name without path separators.';
      return;
    }
    if (operationBusy || !sessionId || !currentPath) return;

    const separator = currentPath.includes('\\') && !currentPath.includes('/') ? '\\' : '/';
    const parent = currentPath.replace(/[\\/]+$/, '');
    const path = `${parent}${separator}${name}`;
    operationBusy = true;
    error = '';
    try {
      const created = await request(`/api/sftp/sessions/${encodeURIComponent(sessionId)}/mkdir`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ path })
      });
      if (!isRecord(created) || typeof created.path !== 'string') {
        throw new Error('Backend returned an invalid folder response.');
      }
      plusMenuOpen = false;
      createFolderOpen = false;
      newFolderName = '';
      await loadDirectory(sessionId, currentPath, created.path);
    } catch (requestError) {
      error = `Could not create folder: ${errorMessage(requestError)}`;
    } finally {
      operationBusy = false;
    }
  }

  function chooseUploadFromMenu() {
    plusMenuOpen = false;
    beginUpload();
  }

  function handleFileSelection(event) {
    const files = event.currentTarget.files;
    if (files?.length) void uploadFiles(files);
    event.currentTarget.value = '';
  }

  function handleDragStart(event, entry) {
    if (
      !sessionId ||
      operationBusy ||
      searchResults ||
      renamingPath === entry.path ||
      !event.dataTransfer ||
      (event.target instanceof Element && event.target.closest('.file-actions'))
    ) {
      event.preventDefault();
      return;
    }

    draggedEntry = {
      sessionId,
      path: entry.path,
      parent: entryParent(entry),
      isDir: entry.is_dir
    };
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData(SFTP_DRAG_TYPE, SFTP_DRAG_MARKER);
  }

  function handleDragEnd() {
    dragMode = '';
    dragTargetPath = '';
    draggedEntry = null;
  }

  function handleDragOver(event, targetPath) {
    if (!sessionId || !targetPath || operationBusy) return;
    const types = Array.from(event.dataTransfer?.types || []);
    const isRemoteEntry = Boolean(draggedEntry) && types.includes(SFTP_DRAG_TYPE);
    const isLocalFiles = types.includes('Files');
    if (!isRemoteEntry && !isLocalFiles) return;

    event.preventDefault();
    event.stopPropagation();
    event.dataTransfer.dropEffect = isRemoteEntry ? 'move' : 'copy';
    dragMode = isRemoteEntry ? 'move' : 'upload';
    dragTargetPath = targetPath;
  }

  function handleDragLeave(event, targetPath) {
    if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) {
      if (dragTargetPath === targetPath) {
        dragMode = '';
        dragTargetPath = '';
      }
    }
  }

  function handleDrop(event, targetPath) {
    const transfer = event.dataTransfer;
    const types = Array.from(transfer?.types || []);
    const isRemoteEntry = Boolean(draggedEntry) &&
      types.includes(SFTP_DRAG_TYPE) &&
      transfer.getData(SFTP_DRAG_TYPE) === SFTP_DRAG_MARKER;
    const isLocalFiles = types.includes('Files');
    if (!isRemoteEntry && !isLocalFiles) return;

    event.preventDefault();
    event.stopPropagation();
    dragMode = '';
    dragTargetPath = '';

    if (isRemoteEntry) {
      if (draggedEntry.sessionId !== sessionId) {
        error = 'The SFTP session changed while the entry was being dragged. Try again.';
        return;
      }
      void moveEntry(draggedEntry, targetPath);
      return;
    }

    if (transfer?.files.length) void uploadFiles(transfer.files, sessionId, targetPath);
  }

  function uploadFile(file, targetSession, targetPath) {
    const params = new URLSearchParams({ path: targetPath, name: file.name });
    const url = `${BACKEND_URL}/api/sftp/sessions/${encodeURIComponent(targetSession)}/upload?${params}`;

    return new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      xhr.open('POST', url);
      xhr.upload.addEventListener('progress', (event) => {
        uploadProgress = {
          name: file.name,
          loaded: event.loaded,
          total: event.lengthComputable ? event.total : file.size,
          percent: event.lengthComputable && event.total > 0
            ? Math.round((event.loaded / event.total) * 100)
            : null
        };
      });
      xhr.addEventListener('load', () => {
        let data = null;
        try {
          data = xhr.responseText ? JSON.parse(xhr.responseText) : null;
        } catch {
          reject(new Error('Backend returned an invalid upload response.'));
          return;
        }
        if (xhr.status < 200 || xhr.status >= 300) {
          reject(new Error(
            typeof data?.detail === 'string' ? data.detail : `Backend returned HTTP ${xhr.status}.`
          ));
          return;
        }
        if (!isRecord(data) || typeof data.id !== 'string' || typeof data.status !== 'string') {
          reject(new Error('Backend returned an invalid upload status.'));
          return;
        }
        updateTransfer(data);
        resolve(data);
      });
      xhr.addEventListener('error', () => {
        reject(new Error(`Could not reach backend at ${BACKEND_URL}.`));
      });
      xhr.addEventListener('abort', () => reject(new Error('Upload was cancelled.')));
      xhr.send(file);
    });
  }

  async function uploadFiles(fileList, targetSession = sessionId, targetPath = currentPath) {
    if (!targetSession || !targetPath || operationBusy) return;
    const files = Array.from(fileList);
    if (files.length === 0) return;

    operationBusy = true;
    error = '';
    try {
      for (const file of files) {
        uploadProgress = { name: file.name, loaded: 0, total: file.size, percent: 0 };
        await uploadFile(file, targetSession, targetPath);
        uploadProgress = null;
      }
      if (targetSession === sessionId && targetPath === currentPath) {
        await loadDirectory(targetSession, targetPath);
      }
    } catch (requestError) {
      const failedName = uploadProgress?.name || 'file';
      if (targetSession === sessionId && targetPath === currentPath) {
        await loadDirectory(targetSession, targetPath);
      }
      error = `Could not upload ${failedName}: ${errorMessage(requestError)}`;
    } finally {
      uploadProgress = null;
      operationBusy = false;
    }
  }

  function startRename(entry) {
    renamingPath = entry.path;
    renameValue = entry.name;
    selectedPath = entry.path;
  }

  function cancelRename() {
    renamingPath = '';
    renameValue = '';
  }

  async function commitRename(entry) {
    const name = renameValue.trim();
    if (!name || name === '.' || name === '..' || /[\\/]/.test(name)) {
      error = 'Enter a valid file name without path separators.';
      return;
    }
    if (name === entry.name) {
      cancelRename();
      return;
    }
    if (operationBusy) return;

    const separatorIndex = Math.max(entry.path.lastIndexOf('/'), entry.path.lastIndexOf('\\'));
    const target = `${entry.path.slice(0, separatorIndex + 1)}${name}`;
    operationBusy = true;
    error = '';
    try {
      await request(`/api/sftp/sessions/${encodeURIComponent(sessionId)}/move`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ source: entry.path, target, overwrite: false })
      });
      cancelRename();
      await loadDirectory(sessionId, entryParent(entry), target);
    } catch (requestError) {
      error = `Could not rename ${entry.name}: ${errorMessage(requestError)}`;
    } finally {
      operationBusy = false;
    }
  }

  function normalizeRemotePath(path) {
    const normalized = path.replace(/\\/g, '/').replace(/\/+/g, '/').replace(/\/+$/, '');
    return normalized || (path.startsWith('/') ? '/' : '');
  }

  function remotePathName(path) {
    return path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path;
  }

  function joinRemotePath(parent, name) {
    const separator = parent.includes('\\') && !parent.includes('/') ? '\\' : '/';
    const base = parent.replace(/[\\/]+$/, '');
    return base ? `${base}${separator}${name}` : `${separator}${name}`;
  }

  async function moveEntry(entry, targetPath) {
    if (!sessionId || !targetPath || operationBusy) return;

    const sourcePath = normalizeRemotePath(entry.path);
    const destinationPath = normalizeRemotePath(targetPath);
    if (entry.isDir && destinationPath.startsWith(`${sourcePath}/`)) {
      error = 'A folder cannot be moved into itself or one of its subfolders.';
      return;
    }
    if (sourcePath === destinationPath || normalizeRemotePath(entry.parent) === destinationPath) return;

    const name = remotePathName(entry.path);
    const target = joinRemotePath(targetPath, name);
    if (moveProgressTimer) clearTimeout(moveProgressTimer);
    moveProgressTimer = null;
    moveProgress = { name, status: 'running' };
    operationBusy = true;
    error = '';
    try {
      await request(`/api/sftp/sessions/${encodeURIComponent(sessionId)}/move`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ source: entry.path, target, overwrite: false })
      });
      moveProgress = { name, status: 'completed' };
      await loadDirectory(sessionId, currentPath);
    } catch (requestError) {
      const detail = errorMessage(requestError);
      error = `Could not move ${name}: ${detail}`;
      moveProgress = { name, status: 'failed', detail };
    } finally {
      operationBusy = false;
      moveProgressTimer = setTimeout(() => {
        moveProgress = null;
        moveProgressTimer = null;
      }, 3000);
    }
  }

  async function deleteEntry(entry) {
    if (operationBusy) return;
    const description = entry.is_dir ? 'the folder and all of its contents' : 'this file';
    if (!window.confirm(`Delete ${description} "${entry.name}"? This cannot be undone.`)) return;

    operationBusy = true;
    error = '';
    try {
      const params = new URLSearchParams({ path: entry.path, recursive: String(entry.is_dir) });
      await request(`/api/sftp/sessions/${encodeURIComponent(sessionId)}/entry?${params}`, {
        method: 'DELETE'
      });
      if (selectedPath === entry.path) selectedPath = '';
      await loadDirectory(sessionId, entryParent(entry));
    } catch (requestError) {
      error = `Could not delete ${entry.name}: ${errorMessage(requestError)}`;
    } finally {
      operationBusy = false;
    }
  }

  async function downloadEntry(entry) {
    if (operationBusy) return;
    const targetSession = sessionId;
    operationBusy = true;
    error = '';
    try {
      const desktop = window.pywebview?.api;
      if (typeof desktop?.choose_download_path === 'function') {
        const localPath = await desktop.choose_download_path(entry.name);
        if (!localPath || sessionId !== targetSession) return;
        const transfer = await request(
          `/api/sftp/sessions/${encodeURIComponent(targetSession)}/transfers`,
          {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
              direction: 'download', local_path: localPath, remote_path: entry.path
            })
          }
        );
        if (!isRecord(transfer) || typeof transfer.id !== 'string') {
          throw new Error('Backend returned an invalid download status.');
        }
        if (!transfers.some((item) => item.id === transfer.id)) updateTransfer(transfer);
        return;
      }

      const params = new URLSearchParams({ path: entry.path });
      const response = await fetch(
        `${BACKEND_URL}/api/sftp/sessions/${encodeURIComponent(targetSession)}/download?${params}`
      );
      if (!response.ok) {
        const data = await response.json().catch(() => null);
        throw new Error(
          typeof data?.detail === 'string' ? data.detail : `Backend returned HTTP ${response.status}.`
        );
      }

      const blob = await response.blob();
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = entry.name;
      document.body.append(anchor);
      anchor.click();
      anchor.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (requestError) {
      error = `Could not download ${entry.name}: ${errorMessage(requestError)}`;
    } finally {
      operationBusy = false;
    }
  }

  onMount(() => {
    const unsubscribe = onEvent('ssh.session', () => void loadSessions());
    const unsubscribeTransfers = onEvent('sftp.transfer', updateTransfer);
    void loadSessions();
    return () => {
      unsubscribe();
      unsubscribeTransfers();
      for (const timer of transferExpiryTimers.values()) clearTimeout(timer);
      transferExpiryTimers.clear();
      if (moveProgressTimer) clearTimeout(moveProgressTimer);
    };
  });
</script>

<section class="files-page" aria-label="Files">
  {#if sessionLoading && sessions.length === 0}
    <div class="files-message">Loading SSH sessions…</div>
  {:else if sessions.length === 0}
    <div class="files-empty">
      {#if sessionError}
        <p role="alert">{sessionError}</p>
      {:else}
        <p>No active SSH sessions. Connect to a server to browse files.</p>
      {/if}
      <button type="button" class="files-add-server" on:click={onAddSession}>Add new server</button>
    </div>
  {:else}
    <div class="files-panel">
      <input
        bind:this={uploadInput}
        class="files-upload-input"
        type="file"
        multiple
        aria-label="Choose files to upload"
        on:change={handleFileSelection}
      />
      <header class="files-head">
        <nav class="breadcrumbs" aria-label="Current folder">
          {#each pathParts as part, index (part.path)}
            {#if index > 0}<span class="breadcrumb-separator">&gt;</span>{/if}
            <button
              type="button"
              class:breadcrumb-current={index === pathParts.length - 1}
              class:breadcrumb--drop-target={dragTargetPath === part.path}
              on:click={() => void loadDirectory(sessionId, part.path)}
              on:dragover={(event) => handleDragOver(event, part.path)}
              on:dragleave={(event) => handleDragLeave(event, part.path)}
              on:drop={(event) => handleDrop(event, part.path)}
            >{part.name}</button>
          {/each}
        </nav>

        <div class="files-controls">
          <div class="session-picker">
            <button
              type="button"
              class="files-session-toggle"
              aria-label={`Select SSH session. Current session: ${sessionLabel}`}
              aria-expanded={sessionMenuOpen}
              disabled={operationBusy}
              on:click={toggleSessionMenu}
            >V</button>
            {#if sessionMenuOpen}
              <div
                class="session-menu"
                role="listbox"
                aria-label="SSH sessions"
                transition:fade={{ duration: motionDuration(120) }}
              >
                {#each visibleSessions as session (session.session_id)}
                  <button
                    type="button"
                    role="option"
                    aria-selected={session.session_id === sessionId}
                    on:click={() => void selectSession(session.session_id)}
                  >{session.username}@{session.host}:{session.port}</button>
                {/each}
              </div>
            {/if}
          </div>
          <div class="create-picker">
            <button
              type="button"
              class="files-create-toggle"
              aria-label={plusMenuOpen ? 'Close create menu' : 'Create folder or upload file'}
              aria-expanded={plusMenuOpen}
              disabled={operationBusy || loading}
              on:click={toggleCreateMenu}
            >+</button>
            {#if plusMenuOpen}
              <div id="files-create-menu" class="files-create-menu" role="group" aria-label="Create or upload">
                {#if createFolderOpen}
                  <form
                    class="create-folder-form"
                    on:submit|preventDefault={createFolder}
                  >
                    <input
                      type="text"
                      bind:value={newFolderName}
                      placeholder="Folder name"
                      aria-label="New folder name"
                      disabled={operationBusy}
                      on:keydown={(event) => event.key === 'Escape' && cancelFolderCreation()}
                    />
                    <div class="create-folder-actions">
                      <button type="submit" disabled={operationBusy || !newFolderName.trim()}>Create</button>
                      <button type="button" disabled={operationBusy} on:click={cancelFolderCreation}>Cancel</button>
                    </div>
                  </form>
                {:else}
                  <button type="button" disabled={operationBusy} on:click={beginFolderCreation}>
                    <span class="create-menu-icon create-menu-icon--folder" aria-hidden="true"></span>
                    <span>Create folder</span>
                  </button>
                  <button type="button" disabled={operationBusy} on:click={chooseUploadFromMenu}>
                    <span class="create-menu-icon create-menu-icon--upload" aria-hidden="true"></span>
                    <span>Upload file</span>
                  </button>
                {/if}
              </div>
            {/if}
          </div>
          <button
            type="button"
            class="files-search-toggle"
            aria-label={searchOpen ? 'Close file search' : 'Search files'}
            aria-expanded={searchOpen}
            on:click={toggleSearch}
          ><span class="files-search-icon" aria-hidden="true"></span></button>
          {#if searchOpen}
            <form
              class="files-search-form"
              on:submit|preventDefault={runSearch}
              transition:fade={{ duration: motionDuration(120) }}
            >
              <input
                type="search"
                aria-label="Filter this folder or search subfolders"
                placeholder="Search"
                bind:value={query}
                on:input={handleQueryInput}
              />
              <button type="submit" disabled={!query.trim() || searchLoading}>
                {searchLoading ? 'Searching…' : 'Search in subfolders'}
              </button>
            </form>
          {/if}
        </div>
      </header>

      {#if error}
        <div class="files-error" role="alert">{error}</div>
      {/if}
      {#if searchNotice}
        <div class="files-search-notice" role="status">{searchNotice}</div>
      {/if}

      {#if uploadProgress}
        <div class="transfer-progress" role="status" aria-live="polite">
          <div class="transfer-progress-label">
            <img src="/icons/sftp/states/Loading.svg" alt="" />
            <span>Sending {uploadProgress.name} to Synex</span>
            <span>{uploadProgress.percent === null ? 'Sending…' : `${uploadProgress.percent}%`}</span>
          </div>
          <div class="transfer-scale">
            <span>0%</span>
            <progress
              max="100"
              value={uploadProgress.percent ?? undefined}
              aria-label={`Uploading ${uploadProgress.name}`}
            ></progress>
            <span>100%</span>
          </div>
        </div>
      {/if}
      {#if visibleTransfers.length || moveProgress}
        <div class="transfer-list" aria-label="Recent file transfers" aria-live="polite">
          {#if moveProgress}
            <div class="transfer-item">
              <div class="transfer-progress-label">
                <img
                  src={moveProgress.status === 'completed'
                    ? '/icons/sftp/states/Done.svg'
                    : moveProgress.status === 'failed'
                      ? '/icons/sftp/states/Disabled.svg'
                      : '/icons/sftp/states/Loading.svg'}
                  alt=""
                />
                <span>{moveProgress.status === 'running'
                  ? `Moving ${moveProgress.name}`
                  : moveProgress.status === 'completed'
                    ? `Moved ${moveProgress.name}`
                    : `Could not move ${moveProgress.name}`}</span>
                <span>{moveProgress.status === 'running'
                  ? 'In progress'
                  : moveProgress.status === 'completed'
                    ? 'Done'
                    : moveProgress.detail || 'Failed'}</span>
              </div>
              <div class="transfer-scale">
                <span></span>
                <progress
                  max="100"
                  value={moveProgress.status === 'completed' ? 100 : moveProgress.status === 'failed' ? 0 : undefined}
                  aria-label={`Moving ${moveProgress.name}`}
                ></progress>
                <span>{moveProgress.status === 'completed' ? '100%' : ''}</span>
              </div>
            </div>
          {/if}
          {#each visibleTransfers as transfer (transfer.id)}
            {@const percent = transferPercent(transfer)}
            <div class="transfer-item" out:fade={{ duration: motionDuration(180) }}>
              <div class="transfer-progress-label">
                <img
                  src={transfer.status === 'completed'
                    ? '/icons/sftp/states/Done.svg'
                    : transfer.status === 'failed' || transfer.status === 'cancelled'
                      ? '/icons/sftp/states/Disabled.svg'
                      : '/icons/sftp/states/Loading.svg'}
                  alt=""
                />
                <span>{transfer.direction === 'upload' ? 'Uploading' : 'Downloading'} {transfer.name}</span>
                <span>{transfer.status === 'failed' ? (transfer.detail || transfer.error || 'Failed') : transferStatus(transfer.status)}</span>
                {#if percent !== null}<span>{Math.round(percent)}%</span>{/if}
              </div>
              <div class="transfer-scale">
                <span>0%</span>
                <progress
                  max="100"
                  value={percent ?? undefined}
                  aria-label={`${transferStatus(transfer.status)} ${transfer.name}`}
                ></progress>
                <span>100%</span>
              </div>
            </div>
          {/each}
        </div>
      {/if}

      <div class="files-browser">
        <aside class="files-tree" aria-label="Folders">
          {#if treeListing}
            {#if parentFolderPath}
              <button
                type="button"
                class="folder-row folder-parent"
                class:folder-row--drop-target={dragTargetPath === parentFolderPath}
                aria-label="Go to parent folder"
                title="Go up one folder"
                on:click={() => void loadDirectory(sessionId, parentFolderPath)}
                on:dragover={(event) => handleDragOver(event, parentFolderPath)}
                on:dragleave={(event) => handleDragLeave(event, parentFolderPath)}
                on:drop={(event) => handleDrop(event, parentFolderPath)}
              >
                <img src="/icons/_Dashboard%20icons/files.svg" alt="" />
                <span>..</span>
              </button>
            {/if}
            <button
              type="button"
              class="folder-root"
              class:folder-root--drop-target={dragTargetPath === treeListing.path}
              aria-current={treeListing.path === currentPath ? 'location' : undefined}
              on:click={() => void loadDirectory(sessionId, treeListing.path)}
              on:dragover={(event) => handleDragOver(event, treeListing.path)}
              on:dragleave={(event) => handleDragLeave(event, treeListing.path)}
              on:drop={(event) => handleDrop(event, treeListing.path)}
            >
              <img src="/icons/_Dashboard%20icons/files.svg" alt="" />
              <span>{folderName(treeListing.path)}</span>
            </button>
            <div class="folder-children">
              {#each treeFolders as folder (folder.path)}
                <button
                  type="button"
                  class="folder-row"
                  class:folder-row--active={folder.path === currentPath}
                  class:folder-row--drop-target={dragTargetPath === folder.path}
                  aria-current={folder.path === currentPath ? 'location' : undefined}
                  on:click={() => void loadDirectory(sessionId, folder.path)}
                  on:dragover={(event) => handleDragOver(event, folder.path)}
                  on:dragleave={(event) => handleDragLeave(event, folder.path)}
                  on:drop={(event) => handleDrop(event, folder.path)}
                >
                  <img src="/icons/_Dashboard%20icons/files.svg" alt="" />
                  <span>{folder.name}</span>
                </button>
              {/each}
            </div>
          {/if}
        </aside>

        <div
          class="files-table"
          class:files-table--drag-active={dragTargetPath === currentPath && dragMode !== ''}
          role="region"
          aria-label="Remote files and drag-and-drop area"
          aria-busy={loading || searchLoading || operationBusy}
          on:dragover={(event) => handleDragOver(event, currentPath)}
          on:dragleave={(event) => handleDragLeave(event, currentPath)}
          on:drop={(event) => handleDrop(event, currentPath)}
        >
          {#if dragTargetPath === currentPath && dragMode !== ''}
            <div class="files-drop-overlay" aria-hidden="true">
              {dragMode === 'move' ? 'Drop to move here' : 'Drop files to upload here'}
            </div>
          {/if}
          <div class="files-table-head">
            <span>NAME</span>
            <span>SIZE</span>
            <span class="files-actions-heading">ACTIONS</span>
          </div>
          {#if loading && !listing}
            <p class="files-message">Loading folder…</p>
          {:else if visibleEntries.length === 0}
            <p class="files-message">
              {searchLoading ? 'Searching…' : query.trim() ? 'No matching files.' : 'This folder is empty.'}
            </p>
          {:else}
            {#each visibleEntries as entry (entry.path)}
              <div
                class="file-row"
                class:file-row--selected={selectedPath === entry.path}
                class:file-row--drop-target={entry.is_dir && dragTargetPath === entry.path}
              >
                {#if renamingPath === entry.path}
                  <form
                    class="file-rename-form"
                    on:submit|preventDefault={() => void commitRename(entry)}
                  >
                    <span
                      class="entry-icon"
                      class:entry-icon--folder={entry.is_dir}
                      class:entry-icon--file={!entry.is_dir}
                      aria-hidden="true"
                    ></span>
                    <input
                      bind:value={renameValue}
                      aria-label={`New name for ${entry.name}`}
                      disabled={operationBusy}
                      on:keydown={(event) => event.key === 'Escape' && cancelRename()}
                    />
                    <button type="submit" class="rename-confirm" aria-label="Save name" disabled={operationBusy}>✓</button>
                    <button type="button" class="rename-cancel" aria-label="Cancel rename" on:click={cancelRename}>×</button>
                  </form>
                {:else}
                  <button
                    type="button"
                    class="file-open"
                    disabled={operationBusy}
                    draggable={!operationBusy && !searchResults}
                    on:dragstart={(event) => handleDragStart(event, entry)}
                    on:dragend={handleDragEnd}
                    on:dragover={(event) => entry.is_dir && handleDragOver(event, entry.path)}
                    on:dragleave={(event) => entry.is_dir && handleDragLeave(event, entry.path)}
                    on:drop={(event) => entry.is_dir && handleDrop(event, entry.path)}
                    on:click={() => searchResults ? void openSearchResult(entry) : openEntry(entry)}
                  >
                    <span
                      class="entry-icon"
                      class:entry-icon--folder={entry.is_dir}
                      class:entry-icon--file={!entry.is_dir}
                      aria-hidden="true"
                    ></span>
                    <span class="file-name">{entry.name}</span>
                  </button>
                {/if}
                <span class="file-size">{formatSize(entry.size)}</span>
                <div class="file-actions">
                  <button
                    type="button"
                    class="file-action"
                    aria-label={`Download ${entry.name}`}
                    title="Download"
                    disabled={operationBusy || entry.is_dir}
                    on:click={() => void downloadEntry(entry)}
                  ><span class="file-action-icon file-action-icon--download" aria-hidden="true"></span></button>
                  <button
                    type="button"
                    class="file-action file-action--rename"
                    aria-label={`Rename ${entry.name}`}
                    title="Rename"
                    disabled={operationBusy}
                    on:click={() => startRename(entry)}
                  >
                    <img class="rename-state rename-state--default" src="/icons/sftp/states/Default.svg" alt="" />
                    <img class="rename-state rename-state--hover" src="/icons/sftp/states/Hover.svg" alt="" />
                    <img class="rename-state rename-state--pressed" src="/icons/sftp/states/Pressed.svg" alt="" />
                    <img class="rename-state rename-state--disabled" src="/icons/sftp/states/Disabled.svg" alt="" />
                  </button>
                  <button
                    type="button"
                    class="file-action file-action--delete"
                    aria-label={`Delete ${entry.name}`}
                    title="Delete"
                    disabled={operationBusy}
                    on:click={() => void deleteEntry(entry)}
                  ><span class="file-action-icon file-action-icon--delete" aria-hidden="true">×</span></button>
                </div>
              </div>
            {/each}
          {/if}
        </div>
      </div>
    </div>
  {/if}
</section>

<style>
  .files-page {
    display: flex;
    flex: 1 1 auto;
    min-height: 0;
    font-family: var(--font-host);
  }

  .files-panel {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    border: 1px solid var(--synex-border-default);
    border-radius: 15px;
    background: var(--synex-bg-surface);
  }

  .files-upload-input {
    display: none;
  }

  .files-head {
    position: relative;
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: space-between;
    gap: var(--synex-space-4);
    min-height: 89px;
    padding: 18px 26px 18px 34px;
    border-bottom: 1px solid var(--synex-border-default);
  }

  .breadcrumbs {
    display: flex;
    min-width: 0;
    align-items: center;
    gap: 12px;
    color: var(--synex-text-secondary);
    font-size: 22px;
    white-space: nowrap;
  }

  .breadcrumbs button {
    overflow: hidden;
    color: inherit;
    text-overflow: ellipsis;
  }

  .breadcrumbs button:hover {
    color: var(--synex-accent);
  }

  .breadcrumbs .breadcrumb--drop-target {
    outline: 1px solid var(--synex-accent);
    outline-offset: 3px;
    border-radius: 2px;
    color: var(--synex-accent);
  }

  .breadcrumbs .breadcrumb-current {
    color: var(--synex-text-secondary);
  }

  .breadcrumb-separator {
    color: var(--synex-text-muted);
  }

  .files-controls {
    position: relative;
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--synex-space-2);
  }

  .files-create-toggle,
  .files-session-toggle,
  .files-search-toggle {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 42px;
    height: 40px;
    border: 1px solid var(--synex-border-strong);
    border-radius: 8px;
    color: var(--synex-border-strong);
    font-size: 23px;
    line-height: 1;
  }

  .file-action:hover:not(:disabled) {
    background: var(--synex-bg-hover);
    box-shadow: 0 0 0 1px var(--synex-ring-off);
  }

  .files-create-toggle:active:not(:disabled),
  .files-session-toggle:active:not(:disabled),
  .files-search-toggle:active:not(:disabled),
  .file-action:active:not(:disabled) {
    border-color: var(--synex-accent-pressed);
    background: var(--synex-bg-active);
    color: var(--synex-accent);
  }

  .files-create-toggle:hover:not(:disabled),
  .files-session-toggle:hover:not(:disabled),
  .files-search-toggle:hover:not(:disabled),
  .files-create-toggle[aria-expanded='true'],
  .files-session-toggle[aria-expanded='true'],
  .files-search-toggle[aria-expanded='true'],
  .files-create-toggle:focus-visible,
  .files-session-toggle:focus-visible,
  .files-search-toggle:focus-visible {
    border-color: var(--synex-accent);
    color: var(--synex-accent);
  }

  .files-create-toggle:disabled,
  .files-session-toggle:disabled,
  .files-search-toggle:disabled,
  .file-action:disabled {
    cursor: default;
    opacity: 0.45;
  }

  .files-search-icon {
    display: block;
    width: 25px;
    height: 25px;
    background-color: currentColor;
    transition: background-color var(--synex-motion-fast) var(--synex-motion-ease);
    -webkit-mask: url('/icons/search.svg') center / contain no-repeat;
    mask: url('/icons/search.svg') center / contain no-repeat;
  }

  .session-picker {
    position: relative;
  }

  .create-picker {
    position: relative;
  }

  .files-create-menu {
    position: absolute;
    z-index: 5;
    top: calc(100% + 6px);
    right: 0;
    display: flex;
    min-width: 190px;
    flex-direction: column;
    gap: 4px;
    padding: 7px;
    border: 1px solid var(--synex-border-default);
    border-radius: 8px;
    background: var(--synex-bg-surface);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
  }

  .files-create-menu > button,
  .create-folder-actions button {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 5px;
    color: var(--synex-text-secondary);
    text-align: left;
  }

  .create-menu-icon {
    display: block;
    flex: 0 0 auto;
    background: var(--synex-border-strong);
  }

  .create-menu-icon--folder {
    width: 22px;
    height: 16px;
    -webkit-mask: url('/icons/sftp/entries/files+folder/folder.svg') center / contain no-repeat;
    mask: url('/icons/sftp/entries/files+folder/folder.svg') center / contain no-repeat;
  }

  .create-menu-icon--upload {
    width: 17px;
    height: 20px;
    -webkit-mask: url('/icons/sftp/actions/Icon/Upload.svg') center / contain no-repeat;
    mask: url('/icons/sftp/actions/Icon/Upload.svg') center / contain no-repeat;
  }

  .files-create-menu > button:hover:not(:disabled),
  .create-folder-actions button:hover:not(:disabled) {
    background: var(--synex-bg-hover);
    color: var(--synex-accent);
  }

  .files-create-menu button:disabled {
    cursor: default;
    opacity: 0.5;
  }

  .create-folder-form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .create-folder-form input {
    min-width: 0;
    padding: 8px 9px;
    border: 1px solid var(--synex-border-default);
    border-radius: 5px;
    outline: none;
    background: var(--synex-bg-app);
    color: var(--synex-text-primary);
  }

  .create-folder-form input:focus {
    border-color: var(--synex-accent);
  }

  .create-folder-actions {
    display: flex;
    justify-content: flex-end;
    gap: 4px;
  }

  .create-folder-actions button:first-child {
    background: var(--synex-accent);
    color: var(--synex-accent-on);
  }

  .session-menu {
    position: absolute;
    z-index: 4;
    top: calc(100% + 6px);
    right: 0;
    display: flex;
    min-width: 230px;
    max-height: 260px;
    flex-direction: column;
    overflow: auto;
    border: 1px solid var(--synex-border-default);
    border-radius: 8px;
    background: var(--synex-bg-surface);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
  }

  .session-menu button {
    padding: 10px 12px;
    color: var(--synex-text-secondary);
    text-align: left;
    white-space: nowrap;
  }

  .session-menu button:hover,
  .session-menu button[aria-selected='true'] {
    background: var(--synex-bg-active);
    color: var(--synex-accent);
  }

  .files-search-form {
    position: absolute;
    z-index: 3;
    top: calc(100% + 8px);
    right: 0;
    display: flex;
    gap: var(--synex-space-2);
    padding: 8px;
    border: 1px solid var(--synex-border-default);
    border-radius: 8px;
    background: var(--synex-bg-surface);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
  }

  .files-search-form input {
    width: 200px;
    min-width: 0;
    padding: 8px 10px;
    border: 1px solid var(--synex-border-default);
    border-radius: 6px;
    outline: none;
    background: var(--synex-bg-app);
    color: var(--synex-text-primary);
  }

  .files-search-form input:focus {
    border-color: var(--synex-accent);
  }

  .files-search-form button {
    padding: 8px 10px;
    border: 1px solid var(--synex-accent);
    border-radius: 6px;
    color: var(--synex-accent);
    font-size: 12px;
    white-space: nowrap;
  }

  .files-search-form button:disabled {
    cursor: default;
    opacity: 0.5;
  }

  .files-error,
  .files-search-notice {
    flex: 0 0 auto;
    margin: var(--synex-space-3) var(--synex-space-4) 0;
    padding: var(--synex-space-2) var(--synex-space-3);
    border: 1px solid var(--synex-danger);
    border-radius: var(--synex-radius-sm);
    background: var(--synex-danger-bg);
    color: var(--synex-danger-fg);
    font-size: 12px;
  }

  .files-search-notice {
    border-color: var(--synex-warning);
    background: var(--synex-warning-bg);
    color: var(--synex-text-secondary);
  }

  .transfer-progress,
  .transfer-list {
    display: flex;
    flex: 0 0 auto;
    flex-direction: column;
    gap: 7px;
    margin: var(--synex-space-3) var(--synex-space-4) 0;
    padding: 9px 12px;
    border: 1px solid var(--synex-border-default);
    border-radius: var(--synex-radius-sm);
    background: var(--synex-bg-app);
  }

  .transfer-item {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .transfer-progress-label {
    display: flex;
    min-width: 0;
    align-items: center;
    gap: 8px;
    color: var(--synex-text-secondary);
    font-size: 12px;
  }

  .transfer-progress-label img {
    flex: 0 0 auto;
    width: 20px;
    height: 20px;
    object-fit: contain;
  }

  .transfer-progress-label span:first-of-type {
    flex: 1 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .transfer-scale {
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr) 36px;
    align-items: center;
    gap: 8px;
    color: var(--synex-text-muted);
    font-size: 11px;
  }

  .transfer-scale span:last-child {
    text-align: right;
  }

  .transfer-scale progress {
    display: block;
    width: 100%;
    height: 5px;
    overflow: hidden;
    border: 0;
    border-radius: var(--synex-radius-full);
    background: var(--synex-border-default);
    color: var(--synex-accent);
    accent-color: var(--synex-accent);
  }

  .transfer-scale progress::-webkit-progress-bar {
    border-radius: var(--synex-radius-full);
    background: var(--synex-border-default);
  }

  .transfer-scale progress::-webkit-progress-value {
    border-radius: var(--synex-radius-full);
    background: var(--synex-accent);
  }

  .transfer-scale progress::-moz-progress-bar {
    border-radius: var(--synex-radius-full);
    background: var(--synex-accent);
  }

  .files-browser {
    display: grid;
    flex: 1 1 auto;
    grid-template-columns: minmax(240px, 330px) minmax(0, 1fr);
    min-height: 0;
  }

  .files-tree {
    min-width: 0;
    overflow: auto;
    padding: 21px 14px;
    border-right: 1px solid var(--synex-border-default);
  }

  .folder-root,
  .folder-row {
    display: flex;
    align-items: center;
    gap: 24px;
    width: 100%;
    min-height: 45px;
    padding: 6px 12px;
    border-radius: 7px;
    color: var(--synex-text-primary);
    text-align: left;
  }

  .folder-root {
    padding-left: 25px;
  }

  .folder-row {
    width: min(220px, 100%);
    margin: 2px 0 2px 31px;
    padding-left: 22px;
    transition:
      background-color var(--synex-motion-fast) var(--synex-motion-ease),
      color var(--synex-motion-fast) var(--synex-motion-ease);
  }

  .folder-row--active,
  .folder-row:hover,
  .folder-root:hover {
    background: rgba(115, 68, 31, 0.65);
  }

  .folder-root--drop-target,
  .folder-row--drop-target,
  .file-row--drop-target {
    outline: 1px solid var(--synex-accent);
    outline-offset: -2px;
    background: var(--synex-bg-hover);
  }

  .folder-parent {
    margin-bottom: 5px;
  }

  .folder-root img,
  .folder-row img {
    flex: 0 0 auto;
    width: 32px;
    height: 24px;
    object-fit: contain;
  }

  .folder-root span,
  .folder-row span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .files-table {
    position: relative;
    min-width: 0;
    overflow: auto;
  }

  .files-table-head,
  .file-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 110px 150px;
    align-items: center;
    gap: var(--synex-space-4);
    padding: 0 44px;
  }

  .files-table-head {
    min-height: 55px;
    border-bottom: 1px solid var(--synex-border-default);
    color: var(--synex-text-muted);
    font-size: 16px;
    transition:
      background-color var(--synex-motion-fast) var(--synex-motion-ease),
      color var(--synex-motion-fast) var(--synex-motion-ease);
  }

  .file-row {
    width: 100%;
    min-height: 39px;
    color: var(--synex-text-primary);
    font-size: 16px;
  }

  .file-row:hover,
  .file-row--selected {
    background: var(--synex-bg-hover);
  }

  .file-open[draggable='true'] {
    cursor: grab;
    -webkit-user-drag: element;
  }

  .file-open[draggable='true']:active {
    cursor: grabbing;
  }

  .file-open {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    overflow: hidden;
    color: inherit;
    text-align: left;
  }

  .file-open[draggable='true'] {
    cursor: grab;
    -webkit-user-drag: element;
  }

  .file-open[draggable='true']:active {
    cursor: grabbing;
  }

  .entry-icon {
    display: block;
    flex: 0 0 auto;
    background: var(--synex-border-strong);
  }

  .entry-icon--folder {
    width: 24px;
    height: 18px;
    -webkit-mask: url('/icons/sftp/entries/files+folder/folder.svg') center / contain no-repeat;
    mask: url('/icons/sftp/entries/files+folder/folder.svg') center / contain no-repeat;
  }

  .entry-icon--file {
    width: 18px;
    height: 22px;
    -webkit-mask: url('/icons/sftp/entries/files+folder/file.svg') center / contain no-repeat;
    mask: url('/icons/sftp/entries/files+folder/file.svg') center / contain no-repeat;
  }

  .file-open:hover {
    color: var(--synex-accent);
  }

  .file-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .file-size {
    color: var(--synex-text-secondary);
    white-space: nowrap;
  }

  .file-actions {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 2px;
  }

  .file-action {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    border: 1px solid transparent;
    border-radius: 6px;
    color: var(--synex-text-muted);
  }

  .file-action:hover:not(:disabled) {
    border-color: var(--synex-border-default);
    color: var(--synex-accent);
  }

  .file-action-icon {
    display: block;
    width: 20px;
    height: 20px;
    background: currentColor;
  }

  .file-action-icon--download {
    -webkit-mask: url('/icons/sftp/actions/Icon/Download.svg') center / contain no-repeat;
    mask: url('/icons/sftp/actions/Icon/Download.svg') center / contain no-repeat;
  }

  .file-action--rename {
    border-color: transparent;
    background: transparent;
    box-shadow: none;
  }

  .file-action--rename:hover:not(:disabled),
  .file-action--rename:active:not(:disabled) {
    border-color: transparent;
    background: transparent;
    box-shadow: none;
  }

  .rename-state {
    display: none;
    width: 32px;
    height: 32px;
    object-fit: contain;
  }

  .rename-state--default {
    display: block;
  }

  .file-action--rename:hover:not(:disabled) .rename-state--default,
  .file-action--rename:active:not(:disabled) .rename-state--default,
  .file-action--rename:disabled .rename-state--default {
    display: none;
  }

  .file-action--rename:hover:not(:disabled) .rename-state--hover {
    display: block;
  }

  .file-action--rename:active:not(:disabled) .rename-state--hover,
  .file-action--rename:disabled .rename-state--hover {
    display: none;
  }

  .file-action--rename:active:not(:disabled) .rename-state--pressed {
    display: block;
  }

  .file-action--rename:disabled .rename-state--disabled {
    display: block;
  }

  .file-action--rename:disabled {
    opacity: 1;
  }

  .file-action-icon--delete {
    width: auto;
    height: auto;
    background: transparent;
    font-size: 22px;
    line-height: 1;
  }

  .file-action--delete:hover:not(:disabled) {
    border-color: var(--synex-danger);
    color: var(--synex-danger-fg);
  }

  .file-rename-form {
    display: flex;
    min-width: 0;
    align-items: center;
    gap: 5px;
  }

  .file-rename-form input {
    flex: 1 1 auto;
    min-width: 0;
    padding: 5px 8px;
    border: 1px solid var(--synex-accent);
    border-radius: 5px;
    outline: none;
    background: var(--synex-bg-app);
    color: var(--synex-text-primary);
    font: inherit;
  }

  .file-rename-form button {
    flex: 0 0 auto;
    width: 24px;
    height: 24px;
    border-radius: 4px;
    color: var(--synex-accent);
  }

  .file-rename-form button:hover {
    background: var(--synex-bg-hover);
  }

  .files-drop-overlay {
    position: absolute;
    z-index: 2;
    inset: 5px;
    display: grid;
    place-items: center;
    border: 2px dashed var(--synex-accent);
    border-radius: var(--synex-radius-md);
    background: rgba(14, 17, 23, 0.92);
    color: var(--synex-accent);
    font-size: 18px;
    font-weight: 600;
    pointer-events: none;
  }

  .files-table--drag-active {
    background: var(--synex-bg-hover);
  }

  .files-message {
    margin: var(--synex-space-5);
    color: var(--synex-text-muted);
    text-align: center;
  }

  .files-empty {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--synex-space-3);
    color: var(--synex-text-muted);
    text-align: center;
  }

  .files-empty p {
    margin: 0;
  }

  .files-add-server {
    padding: 9px 18px;
    border: 1px solid var(--synex-accent);
    border-radius: var(--synex-radius-sm);
    background: var(--synex-accent);
    color: var(--synex-accent-on);
    font-weight: 600;
  }

  @media (max-width: 800px) {
    .files-head {
      align-items: flex-start;
      flex-direction: column;
    }

    .files-controls {
      max-width: 100%;
    }

    .files-search-form {
      right: auto;
      left: 0;
    }

    .files-browser {
      grid-template-columns: minmax(120px, 35%) minmax(0, 1fr);
    }

    .folder-root,
    .folder-row {
      gap: var(--synex-space-2);
      padding-left: 8px;
    }

    .folder-row {
      margin-left: 8px;
    }

    .files-table-head,
    .file-row {
      grid-template-columns: minmax(0, 1fr) 55px 112px;
      padding: 0 var(--synex-space-3);
    }

    .files-actions-heading {
      overflow: hidden;
      font-size: 10px;
    }

    .file-actions {
      gap: 0;
    }

  }
</style>
