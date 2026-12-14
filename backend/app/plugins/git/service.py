"""Git operations over the Rust worker's SSH IPC."""

from __future__ import annotations

import math

from pydantic import TypeAdapter, ValidationError

from app.core.config import settings
from app.core.errors import WorkerCommandError, WorkerTimeoutError
from app.plugins.git.errors import GitError
from app.plugins.ssh.manager import SSHSessionManager

DEPLOY_GIT_TIMEOUT = 120  # Fixed per-command limit in Core's git_deploy.
IPC_GRACE = 5

# Core can run multiple commands under a single worker request. A pull can
# read status twice, run pull, and read the log of incoming commits.
COMMAND_COUNTS = {"git_status": 2, "git_fetch": 3, "git_log": 1, "git_pull": 4}


async def request_git[T](
    manager: SSHSessionManager,
    session_id: str,
    action: str,
    path: str,
    response: TypeAdapter[T],
    *,
    limit: int | None = None,
    command: str | None = None,
    only_if_updated: bool = False,
    deploy_timeout: int = 600,
) -> T:
    payload: dict[str, str | int | bool | None] = {"remote_path": path}
    if action == "git_deploy":
        payload.update(command=command, only_if_updated=only_if_updated, timeout=deploy_timeout)
        deadline = COMMAND_COUNTS["git_pull"] * DEPLOY_GIT_TIMEOUT
        if command is not None:
            deadline += deploy_timeout
    else:
        timeout = math.ceil(min(settings.GIT_TIMEOUT, 3600))
        payload["timeout"] = timeout
        deadline = COMMAND_COUNTS[action] * timeout
    if limit is not None:
        payload["limit"] = limit

    try:
        result = await manager.request(
            session_id, action, payload, timeout=deadline + IPC_GRACE, name="Git"
        )
    except WorkerCommandError as exc:
        raise GitError.from_worker(exc) from exc
    except WorkerTimeoutError as exc:
        raise GitError("git_timeout", "The worker did not finish the Git request in time") from exc

    try:
        return response.validate_json(result.get("stdout", ""), strict=True)
    except ValidationError as exc:
        raise GitError(
            "git_invalid_response", "The worker returned an invalid Git response"
        ) from exc
