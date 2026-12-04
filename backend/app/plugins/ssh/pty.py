"""Interactive SSH terminal. The command-mode WebSocket remains available at /ws."""

from __future__ import annotations

import asyncio
import json
from contextlib import aclosing, suppress
from typing import Annotated, Any

import structlog
from fastapi import WebSocket, WebSocketDisconnect
from pydantic import BaseModel, Field
from starlette.websockets import WebSocketState

from app.core.config import settings
from app.core.errors import AppError, WorkerCommandError, WorkerConnectionError, WorkerTimeoutError
from app.plugins.ssh.errors import SSHSessionNotFoundError
from app.plugins.ssh.manager import SSHSessionManager
from app.plugins.ssh.session import CompanionSession
from app.ws.hub import encode

logger = structlog.get_logger()

PTY_CLOSE_TIMEOUT = 5.0

Dimension = Annotated[int, Field(strict=True, ge=1, le=1000)]


class Input(BaseModel):
    data: str = Field(strict=True, max_length=65_536)


class Resize(BaseModel):
    cols: Dimension
    rows: Dimension


async def serve_pty_socket(
    websocket: WebSocket, manager: SSHSessionManager, session_id: str, cols: int, rows: int
) -> None:
    await websocket.accept()
    outbound = asyncio.Lock()

    async def send(kind: str, data: Any) -> None:
        async with outbound:
            await websocket.send_text(encode(kind, data))

    code = 1000
    session = None
    owns_pty = False
    companion = None
    tasks = set()
    started = asyncio.Event()
    closed = asyncio.Event()
    try:
        session = manager.get(session_id)
        if session.pty_attached:
            await send("error", {"error": "ssh_pty_busy", "detail": "PTY is already attached"})
            code = 4409
            return
        session.pty_attached = owns_pty = True

        # A separate IPC connection isolates a slow terminal and closes its remote
        # channel even if the browser goes away while the worker is opening the PTY.
        async def open_and_forward() -> None:
            nonlocal companion
            companion = await manager.open_companion(session_id, "pty")
            if companion is None:
                raise WorkerConnectionError(
                    "Interactive terminal needs a dedicated worker connection"
                )
            client = companion.channel.client
            async with aclosing(
                client.progress(
                    "ssh_pty_open",
                    {
                        "session_id": companion.id,
                        "cols": cols,
                        "rows": rows,
                        "term": "xterm-256color",
                    },
                    request_id=f"pty-{companion.id}",
                )
            ) as frames:
                try:
                    first = await asyncio.wait_for(anext(frames), settings.SSH_CONNECT_TIMEOUT)
                except (TimeoutError, StopAsyncIteration) as exc:
                    raise WorkerConnectionError("Worker did not start the terminal") from exc
                event = _event(first)
                if event["type"] != "started":
                    raise WorkerConnectionError("Worker sent PTY output before startup")
                started.set()
                async with outbound:
                    await websocket.send_text(first["stdout"])
                async for frame in frames:
                    event = _event(frame)
                    async with outbound:
                        await websocket.send_text(frame["stdout"])
                    if event["type"] == "closed":
                        closed.set()
                        return
                raise WorkerConnectionError("Terminal closed without a final event")

        async def receive() -> None:
            while True:
                message = await websocket.receive()
                if message["type"] == "websocket.disconnect":
                    return
                try:
                    request = json.loads(message.get("text") or "")
                    if not isinstance(request, dict):
                        raise ValueError
                    kind = request.get("type")
                    data = request.get("data")
                    if kind == "ping":
                        await send("pong", data)
                        continue
                    if kind == "close":
                        if started.is_set() and companion is not None:
                            # An explicit stop must finish even if the SSH server does
                            # not acknowledge channel close. This IPC owns only the PTY.
                            try:
                                async with asyncio.timeout(PTY_CLOSE_TIMEOUT):
                                    await companion.channel.client.request(
                                        "cancel", {"target_id": companion.id}
                                    )
                                    await closed.wait()
                            except (TimeoutError, WorkerCommandError) as exc:
                                raise WorkerTimeoutError(
                                    "The worker did not confirm PTY closure"
                                ) from exc
                            return
                        await send("closed", {"reason": "closed", "cause": "closed"})
                        return
                    if kind == "input":
                        payload = Input.model_validate(data).model_dump()
                    elif kind == "resize":
                        payload = Resize.model_validate(data).model_dump()
                    else:
                        raise ValueError
                    if started.is_set() and companion is not None:
                        await _control(companion, kind, **payload)
                    else:
                        await send(
                            "error", {"error": "ssh_pty_starting", "detail": "Wait for started"}
                        )
                except ValueError:
                    await send("error", {"error": "bad_message", "detail": "Invalid PTY message"})
                except WorkerCommandError as exc:
                    await send("error", {"error": exc.code, "detail": exc.detail})

        tasks = {asyncio.create_task(open_and_forward()), asyncio.create_task(receive())}
        done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        pending = tasks - done
        for task in pending:
            task.cancel()
        await asyncio.gather(*pending, return_exceptions=True)
        for task in done:
            task.result()
    except WebSocketDisconnect:
        pass
    except AppError as exc:
        if owns_pty and session.closed:
            with suppress(OSError, WebSocketDisconnect):
                await send("closed", {"reason": session.close_reason, "cause": "session_closed"})
            return
        error = exc.code
        code = 4404 if isinstance(exc, SSHSessionNotFoundError) else 1011
        if isinstance(exc, WorkerCommandError) and "unknown action" in exc.stderr.lower():
            error = "ssh_pty_unsupported"
            code = 4406
        with suppress(OSError, WebSocketDisconnect):
            await send("error", {"error": error, "detail": exc.detail})
    except Exception:
        code = 1011
        logger.exception("SSH PTY WebSocket failed", session_id=session_id)
    finally:
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)
        try:
            if companion is not None:
                await manager.close_companion(companion)
        finally:
            if owns_pty:
                session.pty_attached = False
        if (
            websocket.application_state == WebSocketState.CONNECTED
            and websocket.client_state == WebSocketState.CONNECTED
        ):
            with suppress(OSError, WebSocketDisconnect):
                await websocket.close(code=code)


async def _control(companion: CompanionSession, kind: str, **payload: Any) -> None:
    # Each control request gets its own ID while the stream stays in flight.
    await companion.channel.client.request(
        f"ssh_pty_{kind}", {"session_id": companion.id, **payload}
    )


def _event(frame: dict[str, Any]) -> dict[str, Any]:
    try:
        event = json.loads(frame["stdout"])
        if isinstance(event, dict) and event.get("type") in ("started", "output", "closed"):
            return event
    except (KeyError, ValueError, TypeError):
        pass
    raise WorkerConnectionError("Invalid PTY event from worker")
