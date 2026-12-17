from __future__ import annotations

import re
from pathlib import PurePosixPath
from typing import Annotated, Literal
from urllib.parse import urlsplit

from pydantic import AfterValidator, BaseModel, ConfigDict, Field

from app.plugins.docker.schemas import CONTAINER_PATTERN


def _remote_path(value: str) -> str:
    if not value.strip() or re.search(r"[\x00-\x1f\x7f-\x9f]", value):
        raise ValueError("path must be nonempty and contain no control characters")
    return value


def _bind_path(value: str) -> str:
    if not value.startswith("/"):
        raise ValueError("bind mount paths must be absolute")
    return value


def _repository_url(value: str) -> str:
    if not value.startswith("git@"):
        url = urlsplit(value)
        if (
            not url.hostname
            or url.password is not None
            or (url.scheme in ("https", "http") and url.username is not None)
        ):
            raise ValueError("use a Git URL without embedded credentials")
    return value


def _dockerfile(value: str) -> str:
    path = PurePosixPath(value)
    if path.is_absolute() or ".." in path.parts or path == PurePosixPath("."):
        raise ValueError("Dockerfile must be a path within the repository")
    return value


DeployTimeout = Annotated[int, Field(ge=1, le=3600)]
RemotePath = Annotated[str, Field(min_length=1, max_length=4096), AfterValidator(_remote_path)]
BindPath = Annotated[RemotePath, AfterValidator(_bind_path)]
ComposeName = Annotated[str, Field(pattern=r"^[a-z0-9][a-z0-9_-]{0,127}$")]
ServiceName = Annotated[str, Field(pattern=CONTAINER_PATTERN)]
EnvironmentKey = Annotated[str, Field(pattern=r"^[A-Za-z_][A-Za-z0-9_]{0,254}$")]
EnvironmentValue = Annotated[str, Field(max_length=8192, pattern=r"^[^\x00]*$")]
PortNumber = Annotated[int, Field(ge=1, le=65535)]


class ComposeDeployRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    path: RemotePath
    files: list[RemotePath] = Field(default_factory=list, max_length=32)
    project_name: ComposeName | None = None
    services: list[ServiceName] = Field(default_factory=list, max_length=64)
    build: bool = True
    detach: bool = True
    remove_orphans: bool = False
    pull: bool = False
    timeout: DeployTimeout = Field(default=600, description="Seconds per Docker command")


class RegistrySource(BaseModel):
    model_config = ConfigDict(extra="forbid")

    type: Literal["registry"]
    image: str = Field(max_length=512, pattern=r"^[A-Za-z0-9][A-Za-z0-9_.:/@-]*$")
    pull: bool = False


class GitSource(BaseModel):
    model_config = ConfigDict(extra="forbid")

    type: Literal["git"]
    repository: Annotated[
        str,
        Field(max_length=2048, pattern=r"^(?:https?://|ssh://|git@[^\s#:]+:)[^\s#]+$"),
        AfterValidator(_repository_url),
    ]
    branch: str = Field(default="main", max_length=255, pattern=r"^[^\s:#\x00-\x1f\x7f-\x9f]+$")
    dockerfile: Annotated[RemotePath, AfterValidator(_dockerfile)] = "Dockerfile"


class PortMapping(BaseModel):
    model_config = ConfigDict(extra="forbid")

    host: PortNumber
    container: PortNumber


class BindMount(BaseModel):
    model_config = ConfigDict(extra="forbid")

    host: BindPath
    container: BindPath


class ContainerDeployRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    source: Annotated[RegistrySource | GitSource, Field(discriminator="type")]
    name: ServiceName
    ports: list[PortMapping] = Field(default_factory=list, max_length=64)
    environment: dict[EnvironmentKey, EnvironmentValue] = Field(default_factory=dict, max_length=64)
    volumes: list[BindMount] = Field(default_factory=list, max_length=64)
    restart_policy: Literal["no", "on-failure", "always", "unless-stopped"] = "unless-stopped"
    timeout: DeployTimeout = Field(default=600, description="Seconds per Docker command")


class DockerDeployStep(BaseModel):
    command: str
    ok: bool
    exit_code: int
    stdout: str
    stderr: str
    timed_out: bool
    duration_ms: int = Field(ge=0)


class DockerDeployResult(BaseModel):
    path: str
    services: list[str]
    ok: bool
    steps: list[DockerDeployStep] = Field(min_length=1)
