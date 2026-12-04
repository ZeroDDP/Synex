import asyncio
import os

import pytest
from websockets.asyncio.client import connect

from tests.integration.ui import UI_ORIGIN, Stream


async def test_pty_resize_close_and_leave_parent_usable(ui, ssh_target):
    session_id = await ui.open_session(ssh_target.connection())
    url = f"{ui.ws_base}/api/ssh/sessions/{session_id}/pty?cols=90&rows=25"
    async with connect(url, origin=UI_ORIGIN) as ws:
        terminal = Stream(ws)
        first = await terminal.next()
        if (
            first["type"] == "error"
            and first["data"]["error"] == "ssh_pty_unsupported"
            and os.environ.get("SYNEX_TEST_REQUIRE_PTY") != "1"
        ):
            pytest.skip("bundled worker has no PTY support")
        assert first["type"] == "started", first
        assert (first["data"]["cols"], first["data"]["rows"]) == (90, 25)

        async with connect(url, origin=UI_ORIGIN) as duplicate:
            error = await Stream(duplicate).next()
            assert error["data"]["error"] == "ssh_pty_busy"

        await terminal.send("resize", {"cols": 101, "rows": 34})
        await terminal.send("input", {"data": "printf '\\n__synex_%s__\\n' \"$(stty size)\"\r"})
        expected = "__synex_34 101__"
        await wait_for_output(terminal, expected)

        top_version = await ui.exec(session_id, "top -V", allow_interactive=True)
        if "procps" in top_version["stdout"]:
            await terminal.send(
                "input", {"data": "LC_ALL=C top -d 1; printf '__synex_%s__\\n' top_closed\r"}
            )
            await wait_for_output(terminal, "Tasks:")
            await terminal.send("input", {"data": "q"})
            await wait_for_output(terminal, "__synex_top_closed__")

        await terminal.send(
            "input",
            {"data": 'sh -c "printf __synex_%s__ sleeping; exec sleep 60"\r'},
        )
        await wait_for_output(terminal, "__synex_sleeping__")
        await terminal.send("input", {"data": "\x03"})
        await terminal.send("input", {"data": "printf '__synex_%s__\\n' interrupted\r"})
        await wait_for_output(terminal, "__synex_interrupted__")

        result = await ui.exec(session_id, "printf 'parent alive'")
        assert result["stdout"] == "parent alive"
        await terminal.send("close")
        final = await terminal.wait_for("closed", timeout=10)
        assert final["data"]["cause"] == "cancelled"
        await ws.wait_closed()

    # A new socket can attach, and disconnecting it preserves the parent SSH session.
    async with connect(url, origin=UI_ORIGIN) as reopened:
        assert (await Stream(reopened).next())["type"] == "started"

    result = await ui.exec(session_id, "printf 'parent still alive'")
    assert result["stdout"] == "parent still alive"

    # The preceding disconnect eventually releases its slot.
    async with asyncio.timeout(10):
        while True:
            async with connect(url, origin=UI_ORIGIN) as reopened:
                terminal = Stream(reopened)
                first = await terminal.next()
                if first["type"] == "started":
                    deleted = await ui.api.delete(f"/api/ssh/sessions/{session_id}")
                    assert deleted.is_success
                    final = await terminal.wait_for("closed")
                    assert final["data"]["reason"] == "closed"
                    await reopened.wait_closed()
                    break
                assert first["data"]["error"] == "ssh_pty_busy", first
            await asyncio.sleep(0.05)


async def wait_for_output(terminal: Stream, expected: str) -> None:
    output = ""
    async with asyncio.timeout(10):
        while expected not in output:
            event = await terminal.next()
            assert event["type"] == "output", event
            output = (output + event["data"]["data"])[-8192:]
