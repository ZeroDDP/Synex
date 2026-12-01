import sys
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path


def _app_version() -> str:
    root = (
        Path(sys._MEIPASS) if getattr(sys, "frozen", False) else Path(__file__).resolve().parents[2]
    )
    version_file = root / "VERSION"
    if version_file.is_file():
        return version_file.read_text(encoding="utf-8").strip()
    try:
        return version("synex")
    except PackageNotFoundError:
        return "dev"


__version__ = _app_version()
