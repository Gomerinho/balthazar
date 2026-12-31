"""Deterministic replay cases for BPCE (`accounts_parser.py` and sidecar `_TRANSPORT`)."""

import json
from datetime import date
from decimal import Decimal
from typing import Any

import httpx

from .common import CASSETTES_DIR, SERVICES_DIR, ReplayCase, ReplayOutcome, ensure_base_on_path, load_module

_CASSETTES = CASSETTES_DIR / "bpce"


def _load_bpce() -> tuple[Any, Any]:
    ensure_base_on_path()
    from bpce import accounts_parser, fetcher  # noqa: PLC0415

    return accounts_parser, fetcher


def _load_cassette(name: str) -> dict[str, Any]:
    return json.loads((_CASSETTES / name).read_text(encoding="utf-8"))


def _mock_transport(cassette: dict[str, Any]) -> httpx.MockTransport:
    synthesis = cassette["synthesis"]
    transactions = cassette["transactions"]

    def handler(request: httpx.Request) -> httpx.Response:
        if request.url.path.endswith("/augmentedSynthesisViews"):
            return httpx.Response(200, json=synthesis)
        if request.url.path.endswith("/transactions"):
            account_id = request.url.params.get("accountIds", "")
            pages = transactions.get(account_id)
            if not pages:
                return httpx.Response(200, json={"data": [], "meta": {}})
            token = request.url.params.get("pageToken")
            index = int(token) if token and token.isdigit() else 0
            page = pages[index] if index < len(pages) else {"data": [], "meta": {}}
            return httpx.Response(200, json=page)
        return httpx.Response(404, json={"error": "not-found"})

    return httpx.MockTransport(handler)


async def _replay_caisse_epargne_parser_and_transport() -> ReplayOutcome:
    accounts_parser, fetcher = _load_bpce()
    cassette = _load_cassette("caisse_epargne_happy.json")
    today = date.fromisoformat(cassette["today"])

    # 1. Direct parser replay (synthesis + per-account transactions + cards + unsupported).
    parsed = accounts_parser.build_import(cassette["synthesis"], cassette["transactions"], today=today)
    by_id = {acc["externalId"]: acc for acc in parsed["accounts"]}

    # 2. Full transport replay wired through caisse-epargne-auth/main.py's `_TRANSPORT` seam.
    ce_main: Any = load_module("picsou_replay_ce_main", SERVICES_DIR / "caisse-epargne-auth" / "main.py")
    previous = ce_main._TRANSPORT
    ce_main._TRANSPORT = _mock_transport(cassette)
    try:
        fetched = await fetcher.fetch_import(
            ce_main.SITE,
            "replay-access-token",
            transport=ce_main._TRANSPORT,
            today=today,
        )
    finally:
        ce_main._TRANSPORT = previous

    ok = (
        len(parsed["accounts"]) == 3
        and len(parsed["unsupported"]) == 2
        and by_id["100001"]["iban"] == "FR0000000000000000000000000"
        and by_id["900001"]["kind"] == "CARD"
        and by_id["900001"]["nature"] == "DEFERRED_DEBIT"
        and by_id["900001"]["outstanding"] == Decimal("-85.2")
        and by_id["900001"]["nextDueDate"] == date(2026, 3, 31)
        and by_id["100002"]["kind"] == "LIVRET_A"
        and len(fetched["accounts"]) == 3
        and len(fetched["unsupported"]) == 2
        and fetched["unavailable"] == []
    )
    return ReplayOutcome(
        provider="bpce",
        cassette="caisse_epargne_happy",
        kind="happy",
        ok=ok,
        summary={
            "parsedAccounts": [a["kind"] for a in parsed["accounts"]],
            "unsupportedCount": len(parsed["unsupported"]),
            "cardOutstanding": by_id["900001"]["outstanding"],
            "transportAccounts": len(fetched["accounts"]),
        },
        error=None if ok else "unexpected Caisse d'Epargne replay result",
    )


async def _replay_banque_populaire_transport() -> ReplayOutcome:
    _, fetcher = _load_bpce()
    cassette = _load_cassette("banque_populaire_happy.json")
    today = date.fromisoformat(cassette["today"])

    # Wire Banque Populaire's `_TRANSPORT` seam (`SITE.cards == False`, provisional kinds).
    bp_main: Any = load_module("picsou_replay_bp_main", SERVICES_DIR / "banque-populaire-auth" / "main.py")
    previous = bp_main._TRANSPORT
    bp_main._TRANSPORT = _mock_transport(cassette)
    try:
        fetched = await fetcher.fetch_import(
            bp_main.SITE,
            "replay-access-token",
            transport=bp_main._TRANSPORT,
            today=today,
        )
    finally:
        bp_main._TRANSPORT = previous

    kinds = [acc["kind"] for acc in fetched["accounts"]]
    ok = (
        kinds == ["CURRENT_ACCOUNT", "LIVRET_JEUNE", "LEP", "SAVINGS"]
        and "CARD" not in kinds
        and fetched["unsupported"] == []
        and fetched["unavailable"] == []
    )
    return ReplayOutcome(
        provider="bpce",
        cassette="banque_populaire_happy",
        kind="happy",
        ok=ok,
        summary={
            "accountKinds": kinds,
            "cardsSkipped": "CARD" not in kinds,
            "unavailableCount": len(fetched["unavailable"]),
        },
        error=None if ok else "unexpected Banque Populaire transport replay result",
    )


async def _replay_parse_error(cassette_name: str, expected_error_code: str) -> ReplayOutcome:
    accounts_parser, _ = _load_bpce()
    cassette = _load_cassette(f"{cassette_name}.json")
    today = date.fromisoformat(cassette["today"])
    try:
        accounts_parser.build_import(cassette["synthesis"], cassette["transactions"], today=today)
    except accounts_parser.ParseError as exc:
        ok = exc.code == expected_error_code
        return ReplayOutcome(
            provider="bpce",
            cassette=cassette_name,
            kind="error",
            ok=ok,
            summary={"raised": type(exc).__name__, "errorCode": exc.code},
            error=None if ok else f"expected {expected_error_code}, got {exc.code}",
        )
    return ReplayOutcome(
        provider="bpce",
        cassette=cassette_name,
        kind="error",
        ok=False,
        error=f"expected ParseError({expected_error_code})",
    )


async def _replay_invalid_synthesis() -> ReplayOutcome:
    accounts_parser, _ = _load_bpce()
    return await _replay_parse_error("error_invalid_synthesis", accounts_parser.INVALID_SYNTHESIS)


async def _replay_invalid_transactions() -> ReplayOutcome:
    accounts_parser, _ = _load_bpce()
    return await _replay_parse_error("error_invalid_transactions", accounts_parser.INVALID_TRANSACTIONS)


async def _replay_missing_transactions() -> ReplayOutcome:
    accounts_parser, _ = _load_bpce()
    return await _replay_parse_error("error_missing_transactions", accounts_parser.MISSING_TRANSACTIONS)


def cases() -> list[ReplayCase]:
    return [
        ReplayCase("bpce", "caisse_epargne_happy", "happy", _replay_caisse_epargne_parser_and_transport),
        ReplayCase("bpce", "banque_populaire_happy", "happy", _replay_banque_populaire_transport),
        ReplayCase("bpce", "error_invalid_synthesis", "error", _replay_invalid_synthesis),
        ReplayCase("bpce", "error_invalid_transactions", "error", _replay_invalid_transactions),
        ReplayCase("bpce", "error_missing_transactions", "error", _replay_missing_transactions),
    ]
