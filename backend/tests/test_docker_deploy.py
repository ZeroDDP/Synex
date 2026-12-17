from __future__ import annotations

import json
from pathlib import Path
from unittest.mock import AsyncMock

import pytest

from app.core.errors import WorkerCommandError
from app.plugins.ssh.manager import ServiceResult
from tests.plugin_rig import plugin_rig

DIRECTORY = "/tmp/synex-deploy.Abc123Xyz987"


def worker_result(path: str, *, exit_code: int = 0, timed_out: bool = False) -> dict:
    return {
        "path": path,
        "services": [],
        "ok": exit_code == 0,
        "steps": [
            {
                "command": "docker compose up -d",
                "ok": exit_code == 0,
                "exit_code": exit_code,
                "stdout": "",
                "stderr": "",
                "timed_out": timed_out,
                "duration_ms": 10,
            }
        ],
    }


@pytest.fixture
async def rig(tmp_path, missing_socket_path):
    async with plugin_rig(tmp_path, missing_socket_path, ["docker"], {}) as rig:
        yield rig


async def test_compose_deploy_forwards_settings_and_preserves_a_failed_step(rig, monkeypatch):
    result = worker_result("~/my project", exit_code=124, timed_out=True)
    worker = AsyncMock(return_value={"stdout": json.dumps(result)})
    monkeypatch.setattr(rig.manager, "request", worker)
    response = await rig.api.post(
        f"/api/docker/{rig.session_url}/deploy",
        json={
            "path": "~/my project",
            "files": ["compose.yml", "compose.prod.yml"],
            "services": ["web"],
            "project_name": "site",
            "pull": True,
            "timeout": 12,
        },
    )

    assert response.status_code == 200, response.text
    assert response.json() == result
    args = worker.await_args
    assert args.args[:2] == (rig.session_id, "docker_deploy")
    assert args.args[2] == {
        "remote_path": "~/my project",
        "files": ["compose.yml", "compose.prod.yml"],
        "project_name": "site",
        "services": ["web"],
        "build": True,
        "detach": True,
        "remove_orphans": False,
        "pull": True,
        "timeout": 12,
    }
    assert args.kwargs["timeout"] > 24


@pytest.mark.parametrize(
    ("stderr", "status", "code"),
    [
        ("Unknown action: docker_deploy", 503, "docker_deploy_unsupported"),
        ("docker_compose_not_installed: missing", 404, "docker_compose_not_installed"),
        ("docker_path_not_found: absent", 404, "docker_path_not_found"),
        ("docker_invalid_argument: invalid", 422, "docker_invalid_argument"),
        ("docker_permission_denied: refused", 403, "docker_permission_denied"),
    ],
)
async def test_compose_deploy_errors(rig, monkeypatch, stderr, status, code):
    monkeypatch.setattr(
        rig.manager, "request", AsyncMock(side_effect=WorkerCommandError("docker_deploy", stderr))
    )
    response = await rig.api.post(
        f"/api/docker/{rig.session_url}/deploy", json={"path": "/srv/app"}
    )
    assert response.status_code == status, response.text
    assert response.json()["error"] == code


async def test_compose_deploy_missing_compose_on_new_docker_cli(rig, monkeypatch):
    result = worker_result("/srv/app", exit_code=1)
    result["steps"][0]["stderr"] = "docker: unknown command: docker compose\n"
    worker = AsyncMock(return_value={"stdout": json.dumps(result)})
    monkeypatch.setattr(rig.manager, "request", worker)
    response = await rig.api.post(
        f"/api/docker/{rig.session_url}/deploy", json={"path": "/srv/app"}
    )
    assert response.status_code == 404, response.text
    assert response.json()["error"] == "docker_compose_not_installed"


async def test_compose_deploy_invalid_reply(rig, monkeypatch):
    monkeypatch.setattr(rig.manager, "request", AsyncMock(return_value={"stdout": "{}"}))
    response = await rig.api.post(
        f"/api/docker/{rig.session_url}/deploy", json={"path": "/srv/app"}
    )
    assert response.status_code == 502
    assert response.json()["error"] == "docker_command_failed"


@pytest.mark.parametrize("body", [{"path": " "}, {"path": "/srv/app", "timeout": 0}])
async def test_compose_deploy_rejects_invalid_input(rig, monkeypatch, body):
    worker = AsyncMock()
    monkeypatch.setattr(rig.manager, "request", worker)
    response = await rig.api.post(f"/api/docker/{rig.session_url}/deploy", json=body)
    assert response.status_code == 422
    worker.assert_not_awaited()


@pytest.mark.parametrize(
    "source",
    [
        {"type": "registry", "image": "example.test/repo/app:latest", "pull": True},
        {
            "type": "git",
            "repository": "https://example.test/team/app.git",
            "branch": "release/main",
            "dockerfile": "docker/App.Dockerfile",
        },
    ],
)
async def test_container_deploy_uploads_and_removes_compose_config(rig, monkeypatch, source):
    shell = AsyncMock(
        side_effect=[
            ServiceResult(DIRECTORY, "", 0, False, 1),
            ServiceResult("", "", 0, False, 1),
        ]
    )
    monkeypatch.setattr(rig.manager, "run_service", shell)
    uploaded = []
    calls = []

    async def request(session_id, action, payload, **_kwargs):
        assert session_id == rig.session_id
        calls.append(action)
        if action == "sftp_upload_file":
            assert payload["remote_path"] == DIRECTORY + "/compose.json"
            uploaded.append(Path(payload["local_path"]))
            manifest = json.loads(uploaded[0].read_text(encoding="utf-8"))
            service = manifest["services"]["app"]
            assert service["ports"] == ["8080:80"]
            assert service["environment"] == {"VALUE": "$${HOME}\nnext"}
            assert service["volumes"][0]["source"] == "/srv/files"
            assert service["volumes"][0]["bind"]["create_host_path"] is False
            if source["type"] == "registry":
                assert service["image"] == source["image"]
            else:
                assert service["build"] == {
                    "context": source["repository"] + "#" + source["branch"],
                    "dockerfile": source["dockerfile"],
                }
            return {"stdout": ""}
        assert payload["remote_path"] == DIRECTORY and payload["files"] == ["compose.json"]
        assert payload["build"] == (source["type"] == "git")
        assert payload["pull"] == (source["type"] == "registry")
        assert not uploaded[0].exists()
        return {"stdout": json.dumps(worker_result(DIRECTORY))}

    monkeypatch.setattr(rig.manager, "request", request)
    response = await rig.api.post(
        f"/api/docker/{rig.session_url}/deploy/container",
        json={
            "source": source,
            "name": "synex-app",
            "ports": [{"host": 8080, "container": 80}],
            "environment": {"VALUE": "${HOME}\nnext"},
            "volumes": [{"host": "/srv/files", "container": "/files"}],
        },
    )
    assert response.status_code == 200, response.text
    assert response.json()["ok"] is True
    assert calls == ["sftp_upload_file", "docker_deploy"]
    assert shell.await_count == 2
    assert shell.await_args.args[1] == (
        f"rm -f -- {DIRECTORY}/compose.json && rmdir -- {DIRECTORY}"
    )


async def test_container_deploy_cleans_up_after_upload_failure(rig, monkeypatch):
    shell = AsyncMock(
        side_effect=[
            ServiceResult(DIRECTORY, "", 0, False, 1),
            ServiceResult("", "", 0, False, 1),
        ]
    )
    monkeypatch.setattr(rig.manager, "run_service", shell)
    worker = AsyncMock(side_effect=WorkerCommandError("sftp_upload_file", "upload failed"))
    monkeypatch.setattr(rig.manager, "request", worker)
    response = await rig.api.post(
        f"/api/docker/{rig.session_url}/deploy/container",
        json={"name": "synex-app", "source": {"type": "registry", "image": "alpine"}},
    )
    assert response.status_code == 502
    assert worker.await_count == 1
    assert not Path(worker.await_args.args[2]["local_path"]).exists()
    assert shell.await_count == 2
