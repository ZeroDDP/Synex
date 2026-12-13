"""Запуск как приложение (app/desktop.py) и отдача собранного UI backend (UI_DIR)."""

from __future__ import annotations

import os
import sys
from collections.abc import Iterator
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import MagicMock, Mock

import httpx
import pytest

from app import desktop
from app.core.app import create_app
from app.core.config import settings


@pytest.fixture
def clean_env(monkeypatch, tmp_path: Path) -> Iterator[Path]:
    """Папка данных теста и окружение без настроек, которые задаёт desktop. После теста
    окружение возвращается целиком: prepare_environment пишет прямо в os.environ."""
    saved = dict(os.environ)
    for name in ("PORT", "HOST", "UI_DIR", "UI_DEV_SERVER", "SYNEX_VERSION", "DEBUG",
                 "RUST_EXECUTABLE_PATH_WIN32", "RUST_EXECUTABLE_PATH_UNIX"):  # fmt: skip
        os.environ.pop(name, None)
    data = tmp_path / "data"
    monkeypatch.setattr(desktop, "_user_data_dir_early", lambda: data)
    try:
        yield data
    finally:
        os.environ.clear()
        os.environ.update(saved)


def test_prepare_environment_reads_user_settings(clean_env: Path, monkeypatch, tmp_path: Path):
    ui = tmp_path / "ui"
    ui.mkdir()
    (ui / "index.html").write_text('<div id="app"></div>')
    worker = tmp_path / "synex_worker"
    worker.write_text("")
    where = desktop.Layout(frozen=True, root=tmp_path, ui=ui, worker=worker, version="0.1.0")

    env_file = desktop.prepare_environment(where, 8123)
    assert env_file == clean_env / "synex.env"
    assert "DEBUG=true" in env_file.read_text(encoding="utf-8")  # шаблон с подсказками
    assert os.environ["PORT"] == "8123" and os.environ["HOST"] == "127.0.0.1"
    assert os.environ["UI_DIR"] == str(ui)
    assert os.environ["RUST_EXECUTABLE_PATH_UNIX"] == str(worker)
    assert os.environ["UI_DEV_SERVER"] == "false"
    assert os.environ["SYNEX_VERSION"] == "0.1.0"

    # Настройки пользователя из synex.env; переменные окружения важнее файла
    for name in ("PORT", "DEBUG"):
        monkeypatch.delenv(name, raising=False)
    env_file.write_text("PORT=9001\nDEBUG=true\n", encoding="utf-8")
    monkeypatch.setenv("DEBUG", "false")
    desktop.prepare_environment(where, 8123)
    assert os.environ["PORT"] == "9001" and os.environ["DEBUG"] == "false"


def test_layout_from_sources():
    where = desktop.layout()
    assert where.frozen is False
    assert where.root.name == "backend"
    assert where.worker is None  # из исходников воркер ищется как обычно


def test_nothing_runs_on_a_free_port():
    assert desktop.running_synex("http://127.0.0.1:1") is False


def test_version_flag(capsys, monkeypatch):
    monkeypatch.setattr(
        desktop, "layout", lambda: desktop.Layout(False, Path("."), None, None, "0.1.0")
    )
    assert desktop.main(["--version"]) == 0
    assert capsys.readouterr().out.strip() == "Synex 0.1.0"


def test_native_key_picker_is_bound_to_the_local_window(monkeypatch, tmp_path: Path):
    url = "http://127.0.0.1:8000"
    key = str(tmp_path / "SSH keys" / "id_ed25519")
    window = Mock(native=None)
    window.get_current_url.return_value = url + "/"
    window.create_file_dialog.side_effect = [(key,), None, ("relative",), (key,)]
    shown = window.events.shown = MagicMock()
    webview = SimpleNamespace(
        OPEN_DIALOG=10, SAVE_DIALOG=30, create_window=Mock(return_value=window), start=Mock()
    )
    monkeypatch.setitem(sys.modules, "webview", webview)

    assert desktop.open_window(url, "Synex", prefer_browser=False) is True
    assert webview.create_window.call_args.kwargs["background_color"] == "#0e1117"
    if sys.platform == "win32":
        shown.__iadd__.assert_called_once_with(desktop._style_windows_caption)
    api = webview.create_window.call_args.kwargs["js_api"]
    assert api.choose_ssh_key() == key
    window.create_file_dialog.assert_called_once_with(webview.OPEN_DIALOG, allow_multiple=False)
    assert api.choose_ssh_key() is None  # cancelled
    assert api.choose_ssh_key() is None  # relative path
    window.get_current_url.side_effect = [url, "https://example.org"]
    assert api.choose_ssh_key() is None  # navigated while the dialog was open
    window.get_current_url.side_effect = None
    window.get_current_url.return_value = "http://127.0.0.1:5173/"
    assert api.choose_ssh_key() is None
    assert window.create_file_dialog.call_count == 4


def test_native_save_dialog_accepts_path_on_each_renderer(tmp_path: Path):
    url = "http://127.0.0.1:8000"
    path = str(tmp_path / "report.txt")
    api = desktop.DesktopApi(url, 10, 30)
    window = api._window = Mock(native=None)
    window.get_current_url.return_value = url
    window.create_file_dialog.side_effect = [path, (path,), None]
    assert api.choose_download_path("../report.txt") == path
    window.create_file_dialog.assert_called_once_with(
        30, allow_multiple=False, save_filename=".._report.txt"
    )
    assert api.choose_download_path("report.txt") == path
    assert api.choose_download_path("report.txt") is None
    window.get_current_url.return_value = "https://example.org"
    assert api.choose_download_path("report.txt") is None
    assert window.create_file_dialog.call_count == 3


def test_browser_mode_skips_the_native_window(monkeypatch):
    webview = SimpleNamespace(create_window=Mock())
    monkeypatch.setitem(sys.modules, "webview", webview)
    browser = Mock()
    monkeypatch.setattr(desktop.webbrowser, "open", browser)
    url = "http://127.0.0.1:8000"

    assert desktop.open_window(url, "Synex", prefer_browser=True) is False
    browser.assert_called_once_with(url)
    webview.create_window.assert_not_called()


def test_port_argument_overrides_desktop_settings(clean_env: Path, monkeypatch):
    clean_env.mkdir()
    (clean_env / desktop.ENV_FILE).write_text("PORT=9001\nHOST=::1\n", encoding="utf-8")
    monkeypatch.setenv("PORT", "9002")
    running = Mock(return_value=True)
    monkeypatch.setattr(desktop, "running_synex", running)

    assert desktop.main(["--port", "9003", "--headless"]) == 0
    running.assert_called_once_with("http://[::1]:9003")


def test_desktop_does_not_reuse_an_unrelated_service(monkeypatch):
    response = SimpleNamespace(read=lambda: b'{"status": "ok"}')
    request = Mock()
    request.return_value.__enter__ = Mock(return_value=response)
    request.return_value.__exit__ = Mock(return_value=False)
    monkeypatch.setattr(desktop.urllib.request, "urlopen", request)
    assert desktop.running_synex("http://127.0.0.1:8000") is False


async def test_backend_serves_the_built_ui(monkeypatch, tmp_path: Path):
    ui = tmp_path / "dist"
    (ui / "assets").mkdir(parents=True)
    (ui / "index.html").write_text('<div id="app"></div>')
    (ui / "assets" / "app.js").write_text("console.log(1)")
    monkeypatch.setattr(settings, "UI_DIR", ui)
    app = create_app()
    transport = httpx.ASGITransport(app=app)
    async with httpx.AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        page = await client.get("/")
        assert page.status_code == 200 and 'id="app"' in page.text
        assert (await client.get("/assets/app.js")).text == "console.log(1)"
        # API важнее UI: неизвестный путь под /api — обычный JSON 404
        missing = await client.get("/api/nothing")
        assert missing.status_code == 404 and missing.json() == {"detail": "Not Found"}
        assert (await client.get("/api/health")).status_code == 200


async def test_no_ui_without_ui_dir(monkeypatch):
    monkeypatch.setattr(settings, "UI_DIR", None)
    transport = httpx.ASGITransport(app=create_app())
    async with httpx.AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        assert (await client.get("/")).status_code == 404
