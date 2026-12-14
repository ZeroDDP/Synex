from __future__ import annotations

from app.plugins.base import BasePlugin
from app.plugins.git.routes import router


class GitPlugin(BasePlugin):
    """Git operations on remote repositories through the Rust worker."""

    name = "git"
    version = "0.1.0"
    description = "Git-репозитории на серверах: состояние, история, обновление и деплой"
    requires = ("ssh",)
    router = router
