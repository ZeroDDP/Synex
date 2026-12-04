# Synex Frontend

**English** · [Русский](README.ru.md)

The Synex interface runs in a desktop WebView or a browser. It uses Svelte and Vite, connects to the local FastAPI backend over HTTP and WebSocket, and uses xterm for the SSH terminal. The backend starts the Rust worker and manages SSH credentials and remote operations.

## What you can do

| Screen | Available in v0.7.0 |
|---|---|
| Dashboard | Select a server and view live metrics and its connection status. The development setup can use demo metrics. |
| Servers | Open and close SSH sessions, reuse saved profiles and connect to the same host and port under different usernames. |
| Terminal | Run commands across SSH tabs, use history and completion, and restore recent output after reconnecting. This screen uses the command-mode WebSocket. |
| Files | Browse a remote directory on an active SSH session and search for files. |
| Docker | Select an SSH session, inspect containers and resource usage, run container actions and read recent logs. |
| Logs and Alerts | Read the remote system journal and track active alerts. |

Navigation, menus and status changes use transitions that respect the operating system's reduced-motion preference.

## Start the development environment

Use Node.js 22.12 or newer with npm, Python 3.12 and uv. Start each block in a separate terminal from the repository root. See the [launch guide](../RUNNING.md) if the worker for your platform needs a local build.

**Terminal 1 — FastAPI and the Rust worker**

```sh
cd backend
uv sync --locked
uv run python -m app.main
```

Open [the backend health endpoint](http://127.0.0.1:8000/api/health) and check that `status` is `ok` and `worker.connected` is `true`.

**Terminal 2 — Vite**

```sh
cd frontend
npm ci
npm run dev
```

Open [http://localhost:5173](http://localhost:5173). By default the dev frontend calls `http://127.0.0.1:8000`. Run `npm ci` after switching to a branch with a changed lockfile or if Vite reports a missing package such as `string-width`.

### Local settings

| Setting | File | Purpose |
|---|---|---|
| `VITE_BACKEND_URL` | `frontend/.env.local` | Overrides the API base URL. For a backend on port 8123, set `VITE_BACKEND_URL=http://127.0.0.1:8123`. |
| `PORT` | `backend/.env` | Changes the backend port. Update the Vite URL to point to the same port when using the dev server. |
| `ALLOWED_ORIGINS` | `backend/.env` | Adds a custom UI origin, including its scheme and port. The default configuration accepts Vite on port 5173. |
| `WS_FAKE_METRICS` | `backend/.env` | Set to `true` to try the Dashboard with demo metrics and no SSH server. |
| `DEBUG` | `backend/.env` | Set to `true` to enable Swagger at `/api/docs` and see the HTTP request and response schemas. |

Restart the service that reads the setting after editing the file. Vite exposes `VITE_*` values to browser code, so keep SSH keys, passwords and other secrets in the backend.

## Build and run the desktop UI

Run from the repository root:

```sh
cd frontend
npm ci
npm run build
cd ../backend
uv run python -m app.desktop
```

Vite writes the build to `frontend/dist/`. The desktop launcher serves it through FastAPI and opens the app window when the required WebView runtime is available. To explicitly open it in a browser, use `uv run python -m app.desktop --browser`. The built UI normally uses the same origin as the backend for HTTP and WebSocket traffic. A standalone `npm run preview` only serves static assets. For native window dependencies and downloadable builds, see the [launch guide](../RUNNING.md) and [packaging guide](../packaging/README.md).

## Code and backend integration

| Path | Responsibility |
|---|---|
| `src/App.svelte`, `src/lib/Sidebar.svelte` | App shell, navigation and shared notifications |
| `src/lib/pages/` | Screen components for monitoring, SSH, Docker, files, logs and alerts |
| `src/lib/SshConnect.svelte`, `src/lib/sshIdentity.js` | SSH form, saved profiles and server or login identity |
| `src/lib/sshRecovery.js` | Restores eligible SSH sessions after reconnecting to the backend |
| `src/lib/api/config.js`, `src/lib/ws.js`, `src/lib/stores.js` | API addresses, WebSocket events and shared UI state |
| `src/app.css`, `src/lib/motion.js`, `public/icons/` | Shared styles, reduced-motion handling and icons |

Use the API base URL from `src/lib/api/config.js`. The shared `/ws` connection receives backend events such as metrics, alerts and SSH session changes. The Terminal has a separate `/api/ssh/sessions/{id}/ws` connection. It uses `since` to replay missed output after reconnecting. Keep the saved profile ID, the live SSH session ID and the server identity distinct when updating selection or recovery logic.

In a browser, **Browse** uses a file input. If the browser provides the key contents without a local path, the form imports the key into the backend vault. An absolute path can also be entered manually. To connect the desktop Browse button to the operating system's file dialog, use the [native SSH key picker contract](../packaging/README.md#native-ssh-key-picker).

## Before opening a pull request

1. Run `npm run build` from `frontend/`.
2. Start the backend and check that the dashboard reconnects after a backend restart. With demo metrics enabled, confirm that updates resume.
3. For navigation or animation changes, switch quickly between screens. Check that the Terminal stays usable, menus return focus as expected and switching works with reduced motion enabled and disabled.
4. For SSH-related changes, use a test server. Verify a saved connection, switching between usernames on the same host and how the UI handles a closed session.
5. For integration changes, try the built UI from `app.desktop --browser` as well as Vite. Verify the requests and WebSocket frames using the browser's Network tab.

If the backend health endpoint works but the UI stays offline, check the actual request URL and the backend log for `forbidden_origin`. If a screen reports a disabled or unavailable module, check the plugin status at `/api/plugins`. See [troubleshooting](../RUNNING.md#troubleshooting) for more cases.

## Remaining frontend work

- Connect xterm to the [interactive PTY API](../RUNNING.md#interactive-ssh-terminal-api). Handle raw input, resize, Ctrl+C and terminal closure. Check interactive applications such as `top` with a test server.
- Wire desktop **Browse** to `choose_ssh_key()`, keep the current selection on cancellation and retain the browser file input fallback.
- Add Docker log following. Resume from `next_since` and show when the backend flags the replay as truncated.
- Build the Git screen and the external plugin installation and permissions flow. The [external plugin API](../RUNNING.md#external-plugins) requires a compatible plugin host for installation.

See the [changelog](../CHANGELOG.md) for release history and the [contribution guide](../CONTRIBUTING.md) for the branch and pull request workflow.
