# Running Synex

**English** | [Русский](RUNNING.ru.md)

How to install and run the app on your machine: backend and UI together. Backend
details: [backend/README.md](backend/README.md).

## What it consists of

| Part | Folder | Address | What it does |
|---|---|---|---|
| backend | `backend/` | http://127.0.0.1:8000 | FastAPI: API, WebSocket `/ws`, plugins (SSH, keys, connections, monitoring, SFTP files, Docker, Git) |
| worker | `core/` | — | Rust program `synex_worker`: SSH, SFTP and server metrics. The backend starts it on its own |
| UI | `frontend/` | http://localhost:5173 | Svelte + Vite. Talks to the backend over WebSocket `/ws` and HTTP |

A prebuilt worker for Windows x64 and Linux x86_64 is in the repository. On macOS, ARM
and older Linux you have to build it (see
[Worker on macOS, ARM and older Linux](#worker-on-macos-arm-and-older-linux)).

## Run a downloaded build

Choose the OS and CPU architecture on [GitHub Releases](https://github.com/ZeroDDP/Synex/releases). Verify the archive against `SHA256SUMS.txt` from that release. The bundled MIT license requires no activation.

- **Windows 10/11 x64.** Extract the entire ZIP and run `Synex.exe`, or use the setup executable if available. The app window uses WebView2. Use `& .\Synex.exe --browser` for browser mode. SmartScreen may warn about builds without Authenticode.
- **Linux x86_64.** On Ubuntu 22.04, Debian 12 and compatible systems, extract `linux-x64.tar.gz`. Install GTK and WebKitGTK from your distribution and run `./Synex` from the extracted directory to open the desktop window. Run `sh install.sh` to add an application menu entry. For ARM or a different libc, build the worker on that system and run from source.
- **macOS.** Use `macos-arm64.zip` on Apple Silicon and `macos-x64.zip` on Intel. CI builds and checks both on macOS 15. Extract the ZIP. To update, quit Synex and move the old application out of Applications first. App data is stored separately.

On Debian and Ubuntu, install the runtime libraries once:

```bash
sudo apt install libgirepository-1.0-1 gir1.2-gtk-3.0 gir1.2-webkit2-4.1
```

Run `./Synex` without flags from a graphical session. To use your browser, pass `./Synex --browser`. If the display or WebKitGTK is unavailable, open `http://127.0.0.1:8000` while Synex is running.

For an official macOS build with a verified checksum, run the following as your regular user:

```bash
mv "$HOME/Downloads/Synex.app" /Applications/
codesign --verify --deep --strict --verbose=2 /Applications/Synex.app
xattr -dr com.apple.quarantine /Applications/Synex.app
open /Applications/Synex.app
```

Run each command in order and continue after the signature check succeeds. If needed, use `~/Applications` and adjust the paths. Start the GUI from your own login session without `sudo`.

If the app fails to launch, inspect the bundle:

```bash
app=/Applications/Synex.app
"$app/Contents/MacOS/Synex" --version
file "$app/Contents/MacOS/Synex"
lipo -info "$app/Contents/MacOS/Synex"
codesign -dv --verbose=4 "$app"
codesign --verify --deep --strict --verbose=2 "$app"
spctl -a -vvv -t exec "$app"
xattr -l "$app"
```

A version response confirms the executable starts. Check LaunchServices, Gatekeeper and `~/Library/Application Support/Synex/logs/synex.log` if the window still fails. For `Killed: 9`, check the signature first. A dyld `incompatible architecture` error points to the executable or a library. Gatekeeper can reject an ad-hoc signature even when `codesign` verifies it. Trusted distribution requires Developer ID and notarization.

## What to install

| Program | Needed for | Check |
|---|---|---|
| Python 3.12 and [uv](https://docs.astral.sh/uv/getting-started/installation/) | backend | `uv --version` |
| [Node.js](https://nodejs.org/) 22.12+ with npm | UI | `node --version` |
| Git | code | `git --version` |
| [Rust](https://rustup.rs/) (cargo) | only if the prebuilt worker does not fit | `cargo --version` |

If Python 3.12 is missing, uv installs it on the first `uv sync`.

## First run (once)

**PowerShell** (Windows):

```powershell
git clone https://github.com/ZeroDDP/Synex.git
cd Synex\backend
uv sync
Copy-Item .env.example .env
cd ..\frontend
npm ci
cd ..
```

**bash** (Linux, macOS):

```bash
git clone https://github.com/ZeroDDP/Synex.git
cd Synex/backend
uv sync
cp .env.example .env
cd ../frontend
npm ci
cd ..
```

`uv sync` installs the backend dependencies into `backend/.venv`, `npm ci` installs the UI
dependencies into `frontend/node_modules` exactly as pinned in `package-lock.json`. Neither
folder goes into git.

## Running

You need two terminals, both started from the repository root.

Terminal 1, backend:

**PowerShell** (Windows):

```powershell
cd backend
uv run python -m app.main
```

**bash** (Linux, macOS):

```bash
cd backend
uv run python -m app.main
```

The backend is ready when the log shows `Application startup complete` and
`Uvicorn running on http://127.0.0.1:8000`. Check: open
http://127.0.0.1:8000/api/health, it shows `"status": "ok"` and `"connected": true` for the worker.

Terminal 2, UI:

**PowerShell** (Windows):

```powershell
cd frontend
npm run dev
```

**bash** (Linux, macOS):

```bash
cd frontend
npm run dev
```

Open http://localhost:5173. The dev server must run on port 5173 exactly: the backend
accepts UI pages only from http://localhost:5173 and http://127.0.0.1:5173.

To stop: Ctrl+C in both terminals. On shutdown the backend closes the SSH sessions and
stops the worker.

### As an app (one window, no dev server)

Build the UI once and start the launcher: it runs the backend, which serves the built UI,
and opens it in a window (with pywebview) or in the browser.

**PowerShell** (Windows):

```powershell
cd frontend
npm run build
cd ..\backend
uv run python -m app.desktop             # --browser: always the browser; --headless: no UI
```

**bash** (Linux, macOS):

```bash
cd frontend
npm run build
cd ../backend
uv run python -m app.desktop             # --browser: always the browser; --headless: no UI
```

Ready-made builds for Windows, Linux and macOS and how to build them:
[packaging/README.md](packaging/README.md).

## What already works

The UI connects to the `/ws` stream and shows metrics on the Dashboard for servers with an
open SSH session. Terminal and Files use active SSH sessions. Files queries only the current directory.

In Files, select an active SSH session. Use the breadcrumbs or `..` to go up. To upload, choose **+ → Upload file** or drag files from your computer onto the table or a folder row. To move a remote file or directory, drag its row to a destination in the tree, table or breadcrumbs. An existing name returns a conflict (HTTP 409).

The row's download button opens the system Save dialog in the desktop app. Files shows the transfer after you choose a path. Cancel the dialog to leave the transfer unstarted. Choose a different name if the destination already exists. With `--browser`, your browser saves the file.

You can check the backend without the UI:

- http://127.0.0.1:8000/api/health: state of the backend and the worker;
- http://127.0.0.1:8000/api/plugins: which plugins are loaded. A plugin can be disabled and
  enabled without restarting the backend: `POST /api/plugins/docker/disable` and
  `POST /api/plugins/docker/enable` (from Swagger; in PowerShell
  `Invoke-RestMethod -Method Post http://127.0.0.1:8000/api/plugins/docker/disable`, in bash
  `curl -X POST http://127.0.0.1:8000/api/plugins/docker/disable`). The choice is remembered:
  a disabled plugin stays disabled after a backend restart;
- with `DEBUG=true` in `backend/.env`, Swagger is at http://127.0.0.1:8000/api/docs. There you
  can save a connection (`POST /api/connections`), open an SSH session
  (`POST /api/connections/{id}/connect`; the first time the answer is 409 with the server key
  fingerprint: confirm it with `POST /api/ssh/known-hosts` and connect again), run a command
  (`POST /api/ssh/sessions/{id}/exec`), browse the server's files
  (`GET /api/sftp/sessions/{id}/list`) and containers
  (`GET /api/docker/sessions/{id}/containers`);
- the UI stream: in the browser console on the page http://127.0.0.1:8000/api/health

  ```js
  const ws = new WebSocket("ws://127.0.0.1:8000/ws");
  ws.onmessage = (e) => console.log(JSON.parse(e.data));
  ```

  Metrics (`metrics`) arrive every 500 ms; a server appears in them once an SSH session to
  it is open. Without an SSH server: `WS_FAKE_METRICS=true` in `backend/.env`, then the
  stream contains the test server `demo.synex.local`.

### SSH private keys

Enter the absolute key path in **SSH Key** and fill in **Passphrase** if required. Browser **Browse** uses the file input and imports the key into the key vault when the browser cannot provide a local path. The desktop exposes a [native bridge](packaging/README.md#native-ssh-key-picker) for wiring Browse to the OS dialog.

To start on another loopback port, pass `--port 8123`. An explicit argument overrides `PORT` from both the environment and `synex.env`.

### Git on a remote server

Enable the Git plugin, open an SSH session, and use the routes under `/api/git/sessions/{id}`. The worker runs Git on the remote server, so that server needs Git and access to its repository remote. The Synex login key is never forwarded to the remote Git process. With `DEBUG=true`, the status, log, fetch, pull and deploy routes are available in Swagger at `/api/docs`.

For example, query `/api/git/sessions/{id}/status?path=%7E%2Fapp` for `~/app`. Fetch refreshes the remote-tracking refs. Pull and deploy use `git pull --ff-only`. Deploy can also run a trusted command in the repository after pull. Check `ok`, `command.exit_code` and `command.timed_out` even when the response is HTTP 200.

`GIT_TIMEOUT` sets the limit for each Git command in status, log, fetch and pull. The worker accepts whole seconds from 1 to 3600. The Git steps inside deploy use the worker's 120-second default. The deploy request's `timeout` applies to the optional command only.

### Docker deployment

On the server, install Docker Engine and Docker Compose v2. The SSH user needs permission to use Docker, and the server needs access to the image registry or Git repository. Configure any required credentials on the server.

In Synex, open an SSH session and go to **Docker → Deploy**. Choose a registry image or a Git repository with a branch and Dockerfile. Set the container name, ports, environment variables, bind mounts and restart policy as needed. Review the configuration and select **Start deploy**. The wizard displays each command's result once the request completes. After success, check the container and its logs in Docker.

To deploy an existing Compose project from a directory on the server, call `POST /api/docker/sessions/{id}/deploy`. The wizard uses `POST /api/docker/sessions/{id}/deploy/container`. In either response, check `ok` and each item in `steps` even when HTTP returns 200. With `DEBUG=true` and the Docker plugin enabled, see both routes at `/api/docs` and the schema at `/api/openapi.json` on the backend port.

### Interactive SSH terminal API

Open an SSH session and select it in **Terminal**. The tab runs the remote shell. In Bash, ↑ and ↓ browse command history, while ← and → move the cursor. To check a password prompt, run `sudo -v` on a test account with sudo access. The server applies its sudo policy and handles password entry. Use Ctrl+C to interrupt the running program.

In v0.8.6, switching terminal tabs starts a new shell when you return to the previous tab. Closing the last tab can leave its PTY attached. To close that PTY, type `exit` before closing the tab.

For direct access from a WebSocket client, start Synex with the bundled or a current Core worker, open an SSH session and connect to `/api/ssh/sessions/{id}/pty?cols=80&rows=24`. With a worker that predates PTY, the endpoint responds with `ssh_pty_unsupported`. Windows Credential Manager, macOS Keychain and Linux Secret Service supply the default SSH vault master key.

After the `started` event, send `{"type":"input","data":{"data":"ls\r"}}` or `{"type":"resize","data":{"cols":100,"rows":30}}`. Write `output.data.data` directly to the terminal. Send Ctrl+C as `"\u0003"` in an input message. `{"type":"close"}` closes the terminal, and the final `closed` event contains the reason. Closing the WebSocket releases the terminal and leaves the original SSH session open. There is one interactive terminal attachment per SSH session. The existing command WebSocket at `/api/ssh/sessions/{id}/ws` still supports history and replay.

If a PTY closes with `worker_timeout`, its dedicated connection has been released. You can reopen the terminal while the original SSH session is active. The interface follows reduced motion from the operating system. For browser mode, the browser provides this setting.

### External plugins

The package API is available in Swagger at `/api/docs` with `DEBUG=true`. With a compatible host configured, upload a local package as multipart field `file` to `POST /api/external-plugins/inspect`. Use the returned `preview_id` for install or update. Read the resulting card before enabling the plugin or granting permissions for the selected server.

On `/ws`, `external_plugin.status` carries `id` and `state`. The `external_plugin.call` event carries `id`, `call_id` and `status`. After reconnecting, refresh the card and fetch any outstanding call at `GET /api/external-plugins/{plugin}/calls/{call_id}`. The REST response includes the result or error.

Docker log clients can resume with `since=next_since`. The cursor takes precedence over `tail` when resuming. `truncated` indicates that the replay reached the backlog limit.

## Settings

`backend/.env` (the template with every setting described: `backend/.env.example`). An empty
value means the default. The main ones:

| Setting | Default | What it does |
|---|---|---|
| `PORT` | `8000` | Backend port |
| `PLUGINS_ENABLED` | `*` | Plugins; `*` means all. If an old `.env` still has `ssh,keys,monitor`, replace it with `*` |
| `UI_DEV_SERVER` | `true` | Accept the UI from http://localhost:5173 and http://127.0.0.1:5173 |
| `ALLOWED_ORIGINS` | empty | Other addresses the UI may call the backend from |
| `WS_FAKE_METRICS` | `false` | Test metrics without an SSH server |
| `DEBUG` | `false` | Verbose logs and Swagger at http://127.0.0.1:8000/api/docs |
| `KEYSTORE_MASTER_KEY` | empty | Only where there is no system password store (headless Linux, CI) |

Restart the backend after changing `.env`.

## Worker on macOS, ARM and older Linux

The backend selects a binary from `backend/app/core/target/release/` (Windows x64, Linux x64, macOS Intel and Apple Silicon). Build from source for other targets.

**PowerShell** (Windows):

```powershell
cd core
cargo build --release
```

**bash** (Linux, macOS):

```bash
cd core
cargo build --release
```

The backend finds `core/target/release/synex_worker` on its own and picks the newest build.
Which file was started is shown in the backend log (`Rust worker started`, `path`).

## Checks before a commit

**PowerShell** (Windows):

```powershell
cd backend
uv run ruff check .
uv run ruff format --check .
uv run pytest
cd ..\frontend
npm run build
```

**bash** (Linux, macOS):

```bash
cd backend
uv run ruff check . && uv run ruff format --check . && uv run pytest
cd ../frontend
npm run build
```

Backend integration tests: `uv run pytest -m integration` (on Linux and macOS the tests
start a local OpenSSH server `sshd` themselves; on Windows they need an SSH server in
`SYNEX_TEST_SSH_*`, see [backend/README.md](backend/README.md#tests)). GitHub Actions runs
the backend checks on every PR by itself.

## Troubleshooting

| What you see | Cause and what to do |
|---|---|
| http://127.0.0.1:8000/api/health does not open | The backend is not running or crashed on startup: look at its terminal |
| `npm run dev` started on 5174 or another port | Port 5173 is taken by another dev server. Close it: the backend accepts the UI only from 5173 (or add the address to `ALLOWED_ORIGINS`) |
| Backend: `Invalid settings in backend/.env` | A wrong value in `.env`; the message names the setting. Fix or clear it |
| `forbidden_origin` in the backend log | The UI is not opened from http://localhost:5173 (or http://127.0.0.1:5173). Open that address or add yours to `ALLOWED_ORIGINS` |
| `/api/plugins` has no `connections`, `docker`, `git`, `sftp` | An old `PLUGINS_ENABLED` in `backend/.env`: set it to `*` |
| A plugin is in `PLUGINS_ENABLED`, but `/api/plugins` shows it as `disabled` | It was disabled with `POST /api/plugins/<name>/disable` in an earlier run. Enable it (`/enable`) or delete `plugins.json` (where it is: see the `plugin_disabled` row) |
| Connecting answers 409 `ssh_host_key_unknown` | Expected on the first connection to a server: the worker connects only to servers with a confirmed key. Servers you have already connected to with `ssh` (their key is in `~/.ssh/known_hosts`) connect without confirmation. Compare the fingerprint from the response (on the server: `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`) and confirm it: `POST /api/ssh/known-hosts`, then connect again |
| Connecting answers 409 `ssh_host_key_mismatch` | The server key has changed: the server was reinstalled or this is an attack. Do not connect until you know why. If the change is expected, confirm the new key: `POST /api/ssh/known-hosts` with `replace: true` |
| Connecting answers 409 `ssh_host_key_revoked` | The server key is marked as revoked (`@revoked`) in the OpenSSH `known_hosts` on this computer (the file and line are named in `detail`). Do not connect: find out why the key was revoked |
| A module answers 404 `plugin_disabled` | It was disabled at runtime, and the backend remembers that after a restart: `POST /api/plugins/<name>/enable`. To return to exactly `PLUGINS_ENABLED`: delete `%LOCALAPPDATA%\Synex\plugins.json` (Linux: `~/.local/share/synex/plugins.json`, macOS: `~/Library/Application Support/Synex/plugins.json`) and restart the backend |
| Files: 502 `sftp_unavailable` with `synex_worker build has no SFTP` in the text | An old worker build without SFTP. Update the repository (`git pull`) or build the worker (`cargo build --release` in `core/`, see [Worker on macOS, ARM and older Linux](#worker-on-macos-arm-and-older-linux)), then restart the backend |
| Files: 502 `sftp_unavailable` with `Subsystem sftp` in the text | SFTP is off on the server: add `Subsystem sftp internal-sftp` to `/etc/ssh/sshd_config` and restart sshd |
| Git: 503 `git_worker_unsupported` | Check the worker path in the startup log. Update the worker from this repository or point `RUST_EXECUTABLE_PATH_WIN32` or `RUST_EXECUTABLE_PATH_UNIX` to an updated build, then restart Synex. |
| Linux: `GLIBC_… not found` | The prebuilt worker does not fit: build it (`cargo build --release` in `core/`, see [Worker on macOS, ARM and older Linux](#worker-on-macos-arm-and-older-linux)) |
| macOS: the worker exits right away with code -9 | macOS quarantine: `xattr -d com.apple.quarantine <path to synex_worker>`, or build the worker yourself |
| `keystore_unavailable` | No system password store: set `KEYSTORE_MASTER_KEY` (how to generate it is written in `backend/.env.example`) |
| Windows: the backend does not connect to the worker when started with `uvicorn --reload` | Start it only with `uv run python -m app.main`: with `--reload` and `--workers` the Named Pipe to the worker does not work |
