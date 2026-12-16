<script>
  import { createEventDispatcher, onMount } from 'svelte';

  export let serverLabel = '';
  export let images = [];
  export let imagesLoading = false;
  export let imagesError = '';

  const dispatch = createEventDispatcher();
  const stages = ['Pulling image / building', 'Stopping old container', 'Starting new container', 'Healthcheck'];

  let step = 1;
  let sourceType = 'registry';
  let image = '';
  let repository = '';
  let branch = 'main';
  let dockerfile = './Dockerfile';
  let containerName = '';
  let nameAuto = true;
  let ports = [{ host: '8080', container: '80' }];
  let environment = [{ key: '', value: '' }];
  let envText = '';
  let envError = '';
  let volumes = [];
  let restartPolicy = 'unless-stopped';
  let showAdvanced = false;
  let previewType = 'run';
  let validationError = '';
  let simulationState = 'idle';
  let activeStage = -1;
  let completedStages = 0;
  let simulationLogs = [];
  let simulationVersion = 0;
  let dialogElement;
  let previousFocus;

  onMount(() => {
    previousFocus = document.activeElement;
    dialogElement?.focus();
    return () => previousFocus?.focus?.();
  });

  $: imageChoices = images
    .filter((entry) => entry.repository)
    .map((entry) => `${entry.repository}${entry.tag ? `:${entry.tag}` : ''}`);
  $: dockerRunPreview = buildDockerRun();
  $: composePreview = buildCompose();

  function slug(value) {
    return String(value || '')
      .toLowerCase()
      .replace(/[^a-z0-9_.-]+/g, '-')
      .replace(/^[^a-z0-9]+/, '')
      .slice(0, 255) || 'app';
  }

  function updateImage(event) {
    image = event.currentTarget.value;
    if (nameAuto) containerName = slug(image.split('/').pop().split(':')[0]);
  }

  function updateRepository(event) {
    repository = event.currentTarget.value;
    if (nameAuto) {
      const path = repository.split(/[/:]/).filter(Boolean).pop() || '';
      containerName = slug(path.replace(/\.git$/i, ''));
    }
  }

  function updateContainerName(event) {
    containerName = event.currentTarget.value;
    nameAuto = false;
  }

  function addPort() {
    ports = [...ports, { host: '', container: '' }];
  }

  function removePort(index) {
    ports = ports.filter((_, portIndex) => portIndex !== index);
  }

  function hasValue(value) {
    return value !== '' && value !== null && value !== undefined;
  }

  function addVariable() {
    environment = [...environment, { key: '', value: '' }];
  }

  function updateVariable(index, field, event) {
    environment = environment.map((variable, variableIndex) =>
      variableIndex === index
        ? { ...variable, [field]: event.currentTarget.value }
        : variable
    );
  }

  function removeVariable(index) {
    environment = environment.filter((_, variableIndex) => variableIndex !== index);
  }

  function addVolume() {
    volumes = [...volumes, { host: '', container: '' }];
  }

  function updateVolume(index, field, event) {
    volumes = volumes.map((volume, volumeIndex) =>
      volumeIndex === index ? { ...volume, [field]: event.currentTarget.value } : volume
    );
  }

  function removeVolume(index) {
    volumes = volumes.filter((_, volumeIndex) => volumeIndex !== index);
  }

  function importEnvText() {
    envError = '';
    const parsed = [];
    for (const [index, rawLine] of envText.split(/\r?\n/).entries()) {
      const line = rawLine.trim();
      if (!line || line.startsWith('#')) continue;
      const separator = line.indexOf('=');
      if (separator < 1) {
        envError = `Line ${index + 1} must use KEY=VALUE format.`;
        return;
      }
      const key = line.slice(0, separator).trim();
      if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) {
        envError = `Line ${index + 1} has an invalid variable name.`;
        return;
      }
      let value = line.slice(separator + 1).trim();
      if (
        (value.startsWith('"') && value.endsWith('"')) ||
        (value.startsWith("'") && value.endsWith("'"))
      ) {
        value = value.slice(1, -1);
      }
      parsed.push({ key, value });
    }
    if (parsed.length === 0) {
      envError = 'No environment variables found.';
      return;
    }
    environment = parsed;
    envText = '';
  }

  async function loadEnvFile(event) {
    envError = '';
    const input = event.currentTarget;
    const file = input.files?.[0];
    if (!file) return;
    try {
      envText = await file.text();
      importEnvText();
    } catch (error) {
      envError = error instanceof Error ? error.message : 'Could not read the selected file.';
    } finally {
      input.value = '';
    }
  }

  function validateCurrentStep() {
    validationError = '';
    if (step === 1) {
      if (sourceType === 'registry' && (!image.trim() || /\s/.test(image.trim()))) {
        validationError = 'Enter a valid Docker image reference.';
      } else if (sourceType === 'git' && !/^(https?:\/\/|ssh:\/\/|git@)/i.test(repository.trim())) {
        validationError = 'Enter a Git repository URL (HTTPS or SSH).';
      } else if (sourceType === 'git' && (!branch.trim() || !dockerfile.trim())) {
        validationError = 'Branch and Dockerfile path are required.';
      }
    } else if (step === 2) {
      if (envError) {
        validationError = envError;
      } else if (!/^[A-Za-z0-9][A-Za-z0-9_.-]{0,254}$/.test(containerName)) {
        validationError = 'Use a container name with letters, numbers, dots, underscores or hyphens.';
      } else {
        const usedPorts = ports.filter((port) => hasValue(port.host) || hasValue(port.container));
        if (
          usedPorts.some(
            (port) =>
              !/^\d+$/.test(port.host) ||
              !/^\d+$/.test(port.container) ||
              Number(port.host) < 1 ||
              Number(port.host) > 65535 ||
              Number(port.container) < 1 ||
              Number(port.container) > 65535
          )
        ) {
          validationError = 'Port mappings must use port numbers from 1 to 65535.';
        } else {
          const usedVariables = environment.filter((variable) => variable.key || variable.value);
          const keys = usedVariables.map((variable) => variable.key);
          if (usedVariables.some((variable) => !/^[A-Za-z_][A-Za-z0-9_]*$/.test(variable.key))) {
            validationError = 'Environment variable names must start with a letter or underscore.';
          } else if (new Set(keys).size !== keys.length) {
            validationError = 'Environment variable names must be unique.';
          } else if (
            volumes.some(
              (volume) =>
                (volume.host || volume.container) && (!volume.host.trim() || !volume.container.trim())
            )
          ) {
            validationError = 'Complete both paths for every volume mapping.';
          }
        }
      }
    }
    return !validationError;
  }

  function nextStep() {
    if (!validateCurrentStep()) return;
    step += 1;
    validationError = '';
  }

  function previousStep() {
    if (step > 1 && simulationState !== 'running') {
      step -= 1;
      validationError = '';
    }
  }

  function shellQuote(value) {
    return `'${String(value).replace(/'/g, "'\\''")}'`;
  }

  function buildDockerRun() {
    const options = [
      '-d',
      '--name',
      shellQuote(containerName || 'app'),
      '--restart',
      restartPolicy
    ];
    for (const port of ports) {
      if (port.host && port.container) options.push('-p', `${port.host}:${port.container}`);
    }
    for (const variable of environment) {
      if (variable.key) options.push('-e', shellQuote(`${variable.key}=${variable.value}`));
    }
    for (const volume of volumes) {
      if (volume.host && volume.container) {
        options.push('-v', shellQuote(`${volume.host}:${volume.container}`));
      }
    }
    const run = `docker run ${options.join(' ')} ${shellQuote(image || 'IMAGE')}`;
    if (sourceType === 'registry') return run;
    return [
      `git clone --branch ${shellQuote(branch || 'BRANCH')} ${shellQuote(repository || 'REPOSITORY')} ${shellQuote(containerName || 'app')}`,
      `cd ${shellQuote(containerName || 'app')}`,
      `docker build -t ${shellQuote(containerName || 'app')} -f ${shellQuote(dockerfile || './Dockerfile')} .`,
      run.replace(shellQuote(image || 'IMAGE'), shellQuote(containerName || 'app'))
    ].join('\n');
  }

  function yamlQuote(value) {
    return JSON.stringify(String(value));
  }

  function buildCompose() {
    const lines = ['services:', `  ${slug(containerName)}:`, `    container_name: ${yamlQuote(containerName || 'app')}`];
    if (sourceType === 'registry') {
      lines.push(`    image: ${yamlQuote(image || 'IMAGE')}`);
    } else {
      lines.push(`    image: ${yamlQuote(containerName || 'app')}`);
      lines.push('    build:');
      const context = repository
        ? `${repository}${repository.includes('#') ? '' : `#${branch || 'main'}`}`
        : 'REPOSITORY';
      lines.push(`      context: ${yamlQuote(context)}`);
      lines.push(`      dockerfile: ${yamlQuote(dockerfile || './Dockerfile')}`);
    }
    lines.push(`    restart: ${restartPolicy}`);
    const usedPorts = ports.filter((port) => port.host && port.container);
    if (usedPorts.length) {
      lines.push('    ports:');
      usedPorts.forEach((port) => lines.push(`      - ${yamlQuote(`${port.host}:${port.container}`)}`));
    }
    const usedVariables = environment.filter((variable) => variable.key);
    if (usedVariables.length) {
      lines.push('    environment:');
      usedVariables.forEach((variable) =>
        lines.push(`      ${variable.key}: ${yamlQuote(variable.value)}`)
      );
    }
    const usedVolumes = volumes.filter((volume) => volume.host && volume.container);
    if (usedVolumes.length) {
      lines.push('    volumes:');
      usedVolumes.forEach((volume) =>
        lines.push(`      - ${yamlQuote(`${volume.host}:${volume.container}`)}`)
      );
    }
    return lines.join('\n');
  }

  function closeWizard() {
    simulationVersion += 1;
    dispatch('close');
  }

  function handleDialogKeydown(event) {
    if (event.key === 'Escape' && simulationState !== 'running') closeWizard();
  }

  function stageClass(index) {
    if (index < completedStages || simulationState === 'complete') return 'done';
    if (index === activeStage && simulationState === 'running') return 'active';
    return '';
  }

  function wait(milliseconds) {
    return new Promise((resolve) => setTimeout(resolve, milliseconds));
  }

  async function runDemo() {
    if (!validateCurrentStep() || simulationState === 'running') return;
    simulationState = 'running';
    step = 4;
    completedStages = 0;
    activeStage = 0;
    simulationLogs = [
      '[DEMO] UI-only simulation started.',
      '[DEMO] No request is sent to Docker; no container will be created.'
    ];
    const version = ++simulationVersion;
    for (let index = 0; index < stages.length; index += 1) {
      if (version !== simulationVersion) return;
      activeStage = index;
      simulationLogs = [...simulationLogs, `[DEMO] ${stages[index]}…`];
      await wait(650);
      if (version !== simulationVersion) return;
      completedStages = index + 1;
    }
    simulationState = 'complete';
    activeStage = -1;
    simulationLogs = [
      ...simulationLogs,
      '[DEMO] Simulation finished. No Docker command was run and no container was deployed.'
    ];
  }
</script>

<div class="deploy-overlay">
  <div
    bind:this={dialogElement}
    class="deploy-dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby="deploy-title"
    tabindex="-1"
    on:keydown={handleDialogKeydown}
  >
    <header class="dialog-header">
      <div>
        <p class="eyebrow">Docker / Deploy</p>
        <h2 id="deploy-title">Deploy container</h2>
      </div>
      <div class="server-chip"><span></span>{serverLabel}</div>
      <button type="button" class="icon-close" aria-label="Close deploy wizard" on:click={closeWizard}>×</button>
    </header>

    <nav class="stepper" aria-label="Deploy steps">
      {#each ['Source', 'Configure', 'Review', 'Deploy'] as label, index}
        <div class:current={step === index + 1} class:done={step > index + 1} class="step">
          <span class="step-number">{step > index + 1 ? '✓' : index + 1}</span>
          <span>{label}</span>
        </div>
        {#if index < 3}<span class="step-line"></span>{/if}
      {/each}
    </nav>

    <div class="dialog-body">
      {#if step === 1}
        <div class="source-tabs" role="tablist" aria-label="Deployment source">
          <button
            type="button"
            class:active={sourceType === 'registry'}
            role="tab"
            aria-selected={sourceType === 'registry'}
            on:click={() => (sourceType = 'registry')}
          >Docker registry</button>
          <button
            type="button"
            class:active={sourceType === 'git'}
            role="tab"
            aria-selected={sourceType === 'git'}
            on:click={() => (sourceType = 'git')}
          >Git repository</button>
        </div>

        {#if sourceType === 'registry'}
          <label class="field">
            <span>Image <small>e.g. nginx:alpine</small></span>
            <input
              list="docker-image-options"
              value={image}
              on:input={updateImage}
              placeholder="nginx:alpine"
              autocomplete="off"
            />
            <datalist id="docker-image-options">
              {#each imageChoices as choice (choice)}<option value={choice}></option>{/each}
            </datalist>
          </label>
          <div class="field">
            <span>Registry credentials</span>
            <div class="inline-field">
              <select disabled aria-label="Registry credentials">
                <option>No saved credentials</option>
              </select>
              <button type="button" class="secondary-button" disabled title="Credential management is not available in the backend yet.">Add token</button>
            </div>
            <small class="hint">Credential management is not available yet. Do not enter or store tokens in this demo.</small>
          </div>
          {#if imagesLoading}
            <p class="hint" role="status">Loading images from the selected server…</p>
          {:else if imagesError}
            <p class="inline-error" role="alert">Could not load existing images: {imagesError}</p>
          {:else if images.length > 0}
            <p class="hint">Existing server images are available as suggestions.</p>
          {/if}
        {:else}
          <label class="field">
            <span>Repository URL</span>
            <input value={repository} on:input={updateRepository} placeholder="https://github.com/example/app.git" autocomplete="url" />
          </label>
          <div class="field-grid">
            <label class="field">
              <span>Branch</span>
              <input bind:value={branch} placeholder="main" />
            </label>
            <label class="field">
              <span>Dockerfile path</span>
              <input bind:value={dockerfile} placeholder="./Dockerfile" />
            </label>
          </div>
          <p class="hint">Git clone and image build need a deploy API that is not available yet.</p>
        {/if}
      {:else if step === 2}
        <label class="field">
          <span>Container name</span>
          <input value={containerName} on:input={updateContainerName} placeholder="my-app" />
        </label>

        <div class="section-title"><span>Ports</span><small>HOST → CONTAINER</small></div>
        {#each ports as port, index (index)}
          <div class="mapping-row">
            <input aria-label={`Host port ${index + 1}`} type="number" min="1" max="65535" bind:value={port.host} placeholder="8080" />
            <span class="mapping-arrow">→</span>
            <input aria-label={`Container port ${index + 1}`} type="number" min="1" max="65535" bind:value={port.container} placeholder="80" />
            {#if ports.length > 1}
              <button type="button" class="remove-row" aria-label={`Remove port mapping ${index + 1}`} on:click={() => removePort(index)}>×</button>
            {/if}
          </div>
        {/each}
        <button type="button" class="text-button" on:click={addPort}>＋ Add port</button>

        <div class="section-title env-title"><span>Environment variables</span><button type="button" class="text-button" on:click={addVariable}>＋ Add variable</button></div>
        {#each environment as variable, index (index)}
          <div class="mapping-row env-row">
            <input aria-label={`Variable name ${index + 1}`} value={variable.key} on:input={(event) => updateVariable(index, 'key', event)} placeholder="KEY" />
            <span class="mapping-arrow">=</span>
            <input aria-label={`Variable value ${index + 1}`} value={variable.value} on:input={(event) => updateVariable(index, 'value', event)} placeholder="value" />
            {#if environment.length > 1}
              <button type="button" class="remove-row" aria-label={`Remove variable ${index + 1}`} on:click={() => removeVariable(index)}>×</button>
            {/if}
          </div>
        {/each}

        <details class="env-import">
          <summary>Import .env file or paste text</summary>
          <textarea bind:value={envText} rows="4" placeholder="KEY=value&#10;ANOTHER_KEY=another value"></textarea>
          <div class="import-actions">
            <label class="file-button">Choose .env file<input type="file" accept=".env,text/plain" on:change={loadEnvFile} /></label>
            <button type="button" class="secondary-button" on:click={importEnvText}>Import text</button>
          </div>
          {#if envError}<p class="inline-error" role="alert">{envError}</p>{/if}
          <p class="hint">Environment values stay in this browser session and are not sent to the backend.</p>
        </details>

        <details class="advanced" bind:open={showAdvanced}>
          <summary>Advanced options</summary>
          <div class="section-title"><span>Volumes</span><button type="button" class="text-button" on:click={addVolume}>＋ Add volume</button></div>
          {#each volumes as volume, index (index)}
            <div class="mapping-row">
              <input aria-label={`Host path ${index + 1}`} value={volume.host} on:input={(event) => updateVolume(index, 'host', event)} placeholder="/host/path" />
              <span class="mapping-arrow">→</span>
              <input aria-label={`Container path ${index + 1}`} value={volume.container} on:input={(event) => updateVolume(index, 'container', event)} placeholder="/container/path" />
              <button type="button" class="remove-row" aria-label={`Remove volume ${index + 1}`} on:click={() => removeVolume(index)}>×</button>
            </div>
          {/each}
          <label class="field restart-field">
            <span>Restart policy</span>
            <select bind:value={restartPolicy}>
              <option value="unless-stopped">unless-stopped</option>
              <option value="always">always</option>
              <option value="on-failure">on-failure</option>
              <option value="no">no</option>
            </select>
          </label>
        </details>
      {:else if step === 3}
        <div class="review-summary">
          <span>{serverLabel}</span>
          <span>{sourceType === 'registry' ? 'Docker image' : 'Git build'}</span>
          <span>{containerName || 'app'}</span>
        </div>
        <div class="preview-tabs" role="tablist" aria-label="Deployment preview format">
          <button type="button" class:active={previewType === 'run'} role="tab" aria-selected={previewType === 'run'} on:click={() => (previewType = 'run')}>docker run</button>
          <button type="button" class:active={previewType === 'compose'} role="tab" aria-selected={previewType === 'compose'} on:click={() => (previewType = 'compose')}>docker-compose.yml</button>
        </div>
        <pre class="preview-code"><code>{previewType === 'run' ? dockerRunPreview : composePreview}</code></pre>
        <p class="demo-notice" role="note"><strong>Preview only.</strong> The backend has no image pull, build or container-create API. The next step is a UI-only demo and will not run these commands.</p>
      {:else}
        <div class="simulation-banner">
          <span class="demo-badge">DEMO SIMULATION</span>
          <span>No Docker commands are being executed.</span>
        </div>
        <div class="stage-list">
          {#each stages as stage, index}
            <div class="stage-card" class:active={stageClass(index) === 'active'} class:done={stageClass(index) === 'done'}>
              <span class="stage-indicator">{stageClass(index) === 'done' ? '✓' : stageClass(index) === 'active' ? '◌' : index + 1}</span>
              <span>{stage}</span>
            </div>
          {/each}
        </div>
        <div class="terminal" aria-label="Demo simulation log" aria-live="polite">
          {#each simulationLogs as line, index (index)}
            <p class:success={line.startsWith('[DEMO] Simulation finished')}>{line}</p>
          {/each}
        </div>
        {#if simulationState === 'complete'}
          <p class="simulation-result" role="status">Simulation complete. No container was deployed. Your real container list is unchanged.</p>
        {/if}
      {/if}
      {#if validationError}<p class="inline-error form-error" role="alert">{validationError}</p>{/if}
    </div>

    <footer class="dialog-footer">
      {#if step < 4}
        <button type="button" class="cancel-button" on:click={closeWizard}>Cancel</button>
        <div class="footer-actions">
          {#if step > 1}<button type="button" class="secondary-button" on:click={previousStep}>Back</button>{/if}
          {#if step < 3}
            <button type="button" class="primary-button" on:click={nextStep}>Next</button>
          {:else}
            <button type="button" class="primary-button" on:click={runDemo}>Start demo</button>
          {/if}
        </div>
      {:else if simulationState === 'complete'}
        <span class="footer-note">Demo only — not deployed</span>
        <button type="button" class="primary-button" on:click={() => dispatch('complete')}>Done</button>
      {:else}
        <button type="button" class="cancel-button" on:click={closeWizard}>Cancel</button>
        {#if simulationState === 'idle'}
          <button type="button" class="primary-button" on:click={runDemo}>Start demo</button>
        {:else}
          <span class="footer-note">Running UI simulation…</span>
        {/if}
      {/if}
    </footer>
  </div>
</div>

<style>
  .deploy-overlay {
    position: fixed;
    z-index: 1000;
    inset: 0;
    display: grid;
    place-items: center;
    padding: 20px;
    background: rgba(5, 7, 10, .78);
    backdrop-filter: blur(3px);
  }

  .deploy-dialog {
    position: relative;
    display: flex;
    flex-direction: column;
    width: min(940px, 100%);
    max-height: min(900px, calc(100vh - 40px));
    overflow: hidden;
    border: 1px solid var(--synex-border-strong);
    border-radius: 16px;
    background: var(--synex-bg-surface);
    box-shadow: 0 24px 80px rgba(0, 0, 0, .48);
    color: var(--synex-text-primary);
    font-family: var(--font-host);
    text-align: left;
  }

  .dialog-header {
    display: flex;
    align-items: center;
    gap: 16px;
    min-height: 78px;
    padding: 16px 24px;
    border-bottom: 1px solid var(--synex-border-default);
  }

  .dialog-header > div:first-child {
    margin-right: auto;
  }

  .eyebrow {
    margin: 0 0 2px;
    color: var(--synex-accent);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: .08em;
    text-transform: uppercase;
  }

  h2 {
    margin: 0;
    font-size: 21px;
    font-weight: 600;
  }

  .server-chip {
    max-width: 260px;
    overflow: hidden;
    padding: 5px 10px;
    border: 1px solid var(--synex-border-strong);
    border-radius: 20px;
    color: var(--synex-text-secondary);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .server-chip span {
    display: inline-block;
    width: 7px;
    height: 7px;
    margin-right: 7px;
    border-radius: 50%;
    background: var(--synex-ok);
  }

  .icon-close {
    width: 32px;
    height: 32px;
    border: 1px solid var(--synex-border-default);
    border-radius: 7px;
    color: var(--synex-text-secondary);
    font-size: 22px;
    line-height: 1;
  }

  .icon-close:hover,
  .remove-row:hover {
    border-color: var(--synex-danger-fg);
    color: var(--synex-danger-fg);
  }

  .stepper {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 22px 26px 18px;
  }

  .step {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--synex-text-muted);
    font-size: 13px;
    font-weight: 600;
    white-space: nowrap;
  }

  .step-number {
    display: grid;
    flex: 0 0 34px;
    width: 34px;
    height: 34px;
    place-items: center;
    border: 1px solid var(--synex-border-strong);
    border-radius: 50%;
    background: #303741;
    color: var(--synex-text-primary);
    font-size: 14px;
  }

  .step.current {
    color: var(--synex-text-primary);
  }

  .step.current .step-number {
    border-color: var(--synex-accent);
    background: var(--synex-bg-active);
    color: var(--synex-accent);
  }

  .step.done .step-number {
    border-color: var(--synex-ok);
    background: var(--synex-ok-bg);
    color: var(--synex-ok);
  }

  .step-line {
    flex: 1 1 30px;
    height: 1px;
    background: var(--synex-border-strong);
  }

  .dialog-body {
    flex: 1 1 auto;
    min-height: 0;
    overflow: auto;
    padding: 4px 28px 24px;
  }

  .source-tabs,
  .preview-tabs {
    display: flex;
    gap: 8px;
    margin-bottom: 22px;
    border-bottom: 1px solid var(--synex-border-default);
  }

  .source-tabs button,
  .preview-tabs button {
    padding: 10px 14px;
    border-bottom: 2px solid transparent;
    color: var(--synex-text-secondary);
    font-weight: 600;
  }

  .source-tabs button.active,
  .preview-tabs button.active {
    border-bottom-color: var(--synex-accent);
    color: var(--synex-accent);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 7px;
    margin-bottom: 16px;
    color: var(--synex-text-secondary);
    font-size: 13px;
    font-weight: 500;
  }

  .field > span small,
  .field > small {
    margin-left: 6px;
    color: var(--synex-text-muted);
    font-size: 11px;
    font-weight: 400;
  }

  .field input,
  .field select,
  .mapping-row input,
  .env-import textarea {
    width: 100%;
    min-width: 0;
    min-height: 42px;
    padding: 9px 12px;
    border: 1px solid var(--synex-border-strong);
    border-radius: 8px;
    outline: none;
    background: #1b2028;
    color: var(--synex-text-primary);
    font: inherit;
    font-size: 13px;
  }

  .field input:focus,
  .field select:focus,
  .mapping-row input:focus,
  .env-import textarea:focus {
    border-color: var(--synex-accent);
  }

  .field input::placeholder,
  .mapping-row input::placeholder,
  .env-import textarea::placeholder {
    color: var(--synex-text-muted);
  }

  .field-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 16px;
  }

  .inline-field {
    display: flex;
    gap: 10px;
  }

  .inline-field select {
    flex: 1;
  }

  .hint {
    margin: 8px 0;
    color: var(--synex-text-muted);
    font-size: 12px;
  }

  .inline-error {
    margin: 8px 0;
    color: var(--synex-danger-fg);
    font-size: 13px;
  }

  .section-title {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 18px 0 8px;
    color: var(--synex-text-secondary);
    font-size: 13px;
    font-weight: 600;
    text-transform: uppercase;
  }

  .section-title small {
    color: var(--synex-text-muted);
    font-size: 11px;
    font-weight: 400;
  }

  .mapping-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 24px minmax(0, 1fr) 32px;
    align-items: center;
    gap: 10px;
    margin: 8px 0;
  }

  .mapping-arrow {
    color: var(--synex-text-muted);
    text-align: center;
  }

  .remove-row {
    width: 30px;
    height: 30px;
    border: 1px solid var(--synex-border-default);
    border-radius: 7px;
    color: var(--synex-text-muted);
    font-size: 18px;
  }

  .text-button {
    color: var(--synex-accent);
    font-size: 13px;
  }

  .text-button:hover {
    color: var(--synex-accent-hover);
  }

  .env-title {
    justify-content: space-between;
    margin-top: 24px;
  }

  .env-import,
  .advanced {
    margin-top: 18px;
    padding-top: 12px;
    border-top: 1px solid var(--synex-border-default);
    color: var(--synex-text-secondary);
    font-size: 13px;
  }

  .env-import summary,
  .advanced summary {
    cursor: pointer;
    color: var(--synex-text-secondary);
  }

  .env-import textarea {
    display: block;
    margin-top: 12px;
    resize: vertical;
    font-family: var(--font-mono);
  }

  .import-actions {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 10px;
  }

  .file-button {
    display: inline-flex;
    align-items: center;
    min-height: 34px;
    padding: 6px 11px;
    border: 1px solid var(--synex-border-strong);
    border-radius: 7px;
    color: var(--synex-text-secondary);
    cursor: pointer;
  }

  .file-button input {
    display: none;
  }

  .advanced {
    padding-bottom: 4px;
  }

  .advanced[open] .section-title {
    margin-top: 16px;
  }

  .restart-field {
    max-width: 320px;
    margin-top: 18px;
  }

  .review-summary {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 14px;
  }

  .review-summary span,
  .demo-badge {
    padding: 5px 10px;
    border: 1px solid var(--synex-border-strong);
    border-radius: 20px;
    background: #252b34;
    color: var(--synex-text-secondary);
    font-size: 12px;
  }

  .preview-tabs {
    justify-content: center;
    margin: 0 0 12px;
  }

  .preview-code {
    min-height: 230px;
    max-height: 340px;
    overflow: auto;
    margin: 0;
    padding: 18px;
    border: 1px solid var(--synex-border-strong);
    border-radius: 10px;
    background: #0e1117;
    color: #d7dce4;
    font: 12px/1.65 var(--font-mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .demo-notice {
    margin: 12px 0 0;
    padding: 10px 12px;
    border: 1px solid rgba(255, 123, 0, .42);
    border-radius: 8px;
    background: rgba(255, 123, 0, .08);
    color: var(--synex-text-secondary);
    font-size: 12px;
  }

  .demo-notice strong {
    color: var(--synex-accent);
  }

  .simulation-banner {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 18px;
    color: var(--synex-warning);
    font-size: 13px;
  }

  .demo-badge {
    border-color: var(--synex-accent);
    background: var(--synex-bg-active);
    color: var(--synex-accent);
    font-size: 10px;
    font-weight: 700;
    letter-spacing: .06em;
  }

  .stage-list {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 10px;
    margin-bottom: 14px;
  }

  .stage-card {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 70px;
    padding: 12px;
    border: 1px solid var(--synex-border-default);
    border-radius: 9px;
    background: #1b2028;
    color: var(--synex-text-secondary);
    font-size: 12px;
  }

  .stage-card.active {
    border-color: var(--synex-accent);
    background: var(--synex-bg-active);
    color: var(--synex-text-primary);
  }

  .stage-card.done {
    border-color: var(--synex-ok);
    background: var(--synex-ok-bg);
  }

  .stage-indicator {
    flex: 0 0 23px;
    color: var(--synex-text-muted);
  }

  .stage-card.active .stage-indicator {
    color: var(--synex-accent);
  }

  .stage-card.done .stage-indicator {
    color: var(--synex-ok);
  }

  .terminal {
    min-height: 160px;
    max-height: 280px;
    overflow: auto;
    padding: 14px 16px;
    border: 1px solid var(--synex-border-strong);
    border-radius: 9px;
    background: #0b0e12;
    color: #c8d0dc;
    font: 11px/1.7 var(--font-mono);
  }

  .terminal p {
    margin: 0;
  }

  .terminal .success,
  .simulation-result {
    color: var(--synex-ok);
  }

  .simulation-result {
    margin: 12px 0 0;
    font-size: 13px;
  }

  .form-error {
    margin-top: 14px;
  }

  .dialog-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 70px;
    padding: 14px 24px;
    border-top: 1px solid var(--synex-border-default);
  }

  .footer-actions {
    display: flex;
    gap: 10px;
    margin-left: auto;
  }

  .cancel-button,
  .secondary-button,
  .primary-button {
    min-height: 38px;
    padding: 7px 14px;
    border: 1px solid var(--synex-border-strong);
    border-radius: 8px;
    font-size: 13px;
    font-weight: 600;
  }

  .cancel-button {
    border-color: var(--synex-danger);
    color: var(--synex-danger-fg);
  }

  .cancel-button:hover {
    background: var(--synex-danger-bg);
  }

  .secondary-button {
    color: var(--synex-text-secondary);
  }

  .secondary-button:disabled {
    cursor: not-allowed;
    opacity: .48;
  }

  .primary-button {
    min-width: 104px;
    border-color: var(--synex-ok);
    background: var(--synex-ok-bg);
    color: var(--synex-ok);
  }

  .primary-button:hover:not(:disabled) {
    background: rgba(18, 169, 63, .22);
  }

  .footer-note {
    color: var(--synex-warning);
    font-size: 12px;
  }

  button:focus-visible,
  input:focus-visible,
  select:focus-visible,
  textarea:focus-visible,
  summary:focus-visible {
    outline: 2px solid var(--synex-accent);
    outline-offset: 2px;
  }

  @media (max-width: 700px) {
    .deploy-overlay {
      padding: 8px;
    }

    .deploy-dialog {
      max-height: calc(100vh - 16px);
    }

    .dialog-header {
      flex-wrap: wrap;
      padding: 12px 16px;
    }

    .server-chip {
      order: 2;
      max-width: calc(100% - 48px);
    }

    .icon-close {
      margin-left: auto;
    }

    .stepper {
      gap: 5px;
      padding: 15px 12px;
    }

    .step {
      flex-direction: column;
      gap: 4px;
      font-size: 10px;
    }

    .step-number {
      flex-basis: 30px;
      width: 30px;
      height: 30px;
    }

    .dialog-body {
      padding: 4px 16px 18px;
    }

    .stage-list {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }

  @media (max-width: 450px) {
    .field-grid {
      grid-template-columns: 1fr;
      gap: 0;
    }

    .mapping-row {
      grid-template-columns: minmax(0, 1fr) 18px minmax(0, 1fr) 26px;
      gap: 5px;
    }

    .mapping-row input {
      padding: 8px;
    }

    .dialog-footer {
      padding: 12px 16px;
    }

    .stage-card {
      padding: 9px;
      font-size: 11px;
    }
  }
</style>
