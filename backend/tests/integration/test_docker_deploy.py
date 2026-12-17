"""Deploy through FastAPI, the bundled worker and an actual Docker Engine."""

from __future__ import annotations

import hashlib
import json
import os
import uuid
from pathlib import Path

import pytest

from app.core.config import settings
from tests.integration import docker_image
from tests.integration.sshd import SSHTarget
from tests.integration.ui import UI


@pytest.fixture(autouse=True)
def docker_plugin(monkeypatch):
    monkeypatch.setattr(settings, "PLUGINS_ENABLED", "ssh,docker")


@pytest.mark.skipif(
    bool(os.environ.get("SYNEX_TEST_SSH_HOST")) or not docker_image.docker_works(),
    reason="needs local OpenSSH and Docker Engine",
)
async def test_docker_deploy_cycle(ui: UI, ssh_target: SSHTarget, tmp_path: Path):
    compose_version = docker_image.docker("compose", "version", check=False)
    if compose_version.returncode != 0:
        pytest.skip("needs Docker Compose")

    name = f"synex-deploy-test-{uuid.uuid4().hex[:8]}"
    base_image = f"{name}:base"
    image = f"{name}:app"
    seed = f"{name}-seed"
    compose_name = f"{name}-compose"
    project = "synex-" + hashlib.sha256(name.encode()).hexdigest()[:20]
    docker_image.build_image(base_image, tmp_path)
    try:
        # Seed the image CMD without pulling an image from the network.
        docker_image.docker(
            "create", "--name", seed, base_image, "/bin/sh", "-c", "exec /bin/sleep 120"
        )
        docker_image.docker("commit", seed, image)
        session_id = await ui.open_session(ssh_target.connection())
        base = f"/api/docker/sessions/{session_id}/deploy"

        config = tmp_path / "compose.json"
        config.write_text(
            json.dumps({"services": {"web": {"image": image, "container_name": compose_name}}}),
            encoding="utf-8",
        )
        compose = await ui.api.post(
            base,
            json={
                "path": str(tmp_path),
                "files": [config.name],
                "project_name": compose_name,
                "build": False,
                "services": ["web"],
                "timeout": 30,
            },
        )
        assert compose.status_code == 200 and compose.json()["ok"], compose.text

        body = {
            "name": name,
            "source": {"type": "registry", "image": image},
            "environment": {"VALUE": "${HOME}\nnext"},
            "timeout": 30,
        }
        for _ in range(2):
            deployed = await ui.api.post(base + "/container", json=body)
            assert deployed.status_code == 200 and deployed.json()["ok"], deployed.text
            assert not Path(deployed.json()["path"]).exists()
        inspected = json.loads(docker_image.docker("inspect", name).stdout)[0]
        assert inspected["State"]["Running"]
        assert "VALUE=${HOME}\nnext" in inspected["Config"]["Env"]
        assert inspected["Config"]["Labels"]["com.docker.compose.project"] == project
    finally:
        docker_image.remove(seed, name, compose_name, image=image)
        docker_image.docker("rmi", "-f", base_image, check=False)
        docker_image.docker("network", "rm", f"{project}_default", check=False)
        docker_image.docker("network", "rm", f"{compose_name}_default", check=False)


async def test_docker_deploy_rejects_missing_remote_directory(ui: UI, ssh_target: SSHTarget):
    session_id = await ui.open_session(ssh_target.connection())
    response = await ui.api.post(
        f"/api/docker/sessions/{session_id}/deploy",
        json={"path": f"/tmp/synex-missing-{uuid.uuid4().hex}"},
    )
    assert response.status_code == 404, response.text
    assert response.json()["error"] == "docker_path_not_found"
