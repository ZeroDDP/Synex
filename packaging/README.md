# Building Synex

[Русская версия](README.ru.md)

Synex ships as a desktop app: one folder (or `Synex.app`) with the backend, the UI and the
`synex_worker` of that OS. There is a builder per OS; each one gets its own worker and then
runs the shared steps in [`build.py`](build.py).

| OS | Builder | Worker | Result in `packaging/dist` |
|---|---|---|---|
| Windows x64 | [`windows/build.ps1`](windows/build.ps1) | `synex_worker_windows.exe` from the repo (`-FromCore` builds it from `core\`) | `Synex-<v>-windows-x64.zip`, `Synex-<v>-windows-x64-setup.exe` (with Inno Setup 6) |
| Linux x86_64 | [`linux/build.sh`](linux/build.sh) | `synex_worker_linux` from the repo (`--from-core` builds it; arm64 always does) | `Synex-<v>-linux-x64.tar.gz` |
| macOS | [`macos/build.sh`](macos/build.sh) | worker for this Mac (use `--from-core` to build it) | `Synex-<v>-macos-<arch>.zip` with `Synex.app` |

The version comes from [`VERSION`](../VERSION). Next to the archives: `SHA256SUMS.txt`.

The release workflow builds every worker from the tagged `core/` source. Linux uses Ubuntu 22.04 for its glibc baseline. The bundled Linux x64 worker uses the same CI runner baseline and requires glibc 2.34 or later. Workers for all four targets support Git, Docker Deploy and SSH PTY over IPC. Since 0.8.6 the Terminal screen uses the interactive PTY. When accepting a packaged build, connect to a test host and check arrow keys, a `sudo` password prompt and Ctrl+C. [Terminal instructions](../RUNNING.md#interactive-ssh-terminal-api)

When checking an archive after a Core update, verify Git status, fetch and a fast-forward pull against a test SSH server. Run the PTY WebSocket check using the worker from the archive. For Docker Deploy, open the wizard against a test host with Compose v2, deploy an image and check the result and container logs. The packaging smoke test verifies startup and UI loading. Backend integration tests cover operations on an SSH server.

## What you need

- Python 3.12 and [uv](https://docs.astral.sh/uv/), Node.js 22 (as for development).
- `-FromCore` / `--from-core`: Rust ([rustup](https://rustup.rs)); macOS also the
  Xcode Command Line Tools.
- Windows installer (optional): [Inno Setup 6](https://jrsoftware.org/isinfo.php).

PyInstaller (and pywebview for the window on Windows and macOS) is installed only for the
build (`uv run --with`), it is not in `uv.lock`.

For a Linux GUI build on Debian or Ubuntu, install the PyGObject build dependencies:

```bash
sudo apt install gcc pkg-config libcairo2-dev libgirepository1.0-dev gir1.2-gtk-3.0 gir1.2-webkit2-4.1
```

The archive includes Python and PyGObject. The app and the WebKit subprocesses use the distribution's GTK and WebKitGTK. To run the archive, install the runtime packages listed in [RUNNING.md](../RUNNING.md#run-a-downloaded-build). CI checks that the app opens a window in Xvfb, the UI connects to `/ws`, and the app exits when the window closes.

## How to build

From the repository root; the result is in `packaging/dist`.

**PowerShell** (Windows):

```powershell
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1             # worker from the repo
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1 -FromCore   # worker built from core\
```

**bash** (Linux, macOS):

```bash
bash packaging/linux/build.sh               # Linux: worker from the repo
bash packaging/linux/build.sh --from-core   # Linux: worker built from core/
bash packaging/macos/build.sh --from-core   # macOS: worker built for the host CPU
```

With PowerShell 7 `pwsh packaging\windows\build.ps1` works too. `-NoInstaller` skips the
Windows installer.

To include an external plugin host, pass `--plugin-host /path/to/synex_plugin_host` to `build.py` or to the platform builder. Supply a native executable for the build target. The build smoke test checks that the packaged host returns its plugin registry. Set `SYNEX_PLUGIN_HOST_PATH` to override the bundled location at runtime. The release matrix uses the default build without an external host.

## What a build does

1. Builds the UI with same-origin API and WebSocket URLs (`npm ci` if needed, `npm run build`).
2. Checks that the worker is an executable of this OS and copies it into the build.
3. Runs PyInstaller with [`synex.spec`](synex.spec): `Synex/` (onedir, starts fast) or
   `Synex.app`. Icons: [`assets/`](assets) (the logo from the Figma design).
4. **Smoke test**: starts the build without a window and with an empty data folder, waits
   for `/api/health` with the bundled worker running and checks that `/` serves the UI.
   Release builds also run Chromium against the same bundle on two ports. The check waits for
   the UI's alerts response and WebSocket greeting, then reads `/api/health` in the page.
   It then opens Files, verifies the empty SSH session list and waits for **Add new server** on the fresh profile.
5. Packs the archive and its SHA-256.

Options of `build.py` go after the builder's own ones: `--clean` (fresh `npm ci`),
`--no-window` (no pywebview: the UI opens in the browser), `--no-smoke`. Set `PORT` in `synex.env` at runtime.

## How the app runs

`Synex` (`Synex.exe`, `Synex.app`) is [`backend/app/desktop.py`](../backend/app/desktop.py):

- reads `synex.env` from the user data folder (`%LOCALAPPDATA%\Synex`,
  `~/Library/Application Support/Synex`, `~/.local/share/synex`); the first start creates
  it with examples. Every setting from `backend/.env.example` works there; environment
  variables win. Keys, connections, terminal history and alert rules are in the same
  folder, so they survive updates;
- if Synex is already running, opens it again instead of starting a second copy;
- starts the backend on `127.0.0.1:8000`; the backend starts the bundled worker and serves
  the UI (`UI_DIR`);
- opens a window (WebView2 on Windows 10/11, WebKit on macOS, GTK/WebKitGTK on Linux).
  `--browser` opens the browser. Closing the native window stops the backend and worker;
- the Windows and macOS builds have no console: the log is `logs/synex.log` in the data
  folder (the previous start: `synex.log.1`).

`Synex --headless` runs the backend without a window (tests, servers), `Synex --version`
prints the version. From the sources: `uv run python -m app.desktop` in `backend/` after
`npm run build` in `frontend/` (see
[RUNNING.md](../RUNNING.md#as-an-app-one-window-no-dev-server)).

On Linux, `sh install.sh` inside the unpacked folder adds Synex to the applications menu
(`--remove` takes it away).

## Native SSH key picker

In pywebview, wait for `pywebviewready` or check for `window.pywebview?.api?.choose_ssh_key` when Browse is pressed. The Promise resolves to an absolute path or `null` on cancellation. The bridge is available to the local Synex window and returns only the path. Send it as `key_path` with an optional `passphrase` in the SSH request. A cancelled dialog leaves the current selection in place. If the method is absent, use the existing `input[type=file]`.

## Downloads in the native window

The download button calls `choose_download_path(name)` in the local pywebview window. The system Save dialog returns an absolute path or `null` on cancellation. Files then starts the SFTP transfer to that path and shows its progress. Windows 11 uses DWM for the title bar color. For acceptance, check cancellation, path selection and downloaded bytes in WebView2, GTK/WebKitGTK and macOS WebKit.

## Memory

[`measure_memory.py`](measure_memory.py) starts a build (or the backend from sources) with
an empty data folder and measures RSS and USS of the backend, the worker and, with
`--window`, the WebView processes:

**PowerShell** (Windows):

```powershell
uv run --project backend --with psutil python packaging/measure_memory.py `
    --app packaging\dist\Synex\Synex.exe
# with SSH scenarios (1 session + terminal + live log, then 5 sessions):
#   --ssh user@host:22 --key $HOME\.ssh\id_ed25519
```

**bash** (Linux, macOS):

```bash
uv run --project backend --with psutil python packaging/measure_memory.py \
    --app packaging/dist/Synex/Synex      # macOS: packaging/dist/Synex.app/Contents/MacOS/Synex
# with SSH scenarios (1 session + terminal + live log, then 5 sessions):
#   --ssh user@host:22 --key ~/.ssh/id_ed25519
```

The report goes to the console and to `packaging/dist/memory-<os>-<arch>.md`. The release
workflow runs it on every OS and puts the tables into the release notes. Target (SYN-72):
under 200 MB idle without the window. For the connected scenario, the sampler waits for the WebSocket hello before timing the sample. It fails the check if the connection closes during that interval.

Linux build 0.1.0 (Ubuntu, x86_64, settle 15 s):

| Scenario | Backend USS | Worker USS | Total USS | Total RSS |
|---|---:|---:|---:|---:|
| idle | 90.1 MB | 2.7 MB | 92.8 MB | 97.7 MB |
| UI connected (/ws, metrics) | 91.2 MB | 2.7 MB | 93.9 MB | 98.9 MB |
| 1 SSH session, terminal, live log | 91.9 MB | 5.2 MB | 97.1 MB | 102.0 MB |
| 5 SSH sessions | 92.0 MB | 5.6 MB | 97.6 MB | 102.5 MB |

With `--window`, the sampler waits for WebView child processes and writes `memory-<os>-<arch>-window.md`. It reports WebView RSS and USS where available. In-process GUI memory is included in Backend. CI adds the window run on Windows and Linux. macOS and headless reports show backend and worker memory.

## Releasing

1. Set `VERSION` and the version in `backend/pyproject.toml`, then run `uv lock --project backend`. Add a `## [X.Y.Z] - date` section to `CHANGELOG.md` and `CHANGELOG.ru.md`.
2. Merge into `main`, then tag the fresh `main`:

   **PowerShell** (Windows):

   ```powershell
   git fetch origin main --tags
   git tag -a vX.Y.Z origin/main -m "Synex X.Y.Z"
   git push origin refs/tags/vX.Y.Z
   ```

   **bash** (Linux, macOS):

   ```bash
   git fetch origin main --tags
   git tag -a vX.Y.Z origin/main -m "Synex X.Y.Z"
   git push origin refs/tags/vX.Y.Z
   ```

3. The [release workflow](../.github/workflows/release.yml) builds Windows, Linux and macOS
   (Apple Silicon and Intel), runs the smoke test and the memory check, and creates the
   GitHub Release with the archives, `SHA256SUMS.txt` and the notes from the changelog.
   `0.x` versions are marked as pre-release; `v1.0.0` will be the first full release.

A manual run (Actions → release → Run workflow) only builds and keeps the files as
artifacts.

## macOS signing and license

After PyInstaller, the builder ad-hoc signs the entire `Synex.app`. Before creating the archive, CI checks the signature with `codesign --verify --deep --strict`, the launcher and worker architecture with `lipo`, and the launcher with `Synex --version`. Those checks repeat after extracting the ZIP. To clear quarantine on a verified download, follow [RUNNING.md](../RUNNING.md#run-a-downloaded-build).

Trusted Gatekeeper distribution requires a Developer ID Application certificate and its private key, Hardened Runtime, a `notarytool` submission and stapling the ticket. Store the certificate and its password, and the Apple API credentials in a protected GitHub release environment. The ZIP and ad-hoc builds do not need signing credentials. [Apple documentation](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/)

The MIT license is next to the executable on Windows and Linux, in `Synex.app/Contents/Resources/LICENSE` on macOS, and a separate GitHub Pre-release asset. No activation is required. Memory results are in the workflow and build reports. `N/A` marks unavailable metrics. CI requires RSS measurements and publishes USS when available.

## Not yet

- Windows Authenticode and automated Apple notarization.
- AppImage or deb/rpm for Linux, dmg for macOS.
- Auto-updates.
