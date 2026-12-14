from __future__ import annotations

from typing import Annotated

from fastapi import APIRouter, Depends, Path, Query
from pydantic import TypeAdapter

from app.plugins.git.schemas import (
    PATH_DESCRIPTION,
    CommitInfo,
    DeployInfo,
    DeployRequest,
    PullInfo,
    RepoPath,
    RepoRequest,
    RepoStatusInfo,
)
from app.plugins.git.service import request_git
from app.plugins.ssh.manager import SSHSessionManager
from app.plugins.ssh.routes import get_ssh_manager
from app.plugins.ssh.schemas import SESSION_ID_PATTERN

router = APIRouter()

STATUS = TypeAdapter(RepoStatusInfo)
HISTORY = TypeAdapter(list[CommitInfo])
PULL = TypeAdapter(PullInfo)
DEPLOY = TypeAdapter(DeployInfo)

Manager = Annotated[SSHSessionManager, Depends(get_ssh_manager)]
SessionId = Annotated[str, Path(pattern=SESSION_ID_PATTERN, description="SSH-сессия на сервер")]
RepoQuery = Annotated[RepoPath, Query(description=PATH_DESCRIPTION)]

ERRORS = {
    404: {"description": "Нет сессии, git, папки или это не репозиторий"},
    409: {"description": "Сессия занята командой пользователя дольше SSH_SERVICE_WAIT"},
    502: {"description": "git завершился с ошибкой или remote недоступен (текст в detail)"},
    503: {"description": "Воркера нет или его версия не поддерживает Git"},
    504: {"description": "Истёк лимит команды Git или запроса IPC"},
}


PULL_ERRORS = {
    **ERRORS,
    409: {
        "description": (
            "pull невозможен: git_local_changes, git_not_fast_forward, git_no_upstream, "
            "git_detached_head; или сессия занята (ssh_session_busy)"
        )
    },
}


@router.get(
    "/sessions/{session_id}/status",
    response_model=RepoStatusInfo,
    summary="Состояние репозитория: ветка, отставание от remote, изменённые файлы",
    responses=ERRORS,
)
async def status(session_id: SessionId, path: RepoQuery, manager: Manager) -> RepoStatusInfo:
    return await request_git(manager, session_id, "git_status", path, STATUS)


@router.post(
    "/sessions/{session_id}/fetch",
    response_model=RepoStatusInfo,
    summary="Получить изменения с remote без обновления файлов (git fetch)",
    description="После fetch в ответе свежие ahead и behind: сколько коммитов придёт с pull.",
    responses=ERRORS,
)
async def fetch(session_id: SessionId, request: RepoRequest, manager: Manager) -> RepoStatusInfo:
    return await request_git(manager, session_id, "git_fetch", request.path, STATUS)


@router.post(
    "/sessions/{session_id}/pull",
    response_model=PullInfo,
    summary="Обновить репозиторий с remote (git pull --ff-only)",
    description=(
        "Только перемотка вперёд: без merge-коммитов и конфликтов. Если на сервере есть "
        "свои изменения или коммиты, ответ 409 с причиной, файлы не меняются."
    ),
    responses=PULL_ERRORS,
)
async def pull_repo(session_id: SessionId, request: RepoRequest, manager: Manager) -> PullInfo:
    return await request_git(manager, session_id, "git_pull", request.path, PULL)


@router.post(
    "/sessions/{session_id}/deploy",
    response_model=DeployInfo,
    summary="Деплой: pull и команда в папке репозитория",
    description=(
        "git pull --ff-only (ошибки как у /pull, команда тогда не выполняется), затем "
        "command в папке репозитория с лимитом timeout. Ответ 200 и при ошибке команды: "
        "смотрите ok, exit_code и вывод. Деплой занимает сессию до конца команды: для "
        "него лучше открыть отдельную сессию."
    ),
    responses=PULL_ERRORS,
)
async def deploy(session_id: SessionId, request: DeployRequest, manager: Manager) -> DeployInfo:
    return await request_git(
        manager,
        session_id,
        "git_deploy",
        request.path,
        DEPLOY,
        command=request.command,
        only_if_updated=request.only_if_updated,
        deploy_timeout=request.timeout,
    )


@router.get(
    "/sessions/{session_id}/log",
    response_model=list[CommitInfo],
    summary="Последние коммиты текущей ветки",
    responses=ERRORS,
)
async def log(
    session_id: SessionId,
    path: RepoQuery,
    manager: Manager,
    limit: Annotated[int, Query(ge=1, le=500)] = 20,
) -> list[CommitInfo]:
    return await request_git(manager, session_id, "git_log", path, HISTORY, limit=limit)
