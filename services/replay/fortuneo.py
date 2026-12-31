"""Deterministic replay cases for `services/fortuneo-auth/fortuneo_parser.py`."""

from decimal import Decimal
from typing import Any

from .common import CASSETTES_DIR, SERVICES_DIR, ReplayCase, ReplayOutcome, load_module

_CASSETTES = CASSETTES_DIR / "fortuneo"


def _parser() -> Any:
    return load_module(
        "picsou_replay_fortuneo_parser",
        SERVICES_DIR / "fortuneo-auth" / "fortuneo_parser.py",
    )


async def _replay_equipment_multipart() -> ReplayOutcome:
    fp = _parser()
    raw = (_CASSETTES / "equipment_multipart.txt").read_text(encoding="utf-8")
    equipment = fp.parse_equipment_multipart(raw)
    extracted = fp.extract_accounts_from_equipment(equipment)
    folded = fp.fold_cash_pockets_into_securities_accounts(extracted)
    by_id = {acc["webId"]: acc for acc in folded}

    ok = (
        len(extracted) == 6
        and len(folded) == 5
        and by_id["acct-chk-001"]["balanceEur"] == Decimal("1250.40")
        and by_id["acct-chk-001"]["cashBalance"] == Decimal("1250.40")
        and by_id["acct-cto-001"]["cashBalance"] == Decimal("420.10")
        and by_id["acct-pea-001"]["cashBalance"] is None
        and by_id["acct-av-001"]["type"] == "ASSURANCE_VIE"
        and by_id["acct-av-001"]["cashBalance"] is None
    )
    return ReplayOutcome(
        provider="fortuneo",
        cassette="equipment_multipart",
        kind="happy",
        ok=ok,
        summary={
            "extractedCount": len(extracted),
            "foldedCount": len(folded),
            "ctoCashBalance": by_id["acct-cto-001"]["cashBalance"],
            "checkingBalance": by_id["acct-chk-001"]["balanceEur"],
        },
        error=None if ok else "unexpected equipment multipart parse result",
    )


async def _replay_equipment_malformed() -> ReplayOutcome:
    fp = _parser()
    raw = (_CASSETTES / "equipment_malformed.txt").read_text(encoding="utf-8")
    try:
        equipment = fp.parse_equipment_multipart(raw)
        fp.extract_accounts_from_equipment(equipment)
    except fp.PortfolioFormatError as exc:
        return ReplayOutcome(
            provider="fortuneo",
            cassette="equipment_malformed",
            kind="error",
            ok=True,
            summary={"raised": type(exc).__name__, "reason": str(exc)},
        )
    return ReplayOutcome(
        provider="fortuneo",
        cassette="equipment_malformed",
        kind="error",
        ok=False,
        error="expected PortfolioFormatError on malformed monetary amount",
    )


async def _replay_positions_pea() -> ReplayOutcome:
    fp = _parser()
    html = (_CASSETTES / "positions_pea.html").read_text(encoding="utf-8")
    positions = fp.parse_portfolio_positions(html)
    summary = fp.parse_portfolio_summary(html)
    legacy_ids = fp.parse_legacy_account_ids(html)

    ok = (
        len(positions) == 2
        and positions[0]["isin"] == "FR0000000001"
        and positions[0]["label"] == "SYNTHETIC WORLD ETF"
        and positions[0]["quantity"] == Decimal(10)
        and positions[0]["currentValueEur"] == Decimal("2150.00")
        and positions[0]["pnlEur"] == Decimal("150.00")
        and positions[1]["isin"] == "LU0000000002"
        and positions[1]["quantity"] == Decimal("2.5")
        and positions[1]["pnlEur"] is None
        and summary["securitiesEur"] == Decimal("2650.00")
        and summary["cashEur"] == Decimal("150.25")
        and summary["totalEur"] == Decimal("2800.25")
        and legacy_ids.get("pea") == "0123456789abcdef0123456789abcdef"
        and legacy_ids.get("compte-titres-pea") == "fedcba9876543210fedcba987654321"
    )
    return ReplayOutcome(
        provider="fortuneo",
        cassette="positions_pea",
        kind="happy",
        ok=ok,
        summary={
            "positionCount": len(positions),
            "securitiesEur": summary["securitiesEur"],
            "cashEur": summary["cashEur"],
            "legacySegments": sorted(legacy_ids),
        },
        error=None if ok else "unexpected positions/summary parse result",
    )


async def _replay_positions_missing_field() -> ReplayOutcome:
    fp = _parser()
    html = (_CASSETTES / "positions_missing_field.html").read_text(encoding="utf-8")
    try:
        fp.parse_portfolio_positions(html)
    except fp.PortfolioFormatError as exc:
        return ReplayOutcome(
            provider="fortuneo",
            cassette="positions_missing_field",
            kind="error",
            ok=True,
            summary={"raised": type(exc).__name__},
        )
    return ReplayOutcome(
        provider="fortuneo",
        cassette="positions_missing_field",
        kind="error",
        ok=False,
        error="expected PortfolioFormatError when valuation cell is missing",
    )


async def _replay_securities_history() -> ReplayOutcome:
    fp = _parser()
    html = (_CASSETTES / "securities_history.html").read_text(encoding="utf-8")
    raw_ops = fp.parse_securities_history(html)
    referential = fp.parse_securities_referential(html)
    attached, unmatched = fp.attach_securities_isins(raw_ops, referential)
    fingerprinted = fp.fingerprint_securities_history(attached)
    classified = [fp.classify_securities_operation(op["operation"]) for op in fingerprinted]
    ignored = [fp.is_ignored_securities_operation(op["operation"]) for op in fingerprinted]

    ok = (
        len(fingerprinted) == 5
        and unmatched == 1
        and fingerprinted[0]["isin"] == "FR0000000001"
        and fingerprinted[0]["netAmount"] == Decimal("-1001.95")
        and classified == ["BUY", "DIVIDEND", None, "BUY", None]
        and ignored == [False, False, True, False, False]
        and all(op["externalId"].startswith("ft_h_") for op in fingerprinted)
    )
    return ReplayOutcome(
        provider="fortuneo",
        cassette="securities_history",
        kind="happy",
        ok=ok,
        summary={
            "operationCount": len(fingerprinted),
            "unmatchedIsinCount": unmatched,
            "classifiedTypes": classified,
            "ignoredCount": sum(ignored),
        },
        error=None if ok else "unexpected securities history parse result",
    )


async def _replay_securities_history_bad_date() -> ReplayOutcome:
    fp = _parser()
    html = (_CASSETTES / "securities_history_bad_date.html").read_text(encoding="utf-8")
    try:
        fp.parse_securities_history(html)
    except fp.PortfolioFormatError as exc:
        return ReplayOutcome(
            provider="fortuneo",
            cassette="securities_history_bad_date",
            kind="error",
            ok=True,
            summary={"raised": type(exc).__name__, "reason": str(exc)},
        )
    return ReplayOutcome(
        provider="fortuneo",
        cassette="securities_history_bad_date",
        kind="error",
        ok=False,
        error="expected PortfolioFormatError on malformed history date",
    )


async def _replay_cash_history() -> ReplayOutcome:
    fp = _parser()
    html = (_CASSETTES / "cash_history.html").read_text(encoding="utf-8")
    movements = fp.fingerprint_cash_history(fp.parse_cash_history(html))
    declared_total = fp.parse_cash_history_total(html)
    announced_cash = fp.parse_announced_cash(html)

    ok = (
        len(movements) == 3
        and declared_total == 3
        and announced_cash == Decimal("150.25")
        and [m["txType"] for m in movements] == ["DEPOSIT", None, "WITHDRAWAL"]
        and all(m["externalId"].startswith("ft_c_") for m in movements)
    )
    return ReplayOutcome(
        provider="fortuneo",
        cassette="cash_history",
        kind="happy",
        ok=ok,
        summary={
            "movementCount": len(movements),
            "declaredTotal": declared_total,
            "announcedCash": announced_cash,
        },
        error=None if ok else "unexpected cash history parse result",
    )


def cases() -> list[ReplayCase]:
    return [
        ReplayCase("fortuneo", "equipment_multipart", "happy", _replay_equipment_multipart),
        ReplayCase("fortuneo", "equipment_malformed", "error", _replay_equipment_malformed),
        ReplayCase("fortuneo", "positions_pea", "happy", _replay_positions_pea),
        ReplayCase("fortuneo", "positions_missing_field", "error", _replay_positions_missing_field),
        ReplayCase("fortuneo", "securities_history", "happy", _replay_securities_history),
        ReplayCase("fortuneo", "securities_history_bad_date", "error", _replay_securities_history_bad_date),
        ReplayCase("fortuneo", "cash_history", "happy", _replay_cash_history),
    ]
