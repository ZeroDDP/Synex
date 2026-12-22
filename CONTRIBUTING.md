# How we work with the repository

**English** | [Русский](CONTRIBUTING.ru.md)

## Branches and pull requests

- `main` is always a working version. Nobody pushes to it directly.
- Your own task, your own branch: `<area>/<task>`, for example `core/worker`, `frontend/ui`, `backend/api`.
- Done: open a pull request into `main`. If someone can review it, ask one reviewer; if there is no time, merge it yourself, but only with green checks.
- Before a PR, pull the fresh `main`: `git pull --rebase origin main`.

For example, the task "file search" in the backend:

**PowerShell** (Windows):

```powershell
git switch -c backend/search              # new branch: <area>/<task>
git add backend/app/plugins/sftp/search.py
git commit -m "Add file search"
git push -u origin backend/search         # then open a PR on GitHub
```

**bash** (Linux, macOS):

```bash
git switch -c backend/search              # new branch: <area>/<task>
git add backend/app/plugins/sftp/search.py
git commit -m "Add file search"
git push -u origin backend/search         # then open a PR on GitHub
```

## Commits

- A short message in the imperative mood: "Add IPC client", "Fix worker startup".
- One commit, one logical change. The commit history is part of the grade.

Changes under `core/` or `backend/app/` also trigger the packaging matrix. On Linux, backend CI checks PTY with the bundled worker and a worker built from source over real OpenSSH. For Terminal acceptance, check resize, Ctrl+C, a full-screen program, all four arrows in Bash and a password prompt on a test account authorized to run `sudo`. Switch tabs and check whether shell state survives, then close the last tab and check whether the PTY can be reopened. For UI changes, include a screenshot or a short capture of the tested flow.

Git changes in the backend should preserve the REST response shapes and pass the Git error code from the worker. Use `uv run pytest tests/test_git.py` from `backend/` to check the HTTP/IPC contract. With a compatible worker and local OpenSSH, run `uv run pytest -m integration -k "git_full_cycle or pty_resize"`. The Git scenario uses a temporary repository and checks fetch, deployment and timeout handling.

For navigation and animation changes, check rapid tab switching, keyboard focus after closing menus and behavior with reduced motion enabled. PTY changes should cover closing and reopening the terminal while the original SSH session remains active.

For Files changes, use a temporary directory on the test server. Create a folder from the **+** menu, upload a file, rename and download it, compare the bytes with the original, then delete the test entry. Regression cases for links and failed replacements live in `tests/test_sftp_api.py`. Search boundary cases live in `tests/test_sftp_search.py`. Both paths are relative to `backend/`.

For drag-and-drop changes, upload onto a specific folder, move a remote entry between directories and navigate with `..`. In the native window, download the file, save it and compare it with the original. When investigating live Docker logs, compare the timestamp, stream and text of each record. Docker can timestamp stdout and stderr records identically.

For Docker Deploy changes, run `uv run pytest tests/test_docker_deploy.py` from `backend/`. To check deployment through the Rust worker, run `uv run pytest -m integration -k docker_deploy` on a Linux test host with local OpenSSH, Docker Engine and Compose v2. For UI changes, try a registry image and a Git repository, then check that the wizard reports failed steps and Docker lists the successful deployment.

## Pre-release

Merge the changes and check the Windows, Linux, macOS Intel and macOS ARM64 matrix. Align `VERSION`, the Python package version and both changelog entries at the commit you tag. Pushing `vX.Y.Z` starts publishing. The release includes the MIT license. Store Apple signing and API keys in GitHub Secrets for the release environment.

After changing the Python package version, refresh its lockfile with `uv lock --project backend` and check it with `uv lock --project backend --check`. Wait for the release matrix on UI and dependency PRs. Before pushing the tag, check that it points to current `origin/main` and that both changelogs contain its entry. The release workflow publishes the English entry with the build and memory reports.

CodeLab mirrors GitHub branches and tags. For changes that belong only on CodeLab, create a dedicated branch such as `codelab/ci` there. Keep its name unique across the two repositories and leave CodeLab's mirrored `main` available for updates from GitHub.

## What must not be committed

- `.env`, keys and tokens: they live only in `.env`.
- Project data: everyone keeps it locally.
- Files over 10 MB, caches, logs, virtual environments: `.gitignore` filters them out, but check `git status` before committing.
