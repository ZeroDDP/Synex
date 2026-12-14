"""Verify the HTTP Git API against the worker's MessagePack/JSON contract."""

from __future__ import annotations

import json

import pytest

from app.core.config import settings
from tests.fake_worker import reply
from tests.plugin_rig import plugin_rig

PATH = "~/apps/Пример app"
COMMIT = {
    "hash": "e204d725ad7ef0296ede203620a0660e9ce765b5",
    "short_hash": "e204d72",
    "author_name": "Тест Юзер",
    "author_email": "test@example.com",
    "date": "2026-12-15T00:15:00+07:00",
    "subject": "Сохранить историю",
}
STATUS = {
    "path": PATH,
    "head": COMMIT["hash"],
    "branch": "main",
    "detached": False,
    "upstream": "origin/main",
    "ahead": 0,
    "behind": 0,
    "clean": False,
    "changes": [
        {
            "path": "новое имя.txt",
            "kind": "renamed",
            "index": "R",
            "worktree": ".",
            "orig_path": "старое имя.txt",
        },
    ],
    "last_commit": COMMIT,
}
PULL = {
    "path": PATH,
    "before": "old",
    "after": COMMIT["hash"],
    "commits": [COMMIT],
    "updated": True,
    "output": "Fast-forward\n",
}


@pytest.fixture
async def rig(tmp_path, missing_socket_path):
    async with plugin_rig(tmp_path, missing_socket_path, ["git"], {}) as rig:
        rig.worker.requests.clear()
        yield rig


@pytest.mark.parametrize(
    ("route", "method", "args", "data", "worker_args"),
    [
        ("status", "GET", {}, STATUS, {}),
        ("log", "GET", {"limit": 2}, [COMMIT], {"limit": 2}),
        ("fetch", "POST", {}, {**STATUS, "behind": 2}, {}),
        ("pull", "POST", {}, PULL, {}),
        (
            "deploy",
            "POST",
            {"command": "pwd", "only_if_updated": True, "timeout": 30},
            {
                "path": PATH,
                "pull": PULL,
                "ok": False,
                "command": {
                    "command": "pwd",
                    "exit_code": 124,
                    "stdout": "",
                    "stderr": "",
                    "timed_out": True,
                    "duration_ms": 30_000,
                },
            },
            {"command": "pwd", "only_if_updated": True, "timeout": 30},
        ),
    ],
)
async def test_routes_use_worker(rig, monkeypatch, route, method, args, data, worker_args):
    monkeypatch.setattr(settings, "GIT_TIMEOUT", 1.25)
    rig.worker.git_reply = lambda request_id, *_: reply(
        request_id, "ok", stdout=json.dumps(data, ensure_ascii=False)
    )
    request = {"path": PATH, **args}
    response = await rig.api.request(
        method,
        f"/api/git/{rig.session_url}/{route}",
        **({"params": request} if method == "GET" else {"json": request}),
    )
    assert response.status_code == 200, response.text
    assert response.json() == data

    (frame,) = rig.worker.requests
    assert (frame["id"], frame["action"]) == (rig.session_id, f"git_{route}")
    assert frame["payload"] == {
        "session_id": rig.session_id,
        "remote_path": PATH,
        "timeout": 2,
        **worker_args,
    }
    assert [e.kind for e in rig.manager.get(rig.session_id).buffer.since(0).entries] == ["opened"]


@pytest.mark.parametrize(
    ("code", "status"),
    [
        ("git_not_installed", 404),
        ("git_path_not_found", 404),
        ("git_not_a_repository", 404),
        ("git_local_changes", 409),
        ("git_no_upstream", 409),
        ("git_not_fast_forward", 409),
        ("git_detached_head", 409),
        ("git_invalid_argument", 422),
        ("git_no_commits", 502),
        ("git_remote_unavailable", 502),
        ("git_timeout", 504),
    ],
)
async def test_worker_error(rig, code, status):
    rig.worker.git_reply = lambda request_id, *_: reply(
        request_id, "error", stderr=f"{code}: A message: with details", exit_code=1
    )
    response = await rig.api.get(f"/api/git/{rig.session_url}/status", params={"path": PATH})
    assert response.status_code == status, response.text
    assert response.json() == {"error": code, "detail": "A message: with details"}


async def test_old_worker_reports_unsupported_without_shell_fallback(rig):
    response = await rig.api.get(f"/api/git/{rig.session_url}/status", params={"path": PATH})
    assert response.status_code == 503, response.text
    assert response.json()["error"] == "git_worker_unsupported"
    assert [frame["action"] for frame in rig.worker.requests] == ["git_status"]


@pytest.mark.parametrize("stdout", ["not JSON", "{}", "[]"])
async def test_invalid_worker_response(rig, stdout):
    rig.worker.git_reply = lambda request_id, *_: reply(request_id, "ok", stdout=stdout)
    response = await rig.api.get(f"/api/git/{rig.session_url}/status", params={"path": PATH})
    assert response.status_code == 502, response.text
    assert response.json()["error"] == "git_invalid_response"


async def test_invalid_requests_are_rejected_before_ipc(rig):
    base = f"/api/git/{rig.session_url}"
    assert (await rig.api.get(f"{base}/status", params={"path": "a\nb"})).status_code == 422
    assert (await rig.api.get(f"{base}/status")).status_code == 422
    assert (
        await rig.api.get(f"{base}/log", params={"path": PATH, "limit": 501})
    ).status_code == 422
    assert (
        await rig.api.post(f"{base}/deploy", json={"path": PATH, "timeout": 0})
    ).status_code == 422
    assert [frame["action"] for frame in rig.worker.requests] == []
