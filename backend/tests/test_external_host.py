import asyncio
import sys
from pathlib import Path

import pytest

from app.external.host import PluginHost
from app.external.ipc import HostError


async def test_duplex_eof_and_timeout():
    async def callback(method, params):
        assert method == "metrics.read"
        return await host.request("list", {})

    host = PluginHost(
        callback,
        lambda *a: None,
        [sys.executable, str(Path(__file__).with_name("plugin_host_stub.py"))],
    )
    await host.start()
    try:
        assert await host.request("invoke", {}) == {"plugins": []}
        with pytest.raises(HostError, match="timed out"):
            await host.request("hang", {}, timeout=0.1)
        with pytest.raises(HostError, match="disconnected"):
            await host.request("disconnect", {})
        async with asyncio.timeout(8):
            while host.channel is None or host.channel.reader.at_eof():
                await asyncio.sleep(0.05)
        assert await host.request("list", {}) == {"plugins": []}
    finally:
        await host.stop()


def test_frozen_host_path_precedence(monkeypatch, tmp_path):
    import os

    name = "synex_plugin_host.exe" if os.name == "nt" else "synex_plugin_host"
    app_dir = tmp_path / "dist"
    app_dir.mkdir()
    bundle = app_dir / "_internal"
    bundled = bundle / "plugin-host" / name
    bundled.parent.mkdir(parents=True)
    configured = tmp_path / "custom-host"
    sidecar = app_dir / name
    monkeypatch.setattr(sys, "frozen", True, raising=False)
    monkeypatch.setattr(sys, "_MEIPASS", str(bundle), raising=False)
    monkeypatch.setattr(sys, "executable", str(app_dir / "Synex"))
    monkeypatch.delenv("SYNEX_PLUGIN_HOST_PATH", raising=False)

    assert PluginHost(None, None).command == [str(sidecar)]
    bundled.touch()
    assert PluginHost(None, None).command == [str(bundled)]
    monkeypatch.setenv("SYNEX_PLUGIN_HOST_PATH", str(configured))
    assert PluginHost(None, None).command == [str(configured)]


async def test_external_host_failure_leaves_ssh_active(
    monkeypatch, shell_worker, missing_socket_path
):
    from types import SimpleNamespace

    from app.external import lifecycle
    from tests.fake_worker import PASSWORD
    from tests.ssh_helpers import make_api

    peer = [sys.executable, str(Path(__file__).with_name("plugin_host_stub.py"))]
    monkeypatch.setattr(lifecycle, "PluginHost", lambda cb, ev: PluginHost(cb, ev, peer))
    api, harness = await make_api(shell_worker.port, missing_socket_path)
    harness.app.state.plugins = SimpleNamespace(loaded=["ssh"])
    try:
        async with api, lifecycle.external_plugins(harness.app):
            opened = await api.post(
                "/api/ssh/sessions",
                json={"host": "10.0.0.1", "username": "root", "password": PASSWORD},
            )
            assert opened.status_code == 201, opened.text
            session_id = opened.json()["session_id"]

            with pytest.raises(HostError, match="disconnected"):
                await harness.app.state.plugin_host.request("disconnect", {})

            result = await api.post(
                f"/api/ssh/sessions/{session_id}/exec", json={"command": "echo host-isolated"}
            )
            assert result.status_code == 200, result.text
            assert result.json()["stdout"] == "host-isolated"
    finally:
        await harness.disconnect()
