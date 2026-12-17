"""Run typed Docker deployments through the Rust worker."""

from __future__ import annotations

import hashlib
import json
import re
import shlex
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

import structlog
from pydantic import ValidationError

from app.core.config import settings
from app.core.errors import AppError, WorkerCommandError
from app.plugins.docker.deploy_schemas import (
    ComposeDeployRequest,
    ContainerDeployRequest,
    DockerDeployResult,
    RegistrySource,
)
from app.plugins.docker.errors import DockerCommandError, DockerComposeNotInstalledError
from app.plugins.docker.service import docker_request
from app.plugins.ssh.manager import SSHSessionManager

logger = structlog.get_logger(__name__)
IPC_GRACE = 10
STAGING_TIMEOUT = 30
MANIFEST = "compose.json"
STAGING_PATH = re.compile(r"/tmp/synex-deploy\.[A-Za-z0-9]{12}")


async def deploy_compose(
    manager: SSHSessionManager, session_id: str, request: ComposeDeployRequest
) -> DockerDeployResult:
    payload = request.model_dump()
    payload["remote_path"] = payload.pop("path")
    reply = await docker_request(
        manager,
        session_id,
        "docker_deploy",
        payload,
        timeout=request.timeout * (2 if request.pull else 1) + IPC_GRACE,
    )
    try:
        result = DockerDeployResult.model_validate(reply, strict=True)
    except ValidationError as exc:
        raise DockerCommandError("Invalid response from docker_deploy") from exc
    for step in result.steps:
        if not step.ok and any(
            line.strip().lower() == "docker: unknown command: docker compose"
            for line in (step.stderr + "\n" + step.stdout).splitlines()
        ):
            raise DockerComposeNotInstalledError("docker compose is not installed on the server")
    return result


def compose_manifest(request: ContainerDeployRequest) -> dict[str, Any]:
    def literal(value: str) -> str:
        # Dollar signs in string values must survive Compose interpolation.
        return value.replace("$", "$$")

    service: dict[str, Any] = {
        "container_name": request.name,
        "restart": request.restart_policy,
        "ports": [f"{port.host}:{port.container}" for port in request.ports],
        "environment": {key: literal(value) for key, value in request.environment.items()},
        "volumes": [
            {
                "type": "bind",
                "source": literal(volume.host),
                "target": literal(volume.container),
                "bind": {"create_host_path": False},
            }
            for volume in request.volumes
        ],
    }
    source = request.source
    if isinstance(source, RegistrySource):
        service["image"] = source.image
    else:
        service["build"] = {
            "context": literal(f"{source.repository}#{source.branch}"),
            "dockerfile": literal(source.dockerfile),
        }
    return {"services": {"app": service}}


async def deploy_container(
    manager: SSHSessionManager, session_id: str, request: ContainerDeployRequest
) -> DockerDeployResult:
    created = await manager.run_service(
        session_id,
        "mktemp -d /tmp/synex-deploy.XXXXXXXXXXXX",
        timeout=STAGING_TIMEOUT,
        name="docker",
    )
    directory = created.stdout.strip()
    if created.exit_code != 0 or created.timed_out or not STAGING_PATH.fullmatch(directory):
        raise DockerCommandError("Could not create a private directory for Docker Deploy")
    remote_file = f"{directory}/{MANIFEST}"
    project_name = "synex-" + hashlib.sha256(request.name.encode()).hexdigest()[:20]
    source = request.source
    try:
        with TemporaryDirectory(prefix="synex-deploy-") as local_dir:
            local_file = Path(local_dir) / MANIFEST
            local_file.write_text(json.dumps(compose_manifest(request)), encoding="utf-8")
            try:
                await manager.request(
                    session_id,
                    "sftp_upload_file",
                    {"local_path": str(local_file), "remote_path": remote_file},
                    timeout=settings.SFTP_TIMEOUT,
                    name="docker",
                )
            except WorkerCommandError as exc:
                raise DockerCommandError("Could not upload the Compose configuration") from exc
        return await deploy_compose(
            manager,
            session_id,
            ComposeDeployRequest(
                path=directory,
                files=[MANIFEST],
                project_name=project_name,
                build=not isinstance(source, RegistrySource),
                pull=isinstance(source, RegistrySource) and source.pull,
                timeout=request.timeout,
            ),
        )
    finally:
        try:
            cleanup = await manager.run_service(
                session_id,
                f"rm -f -- {shlex.quote(remote_file)} && rmdir -- {shlex.quote(directory)}",
                timeout=STAGING_TIMEOUT,
                name="docker",
            )
            if cleanup.exit_code != 0 or cleanup.timed_out:
                logger.warning("Docker Deploy staging cleanup failed", directory=directory)
        except AppError:
            logger.warning("Docker Deploy staging cleanup failed", directory=directory)
