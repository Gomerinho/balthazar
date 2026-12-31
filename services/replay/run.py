#!/usr/bin/env python3
"""Deterministic HTML/JSON cassette replay runner for Python sidecar parsers.

Usage (from the repository root):
  services/.venv/chromium/bin/python services/replay/run.py
  services/.venv/chromium/bin/python services/replay/run.py --provider fortuneo
  services/.venv/chromium/bin/python services/replay/run.py --cassette error_invalid_balance --json
"""

import argparse
import asyncio
import json
import sys
from pathlib import Path

# Allow running both as `python services/replay/run.py` and `python -m replay.run`.
if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from replay import bpce, fortuneo, lbp, revolut
from replay.common import ReplayCase, ReplayOutcome, json_safe

PROVIDERS = ("fortuneo", "bpce", "revolut", "lbp")


def _all_cases() -> list[ReplayCase]:
    return [
        *fortuneo.cases(),
        *bpce.cases(),
        *revolut.cases(),
        *lbp.cases(),
    ]


def _select_cases(provider: str, cassette: str | None) -> list[ReplayCase]:
    selected = _all_cases()
    if provider != "all":
        selected = [c for c in selected if c.provider == provider]
    if cassette:
        selected = [c for c in selected if cassette in c.cassette or cassette == f"{c.provider}/{c.cassette}"]
    return selected


async def _run_cases(cases: list[ReplayCase]) -> list[ReplayOutcome]:
    return [await case.run() for case in cases]


def _format_text(outcomes: list[ReplayOutcome]) -> str:
    lines: list[str] = []
    for outcome in outcomes:
        status = "OK" if outcome.ok else "FAIL"
        line = f"[{status}] {outcome.provider}/{outcome.cassette} ({outcome.kind})"
        if outcome.error:
            line += f": {outcome.error}"
        lines.append(line)
    passed = sum(1 for o in outcomes if o.ok)
    lines.append(f"\n{passed}/{len(outcomes)} replay cassettes passed")
    return "\n".join(lines) + "\n"


def _format_json(outcomes: list[ReplayOutcome]) -> str:
    payload = [
        {
            "provider": o.provider,
            "cassette": o.cassette,
            "kind": o.kind,
            "ok": o.ok,
            "summary": json_safe(o.summary),
            "error": o.error,
        }
        for o in outcomes
    ]
    return json.dumps(payload, indent=2, sort_keys=True) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Replay anonymized HTML/JSON cassettes through real sidecar parsers.")
    parser.add_argument(
        "--provider",
        choices=("all", *PROVIDERS),
        default="all",
        help="Limit replay to one sidecar provider (default: all).",
    )
    parser.add_argument(
        "--cassette",
        default=None,
        help="Filter cassettes by name substring or provider/name.",
    )
    parser.add_argument(
        "--list",
        action="store_true",
        help="List available replay cassettes and exit.",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Emit deterministic JSON results.",
    )
    args = parser.parse_args(argv)

    selected = _select_cases(args.provider, args.cassette)
    if not selected:
        sys.stderr.write("No replay cassettes matched the given filters.\n")
        return 2

    if args.list:
        for case in selected:
            sys.stdout.write(f"{case.provider}/{case.cassette} ({case.kind})\n")
        return 0

    outcomes = asyncio.run(_run_cases(selected))
    output = _format_json(outcomes) if args.json else _format_text(outcomes)
    sys.stdout.write(output)
    return 0 if all(o.ok for o in outcomes) else 1


if __name__ == "__main__":
    raise SystemExit(main())
