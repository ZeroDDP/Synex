# Changelog

All notable changes to Synex. Versions follow [Semantic Versioning](https://semver.org/):
`0.x` releases are previews on the way to `1.0.0`. The version lives in the `VERSION` file;
the [release workflow](.github/workflows/release.yml) publishes a tag `vX.Y.Z` with builds
for Windows, Linux and macOS.

[Русская версия](CHANGELOG.ru.md)

## Unreleased

## [0.8.6] - 2026-12-22

- The Terminal screen opens an interactive SSH shell through PTY. It sends raw input and window size updates. In Bash, the arrow keys navigate history and edit the command line. The terminal supports interactive password prompts, including `sudo` when allowed by the server. [PR #98](https://github.com/ZeroDDP/Synex/pull/98)
- Updated the terminal documentation and acceptance checks. In this release, switching tabs can reset the shell. Closing the last tab can leave the PTY attached until the shell exits or the SSH session closes.
- Removed GitLab CI jobs from CodeLab. GitHub Actions runs tests and builds, and still mirrors branches and tags. [PR #97](https://github.com/ZeroDDP/Synex/pull/97)

## [0.8.4] - 2026-12-20

- The Docker screen can deploy a registry image or build a container from a Git repository. The wizard configures ports, environment variables, bind mounts and the restart policy, and shows the result of each step. [PR #95](https://github.com/ZeroDDP/Synex/pull/95)
- The Docker REST API deploys existing Compose projects and individual containers through the Rust worker. Compose runs on the target server. Bundled workers now support Docker CLI and Compose actions. [Core PR #92](https://github.com/ZeroDDP/Synex/pull/92) · [Backend PR #93](https://github.com/ZeroDDP/Synex/pull/93)
- The Rust worker now exposes Git actions over SSH, including repository inspection, branch and tag operations, staging, commits and deployment. [PR #88](https://github.com/ZeroDDP/Synex/pull/88)
- The existing Git REST API now sends status, history, fetch, fast-forward pull and deployment requests to the Rust worker. An older worker returns `git_worker_unsupported` with HTTP 503. [PR #89](https://github.com/ZeroDDP/Synex/pull/89)
- Updated the bundled workers for Windows x64, Linux x64 and both macOS architectures from the merged Core change. Backend CI exercises Git and interactive PTY with the bundled Linux worker and the source-built worker.
- Updated Vite to 8.4.4 and the Svelte Vite plugin to 7.3.3. [PR #95](https://github.com/ZeroDDP/Synex/pull/95)
- GitHub Actions mirrors branches and tags to CodeLab. GitLab CI defines backend and Rust checks, and the mirror can copy published release assets to the GitLab Package Registry. [PR #94](https://github.com/ZeroDDP/Synex/pull/94)
- The release workflow checks that both changelogs contain the build version and requires release notes before publishing.

## [0.8.2] - 2026-12-13

- Files adds drag-and-drop moves for remote entries, drop uploads onto specific folders, `..` navigation and move status. [PR #85](https://github.com/ZeroDDP/Synex/pull/85)
- On Windows 11, the Synex title bar uses a slightly lighter shade than the app background and keeps the system window controls.
- Files shows a system Save dialog in the desktop app and tracks the download in its transfer list.
- The release publishes separate WebView memory samples on Windows and Linux when the window is measurable. Headless reports show backend and worker memory.
- An HTTP upload with `name` preserves the supplied filename and requires an existing directory at `path`. Pass only `path` for an exact file destination. The temporary file is cleaned up when the response ends, including on send failure.
- Cancelling a transfer before it starts moves it directly to the `cancelled` state.
- The Docker integration test identifies records by timestamp, stream and text. stdout and stderr records may share a timestamp.

## [0.8.0] - 2026-12-06

- Files can create folders, accept uploads from the picker or by drag and drop, download files, rename entries and confirm deletion. The screen shows transfer progress. [PR #81](https://github.com/ZeroDDP/Synex/pull/81)
- SFTP preserves the previous file when a replacement move or copy fails. A copy appears at its destination after the copy completes. A download with overwrite disabled preserves a local file created while it was queued or running.
- Fixed folder creation and uploads inside linked directories. Downloads through file links use the downloaded byte count. Files info returns 404 for closed SSH sessions.
- Search follows a linked starting directory and honors the exact file size limit for content searches. Local searches check the deadline even when no entries match.
- The packaged UI smoke check opens Files on both test ports and verifies the SSH session list response.

## [0.7.0] - 2026-12-04

- Added transitions for navigation, menus and status changes with system reduced-motion support. [PR #78](https://github.com/ZeroDDP/Synex/pull/78)
- Fixed an IPC stall when a client closes a stream while its output queue is full.
- Release the PTY connection if its worker does not confirm closure within five seconds.
- PTY reports closure when its parent SSH session closes. The OpenSSH check covers Ctrl+C and interactive `top` when procps is available.
- Docker log replay uses the cursor instead of the initial `tail` limit after reconnect.
- Added optional plugin-host packaging with a registry smoke test and OpenAPI examples for the plugin workflow.
- Start connected memory measurements after the WebSocket handshake and fail when a required connection closes during the sample.

## [0.6.5] - 2026-12-02

- Fixed log file discovery on SSH servers with zsh when the directory has no matching subdirectory files.
- SSH profiles now distinguish users on the same host and port. Updated server cards in Dashboard and removed duplicate choices in Docker and Files ([#74](https://github.com/ZeroDDP/Synex/pull/74)).
- Core adds an interactive SSH pseudo-terminal, including input, resize, output streaming and channel cleanup ([#75](https://github.com/ZeroDDP/Synex/pull/75)).
- The backend reports the release version in API metadata and the WebSocket handshake.
- Backend exposes the PTY WebSocket for integration. The current Terminal screen continues to use command mode.
- Windows x64, Linux x64 and both macOS release jobs build the worker from the tagged sources. The build jobs keep startup, UI, license and memory checks.

## [0.6.0] - 2026-11-30

- The Linux build opens a GTK/WebKitGTK desktop window. Pass `--browser` to use the browser.
- The SSH form can close active sessions and delete saved connections.
- The desktop bridge provides a native SSH private key picker. It returns an absolute local path or cancellation. The Browse button still needs to call the bridge.
- Fixed desktop port override precedence and IPv6 loopback startup. A generic `{"status":"ok"}` response no longer identifies an existing Synex instance.
- Release builds check version and lockfile consistency. UI and dependency changes also trigger the build matrix in pull requests.

## [0.5.0] - 2026-11-28

- Added the Docker screen with SSH session selection, container and resource views, container actions and recent logs.
- Added SSH session recovery using saved connections and keys. Terminal and Servers update their selection after a session is replaced.
- Added an animated demo to the README.

## [0.4.0] - 2026-11-26

- Files loads the current directory with one request. The backend checks SFTP symlink targets in one bounded batch without listing their contents.
- Updated SSH connection, session selection and Terminal.
- macOS uses ad-hoc signing. CI verifies the signature, architecture and launcher before archiving and after extracting the ZIP.
- Memory reports record RSS independently of USS and flag unavailable metrics and incomplete samples.
- The MIT license ships with the builds and pre-release.

## [0.3.0] - 2026-11-24

- The Rust worker accesses Docker Engine over SSH. The existing API serves containers, images, stats and logs.
- The backend selects a worker for Windows x64, Linux x64, Intel Macs and Apple Silicon. Workers support SSH command and SFTP transfer cancellation.
- Updated Dashboard, Servers, Logs and Terminal views, including SSH usernames for selected servers.

## [0.2.0] - 2026-11-24

- Added IPC for external plugin hosts, local package installation and updates, permissions and REST/WebSocket actions.
- Updated navigation, pages and SSH terminal. Packaged UI uses the application's port. Release builds check HTTP and WebSocket on two ports.

## [0.1.0] - 2026-11-20

The first build of Synex as a desktop app: one download, no Python, Node.js or Rust
needed.

### App

- Builds for Windows 10/11 x64 (zip and installer), Linux x86_64 (tar.gz, Ubuntu 22.04,
  Debian 12 or newer) and macOS 11+ (Apple Silicon and Intel, zip with `Synex.app`). Each
  build carries its own `synex_worker`.
- The app starts the backend and the worker and opens the UI in its own window (WebView2
  on Windows, WebKit on macOS) or in the browser (Linux). A second start opens the running
  copy. Closing the window stops everything.
- User data stays in one place across versions: `%LOCALAPPDATA%\Synex`,
  `~/Library/Application Support/Synex`, `~/.local/share/synex` (keys, saved connections,
  terminal history, alert rules, `synex.env` settings, `logs/`).
- Memory without the window: about 100 MB (backend and worker), see the release notes.

### Features

- SSH: several sessions, encrypted key vault, saved connections, server key verification
  (TOFU, OpenSSH `known_hosts`).
- Terminal: command history per server, Tab completion, Ctrl+C interrupts the running
  command, commands up to 10 minutes, a hint instead of a hang for programs that need a
  real terminal (vim, top, tmux).
- Monitoring: CPU, memory, disks, network and GPU of every server, twice a second.
- Alerts: thresholds for CPU, memory, disks, GPU temperature and "server does not
  respond" on all servers, with history and acknowledgement.
- Logs of the selected server: systemd journal with filters by unit, level, time and
  text, log files from `/var/log`, both live.
- Files: two-pane SFTP manager, folders with verification, search on the server and on
  this computer.
- Docker: containers, actions, logs and live logs. Git: status, history, pull, deploy.
- Plugins: every module can be switched on and off while the app runs.

### Known limitations

- The terminal has no real TTY yet: full-screen programs do not work (needs the core's
  PTY support).
- Builds are not signed: Windows SmartScreen and macOS Gatekeeper ask for confirmation
  on the first start.
- The UI is built for port 8000: if it is taken, set another `PORT` in `synex.env` and
  rebuild, or free the port.
