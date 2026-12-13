"""Замер памяти Synex: backend, воркер и (с окном) WebView.

    uv run --project backend --with psutil python packaging/measure_memory.py \
        [--app packaging/dist/Synex/Synex] [--ssh user@host:port --key ~/.ssh/id_ed25519]

Без --app меряется backend из исходников (python -m app.desktop --headless). Приложение
запускается с пустой папкой данных, сценарии идут по очереди, в каждом через --settle
секунд снимаются RSS и USS (память только этого процесса, без общих библиотек) всех
процессов Synex:

1. idle: приложение запущено, UI не подключён;
2. ui: подключён UI (/ws), идут метрики (WS_FAKE_METRICS: демо-сервер дважды в секунду);
3. ssh (если передан --ssh): открыта SSH-сессия, выполнена команда, открыт живой лог
   журнала и получены метрики сервера;
4. ssh x5: ещё четыре сессии к тому же серверу.

С --window открывается окно pywebview. Замер ждёт появления дочерних процессов
WebView2 или WebKitGTK. Память нативного окна в процессе Python входит в backend,
а память дочерних процессов WebView показывается отдельно.

Результат: таблица в консоли и packaging/dist/memory-<ос>-<арх>.md (+ .json). Цель
SYN-72: до 200 МБ в простое без окна.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import platform
import subprocess
import sys
import tempfile
import time
import urllib.request
from contextlib import AsyncExitStack, suppress
from dataclasses import asdict, dataclass, field
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "packaging" / "dist"
TARGET_MB = 200
MB = 1024 * 1024


@dataclass
class Sample:
    scenario: str
    processes: list[dict[str, object]] = field(default_factory=list)
    missing_rss: list[str] = field(default_factory=list)
    missing_uss: list[str] = field(default_factory=list)
    rss_mb: float | None = None
    uss_mb: float | None = None

    def add(self, process: psutil.Process, role: str | None) -> None:
        try:
            name = process.name()
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            name = "(unknown)"
        try:
            rss = read_rss(process)
            if rss <= 0:
                raise ValueError("RSS is zero")
        except (
            psutil.NoSuchProcess,
            psutil.AccessDenied,
            OSError,
            ValueError,
            subprocess.SubprocessError,
        ) as exc:
            self.missing_rss.append(f"PID {process.pid} ({name}): {type(exc).__name__}")
            return
        try:
            info = process.memory_full_info()
            uss = info.uss / MB if hasattr(info, "uss") else None
            if uss is None:
                self.missing_uss.append(f"PID {process.pid} ({name}): unsupported")
        except (psutil.NoSuchProcess, psutil.AccessDenied) as exc:
            uss = None
            self.missing_uss.append(f"PID {process.pid} ({name}): {type(exc).__name__}")
        self.processes.append(
            {
                "pid": process.pid,
                "role": role or role_of(name),
                "name": name,
                "rss_mb": rss,
                "uss_mb": uss,
            }
        )


def read_rss(process: psutil.Process) -> float:
    try:
        return process.memory_info().rss / MB
    except psutil.AccessDenied:
        if sys.platform != "darwin":
            raise
        result = subprocess.run(
            ["ps", "-o", "rss=", "-p", str(process.pid)],
            capture_output=True,
            check=True,
            text=True,
            timeout=2,
        )
        return int(result.stdout.strip()) / 1024


def role_of(name: str) -> str:
    name = name.lower()
    if "synex_worker" in name:
        return "worker"
    if name.startswith(("msedgewebview2", "webkit", "com.apple.webkit")):
        return "window"
    return "backend" if "synex" in name or "python" in name else "other"


def snapshot(root: psutil.Process, scenario: str, worker_pid: int) -> Sample:
    sample = Sample(scenario)
    sample.add(root, "backend")
    try:
        children = {child.pid: child for child in root.children(recursive=True)}
        if worker_pid not in children:
            children[worker_pid] = psutil.Process(worker_pid)
    except (psutil.NoSuchProcess, psutil.AccessDenied) as exc:
        sample.missing_rss.append(f"Process tree or worker: {type(exc).__name__}")
        children = {}
    for child in children.values():
        sample.add(child, "worker" if child.pid == worker_pid else None)
    if not sample.missing_rss and sample.processes:
        sample.rss_mb = sum(float(p["rss_mb"]) for p in sample.processes)
        if not sample.missing_uss:
            sample.uss_mb = sum(float(p["uss_mb"]) for p in sample.processes)
    return sample


def wait_for_webview(root: psutil.Process, timeout: float = 25) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        for child in root.children(recursive=True):
            with suppress(psutil.NoSuchProcess, psutil.AccessDenied):
                if role_of(child.name()) == "window":
                    return
        time.sleep(0.25)
    raise SystemExit("Synex did not start a measurable native WebView")


def stop_app(process: subprocess.Popen) -> None:
    children = []
    with suppress(psutil.NoSuchProcess, psutil.AccessDenied):
        children = psutil.Process(process.pid).children(recursive=True)
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
    for child in reversed(children):
        with suppress(psutil.NoSuchProcess, psutil.AccessDenied):
            child.terminate()
    psutil.wait_procs(children, timeout=3)


def start_app(app: Path | None, port: int, data: str, *, window: bool) -> subprocess.Popen:
    env = {
        **os.environ,
        "HOME": data,
        "USERPROFILE": data,
        "LOCALAPPDATA": data,
        "XDG_DATA_HOME": data,
        "XDG_RUNTIME_DIR": data,
        "KEYSTORE_MASTER_KEY": "Zm9yLW1lbW9yeS10ZXN0LW9ubHktMDEyMzQ1Njc4OWE=",
        "PORT": str(port),
        "WS_FAKE_METRICS": "true",
        "OPENSSH_KNOWN_HOSTS": "false",
    }
    if window and sys.platform == "win32":
        env["WEBVIEW2_USER_DATA_FOLDER"] = str(Path(data) / "webview")
    flags = [] if window else ["--headless"]
    if app is not None:
        command = [str(app), *flags]
        cwd = None
    else:
        command = [sys.executable, "-m", "app.desktop", *flags]
        cwd = ROOT / "backend"
    return subprocess.Popen(command, env=env, cwd=cwd)


def wait_ready(port: int, process: subprocess.Popen, timeout: float = 60) -> int:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise SystemExit(f"Synex exited with code {process.returncode}")
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/health", timeout=2) as r:
                worker = json.loads(r.read())["worker"]
            if worker.get("connected") and worker.get("worker_pid"):
                return int(worker["worker_pid"])
        except OSError:
            pass
        time.sleep(0.5)
    raise SystemExit("Synex did not start")


def api(port: int, method: str, path: str, body: object | None = None) -> dict:
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}{path}",
        data=data,
        method=method,
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=60) as response:
        text = response.read().decode()
    return json.loads(text) if text else {}


def run_with_clients(port: int, paths: list[str], seconds: float, measure) -> Sample:
    async def main() -> Sample:
        from websockets.asyncio.client import connect

        async def drain(socket) -> None:
            async for _ in socket:
                pass

        async with AsyncExitStack() as stack:
            readers = {}
            try:
                for path in paths:
                    socket = await stack.enter_async_context(
                        connect(f"ws://127.0.0.1:{port}{path}", max_size=None)
                    )
                    async with asyncio.timeout(10):
                        hello = json.loads(await socket.recv())
                    if hello.get("type") != "hello":
                        raise RuntimeError(f"{path} did not send a WebSocket hello")
                    readers[asyncio.create_task(drain(socket))] = path

                done, _ = await asyncio.wait(
                    readers, timeout=seconds, return_when=asyncio.FIRST_COMPLETED
                )
                for reader in done:
                    reader.result()
                    raise RuntimeError(f"{readers[reader]} closed before the memory sample")
                return measure()
            finally:
                for reader in readers:
                    reader.cancel()
                await asyncio.gather(*readers, return_exceptions=True)

    return asyncio.run(main())


def trust_and_connect(port: int, ssh: str, key: str) -> str:
    user, _, address = ssh.partition("@")
    host, _, port_text = address.partition(":")
    body = {
        "host": host,
        "port": int(port_text or 22),
        "username": user,
        "key_path": key,
    }
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}/api/ssh/sessions",
        data=json.dumps(body).encode(),
        method="POST",
        headers={"Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return json.loads(response.read())["session_id"]
    except urllib.error.HTTPError as e:
        data = json.loads(e.read())
        if data.get("error") != "ssh_host_key_unknown":
            raise SystemExit(f"SSH connect failed: {data}") from None
        api(port, "POST", "/api/ssh/known-hosts", {
            "host": host, "port": int(port_text or 22),
            "fingerprint": data["host_key"]["fingerprint"],
        })  # fmt: skip
        with urllib.request.urlopen(request, timeout=60) as response:
            return json.loads(response.read())["session_id"]


def report(samples: list[Sample], meta: dict[str, object]) -> str:
    def memory(sample: Sample, role: str, metric: str) -> float | None:
        values = [p[f"{metric}_mb"] for p in sample.processes if p["role"] == role]
        if values and not sample.missing_rss and None not in values:
            return sum(map(float, values))
        return None

    window_columns = [
        metric
        for metric in ("rss", "uss")
        if meta["window"]
        and any(memory(sample, "window", metric) is not None for sample in samples)
    ]
    header = ["Scenario", "Backend USS", "Worker USS"]
    header += [f"WebView {metric.upper()}" for metric in window_columns]
    header += ["Total USS", "Total RSS"]

    lines = [
        f"# Synex memory: {meta['version']} on {meta['os']}",
        "",
        f"{meta['when']}, {meta['what']}, settle {meta['settle']} s.",
        "RSS counts shared libraries in every process. USS counts private memory.",
        "",
        "| " + " | ".join(header) + " |",
        "|---" + "|---:" * (len(header) - 1) + "|",
    ]
    if window_columns:
        lines[4:4] = [
            "The WebView columns count renderer child processes. "
            "In-process GUI memory is included in Backend."
        ]

    def fmt(value: float | None) -> str:
        return "N/A" if value is None else f"{value:.1f} MB"

    for sample in samples:
        cells = [fmt(memory(sample, role, "uss")) for role in ("backend", "worker")]
        cells.extend(fmt(memory(sample, "window", metric)) for metric in window_columns)
        cells.extend((fmt(sample.uss_mb), fmt(sample.rss_mb)))
        lines.append(f"| {sample.scenario} | " + " | ".join(cells) + " |")
    for sample in samples:
        if sample.missing_rss or sample.missing_uss:
            lines.append("")
            lines.extend(f"- {sample.scenario}, RSS: {error}" for error in sample.missing_rss)
            lines.extend(f"- {sample.scenario}, USS: {error}" for error in sample.missing_uss)
    idle = samples[0]
    if meta["window"]:
        lines += ["", "The 200 MB idle target (SYN-72) applies to the headless run.", ""]
    elif idle.rss_mb is None:
        lines += ["", "Idle RSS measurement incomplete. No result for SYN-72.", ""]
    else:
        verdict = "meets" if idle.rss_mb <= TARGET_MB else "exceeds"
        lines += [
            "",
            f"Idle total RSS {fmt(idle.rss_mb)} {verdict} the {TARGET_MB} MB target (SYN-72).",
            "",
        ]
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description="Measure Synex memory")
    parser.add_argument("--app", type=Path, help="built Synex executable")
    parser.add_argument("--port", type=int, default=18766)
    parser.add_argument("--settle", type=float, default=20.0)
    parser.add_argument("--window", action="store_true", help="measure with the app window")
    parser.add_argument("--ssh", help="user@host:port for the SSH scenarios")
    parser.add_argument("--key", help="private key file for --ssh")
    args = parser.parse_args()

    version = (ROOT / "VERSION").read_text().strip()
    os_name = f"{platform.system()} {platform.release()} {platform.machine()}"
    samples: list[Sample] = []
    with tempfile.TemporaryDirectory(prefix="synex-memory-", ignore_cleanup_errors=True) as data:
        process = start_app(args.app, args.port, data, window=args.window)
        try:
            worker_pid = wait_ready(args.port, process)
            root = psutil.Process(process.pid)
            if args.window:
                wait_for_webview(root)
            time.sleep(args.settle)
            samples.append(snapshot(root, "dashboard" if args.window else "idle", worker_pid))
            samples.append(
                run_with_clients(
                    args.port,
                    ["/ws"],
                    args.settle,
                    lambda: snapshot(root, "ui (/ws, metrics)", worker_pid),
                )
            )
            if args.ssh and args.key:
                session = trust_and_connect(args.port, args.ssh, args.key)
                api(
                    args.port,
                    "POST",
                    f"/api/ssh/sessions/{session}/exec",
                    {"command": "uname -a"},
                )
                server = api(args.port, "GET", f"/api/ssh/sessions/{session}")
                server_id = f"{server['host'].lower()}:{server['port']}"
                paths = [
                    "/ws",
                    f"/api/ssh/sessions/{session}/ws",
                    f"/api/logs/servers/{server_id}/journal/ws?lines=200",
                ]
                samples.append(
                    run_with_clients(
                        args.port, paths, args.settle,
                        lambda: snapshot(root, "ssh: 1 session, terminal, live log", worker_pid),
                    )
                )  # fmt: skip
                for _ in range(4):
                    trust_and_connect(args.port, args.ssh, args.key)
                samples.append(
                    run_with_clients(
                        args.port,
                        paths,
                        args.settle,
                        lambda: snapshot(root, "ssh: 5 sessions", worker_pid),
                    )
                )
        finally:
            stop_app(process)

    meta = {
        "version": version,
        "os": os_name,
        "when": time.strftime("%Y-%m-%d %H:%M"),
        "what": (f"build {args.app.name}" if args.app else "from sources")
        + (" with native window" if args.window else " without a window"),
        "window": args.window,
        "settle": args.settle,
    }
    text = report(samples, meta)
    print(text)
    DIST.mkdir(parents=True, exist_ok=True)
    arch = platform.machine().lower()
    suffix = "-window" if args.window else ""
    stem = DIST / f"memory-{platform.system().lower()}-{arch}{suffix}"
    stem.with_suffix(".md").write_text(text, encoding="utf-8")
    stem.with_suffix(".json").write_text(
        json.dumps({"meta": meta, "samples": [asdict(s) for s in samples]}, indent=2),
        encoding="utf-8",
    )
    missing_window = args.window and any(
        not any(p["role"] == "window" for p in sample.processes) for sample in samples
    )
    return int(missing_window or any(sample.rss_mb is None for sample in samples))


if __name__ == "__main__":
    raise SystemExit(main())
