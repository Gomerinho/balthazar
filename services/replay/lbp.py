"""Deterministic replay cases for `services/lbp-auth/parsers.py` and `HttpxBankClient`."""

import json
from decimal import Decimal
from typing import Any

import httpx

from .common import CASSETTES_DIR, SERVICES_DIR, ReplayCase, ReplayOutcome, load_module

_CASSETTES = CASSETTES_DIR / "lbp"
_LBP_DIR = SERVICES_DIR / "lbp-auth"


def _lbp_modules() -> tuple[Any, Any]:
    parsers_mod = load_module("parsers", _LBP_DIR / "parsers.py", extra_sys_path=_LBP_DIR)
    bank_mod = load_module("picsou_replay_lbp_bank", _LBP_DIR / "bank.py", extra_sys_path=_LBP_DIR)
    return parsers_mod, bank_mod


async def _replay_happy_bank_client() -> ReplayOutcome:
    _, bank_mod = _lbp_modules()
    ccp_html = (_CASSETTES / "happy_ccp_synthesis.html").read_text(encoding="utf-8")
    ep_html = (_CASSETTES / "happy_ep_synthesis.html").read_text(encoding="utf-8")
    ccp_stmt = (_CASSETTES / "happy_ccp_statement.html").read_text(encoding="utf-8")
    ep_stmt = (_CASSETTES / "happy_ep_statement.html").read_text(encoding="utf-8")

    def handler(request: httpx.Request) -> httpx.Response:
        path = request.url.path
        if path == bank_mod.SYNTHESE_CCP:
            return httpx.Response(200, text=ccp_html)
        if path == bank_mod.SYNTHESE_EP:
            return httpx.Response(200, text=ep_html)
        if path == bank_mod.RELEVE_CCP:
            return httpx.Response(200, text=ccp_stmt)
        if path == bank_mod.RELEVE_CNE:
            return httpx.Response(200, text=ep_stmt)
        return httpx.Response(404, text="not-found")

    client = bank_mod.HttpxBankClient(transport=httpx.MockTransport(handler))
    session_state = json.dumps(
        {
            "cookies": [
                {
                    "name": "replay_session",
                    "value": "example",
                    "domain": "voscomptesenligne.labanquepostale.fr",
                    "path": "/",
                }
            ]
        }
    )
    result = await client.accounts(session_state)
    accounts = result["accounts"]
    by_kind = {acc["kind"]: acc for acc in accounts}

    ok = (
        len(accounts) == 2
        and Decimal(by_kind["CURRENT_ACCOUNT"]["balance"]) == Decimal("1250.40")
        and len(by_kind["CURRENT_ACCOUNT"]["transactions"]) == 2
        and Decimal(by_kind["LIVRET_A"]["balance"]) == Decimal("3500.00")
        and by_kind["LIVRET_A"]["transactions"] == []
    )
    return ReplayOutcome(
        provider="lbp",
        cassette="happy_accounts",
        kind="happy",
        ok=ok,
        summary={
            "accountKinds": [a["kind"] for a in accounts],
            "ccpTxCount": len(by_kind["CURRENT_ACCOUNT"]["transactions"]),
            "livretATxCount": len(by_kind["LIVRET_A"]["transactions"]),
        },
        error=None if ok else "unexpected LBP BankClient replay result",
    )


async def _replay_non_eur_balance() -> ReplayOutcome:
    parsers_mod, _ = _lbp_modules()
    html = (_CASSETTES / "error_non_eur_balance.html").read_text(encoding="utf-8")
    try:
        parsers_mod.parse_account_cards(html)
    except parsers_mod.FormatError as exc:
        return ReplayOutcome(
            provider="lbp",
            cassette="error_non_eur_balance",
            kind="error",
            ok=True,
            summary={"raised": type(exc).__name__, "errorCode": exc.code},
        )
    return ReplayOutcome(
        provider="lbp",
        cassette="error_non_eur_balance",
        kind="error",
        ok=False,
        error="expected FormatError on non-EUR balance",
    )


async def _replay_missing_table() -> ReplayOutcome:
    parsers_mod, _ = _lbp_modules()
    html = (_CASSETTES / "error_missing_table.html").read_text(encoding="utf-8")
    try:
        parsers_mod.parse_transactions(html)
    except parsers_mod.FormatError as exc:
        return ReplayOutcome(
            provider="lbp",
            cassette="error_missing_table",
            kind="error",
            ok=True,
            summary={"raised": type(exc).__name__, "errorCode": exc.code},
        )
    return ReplayOutcome(
        provider="lbp",
        cassette="error_missing_table",
        kind="error",
        ok=False,
        error="expected FormatError when statement table is absent",
    )


def cases() -> list[ReplayCase]:
    return [
        ReplayCase("lbp", "happy_accounts", "happy", _replay_happy_bank_client),
        ReplayCase("lbp", "error_non_eur_balance", "error", _replay_non_eur_balance),
        ReplayCase("lbp", "error_missing_table", "error", _replay_missing_table),
    ]
