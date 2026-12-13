<div align="center">

# Synex

**One window for your servers.**<br>
SSH terminal, live monitoring, Docker, SFTP and git deploys in a single desktop app.

**English** | [Русский](README.ru.md)

[![backend](https://github.com/ZeroDDP/Synex/actions/workflows/backend.yml/badge.svg)](https://github.com/ZeroDDP/Synex/actions/workflows/backend.yml)
[![core](https://github.com/ZeroDDP/Synex/actions/workflows/rust.yml/badge.svg)](https://github.com/ZeroDDP/Synex/actions/workflows/rust.yml)
![License: MIT](https://img.shields.io/badge/license-MIT-blue)
![Platforms](https://img.shields.io/badge/platforms-Windows%20·%20Linux%20·%20macOS-lightgrey)

<p align="center">
  <a href="https://github.com/ZeroDDP/Synex/releases">
    <img src="https://img.shields.io/github/v/release/ZeroDDP/Synex?include_prereleases&amp;sort=semver&amp;label=Download_Synex&amp;color=D35400&amp;style=for-the-badge&amp;logo=github&amp;logoColor=white" alt="Download Synex">
  </a>
  <br>
  <sub>Windows · Linux · macOS</sub>
</p>

[Features](#features) · [Architecture](#architecture) · [Quick start](#quick-start) · [Configuration](#configuration) · [Development](#development) · [Roadmap](#roadmap) · [Team](#team)

</div>

<p align="center">
  <a href="docs/media/synex-overview-large.gif?raw=true">
    <img src="docs/media/synex-overview.gif" alt="Synex demo showing the dashboard, Docker, the terminal and the Files screen" width="720">
  </a>
  <br>
  <sub><a href="docs/media/synex-overview-large.gif?raw=true">Open the 960 × 540 animation</a></sub>
</p>

---

## Why

Managing a handful of servers usually means a terminal, an SFTP client, a Docker UI, a
monitoring dashboard and a pile of shell scripts. Synex puts them into one minimal
workspace, and every part of it is a plugin you can switch on or off while the app runs.

## Features

| | Module | What it does | Backend | UI |
|---|---|---|:---:|:---:|
| 🔐 | **SSH** | Several sessions at once with a terminal each, encrypted key vault, saved connections. Server keys are verified on first use (TOFU); keys already in `~/.ssh/known_hosts` are trusted automatically | ✅ | ✅ |
| 📈 | **Monitoring** | CPU, RAM, disks, network and GPU of every connected server, streamed to the UI twice a second, with avg / min / max over a window | ✅ | ✅ |
| 🔔 | **Alerts** | CPU, memory, disk, GPU temperature and "server does not respond" thresholds for every connected server, with history and acknowledgement | ✅ | 🚧 |
| 📜 | **Logs** | systemd journal with filters by unit, level, time and text, log files from `/var/log`, both live | ✅ | 🚧 |
| 🐳 | **Docker** | Container actions and recent logs. Live logs are available through the WebSocket API | ✅ | 🚧 |
| 📁 | **Files** | Remote directory tree, search, moving entries between directories and drop uploads. The API supports a local pane and folder transfers | ✅ | 🚧 |
| 🚀 | **Git** | Repositories on the server: status, history, fetch, fast-forward pull and deploy with your own command | ✅ | 🚧 |
| 🧩 | **Plugins** | Every module is a plugin: enable or disable it at runtime, the choice survives a restart | ✅ | — |

✅ done · 🚧 in progress

<!-- TODO(screenshots): когда экраны будут готовы, по два в ряд
<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/dashboard.png" alt="Dashboard"><p align="center"><sub>Dashboard: live metrics</sub></p></td>
    <td width="50%"><img src="docs/screenshots/terminal.png" alt="Terminal"><p align="center"><sub>Terminal: several sessions</sub></p></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/files.png" alt="Files"><p align="center"><sub>Files: two-pane SFTP</sub></p></td>
    <td width="50%"><img src="docs/screenshots/docker.png" alt="Docker"><p align="center"><sub>Docker: containers and logs</sub></p></td>
  </tr>
</table>
-->

## Architecture

A microkernel: the core provides only the platform, the UI shell and a data bus. Features
live in independent plugins, so the system grows without breaking its foundation.

```mermaid
flowchart LR
    UI["🖥️ UI<br/>Svelte 5 + Vite"] <-- "REST + WebSocket /ws" --> API["⚙️ Backend<br/>FastAPI · plugin manager · data bus"]
    API <-- "IPC · MessagePack<br/>named pipe / unix socket" --> W["🦀 Worker<br/>Rust · tokio · russh"]
    W <-- "SSH / SFTP" --> S[("☁️ Servers")]
```

| Layer | Folder | Stack | Role |
|---|---|---|---|
| UI | [`frontend/`](frontend) | Svelte 5, Vite | Screens, live charts, terminal |
| Backend | [`backend/`](backend) | Python 3.12, FastAPI, WebSockets, uv | API for the UI, plugins, data bus; starts and supervises the worker |
| Core | [`core/`](core) | Rust, tokio, russh, russh-sftp | SSH sessions, SFTP, server metrics |

**Plugins** (`backend/app/plugins/`):

| Plugin | Version | Needs | API |
|---|---|---|---|
| `ssh` | 0.6.0 | — | `/api/ssh` — sessions, commands, command WebSocket with Ctrl+C, history and completion, and interactive PTY WebSocket, trusted server keys |
| `keys` | 0.1.0 | — | `/api/keys` — encrypted SSH key vault |
| `connections` | 0.1.0 | `ssh` | `/api/connections` — saved servers |
| `monitor` | 0.2.0 | `ssh` | `/api/monitor` and the `metrics` stream in `/ws` |
| `alerts` | 0.1.0 | `monitor` | `/api/alerts` — alerts of all servers by metric thresholds, `alert` events in `/ws` |
| `logs` | 0.1.0 | `ssh` | `/api/logs` — systemd journal and log files of a server, live log WebSocket |
| `docker` | 0.2.0 | `ssh` | `/api/docker` — containers, logs, live log WebSocket |
| `git` | 0.1.0 | `ssh` | `/api/git` — status, log, fetch, pull, deploy |
| `sftp` | 0.1.0 | `ssh` | `/api/sftp` — files and folders, transfers with progress in `/ws` |

Enable or disable any of them at runtime: `POST /api/plugins/{name}/enable` and `/disable`.

**Security by design:** the API listens on `127.0.0.1` only and refuses requests from
other web origins; SSH keys are stored encrypted (master key in the OS keychain);
server keys are verified before every connection; passwords never reach the logs.

More: [backend/README.md](backend/README.md) (API, plugins, errors, tests) ·
[core/README.md](core/README.md) (worker protocol).

## Quick start

You need **Python 3.12 + [uv](https://docs.astral.sh/uv/)** and **Node.js 22**. The worker is
prebuilt for Windows x64, Linux x64, macOS Intel and Apple Silicon.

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

Run in two terminals, from the repository root:

**PowerShell** (Windows):

```powershell
cd backend; uv run python -m app.main     # terminal 1: API on http://127.0.0.1:8000
cd frontend; npm run dev                  # terminal 2: UI on http://localhost:5173
```

**bash** (Linux, macOS):

```bash
cd backend && uv run python -m app.main   # terminal 1: API on http://127.0.0.1:8000
cd frontend && npm run dev                # terminal 2: UI on http://localhost:5173
```

No server at hand? Set `WS_FAKE_METRICS=true` in `backend/.env` and the dashboard shows a demo server.
Health check: http://127.0.0.1:8000/api/health. Step-by-step guide and troubleshooting: **[RUNNING.md](RUNNING.md)**.

### Download

Ready builds are on the [releases page](https://github.com/ZeroDDP/Synex/releases):

| OS | File |
|---|---|
| Windows 10/11 x64 | `Synex-<version>-windows-x64-setup.exe` (installer) or `…-windows-x64.zip` |
| Linux x86_64 | `Synex-<version>-linux-x64.tar.gz`: unpack, install GTK/WebKitGTK, run `Synex` (`sh install.sh` adds it to the menu) |
| macOS (Apple Silicon / Intel) | `Synex-<version>-macos-arm64.zip` / `…-macos-x64.zip` with `Synex.app` |

See [RUNNING.md](RUNNING.md#run-a-downloaded-build) for launching a download, including signature verification and quarantine on macOS. Builds include the MIT license.

## Configuration

All settings live in `backend/.env`; every one of them is described in
[`backend/.env.example`](backend/.env.example). The ones you are most likely to touch:

| Setting | Default | What it does |
|---|---|---|
| `PLUGINS_ENABLED` | `*` | Which plugins to load (`*` = all) |
| `WS_FAKE_METRICS` | `false` | Demo metrics without an SSH server |
| `OPENSSH_KNOWN_HOSTS` | `true` | Trust servers whose keys are already in `~/.ssh/known_hosts` |
| `PLUGINS_REMEMBER` | `true` | Keep plugins switched at runtime switched after a restart |
| `SFTP_FOLDER_LIMIT` | `100000` | Max files and folders in one folder transfer |
| `DEBUG` | `false` | Swagger UI at http://127.0.0.1:8000/api/docs |

## Development

```text
Synex/
├── backend/        FastAPI app, plugins, tests (unit + integration with a real SSH server)
├── core/           Rust workspace: synex_core (SSH, SFTP, metrics) and synex_worker (IPC server)
├── frontend/       Svelte UI
├── packaging/      App builders for Windows, Linux and macOS, icons, memory check
└── .github/        CI workflows
```

**Tests**

**PowerShell** (Windows):

```powershell
cd backend
uv run ruff check .
uv run ruff format --check .
uv run pytest                       # unit tests, run anywhere
uv run pytest -m integration        # full cycle: real worker + the SSH server from SYNEX_TEST_SSH_*
cd ..\core
cargo test
```

**bash** (Linux, macOS):

```bash
cd backend
uv run ruff check . && uv run ruff format --check .
uv run pytest                       # unit tests, run anywhere
uv run pytest -m integration        # full cycle: real worker + local sshd
cd ../core
cargo test
```

**CI** on every pull request: lint, backend tests on Linux, Windows and macOS (plus an
emulated-shell run), integration tests with the bundled worker and with a worker built from
`core/`, Rust builds for Linux and Windows.

**Contributing:** one task, one branch (`backend/…`, `core/…`, `frontend/…`), pull requests
into `main` with green checks. Details: [CONTRIBUTING.md](CONTRIBUTING.md).

## Roadmap

- [x] SSH sessions, key vault, saved connections, server key verification
- [x] Live monitoring: CPU, RAM, disks, network, GPU
- [x] Docker: containers and live logs
- [x] SFTP: files and whole folders with verification
- [x] Git: pull and deploy
- [x] Plugin manager: switch modules at runtime
- [x] UI: Terminal, Files and Docker screens
- [ ] UI: Git screen and external plugin installation
- [x] Desktop builds for Windows, Linux and macOS (v0.1.0)
- [ ] Release Candidate v1.0.0-rc1
- [x] Cancel SSH commands and companion SFTP transfers in the worker
- [ ] Linux musl builds of the worker
- [ ] AI assistant integration (v2.0)

<!-- TODO(release): ссылка на CHANGELOG или страницу релизов после v1.0.0-rc1 -->

### Team status for 0.8.2

Files accepts local files dropped onto a remote folder and moves remote entries within the active SSH session. Breadcrumbs and the `..` row navigate to parent folders. The screen shows upload and move status. [PR #85](https://github.com/ZeroDDP/Synex/pull/85) · [Changelog](CHANGELOG.md)

| Team | Available | Next steps |
|---|---|---|
| Backend | Desktop downloads use a system Save dialog and the Files transfer list. Named uploads require an existing directory. Cancelling a queued transfer marks it cancelled before it starts | Accept PTY with xterm, connect system and file log streaming after Core support lands, test the API with the real plugin host |
| Core | SSH, SFTP, PTY, cancellation and Docker over SSH. Files uses the existing IPC actions | Deliver the plugin host, stream ordinary SSH commands, reuse SFTP channels and expose link target types. Preserve UTF-8 and handle equal timestamps when resuming Docker logs. Build for musl |
| Frontend | Local uploads and remote moves by drag and drop, breadcrumb and parent navigation, move status | Handle stale search and navigation responses. Use POSIX paths for names containing backslashes. Connect xterm, native key selection and live Docker logs. Add Git and external plugin screens |
| Design | Files highlights drop targets and displays move states | Review contrast, keyboard moves, failures and cancellation. Specify PTY and plugin permission states |
| Release | 0.8.0 shipped for Windows x64, Linux x64 and both macOS architectures. The 0.8.2 matrix adds a separate WebView memory run for Windows and Linux | Check the 0.8.2 matrix and the native download dialog in each packaged app. Test Linux and macOS upgrades with existing profiles. Configure Developer ID and notarization |

## Team status for 0.4.0

| Team | Implemented | Open |
|---|---|---|
| Backend | External plugin IPC and REST/WS with the test host, Docker and cancellation via Rust, batched SFTP link checks | End-to-end verification with the real plugin host and upgrade testing with user data |
| Core | Windows/Linux/macOS workers, Docker Engine over SSH, SSH and SFTP cancellation | PTY and SSH output streaming over IPC, a plugin host executable, cheaper symlink metadata and reusable SFTP channels |
| Frontend | SSH session selection, updated Terminal and one listing per Files navigation ([#64](https://github.com/ZeroDDP/Synex/pull/64), [#65](https://github.com/ZeroDDP/Synex/pull/65)) | PTY terminal, external plugin installation UI and acceptance of the Docker/Git flows |

## Team

**ZeroDDP** — student software development team, Tomsk Polytechnic University (ESITR).

| | Role |
|---|---|
| [Danil Tyustin](https://github.com/Rinneway) | Backend & logic |
| [Ivan Blinnikov](https://github.com/MAGVANCHiK) | Core (Rust) |
| [Ilya Kolesnikov](https://github.com/Prefifix) | Frontend |
| [Polina Smirnykh](https://github.com/appolsmirnykh-ship-it) | Design |

## License

[MIT](LICENSE) © 2026 ZeroDDP

