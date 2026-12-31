"""Shared types and module loading helpers for deterministic sidecar replay."""

import importlib.util
import sys
from collections.abc import Awaitable, Callable
from dataclasses import dataclass, field
from datetime import date
from decimal import Decimal
from pathlib import Path
from types import ModuleType
from typing import Any

SERVICES_DIR = Path(__file__).resolve().parent.parent
CASSETTES_DIR = Path(__file__).resolve().parent / "cassettes"


@dataclass(frozen=True)
class ReplayOutcome:
    """Result of replaying one anonymized cassette through a real parser."""

    provider: str
    cassette: str
    kind: str
    ok: bool
    summary: dict[str, Any] = field(default_factory=dict)
    error: str | None = None


@dataclass(frozen=True)
class ReplayCase:
    """One named replay case bound to its provider."""

    provider: str
    cassette: str
    kind: str
    run: Callable[[], Awaitable[ReplayOutcome]]


def ensure_base_on_path() -> None:
    """Make `services/base` importable without mutating installed environments."""
    base = str(SERVICES_DIR / "base")
    if base not in sys.path:
        sys.path.insert(0, base)


def load_module(module_name: str, file_path: Path, *, extra_sys_path: Path | None = None) -> ModuleType:
    """Load a sidecar Python file under a unique module name."""
    ensure_base_on_path()
    if extra_sys_path is not None:
        extra = str(extra_sys_path)
        if extra not in sys.path:
            sys.path.insert(0, extra)
    existing = sys.modules.get(module_name)
    if existing is not None:
        return existing
    spec = importlib.util.spec_from_file_location(module_name, file_path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Cannot load module from {file_path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[module_name] = module
    spec.loader.exec_module(module)
    return module


def json_safe(value: Any) -> Any:
    """Convert Decimals and dates into deterministic JSON-serializable values."""
    if isinstance(value, Decimal):
        return format(value, "f")
    if isinstance(value, date):
        return value.isoformat()
    if isinstance(value, dict):
        return {str(k): json_safe(v) for k, v in value.items()}
    if isinstance(value, list):
        return [json_safe(item) for item in value]
    return value
