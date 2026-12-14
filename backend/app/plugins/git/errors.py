from __future__ import annotations

from app.core.errors import AppError, WorkerCommandError

GIT_ERROR_STATUSES = {
    "git_not_installed": 404,
    "git_path_not_found": 404,
    "git_not_a_repository": 404,
    "git_local_changes": 409,
    "git_not_fast_forward": 409,
    "git_no_upstream": 409,
    "git_detached_head": 409,
    "git_conflict": 409,
    "git_invalid_argument": 422,
    "git_timeout": 504,
    "git_worker_unsupported": 503,
    "git_remote_unavailable": 502,
    "git_command_failed": 502,
    "git_invalid_response": 502,
    "git_no_commits": 502,
}


class GitError(AppError):
    def __init__(self, code: str, detail: str) -> None:
        super().__init__(detail)
        self.code = code
        self.status_code = GIT_ERROR_STATUSES[code]

    @classmethod
    def from_worker(cls, exc: WorkerCommandError) -> GitError:
        if exc.stderr == f"Unknown action: {exc.action}":
            return cls(
                "git_worker_unsupported",
                "This synex_worker does not support Git. Update the worker and restart Synex.",
            )

        code, _, detail = exc.stderr.partition(": ")
        if code in GIT_ERROR_STATUSES and detail:
            return cls(code, detail)

        return cls("git_command_failed", exc.detail)
